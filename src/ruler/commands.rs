//! 快捷键与工具栏按钮：两条入口执行同一套命令。

use std::time::Instant;

use super::{REPEAT_DELAY, REPEAT_INTERVAL, Ruler, Tool};
use crate::model::guides::{Axis, GUIDE_COLOR_NAMES, GUIDE_COLORS, quantize};
use crate::model::store::Settings;
use crate::platform::hotkeys::Command;
use crate::platform::mac;

/// 只有工具栏才有的操作（快捷键能做的直接用 `Command`）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ToolbarAction {
    Run(Command),
    ToggleSnap,
    /// 放大镜：跟随光标 ↔ 停靠在工具栏旁。
    MoveLoupe,
    /// 参考线换下一种颜色。
    CycleGuideColor,
    ToggleLock,
    ToggleOrientation,
    ToggleCollapsed,
    /// 隐藏工具栏（菜单栏图标里再打开）。
    HideToolbar,
    OpenSettings,
    /// 打开 Onspec 的设置窗口（`OpenSettings` 是系统设置里的屏幕录制授权）。
    OpenPreferences,
    RemoveDesigns,
}

impl Ruler {
    /// 方向键自己做长按连发：Carbon 热键按住时只发一次按下。若系统也重复发送按下，
    /// 连发期间收到的同一命令按下会被忽略，不会叠加成双倍速度。
    pub(super) fn on_key(&mut self, command: Command, pressed: bool) -> bool {
        self.note_activity();
        let repeating = self.repeat.map(|(c, _)| c);
        match (command, pressed) {
            (Command::Arrow(..), true) if repeating == Some(command) => true,
            (Command::Arrow(..), true) => {
                self.repeat = Some((command, Instant::now() + REPEAT_DELAY));
                self.arrow(command, true);
                true
            }
            (_, false) => {
                if repeating == Some(command) {
                    self.repeat = None;
                }
                true
            }
            // 截图模式里按单字母切工具、⌃⌥L：多半是误按，照常执行会退出截图、丢掉选区和截图上画的标注。
            // 只挡键盘；工具栏、菜单、链接是有意操作，照旧退出再执行
            (Command::SelectTool(_), true) if self.capturing() => {
                self.toast(crate::tr!(
                    "截图模式里不能切换工具，先按 Esc 退出截图",
                    "Press Esc to leave capture before switching tools"
                ));
                true
            }
            (Command::ToggleVisible, true) if self.capturing() => {
                self.toast(crate::tr!(
                    "截图模式里不能隐藏，先按 Esc 退出截图",
                    "Press Esc to leave capture before hiding markings"
                ));
                true
            }
            // 截图模式里按清空：只清截图上画的，留在截图里
            (Command::ClearAll, true) if self.capturing() => self.apply(Command::ClearDrawings),
            (_, true) => self.apply(command),
        }
    }

    /// 松开事件可能丢（按住时切换 ⇧ 换成了另一个热键、别的应用开启了安全输入），
    /// 所以每次都确认方向键是否还按着，没按着就停止连发。
    pub(super) fn repeat_arrow(&mut self) {
        if self.repeat.is_some() && !mac::arrow_key_down() {
            self.repeat = None;
        }
        if let Some((command, at)) = self.repeat
            && Instant::now() >= at
        {
            self.repeat = Some((command, Instant::now() + REPEAT_INTERVAL));
            self.arrow(command, false);
        }
    }

    /// 有没有可清空的参考线、测量框、固定标注、标注（⌃⌥⌫ 和 `onspec://clear` 共用）。参考线锁定时不算参考线。
    pub(super) fn has_markings(&self) -> bool {
        let guides = !self.settings.guides_locked && !self.guides.to_saved().is_empty();
        guides || !(self.boxes.is_empty() && self.pins.is_empty() && self.annotations.is_empty())
    }

