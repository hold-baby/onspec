//! 截图模式的按键与工具条按钮：Return / Esc / Tab / 1–9 / 方向键微调、中键，以及工具条上的确认、标注、层级按钮。

use crate::i18n::T;
use crate::platform::hotkeys::Command;
use crate::ruler::Ruler;
use crate::ruler::region_geometry::{Candidates, Level, resize_within, shift_within};

use super::{CaptureButton, Confirm, Phase};
use crate::ruler::guide_ops::Ask;
use crate::ruler::region_geometry::clamp_rect;

impl Ruler {
    /// 截图模式下的按键。返回 Some 表示已处理（值同 `apply`），None 表示交给平常的处理。
    pub(in crate::ruler) fn region_key(&mut self, command: Command) -> Option<bool> {
        self.region.as_ref()?;
        match command {
            // 拖选区或手柄到一半：Esc 只撤回这次拖动，和拖测量框、拖标注时一样
            Command::Escape if self.capture_guide_escape() || self.revert_region_drag() => {}
            // 画标注时 Esc 先放弃画到一半的 / 取消选中，再结束画标注，最后才退出
            Command::Escape if self.stop_capture_annotating() => {}
            Command::AnnotateKind(n) => self.select_annotation_kind(n),
            Command::Undo | Command::Redo => {
                // 拖线到一半撤销：先放下，不然下一个 tick 又把线摆回拖动位置
                self.end_drag();
                if !self.undo_scratch(command == Command::Redo) && self.capture_annotating() {
                    self.toast(if command == Command::Redo {
                        crate::tr!("没有可重做的标注", "Nothing to redo")
                    } else {
                        crate::tr!("没有可撤销的标注", "Nothing to undo")
                    });
                }
            }
            Command::DeleteSelected => {
                if !self.delete_selected_annotation() {
                    self.delete_selected_guide();
                }
            }
            Command::ClearDrawings => self.clear_scratch(),
            Command::Escape | Command::CaptureCancel | Command::Export | Command::Ocr | Command::OcrCopy => {
                self.exit_region_capture()
            }
            Command::CaptureOcr => self.confirm_ocr(),
            Command::Commit => match self.region_phase() {
                Some(Phase::Selected { .. }) => self.confirm_default(),
                Some(Phase::Hover { .. }) => self.capture_hovered(),
                // 拖到一半（左键还按着）：等松开
                _ => {}
            },
            Command::Copy if matches!(self.region_phase(), Some(Phase::Hover { .. })) => {
                self.toast(crate::tr!("请先单击或拖动选区，再复制", "Click or drag to select an area before copying"));
            }
            Command::Copy => self.confirm_region(Confirm::Copy, false),
            Command::CaptureConfirm { save, padded } => {
                self.confirm_region(if save { Confirm::Save } else { Confirm::Copy }, padded)
            }
            Command::CapturePin => self.confirm_pin(),
            Command::CaptureScreen => self.select_whole_screen(),
            Command::CaptureLast => self.select_last_region(),
            Command::CaptureSize => self.prompt_region_size(),
            Command::CycleTool => self.cycle_region_level(),
            // 选好区域后 ⇧⌘C 识别并直接复制文字；还没选时和 C 一样复制光标处的颜色
            Command::CopyColor if matches!(self.region_phase(), Some(Phase::Selected { .. })) => {
                self.confirm_ocr_copy()
            }
            Command::ToggleColorRef if matches!(self.region_phase(), Some(Phase::Hover { .. })) => self.copy_color(),
            // 方向键、取色、放大镜照常；网格、单位、设计稿也照常（截图前调好再截）
            Command::Arrow(..)
            | Command::CopyColor
            | Command::ToggleLoupe
            | Command::LockLoupe
            | Command::CycleGrid
            | Command::CycleUnit
            | Command::CycleLengthScale => return None,
            // 没有设计稿时 ⇧F3 会开文件框，落到下面「先退出」
            Command::ToggleDesign if !self.designs.is_empty() => return None,
            // 截图模式里这些编辑键没有意义，吞掉，免得改到下面的标注；
            // ⌘V / F3 钉剪贴板里的图会先退出截图、丢掉截图上画的标注，也不理它
            Command::CaptureSpace | Command::PasteDesign | Command::ToggleColorRef | Command::CycleColorFormat => {}
            // 其余（切工具、全局快捷键）：先退出截图模式再照常执行。
            // 键盘误按切工具、⌃⌥L 在 `on_key` 里就挡掉了，走到这里的是工具栏、菜单、链接
            _ => {
                self.exit_region_capture();
                return None;
            }
        }
        Some(true)
    }

    /// 工具条按钮。
    pub fn region_button(&mut self, button: CaptureButton) {
        // 按钮位置是上一帧画的：已经退出了（还没重画）就不算
        if self.region_phase().is_none() {
            return;
        }
        // 双击按钮时第二下不能落到退出后的工具上（竖线工具会在按钮处放一条线）
        self.input.swallow_double = !matches!(button, CaptureButton::Annotate(_));
        match button {
            CaptureButton::Ocr => self.confirm_ocr(),
            CaptureButton::Copy => self.confirm_region(Confirm::Copy, false),
            CaptureButton::Save => self.confirm_region(Confirm::Save, false),
            CaptureButton::Cancel => self.exit_region_capture(),
            CaptureButton::Annotate(item) => {
                self.input.swallow_double = false;
                self.panel_button(item);
            }
            CaptureButton::Undo | CaptureButton::Redo => {
                self.input.swallow_double = false;
                self.undo_scratch(button == CaptureButton::Redo);
            }
            CaptureButton::Pin => self.confirm_pin(),
        }
    }

