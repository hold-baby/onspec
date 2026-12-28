//! 设计稿叠加的纯逻辑：载入图片、按文件名推断缩放、计算「屏幕 − 设计稿」的差异图。
//!
//! 界面框架没有混合模式，差异只能在 CPU 上逐像素算：两边一样的像素为黑，对不齐的边缘会亮出来
//! （与 Photoshop / PerfectPixel 的 Difference 一致）。

use std::path::Path;

use anyhow::{Context as _, Result};
use image::RgbaImage;

use crate::model::images::Rgba;

use crate::model::snap::Region;

/// 文件名里的 `@2x` / `@3x`：一个逻辑点对应几个图片像素。没有标记时返回 None。
pub fn scale_from_name(path: &Path) -> Option<f32> {
    let stem = path.file_stem()?.to_str()?;
    let tail = if let Some((_, scale, _)) = capture_pin_parts(stem) {
        scale
    } else {
        let (_, suffix) = stem.rsplit_once('@')?;
        suffix.strip_suffix('x')?
    };
    let scale: f32 = tail.parse().ok()?;
    (1.0..=4.0).contains(&scale).then_some(scale)
}

/// 截图钉图文件名中的本地时间、倍率和同秒序号。
pub fn capture_pin_parts(stem: &str) -> Option<(&str, &str, usize)> {
    let (stamp, suffix) = stem.strip_prefix("Onspec-pin-")?.split_once('@')?;
    let (day, time) = stamp.split_once('-')?;
    if day.len() != 8 || time.len() != 6 || !day.bytes().chain(time.bytes()).all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (scale, number) = match suffix.split_once("x-") {
        Some((scale, number)) => (scale, number.parse::<usize>().ok().filter(|&n| n >= 2)?),
        None => (suffix.strip_suffix('x')?, 1),
    };
    (1.0..=4.0).contains(&scale.parse::<f32>().ok()?).then_some((stamp, scale, number))
}

/// GPU 纹理的边长上限（Metal 图集按 16384 截断，超出的图画不出来）。
const MAX_SIDE: u32 = 16384;

fn io_kind(err: &anyhow::Error) -> Option<std::io::ErrorKind> {
    err.chain().find_map(|cause| {
        let io = cause.downcast_ref::<std::io::Error>().or_else(|| match cause.downcast_ref::<image::ImageError>() {
            Some(image::ImageError::IoError(io)) => Some(io),
            _ => None,
        });
        io.map(std::io::Error::kind)
    })
}

pub fn permission_denied(err: &anyhow::Error) -> bool {
    io_kind(err) == Some(std::io::ErrorKind::PermissionDenied)
}

/// 文件路径是外层上下文，真正的失败原因可能在 image 包装的 I/O 错误里。
pub fn load_error(err: &anyhow::Error) -> String {
    use std::io::ErrorKind;
    let damaged = crate::tr!("图片损坏或格式不支持", "Image damaged or format unsupported");
    match io_kind(err) {
        Some(ErrorKind::PermissionDenied) => crate::tr!("没有权限读取设计稿", "No permission to read the design"),
        Some(ErrorKind::NotFound) => crate::tr!("找不到设计稿文件", "Design file not found"),
        Some(ErrorKind::InvalidData | ErrorKind::UnexpectedEof) => damaged,
        None if err.downcast_ref::<image::ImageError>().is_some() => damaged,
        // 超限等错误自带双语说明，保留原始尺寸和处理建议。
        _ => return err.to_string(),
    }
    .to_owned()
}

pub fn load(path: &Path) -> Result<RgbaImage> {
    let image =
        image::open(path).with_context(|| crate::msg!("打不开图片 {}", "Can't open the image {}", path.display()))?;
    check_size(image.width(), image.height())?;
    Ok(image.to_rgba8())
}

fn check_size(w: u32, h: u32) -> Result<()> {
    if w > MAX_SIDE || h > MAX_SIDE {
        anyhow::bail!(crate::msg!(
            "图片太大（{w}×{h} 像素），边长超过 {MAX_SIDE} 画不出来，请裁成几段",
            "Image too large ({w}×{h} px): sides over {MAX_SIDE} px can't be drawn. Split it into smaller pieces"
        ));
    }
    Ok(())
}