    /// 返回 false 表示要退出。
    pub(super) fn apply(&mut self, command: Command) -> bool {
        if let Some(handled) = self.region_key(command) {
            return handled;
        }
        match command {
            Command::Quit => {
                self.save();
                self.prepare_quit();
                return false;
            }
            Command::ToggleVisible => {
                self.visible = !self.visible;
                self.end_drag();
                self.cancel_box();
                self.loupe_lock = None;
                self.sync_keys();
                self.toast(if self.visible {
                    crate::tr!("已显示（⌃⌥L 隐藏）", "Markings shown (⌃⌥L to hide)")
                } else {
                    crate::tr!("已隐藏（⌃⌥L 显示）", "Markings hidden (⌃⌥L to show)")
                });
            }
            Command::ToggleEdit => {
                self.visible = true;
                let tool = if self.tool == Tool::Pointer { self.last_edit_tool } else { Tool::Pointer };
                self.select_tool_from_user(tool);
            }
            Command::ToggleAnnotate => {
                self.visible = true;
                let tool = if self.tool == Tool::Annotate { Tool::Pointer } else { Tool::Annotate };
                self.select_tool_from_user(tool);
            }
            Command::CycleLengthScale => self.cycle_length_scale(),
            Command::CycleUnit => {
                self.settings.unit = self.settings.unit.next();
                log::info!("单位：{}", self.settings.unit.label());
                self.mark_dirty();
                let screen = self.pointer.map_or(0, |p| p.screen);
                let unavailable = self.screens.get(screen).is_some_and(|s| s.metrics().mm_unavailable(self.unit()));
                if unavailable {
                    self.toast(crate::tr!(
                        "单位：mm（这块显示器没有上报物理尺寸，按 pt 显示）",
                        "Units: mm (this display doesn't report its physical size, so pt is shown)"
                    ));
                } else {
                    self.toast(crate::trf!("单位：{}", "Units: {}", self.settings.unit.label()));
                }
            }
            Command::ClearAll => {
                let locked = self.settings.guides_locked;
                if !self.has_markings() {
                    self.toast(if locked {
                        crate::tr!("参考线已锁定，没有别的可清空", "Guides are locked; nothing else to clear")
                    } else {
                        crate::tr!("没有可清空的内容", "Nothing to clear")
                    });
                    return true;
                }
                self.checkpoint();
                // 锁定的意思是线不被改动：清空也不动它们（和 ⌫、切换方案一致）
                if !locked {
                    self.guides.clear();
                    self.selected = None;
                    self.drag = None;
                }
                self.boxes.clear();
                self.pins.clear();
                self.clear_annotations();
                self.box_tool.selected = None;
                self.cancel_box();
                self.analysis = None;
                self.mark_dirty();
                self.toast(if locked {
                    crate::tr!(
                        "已清空测量框和标注，锁定的参考线保留（⌘Z 撤销）",
                        "Cleared boxes and annotations; locked guides kept (⌘Z to undo)"
                    )
                } else {
                    crate::tr!("已清空（⌘Z 撤销）", "Cleared (⌘Z to undo)")
                });
            }
            Command::ClearDrawings if self.tool == Tool::Annotate => self.clear_screen_annotations(),
            Command::ClearDrawings => return self.apply(Command::ClearAll),
            Command::ClearAnnotations => self.clear_screen_annotations(),
            Command::Escape => {
                // 拖线到一半：回到原位、留在当前工具（和拖框、拖标注时一样）
                if self.cancel_line_drag() || self.revert_guide_drag() {
                } else if self.loupe_lock.is_some() {
                    self.toggle_loupe_lock();
                } else if self.box_tool.start.is_some() {
                    self.cancel_box();
                } else if self.box_tool.edit.is_some() {
                    self.revert_box_edit();
                } else if self.color_ref.take().is_some() {
                    self.toast(crate::tr!("已清除对比色", "Reference color cleared"));
                } else if self.annotate_escape() {
                    // 标注工具：先放弃画到一半的、取消选中
                } else if self.tool == Tool::Overlay && self.current_design().is_some_and(|d| d.is_pin()) {
                    // 钉图：Esc 关闭当前这张；自己打开的设计稿留着，只回到指针
                    self.close_current_design();
                } else {
                    self.set_tool(Tool::Pointer);
                }
                self.touch();
            }
            Command::CycleTool => self.select_tool_from_user(self.tool.next()),
            Command::SelectTool(Tool::Overlay) if self.designs.is_empty() => {
                self.toast(crate::tr!(
                    "还没有设计稿：把 PNG 拖到工具栏，或点工具栏的「叠加」按钮",
                    "No design yet. Drag a PNG onto the toolbar, or click the Design overlay button in the toolbar"
                ));
            }
            Command::SelectTool(tool) => self.select_tool_from_user(tool),
            Command::Arrow(..) => self.arrow(command, true),
            Command::AnnotateKind(n) => self.select_annotation_kind(n),
            Command::DeleteSelected => {
                // 标注工具下 ⌫ 只删标注：别的工具里选中的框、线还是选中状态，不能顺带删掉
                if self.delete_selected_annotation() || self.tool == Tool::Annotate || self.delete_selected_box() {
                    return true;
                }
                if self.settings.guides_locked {
                    self.toast(crate::tr!(
                        "参考线已锁定，先在工具栏解锁",
                        "Guides are locked. Unlock them in the toolbar first"
                    ));
                } else {
                    self.delete_selected_guide();
                }
            }
            Command::Copy if self.tool == Tool::Overlay && self.current_design().is_some() => self.copy_design(),
            Command::Copy => match self.last_measure.clone() {
                Some(text) => self.copy_text(text),
                None => self.toast(crate::tr!("还没有测量结果可复制", "No measurement to copy yet")),
            },
            Command::CopyColor => self.copy_color(),
            Command::CycleColorFormat => self.cycle_color_format(),
            Command::ToggleColorRef => self.toggle_color_ref(),
            Command::Undo => {
                if !self.undo() {
                    self.toast(crate::tr!("没有可撤销的操作", "Nothing to undo"));
                }
            }
            Command::Redo => {
                if !self.redo() {
                    self.toast(crate::tr!("没有可重做的操作", "Nothing to redo"));
                }
            }
            Command::LockLoupe => self.toggle_loupe_lock(),
            Command::ToggleLoupe => self.toggle_loupe(),
            Command::ToggleDesign => self.toggle_design(),
            Command::CycleGrid => self.cycle_grid(),
            Command::Export => self.toggle_region_capture(false),
            Command::Ocr => self.toggle_region_capture(true),
            Command::OcrCopy => self.toggle_ocr_copy(),
            Command::QuickCapture => self.quick_capture(),
            Command::RepeatRegion => self.repeat_region(),
            Command::PasteDesign => self.paste_design(),
            // 只在截图模式里注册，由 region_key 处理
            Command::CaptureConfirm { .. }
            | Command::CapturePin
            | Command::CaptureScreen
            | Command::CaptureLast
            | Command::CaptureSize
            | Command::CaptureCancel
            | Command::CaptureSpace
            | Command::CaptureOcr => {}
            // 这几个只在叠加工具下注册（见 `sync_keys`）
            Command::CloseDesign => self.close_current_design(),
            Command::SaveDesign => self.save_design(),
            Command::DesignOcr => self.recognize_design(),
            Command::Opacity(n) => self.set_design_opacity(n),
            Command::ToggleDifference => {
                self.toggle_difference();
                if self.visible && self.current_design().is_some_and(|d| d.difference) {
                    self.resume_capture_from_user();
                }
            }
            Command::CycleDesignScale => self.cycle_design_scale(),
            Command::BindWindow => self.toggle_window_binding(),
            Command::PlaceExact => self.prompt_position(),
            Command::Duplicate => self.prompt_duplicate(),
            Command::Split => self.prompt_split(),
            Command::Schemes => self.open_schemes(),
            Command::NextScheme => self.next_scheme(),
            Command::Commit => {
                let Some(p) = self.pointer else { return true };
                if self.box_tool.start.is_some() {
                    // 框选第二次 Return：以光标处为终点
                    let region = self.sample_around_pointer();
                    self.drag_box(region.as_ref());
                    self.finish_box();
                } else {
                    let (shift, alt) = (self.mods.shift, self.mods.alt);
                    self.press_at(p.screen, p.local, 1, shift, alt);
                    // 键盘「单击」没有松开事件：放线、选线立即收尾；框选等第二次 Return
                    self.end_drag();
                    self.box_tool.by_keyboard = self.box_tool.start.is_some();
                }
            }
        }
        true
    }

