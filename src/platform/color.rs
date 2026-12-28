//! 取色：屏幕像素换成 sRGB、复制格式、WCAG 对比度。
//!
//! 采集流给的是显示器色彩空间里的值（内建屏接近 Display P3），网页 CSS、Figma 的 #RRGGBB 是 sRGB，
//! 所以读数和复制前先用 ColorSync 换到 sRGB；对比度也按 sRGB 算（WCAG 的公式就是按 sRGB 定义的）。

use objc2_core_graphics::{CGColor, CGColorRenderingIntent, CGColorSpace, kCGColorSpaceExtendedSRGB};
use serde::{Deserialize, Serialize};

/// 取到的颜色：sRGB 的 8 位值；`clipped` 为 true 表示原色超出 sRGB 色域，值已截断到最近的 sRGB 颜色。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Picked {
    pub rgb: [u8; 3],
    pub clipped: bool,
}

/// 扩展 sRGB 分量（超出色域时小于 0 或大于 1）→ 8 位值。差不到半个 8 位台阶的不算越界，只是舍入。
pub fn quantize_srgb(c: [f64; 3]) -> Picked {
    let slack = 0.5 / 255.0;
    let clipped = c.iter().any(|&v| !(-slack..=1.0 + slack).contains(&v));
    Picked { rgb: c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8), clipped }
}

/// 把 `space`（帧所在的色彩空间）里的 8 位颜色换成 sRGB。换不了（色彩空间不是 RGB 等）返回 None。
pub fn to_srgb(space: &CGColorSpace, rgb: [u8; 3]) -> Option<Picked> {
    let components = [rgb[0] as f64 / 255.0, rgb[1] as f64 / 255.0, rgb[2] as f64 / 255.0, 1.0];
    // SAFETY: 分量个数 = RGB 三个 + alpha，与 RGB 色彩空间要求一致；不是 RGB 的空间在前面已排除。
    let color = unsafe {
        if CGColorSpace::number_of_components(Some(space)) != 3 {
            return None;
        }
        CGColor::new(Some(space), components.as_ptr())?
    };
    let extended = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceExtendedSRGB }))?;
    // 渲染意图用默认：实测与 ScreenCaptureKit 自己输出 sRGB 时的结果差不超过 1
    let converted = unsafe {
        CGColor::new_copy_by_matching_to_color_space(
            Some(&extended),
            CGColorRenderingIntent::RenderingIntentDefault,
            Some(&color),
            None,
        )
    }?;
    if CGColor::number_of_components(Some(&converted)) < 3 {
        return None;
    }
    let ptr = CGColor::components(Some(&converted));
    // SAFETY: 上面确认过至少三个分量，指针在 `converted` 存活期间有效。
    let c = unsafe { [*ptr, *ptr.add(1), *ptr.add(2)] };
    Some(quantize_srgb(c))
}

/// 复制和放大镜读数用的格式。存档里写小写名字，手改成不认识的值时回到 HEX。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ColorFormat {
    #[default]
    Hex,
    Rgb,
    Hsl,
    SwiftUi,
    UiKit,
    AppKit,
    /// Jetpack Compose 与 Flutter 写法相同：Color(0xFFRRGGBB)。
    Compose,
}

impl ColorFormat {
    pub(crate) const ALL: [ColorFormat; 7] = [
        ColorFormat::Hex,
        ColorFormat::Rgb,
        ColorFormat::Hsl,
        ColorFormat::SwiftUi,
        ColorFormat::UiKit,
        ColorFormat::AppKit,
        ColorFormat::Compose,
    ];

    pub fn next(self) -> Self {
        let i = Self::ALL.iter().position(|&f| f == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }

    pub fn label(self) -> &'static str {
        match self {
            ColorFormat::Hex => "HEX",
            ColorFormat::Rgb => "rgb()",
            ColorFormat::Hsl => "hsl()",
            ColorFormat::SwiftUi => "SwiftUI",
            ColorFormat::UiKit => "UIKit",
            ColorFormat::AppKit => "AppKit",
            ColorFormat::Compose => "Compose",
        }
    }

    /// 复制到剪贴板的完整写法。
    pub fn format(self, c: [u8; 3]) -> String {
        let [r, g, b] = c.map(unit);
        match self {
            ColorFormat::Hex => hex(c),
            ColorFormat::Rgb => format!("rgb({}, {}, {})", c[0], c[1], c[2]),
            ColorFormat::Hsl => {
                let (h, s, l) = hsl(c);
                format!("hsl({h}, {s}%, {l}%)")
            }
            ColorFormat::SwiftUi => format!("Color(red: {r}, green: {g}, blue: {b})"),
            ColorFormat::UiKit => format!("UIColor(red: {r}, green: {g}, blue: {b}, alpha: 1)"),
            ColorFormat::AppKit => format!("NSColor(srgbRed: {r}, green: {g}, blue: {b}, alpha: 1)"),
            ColorFormat::Compose => format!("Color(0xFF{:02X}{:02X}{:02X})", c[0], c[1], c[2]),
        }
    }

