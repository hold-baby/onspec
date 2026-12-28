//! 截图模式的确认与输出：Return / 双击 / 工具条按钮把选区交给截图导出（复制、保存、OCR、钉图），
//! ⌃⌥⇧S 重截上次的区域，⇧F1 整屏直接存文件。

use super::Ruler;
use super::export_job::EXPORT_PADDING;
use super::region_capture::{Confirm, Phase};
use super::region_geometry::clamp_rect;
use crate::i18n::T;
use crate::platform::export::ExportTarget;

impl Ruler {
    /// 光标所在屏；光标在工具栏上时是工具栏所在屏。
    fn current_screen(&self) -> usize {
        self.pointer.map(|p| p.screen).or_else(|| self.toolbar_screen()).unwrap_or(0)
    }

    /// Return（还没选）：直接截高亮着的目标；没有高亮（光标在工具栏上）时截整屏。
    pub(super) fn capture_hovered(&mut self) {
        let screen = self.current_screen();
        let Some(s) = self.screens.get(screen) else { return };
        let whole = (screen, (0.0, 0.0, s.size().0, s.size().1), T::new("整屏", "Full screen"));
        let (screen, rect, what) = self.hovered_target().unwrap_or(whole);
        self.set_phase(Phase::Selected { screen, rect, what, grab: None });
        self.confirm_default();
    }

    /// ⇧F1：光标所在的整屏直接存成文件，不进截图模式、不动剪贴板。设置为只复制时存到桌面。
    pub(super) fn quick_capture(&mut self) {
        let target = match &self.settings.export {
            ExportTarget::Clipboard => ExportTarget::Desktop,
            target => target.clone(),
        };
        let screen = self.current_screen();
        if self.screens.is_empty() {
            return;
        }
        if !matches!(self.export, super::ExportStage::Idle) {
            self.toast(crate::tr!(
                "上一张截图仍在处理中，请稍后重试",
                "Still processing the previous capture. Try again shortly"
            ));
            return;
        }
        self.begin_file_export(screen, T::new("整屏", "Full screen"), target);
    }

    /// Return / 双击：F4 进来的识别文字，否则按设置截图。
    pub(super) fn confirm_default(&mut self) {
        if self.region.as_ref().is_some_and(|r| r.ocr) {
            self.confirm_ocr();
        } else {
            self.confirm_region(Confirm::Default, false);
        }
    }

    /// 识别选区里的文字（工具条「识别文字」/ ⌘O / T）；⇧F4 进来的识别完直接复制。
    pub(super) fn confirm_ocr(&mut self) {
        let copy = self.region.as_ref().is_some_and(|r| r.ocr_copy);
        self.recognize_region(copy);
    }

    /// ⇧⌘C：识别选区里的文字并直接复制。
    pub(super) fn confirm_ocr_copy(&mut self) {
        self.recognize_region(true);
    }

    fn recognize_region(&mut self, copy: bool) {
        let Some(Phase::Selected { screen, rect, .. }) = self.region_phase() else { return };
        if rect.2 < 1.0 || rect.3 < 1.0 {
            return;
        }
        let Some(frame) = self.take_frozen_frame(screen) else { return };
        self.last_region = Some((self.screens[screen].key.clone(), rect));
        self.exit_region_capture();
        self.begin_ocr(screen, rect, frame, copy);
    }

    /// 截选区：按住 ⌥ 时四周加边距。记下这块区域，⌃⌥⇧S 可以再截一次。
    /// `padded`：按的是带 ⌥ 的确认键。其余入口（Return、双击、按钮）看当时按没按着 ⌥。
    pub(super) fn confirm_region(&mut self, how: Confirm, padded: bool) {
        let Some(Phase::Selected { screen, rect, what, .. }) = self.region_phase() else { return };
        if rect.2 < 1.0 || rect.3 < 1.0 {
            return;
        }
        let padding = if padded || self.mods.alt { EXPORT_PADDING } else { 0.0 };
        let target = match (how, &self.settings.export) {
            (Confirm::Copy, _) => ExportTarget::Clipboard,
            (Confirm::Save, ExportTarget::Clipboard) => ExportTarget::Desktop,
            (_, target) => target.clone(),
        };
        let Some(frame) = self.take_frozen_frame(screen) else { return };
        self.last_region = Some((self.screens[screen].key.clone(), rect));
        self.exit_region_capture();
        self.begin_export(screen, Some((rect, padding)), what, target, Some(frame));
    }

    /// ⌘T / 工具条「钉到屏幕」：截下选区（不带参考线等标注，截图上画的标注照带），原位作为设计稿叠加。
    /// 在设计图上框一块、钉住、拖到实现上按 D 比对，不用先导出文件。
    pub(super) fn confirm_pin(&mut self) {
        let Some(Phase::Selected { screen, rect, .. }) = self.region_phase() else { return };
        if rect.2 < 1.0 || rect.3 < 1.0 {
            return;
        }
        let Some(frame) = self.take_frozen_frame(screen) else { return };
        self.exit_region_capture();
        self.begin_pin(screen, rect, frame);
    }

    /// ⌃⌥⇧S：再截一次上次的区域。
    pub(super) fn repeat_region(&mut self) {
        let Some((key, rect)) = self.last_region.clone() else {
            self.toast(crate::tr!("还没有截过区域：先按 F1 选一块", "No area captured yet: press F1 to select one"));
            return;
        };
        let Some(screen) = self.screens.iter().position(|s| s.key == key) else {
            self.toast(crate::tr!(
                "上次截图的显示器不在了",
                "The display from the last capture is no longer connected"
            ));
            return;
        };
        let rect = clamp_rect(rect, self.screens[screen].size());
        let target = self.settings.export.clone();
        self.begin_export(screen, Some((rect, 0.0)), T::new("上次的区域", "Last area"), target, None);
    }
}