    /// ⌫：删掉选中的参考线。锁定时不动。
    pub(super) fn delete_selected_guide(&mut self) {
        if self.settings.guides_locked {
            return;
        }
        if let Some(id) = self.selected.take() {
            self.checkpoint();
            self.drag = None;
            self.guides.remove(id);
            self.mark_dirty();
            self.touch();
        }
    }

    pub fn toolbar_action(&mut self, action: ToolbarAction) {
        match action {
            ToolbarAction::Run(command) => {
                if !self.apply(command) {
                    // 工具栏的「退出」：在下一个 tick 交给驱动层退出
                    self.quit_requested = true;
                    return;
                }
            }
            ToolbarAction::ToggleSnap => {
                self.settings.snap = !self.settings.snap;
                if self.settings.snap {
                    self.resume_capture_from_user();
                }
                self.mark_dirty();
                self.toast(if self.settings.snap {
                    crate::tr!("吸附：开（按住 ⌘ 临时关闭）", "Snap: on (hold ⌘ to turn it off for a moment)")
                } else {
                    crate::tr!("吸附：关（按住 ⌘ 临时打开）", "Snap: off (hold ⌘ to turn it on for a moment)")
                });
            }
            ToolbarAction::MoveLoupe => self.move_loupe(),
            ToolbarAction::CycleGuideColor => {
                let guide_color = (self.settings.guide_color + 1) % GUIDE_COLORS.len();
                self.set_settings(Settings { guide_color, ..self.settings.clone() });
                // 屏幕上还没有线时看不出换了，说一声
                self.toast(crate::trf!(
                    "参考线颜色：{}",
                    "Guide color: {}",
                    GUIDE_COLOR_NAMES[self.settings.guide_color].get()
                ));
            }
            ToolbarAction::ToggleLock => {
                self.settings.guides_locked = !self.settings.guides_locked;
                // 锁定前选中的线也不能再被删除或微调
                self.selected = None;
                self.drag = None;
                self.gap_labels = Default::default();
                self.mark_dirty();
                self.toast(if self.settings.guides_locked {
                    crate::tr!("参考线已锁定：不能拖动或删除", "Guides locked: they can't be dragged or deleted")
                } else {
                    crate::tr!("参考线已解锁", "Guides unlocked")
                });
            }
            ToolbarAction::ToggleOrientation => {
                self.settings.toolbar_vertical = !self.settings.toolbar_vertical;
                self.mark_dirty();
                self.relayout_toolbar();
            }
            ToolbarAction::ToggleCollapsed => {
                self.settings.toolbar_collapsed = !self.settings.toolbar_collapsed;
                self.mark_dirty();
                self.relayout_toolbar();
            }
            ToolbarAction::HideToolbar => self.set_toolbar_hidden(true),
            ToolbarAction::RemoveDesigns => self.remove_designs(),
            ToolbarAction::OpenPreferences => self.open_settings(),
            ToolbarAction::OpenSettings => {
                self.ask_permission();
                self.toast_for(
                    crate::tr!(
"授权后自动启用；没反应时从设置 › 关于 › 快速上手 里重新启动",
"Turns on by itself once you allow access. If nothing happens, restart from Settings › About › Quick Start"
),
                    std::time::Duration::from_secs(6),
                );
            }
        }
        // 不在这里改工具栏尺寸：此刻正在工具栏窗口自己的事件里，界面层已把它取出，更新会失败；交给下一次 tick
        self.toolbar.hint = None;
        self.touch();
    }

