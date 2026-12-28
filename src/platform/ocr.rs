//! OCR：用系统 Vision 识别截图里的文字。
//! `recognize` 是同步调用（100–300ms），只在后台线程调；行过滤、按阅读顺序拼接是纯函数（单测）。

use anyhow::{Context, Result, anyhow};
use objc2::AnyThread;
use objc2::rc::{Retained, autoreleasepool};
use objc2_core_foundation::{CFData, CFRetained};
use objc2_core_graphics::{
    CGBitmapInfo, CGColorRenderingIntent, CGColorSpace, CGDataProvider, CGImage, CGImageAlphaInfo, kCGColorSpaceSRGB,
};
use objc2_foundation::{NSArray, NSDictionary, NSString};
use objc2_vision::{
    VNImageRequestHandler, VNRecognizeTextRequest, VNRecognizeTextRequestRevision3, VNRequest,
    VNRequestTextRecognitionLevel,
};

/// 识别语言。中文必须排在最前：实测顺序反过来（英文在前）时中文整行认错。
const LANGUAGES: [&str; 3] = ["zh-Hans", "zh-Hant", "en-US"];
/// 置信度到这一档及以下、只有一个字的行当作图标丢掉。实测 `.accurate` + 语言纠正只给 0.3 / 0.5 / 1.0 几档，
/// 界面图标常被认成「口」「w」，都在最低档。
const ICON_CONFIDENCE: f32 = 0.3;

/// 识别出的一行：文字，图里的位置（像素，左上原点）。
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub text: String,
    pub rect: (f32, f32, f32, f32),
    pub confidence: f32,
}

/// 识别 RGBA（sRGB、未预乘）图里的文字，按阅读顺序返回。阻塞到识别完。
pub fn recognize(rgba: &[u8], w: usize, h: usize) -> Result<Vec<Line>> {
    let image = cgimage(rgba, w, h)
        .context(crate::msg!("截图转 CGImage 失败", "Couldn't convert the screenshot to an image"))?;
    let lines = autoreleasepool(|_| -> Result<Vec<Line>> {
        // SAFETY：CGImage 有效，选项字典为空。
        let handler = unsafe {
            VNImageRequestHandler::initWithCGImage_options(VNImageRequestHandler::alloc(), &image, &NSDictionary::new())
        };
        let request = VNRecognizeTextRequest::new();
        // SAFETY：Revision3 是 macOS 13 起的常量，Info.plist 的最低系统是 14。
        unsafe { request.setRevision(VNRecognizeTextRequestRevision3) };
        // `.fast` 不支持中文
        request.setRecognitionLevel(VNRequestTextRecognitionLevel::Accurate);
        request.setUsesLanguageCorrection(true);
        let languages: Vec<Retained<NSString>> = LANGUAGES.iter().map(|s| NSString::from_str(s)).collect();
        request.setRecognitionLanguages(&NSArray::from_retained_slice(&languages));
        let base: &VNRequest = &request;
        handler
            .performRequests_error(&NSArray::from_slice(&[base]))
            .map_err(|e| anyhow!("{}", e.localizedDescription()))?;
        let mut out = Vec::new();
        for observation in request.results().unwrap_or_default().iter() {
            let Some(top) = observation.topCandidates(1).firstObject() else { continue };
            // SAFETY：结果里的观察都是 VNRecognizedTextObservation，boundingBox 是普通属性。
            let bb = unsafe { observation.boundingBox() };
            let rect = top_left((bb.origin.x, bb.origin.y, bb.size.width, bb.size.height), w, h);
            out.push(Line { text: top.string().to_string(), rect, confidence: top.confidence() });
        }
        Ok(out)
    })?;
    Ok(lines.into_iter().filter(keep).collect())
}

/// RGBA → CGImage（像素拷进 CFData，CGImage 自己持有）。
fn cgimage(rgba: &[u8], w: usize, h: usize) -> Option<CFRetained<CGImage>> {
    if rgba.len() != w * h * 4 || w == 0 || h == 0 {
        return None;
    }
    let data = CFData::from_bytes(rgba);
    let provider = CGDataProvider::with_cf_data(Some(&data))?;
    // SAFETY：读系统导出的常量。
    let space = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }))?;
    let info = CGBitmapInfo(CGImageAlphaInfo::Last.0);
    // SAFETY：尺寸、步长和数据长度一致（上面已校验），解码表为空。
    unsafe {
        CGImage::new(
            w,
            h,
            8,
            32,
            w * 4,
            Some(&space),
            info,
            Some(&provider),
            std::ptr::null(),
            false,
            CGColorRenderingIntent::RenderingIntentDefault,
        )
    }
}

/// Vision 的归一化框（原点左下）→ 像素框（原点左上）。
fn top_left(bb: (f64, f64, f64, f64), w: usize, h: usize) -> (f32, f32, f32, f32) {
    let (w, h) = (w as f64, h as f64);
    let (x, y, bw, bh) = bb;
    ((x * w) as f32, ((1.0 - y - bh) * h) as f32, (bw * w) as f32, (bh * h) as f32)
}

/// 丢掉多半是图标的行：只有一个字、置信度在最低档。
fn keep(line: &Line) -> bool {
    let text = line.text.trim();
    !text.is_empty() && !(text.chars().count() == 1 && line.confidence <= ICON_CONFIDENCE)
}

/// 竖向空白缝至少这么多倍行高才算分栏（侧边栏和正文之间的缝）。
const GUTTER_LINES: f32 = 3.0;

