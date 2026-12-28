//! 取色：放大镜中心（没显示时是光标处）的颜色换成 sRGB、按设置的格式复制、记住一个对比色算 WCAG 对比度。

use super::{CaptureState, Loupe, Ruler};
use crate::platform::color::{self, Picked, Wcag};

impl Ruler {
    /// 显示器色彩空间里的颜色换成 sRGB；帧上没有色彩空间时原样当作 sRGB。
    pub(super) fn pick_color(&self, display_id: u32, raw: [u8; 3]) -> Picked {
        let CaptureState::Ready(capture) = &self.capture else { return Picked { rgb: raw, clipped: false } };
        capture
            .color_space(display_id)
            .and_then(|space| color::to_srgb(&space, raw))
            .unwrap_or(Picked { rgb: raw, clipped: false })
    }

    /// ⇧⌘C（截图时还没选区域也可以按 C）：按当前格式复制光标处的颜色。
    pub(super) fn copy_color(&mut self) {
        match self.color_at_pointer() {
            Some(color) => {
                let text = self.settings.color_format.format(color.rgb);
                self.copy_text(text);
            }
            None => self.no_color(),
        }
    }

    fn no_color(&mut self) {
        self.toast(crate::tr!(
            "这个工具下不读屏幕，取不到颜色：换到放线、测距工具，或进入截图",
            "This tool doesn't read the screen, so there's no color to pick. Use a guide or Measure tool, or start a capture"
        ));
    }

    /// ⇧C：下一个取色格式。
    pub(super) fn cycle_color_format(&mut self) {
        let format = self.settings.color_format.next();
        self.settings.color_format = format;
        self.mark_dirty();
        let sample =
            self.color_at_pointer().map_or_else(String::new, |c| crate::trf!("：{}", ": {}", format.format(c.rgb)));
        self.toast(crate::trf!("取色格式 {}{sample}", "Color format {}{sample}", format.label()));
    }

    /// C：记住光标处的颜色作为对比色；已经记着时清除。
    pub(super) fn toggle_color_ref(&mut self) {
        if self.color_ref.take().is_some() {
            self.toast(crate::tr!("已清除对比色", "Reference color cleared"));
            return;
        }
        let Some(rgb) = self.color_at_pointer().map(|c| c.rgb) else {
            self.no_color();
            return;
        };
        self.color_ref = Some(rgb);
        self.toast(crate::trf!(
            "对比色 {}：移到另一个颜色看对比度，C 或 Esc 清除",
            "Reference color {}: move to another color to see the contrast ratio; C or Esc clears it",
            color::hex(rgb)
        ));
    }

    /// 放大镜底部坐标行以下的几行：颜色（超出 sRGB 时前面加 ≈）、格式与倍率、对比度。
    pub fn loupe_color_lines(&self, loupe: &Loupe) -> Vec<String> {
        let Picked { rgb, clipped } = loupe.color;
        let format = self.settings.color_format;
        let mut lines = vec![
            format!("{}{}", if clipped { "≈ " } else { "" }, format.short(rgb)),
            format!(
                "{}  {}×{}",
                format.label(),
                self.settings.loupe_zoom,
                if loupe.locked { crate::tr!("  已锁定", "  Locked") } else { "" }
            ),
        ];
        if let Some(reference) = self.color_ref {
            let ratio = color::contrast_ratio(rgb, reference);
            lines.push(format!(
                "{} {} vs {}",
                color::ratio_text(ratio),
                Wcag::of(ratio).label(),
                color::hex(reference)
            ));
        }
        lines
    }
}