    /// 标记工具栏要按设置重算尺寸；由下一次 tick 的 `apply_toolbar_layout` 执行。
    pub fn relayout_toolbar(&mut self) {
        self.toolbar.relayout = true;
    }

    /// 改工具栏窗口尺寸（左上角不动）。里面的 NSH 视图随窗口自动改尺寸，不用另外通知界面层。
    /// 在屏幕上时有动画，期间窗口的位置一直在变：`poll_toolbar` 每次读到的左上角是同一处。
    pub(super) fn apply_toolbar_layout(&mut self) {
        if !std::mem::take(&mut self.toolbar.relayout) {
            return;
        }
        let Some(toolbar) = &self.toolbar.window else { return };
        let Some(ns) = &toolbar.ns else { return };
        let frame = mac::window_frame(ns);
        let (w, h) = crate::model::toolbar_model::size(&self.settings, self.capture_warning());
        if (frame.w, frame.h) == (w, h) {
            return;
        }
        let to = mac::Rect { w, h, ..frame };
        if toolbar.shown { mac::resize_toolbar(ns, to) } else { mac::set_window_frame(ns, to) }
    }

    /// 工具栏中心不在任何显示器上（显示器被拔掉、存档位置失效）时，挪回主屏顶部居中。
    pub fn ensure_toolbar_on_screen(&mut self, displays: &[mac::Rect], main: mac::Rect, top: f64) {
        let Some(toolbar) = &self.toolbar.window else { return };
        let Some(ns) = &toolbar.ns else { return };
        let f = mac::window_frame(ns);
        if displays.iter().any(|d| d.contains((f.x + f.w / 2.0, f.y + f.h / 2.0))) {
            return;
        }
        let to = mac::Rect { x: main.x + (main.w - f.w) / 2.0, y: main.y + top + 8.0, ..f };
        log::info!("工具栏不在任何显示器上，挪回主屏：{to:?}");
        mac::set_window_frame(ns, to);
    }