/// 解码出的图交给界面层：直通 RGBA，像素搬进共享缓冲。
pub fn to_rgba(image: RgbaImage) -> Rgba {
    let (w, h) = image.dimensions();
    Rgba { w, h, px: image.into_raw().into() }
}

/// 设计稿与屏幕重叠的部分（物理像素）：(x, y, w, h)。`rect` 是设计稿在屏幕上的位置。
pub fn overlap(rect: (f32, f32, f32, f32), screen: (usize, usize)) -> Option<(i64, i64, usize, usize)> {
    let x0 = rect.0.max(0.0).floor() as i64;
    let y0 = rect.1.max(0.0).floor() as i64;
    let x1 = ((rect.0 + rect.2).min(screen.0 as f32)).ceil() as i64;
    let y1 = ((rect.1 + rect.3).min(screen.1 as f32)).ceil() as i64;
    (x1 > x0 && y1 > y0).then(|| (x0, y0, (x1 - x0) as usize, (y1 - y0) as usize))
}

/// 差异图：`region` 是屏幕像素（物理像素坐标），设计稿左上角在屏幕的 `origin`（物理像素），
/// `ratio` 为一个屏幕像素对应几个设计稿像素。返回与 `region` 同尺寸的 RGBA 字节。
/// 设计稿透明的地方和落在设计稿外的地方画黑色（没有可比的内容）。
pub fn difference(region: &Region, design: &Rgba, origin: (f32, f32), ratio: f32) -> Vec<u8> {
    let (dw, dh) = (design.w as i64, design.h as i64);
    let mut out = Vec::with_capacity(region.w * region.h * 4);
    for y in region.y0..region.y0 + region.h {
        let dy = ((y as f32 - origin.1) * ratio).floor() as i64;
        for x in region.x0..region.x0 + region.w {
            let dx = ((x as f32 - origin.0) * ratio).floor() as i64;
            let s = region.get(x, y).unwrap_or([0, 0, 0]);
            let pixel = (0..dw).contains(&dx) && (0..dh).contains(&dy);
            let d = if pixel { design.get(dx as u32, dy as u32) } else { None };
            match d {
                Some([r, g, b, a]) if a > 0 => {
                    out.extend_from_slice(&[s[0].abs_diff(r), s[1].abs_diff(g), s[2].abs_diff(b), 255]);
                }
                _ => out.extend_from_slice(&[0, 0, 0, 255]),
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::io;

    #[test]
    fn permission_denied_is_told_apart_from_a_missing_file() {
        let denied = anyhow::Error::new(image::ImageError::IoError(io::Error::from(io::ErrorKind::PermissionDenied)))
            .context("打不开图片 a.png");
        assert!(permission_denied(&denied));
        let missing = anyhow::Error::new(image::ImageError::IoError(io::Error::from(io::ErrorKind::NotFound)))
            .context("打不开图片 a.png");
        assert!(!permission_denied(&missing));
        let broken = anyhow::Error::new(image::ImageError::IoError(io::Error::from(io::ErrorKind::InvalidData)));
        assert!(!permission_denied(&broken), "坏文件要移除，不能当成没权限留着");
        assert!(permission_denied(&anyhow::Error::new(io::Error::from(io::ErrorKind::PermissionDenied))));
    }
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn scale_from_retina_suffix() {
        assert_eq!(scale_from_name(&PathBuf::from("/a/首页@2x.png")), Some(2.0));
        assert_eq!(scale_from_name(&PathBuf::from("card@3x.jpg")), Some(3.0));
        assert_eq!(scale_from_name(&PathBuf::from("card.png")), None);
        assert_eq!(scale_from_name(&PathBuf::from("me@home.png")), None);
        assert_eq!(scale_from_name(&PathBuf::from("big@9x.png")), None, "超出合理范围");
    }

    #[test]
    fn numbered_pins_keep_their_capture_scale() {
        assert_eq!(scale_from_name(Path::new("Onspec-pin-20261208-143200@2x-2.png")), Some(2.0));
        assert_eq!(scale_from_name(Path::new("Onspec-pin-20261208-143200@1.5x-10.png")), Some(1.5));
        assert_eq!(scale_from_name(Path::new("card@2x-2.png")), None);
    }

    #[test]
    fn oversized_images_are_rejected() {
        assert!(check_size(16384, 16384).is_ok());
        let err = check_size(1440, 16385).unwrap_err();
        for (lang, reason) in [(crate::i18n::Lang::Zh, "图片太大"), (crate::i18n::Lang::En, "Image too large")] {
            let text = crate::i18n::with_lang(lang, || load_error(&err));
            assert!(text.contains(reason) && text.contains("16385"));
        }
    }

    #[test]
    fn rgba_keeps_channel_order() {
        let rgba = to_rgba(RgbaImage::from_pixel(2, 1, image::Rgba([10, 20, 30, 40])));
        assert_eq!((rgba.w, rgba.h), (2, 1));
        assert_eq!(rgba.get(1, 0), Some([10, 20, 30, 40]));
        assert_eq!(rgba.get(2, 0), None);
    }

    #[test]
    fn overlap_clips_to_screen() {
        assert_eq!(overlap((-10.0, 5.0, 50.0, 20.0), (100, 100)), Some((0, 5, 40, 20)));
        assert_eq!(overlap((90.0, 90.0, 50.0, 50.0), (100, 100)), Some((90, 90, 10, 10)));
        assert_eq!(overlap((200.0, 0.0, 10.0, 10.0), (100, 100)), None);
    }

    /// 8×4 的图：x >= 4 为黑，其余白。
    fn half_black(w: u32, h: u32, edge: u32) -> RgbaImage {
        RgbaImage::from_fn(w, h, |x, _| {
            if x >= edge { image::Rgba([0, 0, 0, 255]) } else { image::Rgba([255, 255, 255, 255]) }
        })
    }

    fn screen_like(design: &RgbaImage, shift: usize) -> Region {
        let (w, h) = (design.width() as usize, design.height() as usize);
        let px = (0..h)
            .flat_map(|y| (0..w).map(move |x| (x, y)))
            .map(|(x, y)| {
                let sx = x.saturating_sub(shift) as u32;
                let p = design.get_pixel(sx, y as u32).0;
                [p[0], p[1], p[2]]
            })
            .collect();
        Region { x0: 0, y0: 0, w, h, px }
    }

    #[test]
    fn identical_pixels_are_black() {
        let design = half_black(8, 4, 4);
        let diff = difference(&screen_like(&design, 0), &to_rgba(design), (0.0, 0.0), 1.0);
        assert!(diff.chunks(4).all(|p| p[..3] == [0, 0, 0]));
    }

    #[test]
    fn one_pixel_shift_lights_only_the_edge() {
        let design = half_black(8, 4, 4);
        let diff = difference(&screen_like(&design, 1), &to_rgba(design), (0.0, 0.0), 1.0);
        let lit: Vec<usize> = diff.chunks(4).enumerate().filter(|(_, p)| p[0] > 0).map(|(i, _)| i % 8).collect();
        assert!(!lit.is_empty());
        assert!(lit.iter().all(|&x| x == 4), "只有边界那一列亮：{lit:?}");
    }

    #[test]
    fn retina_ratio_samples_design_at_half_rate() {
        // 设计稿 4×2（@1x）铺在 8×4 的屏幕像素上：ratio 0.5，每 2 个屏幕像素对应 1 个设计稿像素
        let design = half_black(4, 2, 2);
        let px = (0..4).flat_map(|_| (0..8).map(|x| if x >= 4 { [0, 0, 0] } else { [255, 255, 255] })).collect();
        let region = Region { x0: 0, y0: 0, w: 8, h: 4, px };
        let diff = difference(&region, &to_rgba(design), (0.0, 0.0), 0.5);
        assert!(diff.chunks(4).all(|p| p[..3] == [0, 0, 0]));
    }

    #[test]
    fn difference_is_straight_rgba() {
        // 屏幕纯红、设计稿纯黑：差值只在红通道
        let design = to_rgba(RgbaImage::from_pixel(1, 1, image::Rgba([0, 0, 0, 255])));
        let region = Region { x0: 0, y0: 0, w: 1, h: 1, px: vec![[200, 0, 0]] };
        assert_eq!(difference(&region, &design, (0.0, 0.0), 1.0), [200, 0, 0, 255]);
    }
}