/// 按阅读顺序拼成文字：先按竖向空白缝分栏（栏从左到右），栏内竖直方向重叠过半的算同一行，
/// 行内从左到右用空格隔开，行与行换行。实测整屏识别时侧边栏条目和正文同一高度的行会被拼到一起，所以要先分栏。
pub fn to_text(lines: &[Line]) -> String {
    columns(lines).iter().map(|column| rows_text(column)).filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n")
}

/// 按竖向空白缝分栏：所有行在 x 方向都没盖到、宽度够的缝才切；切出来只有一行的栏并回左边
/// （卡片里「This computer」右边隔得很远的「Save」仍然和它同一行，不单独成栏）。
fn columns(lines: &[Line]) -> Vec<Vec<&Line>> {
    if lines.is_empty() {
        return Vec::new();
    }
    let mut heights: Vec<f32> = lines.iter().map(|l| l.rect.3).collect();
    heights.sort_by(f32::total_cmp);
    let min_gap = heights[heights.len() / 2] * GUTTER_LINES;
    let mut spans: Vec<(f32, f32)> = lines.iter().map(|l| (l.rect.0, l.rect.0 + l.rect.2)).collect();
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    // 扫一遍合并重叠的 x 区间，区间之间够宽的空白就是切点
    let mut cuts = Vec::new();
    let mut reach = spans[0].1;
    for &(x0, x1) in &spans[1..] {
        if x0 - reach >= min_gap {
            cuts.push((reach + x0) / 2.0);
        }
        reach = reach.max(x1);
    }
    let mut groups: Vec<Vec<&Line>> = vec![Vec::new(); cuts.len() + 1];
    for line in lines {
        let index = cuts.iter().filter(|&&c| line.rect.0 > c).count();
        groups[index].push(line);
    }
    let mut out: Vec<Vec<&Line>> = Vec::new();
    for group in groups {
        match out.last_mut() {
            Some(prev) if group.len() < 2 || prev.len() < 2 => prev.extend(group),
            _ => out.push(group),
        }
    }
    out
}

fn rows_text(lines: &[&Line]) -> String {
    let mut sorted: Vec<&Line> = lines.to_vec();
    sorted.sort_by(|a, b| a.rect.1.total_cmp(&b.rect.1));
    let mut rows: Vec<Vec<&Line>> = Vec::new();
    for line in sorted {
        let same_row = rows.last().and_then(|row| row.first()).is_some_and(|first| {
            let (a0, a1) = (first.rect.1, first.rect.1 + first.rect.3);
            let (b0, b1) = (line.rect.1, line.rect.1 + line.rect.3);
            let overlap = a1.min(b1) - a0.max(b0);
            overlap > first.rect.3.min(line.rect.3) / 2.0
        });
        match rows.last_mut() {
            Some(row) if same_row => row.push(line),
            _ => rows.push(vec![line]),
        }
    }
    rows.into_iter()
        .map(|mut row| {
            row.sort_by(|a, b| a.rect.0.total_cmp(&b.rect.0));
            row.iter().map(|l| l.text.trim()).collect::<Vec<_>>().join(" ")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str, rect: (f32, f32, f32, f32), confidence: f32) -> Line {
        Line { text: text.into(), rect, confidence }
    }

    #[test]
    fn flips_vision_box_to_top_left_pixels() {
        assert_eq!(top_left((0.1, 0.8, 0.5, 0.1), 1000, 500), (100.0, 50.0, 500.0, 50.0));
        assert_eq!(top_left((0.0, 0.0, 1.0, 1.0), 10, 20), (0.0, 0.0, 10.0, 20.0));
    }

    #[test]
    fn drops_low_confidence_single_glyphs() {
        assert!(!keep(&line("口", (0.0, 0.0, 9.0, 9.0), 0.3)), "图标认成的单字");
        assert!(keep(&line("口", (0.0, 0.0, 9.0, 9.0), 1.0)), "高置信度的单字留着");
        assert!(keep(&line("OK", (0.0, 0.0, 9.0, 9.0), 0.3)), "两个字以上留着");
        assert!(!keep(&line("  ", (0.0, 0.0, 9.0, 9.0), 1.0)), "空白");
    }

    #[test]
    fn joins_lines_in_reading_order() {
        let lines = [
            line("第二行", (10.0, 40.0, 60.0, 20.0), 1.0),
            line("右边", (200.0, 12.0, 40.0, 20.0), 1.0),
            line("第一行", (10.0, 10.0, 60.0, 20.0), 1.0),
        ];
        assert_eq!(to_text(&lines), "第一行 右边\n第二行", "同一行左到右，行间换行");
        assert_eq!(to_text(&[]), "");
    }

    #[test]
    fn sidebar_and_body_are_separate_columns() {
        // 左边侧边栏两行，右边正文两行，高度互相对齐
        let lines = [
            line("New", (10.0, 10.0, 40.0, 20.0), 1.0),
            line("正文第一行", (300.0, 12.0, 300.0, 20.0), 1.0),
            line("Artifacts", (10.0, 40.0, 70.0, 20.0), 1.0),
            line("正文第二行", (300.0, 42.0, 300.0, 20.0), 1.0),
        ];
        assert_eq!(to_text(&lines), "New\nArtifacts\n正文第一行\n正文第二行");
    }

    #[test]
    fn slightly_offset_boxes_stay_on_one_row() {
        // 同一行里不同字号的框上下差几个像素
        let lines =
            [line("Save", (300.0, 104.0, 40.0, 16.0), 1.0), line("This computer", (60.0, 100.0, 120.0, 22.0), 1.0)];
        assert_eq!(to_text(&lines), "This computer Save");
    }
}