    pub(super) fn select_tool_from_user(&mut self, tool: Tool) {
        if tool == Tool::Overlay && !self.designs.is_empty() && self.current_design().is_none() {
            self.designs.iter_mut().for_each(|d| d.visible = true);
            self.mark_dirty();
        }
        self.set_tool(tool);
        self.resume_capture_for_selected_tool();
    }

    pub(super) fn set_tool(&mut self, tool: Tool) {
        self.exit_region_capture();
        self.forget_annotation_edit();
        self.end_drag();
        self.cancel_box();
        self.loupe_lock = None;
        if tool == Tool::Pointer {
            // 指针工具下 C、Esc 都不注册，对比色清不掉，回指针时一起清
            self.color_ref = None;
        }
        self.tool = tool;
        self.visible = true;
        if tool != Tool::Pointer {
            self.last_edit_tool = tool;
        }
        self.placement = None;
        self.hover = None;
        self.gap_labels.hover = None;
        self.sync_keys();
        log::info!("工具：{}", tool.name().zh);
        self.touch();
    }

    /// 复制到剪贴板并 toast 提示。⌘C、⇧⌘C 和单击测量标签都走这里。
    pub fn copy_text(&mut self, text: String) {
        mac::write_clipboard_text(&text);
        self.toast(crate::trf!("已复制 {text}", "Copied {text}"));
    }