    /// 放大镜底部放得下的写法：小数分量的几种只写三个分量（格式名在下一行）。
    pub fn short(self, c: [u8; 3]) -> String {
        match self {
            ColorFormat::SwiftUi | ColorFormat::UiKit | ColorFormat::AppKit => {
                let [r, g, b] = c.map(unit);
                format!("{r} {g} {b}")
            }
            _ => self.format(c),
        }
    }
}

pub fn hex(c: [u8; 3]) -> String {
    format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2])
}

/// 0–255 → 0–1，三位小数：8 位值换回来不会差一级（1/255 ≈ 0.0039，三位小数误差最多 0.0005）。
fn unit(v: u8) -> String {
    match v {
        0 => "0".into(),
        255 => "1".into(),
        _ => format!("{:.3}", v as f64 / 255.0).trim_end_matches('0').to_owned(),
    }
}

/// HSL，色相取整到度，饱和度、亮度取整到百分比（与 Figma、Chrome DevTools 的显示一致；会有 1–2 级的舍入误差）。
fn hsl(c: [u8; 3]) -> (i64, i64, i64) {
    let [r, g, b] = c.map(|v| v as f64 / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let l = (max + min) / 2.0;
    let d = max - min;
    if d == 0.0 {
        return (0, 0, (l * 100.0).round() as i64);
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs());
    let h = if max == r {
        60.0 * ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    ((h.round() as i64) % 360, (s * 100.0).round() as i64, (l * 100.0).round() as i64)
}

/// WCAG 2.x 相对亮度：https://www.w3.org/TR/WCAG22/#dfn-relative-luminance
/// 线性化阈值用 sRGB 标准的 0.04045；WCAG 2.0 原文写的 0.03928 对 8 位值没有区别（两者之间没有整数台阶）。
pub fn relative_luminance(c: [u8; 3]) -> f64 {
    let linear = |v: u8| {
        let s = v as f64 / 255.0;
        if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * linear(c[0]) + 0.7152 * linear(c[1]) + 0.0722 * linear(c[2])
}

/// WCAG 2.x 对比度 (L1 + 0.05) / (L2 + 0.05)，L1 为较亮的一方：https://www.w3.org/TR/WCAG22/#dfn-contrast-ratio
pub fn contrast_ratio(a: [u8; 3], b: [u8; 3]) -> f64 {
    let (la, lb) = (relative_luminance(a), relative_luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// 正文文字的 WCAG 结论（1.4.3 AA 4.5、1.4.6 AAA 7；大字与非文字界面元素 3）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wcag {
    Aaa,
    Aa,
    /// 只够大字（18pt 或 14pt 粗体）和图标、边框等非文字元素（1.4.11）。
    AaLarge,
    Fail,
}

impl Wcag {
    /// WCAG 不允许四舍五入：4.499 就是不到 4.5。
    pub fn of(ratio: f64) -> Self {
        if ratio >= 7.0 {
            Wcag::Aaa
        } else if ratio >= 4.5 {
            Wcag::Aa
        } else if ratio >= 3.0 {
            Wcag::AaLarge
        } else {
            Wcag::Fail
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Wcag::Aaa => "AAA",
            Wcag::Aa => "AA",
            Wcag::AaLarge => crate::tr!("AA大字", "AA Large"),
            Wcag::Fail => crate::tr!("不达标", "Fail"),
        }
    }
}

/// 对比度读数：截断到两位小数，免得 4.499 显示成 4.50 却判不达标。
pub fn ratio_text(ratio: f64) -> String {
    format!("{:.2}:1", (ratio * 100.0).floor() / 100.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2_core_graphics::kCGColorSpaceDisplayP3;

    const BLUE: [u8; 3] = [0x34, 0x78, 0xF6];

    #[test]
    fn formats() {
        assert_eq!(ColorFormat::Hex.format(BLUE), "#3478F6");
        assert_eq!(ColorFormat::Rgb.format(BLUE), "rgb(52, 120, 246)");
        assert_eq!(ColorFormat::Hsl.format(BLUE), "hsl(219, 92%, 58%)");
        assert_eq!(ColorFormat::SwiftUi.format(BLUE), "Color(red: 0.204, green: 0.471, blue: 0.965)");
        assert_eq!(ColorFormat::UiKit.format(BLUE), "UIColor(red: 0.204, green: 0.471, blue: 0.965, alpha: 1)");
        assert_eq!(ColorFormat::AppKit.format(BLUE), "NSColor(srgbRed: 0.204, green: 0.471, blue: 0.965, alpha: 1)");
        assert_eq!(ColorFormat::Compose.format(BLUE), "Color(0xFF3478F6)");
        assert_eq!(ColorFormat::SwiftUi.format([0, 255, 128]), "Color(red: 0, green: 1, blue: 0.502)");
    }

    #[test]
    fn hsl_edges() {
        assert_eq!(ColorFormat::Hsl.format([255, 0, 0]), "hsl(0, 100%, 50%)");
        assert_eq!(ColorFormat::Hsl.format([0, 255, 0]), "hsl(120, 100%, 50%)");
        assert_eq!(ColorFormat::Hsl.format([0, 0, 255]), "hsl(240, 100%, 50%)");
        assert_eq!(ColorFormat::Hsl.format([255, 0, 1]), "hsl(0, 100%, 50%)", "359.8° 取整后回到 0，不写 360");
        assert_eq!(ColorFormat::Hsl.format([128, 128, 128]), "hsl(0, 0%, 50%)");
        assert_eq!(ColorFormat::Hsl.format([255, 255, 255]), "hsl(0, 0%, 100%)");
    }

    #[test]
    fn three_decimals_round_trip_every_8bit_value() {
        for v in 0..=255u8 {
            let back = (unit(v).parse::<f64>().unwrap() * 255.0).round() as u8;
            assert_eq!(back, v);
        }
    }

    #[test]
    fn short_fits_loupe_footer() {
        // 放大镜底部文字区约 156pt，11px 字约 24 个半角字符；超色域时前面还有「≈ 」
        for format in ColorFormat::ALL {
            for c in [[255, 255, 255], [254, 254, 254], [100, 200, 50]] {
                assert!(format.short(c).chars().count() + 2 <= 24, "{format:?} {}", format.short(c));
            }
        }
        assert_eq!(ColorFormat::SwiftUi.short(BLUE), "0.204 0.471 0.965");
    }

    #[test]
    fn format_cycles_through_all() {
        let mut f = ColorFormat::Hex;
        let mut seen = Vec::new();
        for _ in 0..ColorFormat::ALL.len() {
            seen.push(f);
            f = f.next();
        }
        assert_eq!(f, ColorFormat::Hex);
        assert_eq!(seen, ColorFormat::ALL);
    }

    #[test]
    fn unknown_format_in_settings_falls_back_to_hex() {
        assert_eq!(serde_json::from_str::<ColorFormat>(r#""swiftui""#).unwrap(), ColorFormat::SwiftUi);
        assert!(serde_json::from_str::<ColorFormat>(r#""cmyk""#).is_err(), "交给 store 的 lenient 回落");
    }

    #[test]
    fn wcag_contrast_reference_values() {
        // 黑白 21:1；#767676 是白底上能过 AA 的最浅灰（4.54），#777777 就不过（4.47）
        assert_eq!(ratio_text(contrast_ratio([0, 0, 0], [255, 255, 255])), "21.00:1");
        let pass = contrast_ratio([0x76; 3], [255; 3]);
        let fail = contrast_ratio([0x77; 3], [255; 3]);
        assert_eq!((ratio_text(pass), Wcag::of(pass)), ("4.54:1".into(), Wcag::Aa));
        assert_eq!((ratio_text(fail), Wcag::of(fail)), ("4.47:1".into(), Wcag::AaLarge));
        assert_eq!(contrast_ratio(BLUE, [255; 3]), contrast_ratio([255; 3], BLUE), "与先后无关");
        assert_eq!(Wcag::of(contrast_ratio(BLUE, BLUE)), Wcag::Fail);
        assert!((relative_luminance([255, 0, 0]) - 0.2126).abs() < 1e-12);
    }

    #[test]
    fn wcag_thresholds_do_not_round() {
        assert_eq!(Wcag::of(4.499), Wcag::AaLarge);
        assert_eq!(ratio_text(4.499), "4.49:1");
        assert_eq!(Wcag::of(7.0), Wcag::Aaa);
        assert_eq!(Wcag::of(6.999), Wcag::Aa);
        assert_eq!(Wcag::of(3.0), Wcag::AaLarge);
        assert_eq!(Wcag::of(2.999), Wcag::Fail);
    }

    #[test]
    fn quantize_marks_out_of_gamut() {
        assert_eq!(quantize_srgb([1.0004, 0.5, -0.0004]), Picked { rgb: [255, 128, 0], clipped: false });
        assert_eq!(quantize_srgb([1.09, -0.22, -0.15]), Picked { rgb: [255, 0, 0], clipped: true });
    }

    #[test]
    fn display_p3_converts_to_srgb() {
        let p3 = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceDisplayP3 })).unwrap();
        // P3 纯红在 sRGB 之外：截断成 #FF0000 并标出来
        assert_eq!(to_srgb(&p3, [255, 0, 0]), Some(Picked { rgb: [255, 0, 0], clipped: true }));
        // 灰阶两边传递函数相同，值不变
        assert_eq!(to_srgb(&p3, [128, 128, 128]), Some(Picked { rgb: [128, 128, 128], clipped: false }));
        // 不换色彩空间就会和 CSS 值对不上：P3 的 #3478F6 换到 sRGB 是 #007AFF，且略超出 sRGB
        assert_eq!(to_srgb(&p3, BLUE), Some(Picked { rgb: [0x00, 0x7A, 0xFF], clipped: true }));
    }
}