    /// Tab：高亮的下一级，到整屏后回到元素。
    fn cycle_region_level(&mut self) {
        self.change_region_level(|candidates, shown| candidates.next_after(shown));
    }

    /// 滚轮：向上换大一级，向下换小一级，到头停住。
    pub(in crate::ruler) fn step_region_level(&mut self, larger: bool) {
        self.change_region_level(|candidates, shown| candidates.step(shown, larger));
    }

    fn change_region_level(&mut self, next: impl Fn(&Candidates, Level) -> Level) {
        if self.region_preparing() {
            return;
        }
        let Some(state) = &self.region else { return };
        let Phase::Hover { target } = state.phase else { return };
        let Some((_, candidates)) = self.candidates(Level::Element) else { return };
        let shown = target.map_or(state.level, |(_, l, _)| l);
        let level = next(&candidates, shown);
        if level == shown {
            return;
        }
        if let Some(state) = self.region.as_mut() {
            state.level = level;
            state.hovered = None;
        }
        self.toast(crate::trf!("高亮{}", "Highlight: {}", level.label()));
    }

    /// 中键：钉到屏幕。还没选区域时钉高亮的目标。
    pub(in crate::ruler) fn region_middle_click(&mut self) {
        if let Some((screen, rect, what)) = self.hovered_target() {
            self.set_phase(Phase::Selected { screen, rect, what, grab: None });
        }
        self.confirm_pin();
    }

    /// ⌘A：选中光标所在的整屏。
    fn select_whole_screen(&mut self) {
        if self.region_preparing() || self.region_dragging() {
            return;
        }
        let screen = self.pointer.map(|p| p.screen).or_else(|| self.toolbar_screen()).unwrap_or(0);
        let Some(s) = self.screens.get(screen) else { return };
        let (w, h) = s.size();
        self.pick_region(screen, (0.0, 0.0, w, h), Level::Screen.name());
    }

    /// R：选中上次截过的区域（可以再调整，不像 ⌃⌥⇧S 那样直接截）。
    fn select_last_region(&mut self) {
        if self.region_preparing() || self.region_dragging() {
            return;
        }
        let last = self.last_region.clone().and_then(|(key, rect)| {
            let screen = self.screens.iter().position(|s| s.key == key)?;
            Some((screen, clamp_rect(rect, self.screens[screen].size())))
        });
        match last {
            Some((screen, rect)) => self.pick_region(screen, rect, T::new("上次的区域", "Last area")),
            None => self.toast(crate::tr!("还没有截过区域", "No area captured yet")),
        }
    }

    /// ⌘R：输入选区的宽高。选好了就改这个选区（左上角不动，放不下时往回挪），没选时以光标为中心新选一块。
    fn prompt_region_size(&mut self) {
        if self.region_preparing() || self.region_dragging() {
            return;
        }
        let (screen, rect) = match self.region_phase() {
            Some(Phase::Selected { screen, rect, .. }) => (screen, Some(rect)),
            _ => match self.pointer {
                Some(p) => (p.screen, None),
                None => return,
            },
        };
        let (unit, m) = (self.unit(), self.metrics(&self.screens[screen]));
        let at = self.pointer.filter(|p| p.screen == screen).map(|p| p.local);
        let plain = |v: f32| crate::ruler::guide_input::plain(v, unit, m);
        let ask = Ask {
            title: crate::tr!("选区大小", "Selection Size").into(),
            info: crate::trf!(
                "宽 × 高，不写单位按 {}，也可以写 px / pt / mm。",
                "Width × height. Numbers without a unit are in {}; px, pt and mm also work.",
                unit.label()
            ),
            default: rect.map_or_else(|| "800 × 600".into(), |r| format!("{} × {}", plain(r.2), plain(r.3))),
            choices: Vec::new(),
            buttons: vec![crate::tr!("确定", "OK"), crate::tr!("取消", "Cancel")],
            field: crate::platform::mac::PromptField::Line,
        };
        self.ask(ask, move |r, _, text| {
            // 输入框开着时可能已经退出截图（显示器变了）
            if !r.capturing() || r.region_preparing() || screen >= r.screens.len() {
                return;
            }
            let (w, h) = match crate::ruler::guide_input::parse_size(&text, unit, m) {
                Ok(size) => size,
                Err(message) => return r.toast(message),
            };
            let (scale, size) = (r.screens[screen].scale, r.screens[screen].size());
            let from = rect.map_or_else(
                || {
                    let (x, y) = at.unwrap_or((size.0 / 2.0, size.1 / 2.0));
                    (x - w / 2.0, y - h / 2.0)
                },
                |r| (r.0, r.1),
            );
            r.pick_region(screen, resize_within(from, (w, h), size, scale), T::new("区域", "Area"));
        });
    }

    /// 正按着鼠标拖选区或手柄：这时候换选区，松开时会被拖动的结果盖掉。
    fn region_dragging(&self) -> bool {
        matches!(self.region_phase(), Some(Phase::Drawing { .. } | Phase::Selected { grab: Some(_), .. }))
    }

    /// 方向键挪选区：1 个物理像素，⇧ 10pt。没有选区时返回 false（照常移光标）。
    pub(in crate::ruler) fn nudge_region(&mut self, dx: i8, dy: i8, big: bool) -> bool {
        let Some(Phase::Selected { screen, rect, grab: None, .. }) = self.region_phase() else { return false };
        let s = &self.screens[screen];
        let step = if big { 10.0 } else { 1.0 / s.scale };
        let next = shift_within(rect, (dx as f32 * step, dy as f32 * step), s.size());
        self.set_phase(Phase::Selected { screen, rect: next, what: T::new("区域", "Area"), grab: None });
        true
    }
}