    /// 方向键：放大镜锁定时移采样点；选中线时微调线（1pt，⇧ 10pt）；否则移光标（1 个物理像素，⇧ 10pt）。
    /// `first` 为这次按键的第一下，用来只记一次撤销点。
    fn arrow(&mut self, command: Command, first: bool) {
        let Command::Arrow(dx, dy, big) = command else { return };
        if self.move_loupe_lock(dx, dy, big) {
            return;
        }
        // 截图上画标注时，选中的标注优先于选区
        if self.capture_annotating() && self.nudge_annotation(dx, dy, big, first) {
            return;
        }
        // 截图时也一样：在截图里（按住 ⌥）选中的线优先于选区
        let capturing = self.capturing();
        if !(capturing && self.selected.is_some()) && self.nudge_region(dx, dy, big) {
            return;
        }
        // 截图模式下还没选区时方向键只移光标，不动下面选中的框
        if !capturing && self.tool == Tool::Overlay && self.nudge_design(dx, dy, big) {
            return;
        }
        if !capturing && self.nudge_annotation(dx, dy, big, first) {
            return;
        }
        // 标注工具下没选中标注时方向键只移光标，不动别的工具里选中的框、线
        let others = !capturing && self.tool != Tool::Annotate;
        if others && self.nudge_box(dx, dy, big, first) {
            return;
        }
        if let Some(guide) = self.selected.and_then(|id| self.guides.get(id)).filter(|_| others || capturing) {
            // 竖线只认左右、横线只认上下；不相关的方向和锁定状态下都不动，也不记撤销点
            let relevant = match guide.axis {
                Axis::Vertical => dx != 0,
                Axis::Horizontal => dy != 0,
            };
            if !relevant || self.settings.guides_locked {
                return;
            }
            if first {
                self.checkpoint();
            }
            let step = if big { 10.0 } else { 1.0 };
            self.nudge(dx as f32 * step, dy as f32 * step);
            return;
        }
        let Some(p) = self.pointer else { return };
        let screen = &self.screens[p.screen];
        let step = if big { 10.0 } else { 1.0 / screen.scale as f64 };
        let f = screen.frame;
        let to = (
            (f.x + p.local.0 as f64 + dx as f64 * step).clamp(f.x, f.x + f.w - step),
            (f.y + p.local.1 as f64 + dy as f64 * step).clamp(f.y, f.y + f.h - step),
        );
        // 系统光标只能停在整数点上：移到最近的点，精确位置记在 virtual_cursor 里
        mac::warp_cursor(to);
        self.input.virtual_cursor = Some((to, mac::cursor()));
        self.touch();
    }

    fn nudge(&mut self, dx: f32, dy: f32) {
        let Some(guide) = self.selected.and_then(|id| self.guides.get(id)).cloned() else { return };
        let delta = match guide.axis {
            Axis::Vertical => dx,
            Axis::Horizontal => dy,
        };
        let Some(screen) = self.screens.iter().find(|s| s.key == guide.display) else { return };
        if delta == 0.0 {
            return;
        }
        let limit = match guide.axis {
            Axis::Vertical => screen.size().0,
            Axis::Horizontal => screen.size().1,
        };
        let pos = quantize(guide.pos + delta, screen.scale).clamp(0.0, limit);
        if self.guides.set_pos(guide.id, pos) {
            self.mark_dirty();
            self.touch();
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::host::Effect;
    use crate::model::annotation::{Annotation, Kind};
    use crate::model::guides::Axis;
    use crate::model::store::Saved;
    use crate::platform::hotkeys::Command;
    use crate::platform::mac;
    use crate::ruler::{Ruler, Screen};

    fn ruler() -> Ruler {
        let mut r = Ruler::new(Saved::default(), None);
        r.screens.push(Screen::for_test("d", mac::Rect { x: 0.0, y: 0.0, w: 1512.0, h: 982.0 }, 2.0));
        r
    }

    fn asks(r: &mut Ruler) -> usize {
        r.take_effects().iter().filter(|e| matches!(e, Effect::Ask { .. })).count()
    }

    #[test]
    fn clear_all_keeps_locked_guides() {
        let mut r = ruler();
        r.guides.add("d", Axis::Vertical, 100.0);
        r.boxes.push(crate::ruler::measuring::MeasureBox {
            id: 1,
            display: "d".into(),
            x: 0.0,
            y: 0.0,
            w: 10.0,
            h: 10.0,
        });
        r.settings.guides_locked = true;
        r.apply(Command::ClearAll);
        assert_eq!(r.guides.all().count(), 1, "锁定的参考线不清");
        assert!(r.boxes.is_empty(), "其余照清");
        r.apply(Command::Undo);
        assert_eq!(r.boxes.len(), 1, "仍可撤销");
    }

    #[test]
    fn quit_link_asks_first_only_when_screen_annotations_would_be_lost() {
        let mut r = ruler();
        assert!(!r.quit_from_link(), "没有标注：直接退出");

        let mut r = ruler();
        r.annotations.push(Annotation {
            id: 1,
            display: "d".into(),
            kind: Kind::Arrow,
            points: vec![(0.0, 0.0), (10.0, 10.0)],
            color: 0,
            weight: 0,
            opacity: 1.0,
            radius: 0.0,
            text: String::new(),
            text_widths: None,
            number: 0,
            scratch: false,
            mosaic: None,
        });
        assert!(r.quit_from_link(), "有屏幕标注：不直接退出");
        assert_eq!(asks(&mut r), 1, "先弹确认");

        let mut r = ruler();
        r.select_region_for_test(0, (0.0, 0.0, 10.0, 10.0));
        assert!(r.quit_from_link(), "截图中：不直接退出");
        assert_eq!(asks(&mut r), 1);
    }

    fn mark(id: u64) -> Annotation {
        Annotation {
            id,
            display: "d".into(),
            kind: Kind::Rect,
            points: vec![(0.0, 0.0), (10.0, 10.0)],
            color: 0,
            weight: 0,
            opacity: 1.0,
            radius: 0.0,
            text: String::new(),
            text_widths: None,
            number: 0,
            scratch: false,
            mosaic: None,
        }
    }

    #[test]
    fn clearing_annotations_leaves_guides_alone() {
        for (tool, command) in [
            (crate::ruler::Tool::Annotate, Command::ClearDrawings),
            (crate::ruler::Tool::Pointer, Command::ClearAnnotations),
        ] {
            let mut r = ruler();
            r.tool = tool;
            r.guides.add("d", Axis::Vertical, 100.0);
            r.annotations.extend([mark(1), mark(2)]);
            r.apply(command);
            assert!(r.annotations.is_empty(), "{command:?}");
            assert_eq!(r.guides.all().count(), 1);
            r.apply(Command::Undo);
            assert_eq!(r.annotations.len(), 2, "可撤销");
        }
        // 别的编辑工具下 ⌘⌫ 清空全部
        let mut r = ruler();
        r.tool = crate::ruler::Tool::Vertical;
        r.guides.add("d", Axis::Vertical, 100.0);
        r.annotations.push(mark(1));
        r.apply(Command::ClearDrawings);
        assert!(r.annotations.is_empty() && r.guides.all().count() == 0);
    }

    #[test]
    fn right_clicking_a_guide_tool_goes_through_every_color_and_names_it() {
        use crate::model::guides::{GUIDE_COLOR_NAMES, GUIDE_COLORS};
        use crate::ruler::ToolbarAction;
        let mut r = ruler();
        let tools = [crate::ruler::Tool::Vertical, crate::ruler::Tool::Horizontal].map(Command::SelectTool);
        let model = crate::model::toolbar_model::toolbar_model(&r);
        let buttons = model.slots.iter().filter_map(|slot| match slot {
            crate::model::toolbar_model::ToolbarSlot::Button(b) => Some(b),
            _ => None,
        });
        let on_lines: Vec<_> = buttons
            .filter(|b| tools.iter().any(|t| b.action == ToolbarAction::Run(*t)))
            .map(|b| b.secondary.expect("右键有操作"))
            .collect();
        assert_eq!(on_lines, [ToolbarAction::CycleGuideColor; 2]);
        r.selected = Some(r.guides.add("d", Axis::Vertical, 100.0));
        for i in (1..GUIDE_COLORS.len()).chain([0]) {
            r.toolbar_action(on_lines[0]);
            assert_eq!(r.settings.guide_color, i);
            assert_eq!(r.selected, None, "刚放的线是选中的蓝色，放下才看得到新颜色");
            assert!(r.toast_text().is_some_and(|t| t.contains(GUIDE_COLOR_NAMES[i].get())), "说出换成了什么");
        }
        assert!(r.saving.dirty_at.is_some(), "记进存档");
    }

    #[test]
    fn magnifier_toggles_back_to_where_it_was() {
        use crate::model::store::LoupeMode;
        let mut r = ruler();
        r.toolbar_action(crate::ruler::ToolbarAction::MoveLoupe);
        assert_eq!(r.settings.loupe, LoupeMode::Docked);
        r.apply(Command::ToggleLoupe);
        assert_eq!(r.settings.loupe, LoupeMode::Off);
        assert!(r.toast_text().is_some_and(|t| t.contains('Z')), "关掉时告诉怎么再打开");
        r.apply(Command::ToggleLoupe);
        assert_eq!(r.settings.loupe, LoupeMode::Docked);
    }
}
