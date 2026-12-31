use super::*;
use std::sync::Arc;

#[test]
fn freeze_waits_for_all_displays_and_keeps_display_order() {
    let mut capture = region();
    let (first, first_rx) = mpsc::channel();
    let (second, second_rx) = mpsc::channel();
    capture.pending = vec![
        PendingFrame { display: 1, size: (1, 1), receiver: first_rx, shot: None, failed: false },
        PendingFrame { display: 2, size: (1, 1), receiver: second_rx, shot: None, failed: false },
    ];
    second.send(Ok(export::Shot { rgba: vec![20, 40, 60, 255].into(), w: 1, h: 1 })).unwrap();
    assert!(!capture.poll_frames().unwrap());
    assert!(capture.frame(0).is_none());
    first.send(Ok(export::Shot { rgba: vec![10, 30, 50, 255].into(), w: 1, h: 1 })).unwrap();
    assert!(capture.poll_frames().unwrap());
    let first = capture.frame(0).unwrap();
    assert_eq!(*first.shot.rgba, [10, 30, 50, 255]);
    assert!(Arc::ptr_eq(&first.image.rgba.px, &first.shot.rgba), "底图和截屏共用像素");
    assert_eq!(*capture.frame(1).unwrap().shot.rgba, [20, 40, 60, 255]);
}

fn shot(v: u8) -> export::Shot {
    export::Shot { rgba: vec![v, v, v, 255].into(), w: 1, h: 1 }
}

#[test]
fn one_display_failing_to_freeze_leaves_the_others_usable() {
    let mut capture = region();
    let (first, first_rx) = mpsc::channel();
    let (second, second_rx) = mpsc::channel();
    let (_third, third_rx) = mpsc::channel();
    capture.pending = vec![
        PendingFrame { display: 1, size: (1, 1), receiver: first_rx, shot: None, failed: false },
        PendingFrame { display: 2, size: (1, 1), receiver: second_rx, shot: None, failed: false },
        PendingFrame { display: 3, size: (1, 1), receiver: third_rx, shot: None, failed: false },
    ];
    first.send(Ok(shot(10))).unwrap();
    second.send(Err(anyhow!("SCK 里没有这块屏"))).unwrap();
    assert!(!capture.poll_frames().unwrap(), "第三块还在等");
    capture.requested_at = Instant::now() - FREEZE_TIMEOUT;
    assert!(capture.poll_frames().unwrap(), "超时的那块也算失败，其余照用");
    assert_eq!(*capture.frame(0).unwrap().shot.rgba, [10, 10, 10, 255]);
    assert!(capture.frame(1).is_none() && capture.frame(2).is_none(), "失败的屏没有画面，下标不错位");
    assert_eq!(capture.failed_displays(), 2);
}

#[test]
fn freeze_reports_timeout_and_rejects_missing_frames() {
    let mut capture = region();
    let (_sender, receiver) = mpsc::channel();
    capture.pending.push(PendingFrame { display: 1, size: (1, 1), receiver, shot: None, failed: false });
    capture.requested_at = Instant::now() - FREEZE_TIMEOUT;
    assert!(capture.poll_frames().is_err(), "全部屏都没截到：整体失败");
    let mut capture = region();
    let (sender, receiver) = mpsc::channel::<Result<export::Shot>>();
    capture.pending.push(PendingFrame { display: 1, size: (1, 1), receiver, shot: None, failed: false });
    drop(sender);
    assert!(capture.poll_frames().is_err());
    assert!(capture.frames.iter().all(Option::is_none));
}

/// 单测用：进入截图模式、在 `screen` 上选好 `rect`（不截屏）。
impl Ruler {
    pub(crate) fn select_region_for_test(&mut self, screen: usize, rect: RectPt) {
        let phase = Phase::Selected { screen, rect, what: T::new("区域", "Area"), grab: None };
        self.region = Some(RegionCapture { phase, ..region() });
    }

    /// 单测用：第一块屏冻结成 `shot`，接下来就能确认选区了。
    pub(crate) fn freeze_for_test(&mut self, shot: export::Shot) {
        self.region.as_mut().unwrap().frames = vec![Some(FrozenFrame::new(shot))];
    }
}

fn region() -> RegionCapture {
    RegionCapture {
        phase: Phase::Hover { target: None },
        requested_at: Instant::now(),
        checked_at: Instant::now(),
        windows: Vec::new(),
        pending: Vec::new(),
        frames: Vec::new(),
        level: Level::Element,
        hovered: None,
        scanned_at: None,
        was_visible: true,
        ocr: false,
        ocr_copy: false,
        annotating: false,
        scratch: History::default(),
        guides_before: None,
        guide_press: None,
        own: Vec::new(),
        own_on_top: false,
    }
}

fn marks(n: usize) -> Vec<Annotation> {
    (0..n)
        .map(|i| Annotation {
            id: i as u64,
            display: "d".into(),
            kind: crate::model::annotation::Kind::Arrow,
            points: vec![(0.0, 0.0), (10.0, 10.0)],
            color: 0,
            weight: 0,
            opacity: 1.0,
            radius: 0.0,
            text: String::new(),
            text_widths: None,
            number: 0,
            scratch: true,
            mosaic: None,
        })
        .collect()
}

fn drawn(n: usize) -> Drawn {
    Drawn { marks: marks(n), guides: Guides::default() }
}

use crate::model::store::Saved;
use crate::platform::hotkeys::Command;
use crate::ruler::Screen;

const A: RectPt = (10.0, 10.0, 100.0, 50.0);

/// 一块屏（key 和 `marks` 的标注同为 "d"），截图模式里选好了 `A`。
fn capturing() -> Ruler {
    let mut r = Ruler::new(Saved::default(), None);
    r.screens.push(Screen::for_test("d", mac::Rect { x: 0.0, y: 0.0, w: 1512.0, h: 982.0 }, 2.0));
    r.select_region_for_test(0, A);
    r
}

#[test]
fn capture_shortcuts_report_busy_without_replacing_the_export() {
    use crate::ruler::ExportStage;

    let mut r = capturing();
    r.exit_region_capture();
    r.start_export_for_test(0);
    r.apply(Command::Export);
    assert!(r.toast_text().is_some());
    assert!(matches!(r.export, ExportStage::Hiding { .. }));
    assert!(!r.capturing());

    r.toast = None;
    r.export = ExportStage::Encoding(mpsc::channel().1, T::new("区域", "Area"), true);
    r.apply(Command::Ocr);
    assert!(r.toast_text().is_some());
    assert!(matches!(r.export, ExportStage::Encoding(..)));

    r.toast = None;
    r.export = ExportStage::Recognizing(mpsc::channel().1, Instant::now(), crate::ruler::export_job::Recognize::Show);
    r.apply(Command::Export);
    assert!(r.toast_text().is_some());
    assert!(matches!(r.export, ExportStage::Recognizing(..)));
    let busy = r.toast_text().unwrap().to_owned();
    r.poll_export();
    assert!(matches!(r.export, ExportStage::Idle));
    assert!(r.toast_text().is_some_and(|t| t != busy), "识别结果要替换忙碌提示");
}

#[test]
fn copy_while_hovering_prompts_for_selection_and_keeps_target() {
    for target in [None, Some((0, Level::Element, A))] {
        let mut r = capturing();
        r.set_phase(Phase::Hover { target });
        r.apply(Command::Copy);
        assert!(r.toast_text().is_some());
        assert!(matches!(r.region_phase(), Some(Phase::Hover { target: after }) if after == target));
        assert!(r.last_region.is_none());
        assert!(matches!(r.export, crate::ruler::ExportStage::Idle));
    }
}

#[test]
fn copy_during_freeze_does_not_prompt_for_selection() {
    let mut r = capturing();
    let mut capture = region();
    capture.pending.push(PendingFrame {
        display: 1,
        size: (1, 1),
        receiver: mpsc::channel().1,
        shot: None,
        failed: false,
    });
    r.region = Some(capture);
    r.apply(Command::Copy);
    assert!(r.region_preparing());
    assert!(r.toast_text().is_none());
}

#[test]
fn esc_while_dragging_the_selection_reverts_it_and_stays_in_capture() {
    let mut r = capturing();
    let grab = Grab { hit: BoxHit::Move, from: A, press: (20.0, 20.0), moved: true, what: T::new("按钮", "Button") };
    r.set_phase(Phase::Selected {
        screen: 0,
        rect: (50.0, 50.0, 100.0, 50.0),
        what: T::new("区域", "Area"),
        grab: Some(grab),
    });
    r.apply(Command::Escape);
    assert!(matches!(r.region_phase(), Some(Phase::Selected { rect: A, grab: None, .. })), "选区回到拖动前");
    assert!(
        matches!(r.region_phase(), Some(Phase::Selected { what, .. }) if what.get() == T::new("按钮", "Button").get()),
        "名字也还原"
    );

    r.set_phase(Phase::Drawing {
        screen: 0,
        anchor: (0.0, 0.0),
        press: (0.0, 0.0),
        last: (30.0, 30.0),
        moved: true,
        rect: (0.0, 0.0, 30.0, 30.0),
        picked: None,
        previous: None,
    });
    r.apply(Command::Escape);
    assert!(matches!(r.region_phase(), Some(Phase::Hover { .. })), "拖新选区时 Esc 回到重选，不退出截图");
}

#[test]
fn tool_and_hide_keys_do_not_leave_capture_but_buttons_and_links_do() {
    let mut r = capturing();
    let tool = r.tool;
    r.on_key(Command::SelectTool(Tool::Vertical), true);
    r.on_key(Command::ToggleVisible, true);
    assert!(r.capturing(), "误按工具键不退出截图");
    assert_eq!(r.tool, tool);
    assert!(r.visible);

    // 工具栏、菜单、链接是有意的操作：照旧退出截图再切工具
    r.apply(Command::SelectTool(Tool::Vertical));
    assert!(!r.capturing());
    assert_eq!(r.tool, Tool::Vertical);
}

#[test]
fn reselecting_clears_the_old_annotations_and_undo_brings_them_back() {
    let mut r = capturing();
    r.annotations.extend(marks(2));
    r.region_right_click();
    assert!(matches!(r.region_phase(), Some(Phase::Hover { .. })));
    assert!(r.annotations.iter().all(|a| !a.scratch), "重选时清掉旧选区上的标注");
    r.apply(Command::Undo);
    assert_eq!(r.annotations.iter().filter(|a| a.scratch).count(), 2, "⌘Z 恢复");

    // 在选区外按下：还没选出新区域时 Esc 回到原选区，标注也在
    let mut r = capturing();
    r.annotations.extend(marks(1));
    r.region_press(0, (500.0, 500.0), false);
    r.apply(Command::Escape);
    assert!(matches!(r.region_phase(), Some(Phase::Selected { rect: A, .. })), "Esc 回到原选区");
    assert_eq!(r.annotations.iter().filter(|a| a.scratch).count(), 1);

    // 在选区外按下再松开（选出新区域或回到悬停）：清掉
    r.region_press(0, (500.0, 500.0), false);
    r.region_release();
    assert!(r.annotations.iter().all(|a| !a.scratch));
}

#[test]
fn scratch_undo_and_redo_walk_back_and_forth() {
    let mut r = region();
    assert_eq!(r.step_scratch(drawn(0), false).map(|d| d.marks), None, "没画过：没有可撤销的");
    r.remember_scratch(drawn(0)); // 画第 1 笔之前
    r.remember_scratch(drawn(1)); // 画第 2 笔之前
    assert_eq!(r.step_scratch(drawn(2), false).map(|d| d.marks.len()), Some(1), "撤销第 2 笔");
    assert_eq!(r.step_scratch(drawn(1), false).map(|d| d.marks.len()), Some(0), "再撤销第 1 笔");
    assert_eq!(r.step_scratch(drawn(0), false).map(|d| d.marks), None);
    assert_eq!(r.step_scratch(drawn(0), true).map(|d| d.marks.len()), Some(1), "重做回来");
    r.remember_scratch(drawn(1)); // 重做后又画了一笔：重做栈作废
    assert_eq!(r.step_scratch(drawn(2), true).map(|d| d.marks), None);
}

fn wheel(r: &mut Ruler, up: bool, mods: mac::Mods) {
    let delta = crate::ui_event::WheelDelta::Lines(if up { 1.0 } else { -1.0 });
    r.handle(crate::ui_event::UiEvent::Wheel { delta, mods });
}

const ALT: mac::Mods = mac::Mods { ctrl: false, alt: true, shift: false, cmd: false };
const SHIFT: mac::Mods = mac::Mods { ctrl: false, alt: false, shift: true, cmd: false };

/// 截图上画着标注（选了矩形）。
fn drawing() -> Ruler {
    let mut r = capturing();
    r.apply(Command::AnnotateKind(1));
    assert!(r.capture_annotating());
    r
}

#[test]
fn clearing_in_capture_only_touches_the_drawings_and_can_be_undone() {
    for command in [Command::ClearDrawings, Command::ClearAll] {
        let mut r = drawing();
        r.annotations.extend(marks(3));
        r.annotations.push(Annotation { id: 90, scratch: false, ..marks(1).remove(0) });
        r.guides.add("d", crate::model::guides::Axis::Vertical, 100.0);
        r.on_key(command, true);
        assert!(r.capturing(), "{command:?} 留在截图里");
        assert_eq!(r.annotations.iter().map(|a| a.id).collect::<Vec<_>>(), [90], "屏幕标注不动");
        assert_eq!(r.guides.all().count(), 1, "参考线不动");
        r.on_key(Command::Undo, true);
        assert_eq!(r.annotations.iter().filter(|a| a.scratch).count(), 3);
    }
}

#[test]
fn right_click_steps_back_one_level_at_a_time() {
    let mut r = drawing();
    r.annotations.extend(marks(1));
    r.annotate.selected = Some(0);
    let right = |r: &mut Ruler| r.handle(crate::ui_event::UiEvent::Right { screen: 0, at: (15.0, 15.0) });
    right(&mut r);
    assert!(r.capture_annotating() && r.annotate.selected.is_none(), "先取消选中");
    assert_eq!(r.annotations.len(), 1, "右键不删光标下的标注");
    right(&mut r);
    assert!(!r.capture_annotating() && matches!(r.region_phase(), Some(Phase::Selected { .. })), "再放下工具");
    right(&mut r);
    assert!(matches!(r.region_phase(), Some(Phase::Hover { .. })), "再回到重选");
    right(&mut r);
    assert!(!r.capturing(), "最后退出");
}

#[test]
fn wheel_while_drawing_changes_style_as_one_undo_step() {
    let mut r = drawing();
    r.annotations.push(Annotation { kind: crate::model::annotation::Kind::Rect, ..marks(1).remove(0) });
    r.annotate.selected = Some(0);
    wheel(&mut r, true, mac::Mods::default());
    wheel(&mut r, true, mac::Mods::default());
    wheel(&mut r, false, ALT);
    wheel(&mut r, true, SHIFT);
    let a = &r.annotations[0];
    assert_eq!((a.weight, a.opacity), (2, 0.95));
    assert!(a.radius > 0.0);
    assert_eq!(r.settings.annotate_weight, 2, "接下来画的也用这个粗细");
    r.apply(Command::Undo);
    let a = &r.annotations[0];
    assert_eq!((a.weight, a.opacity, a.radius), (0, 1.0, 0.0), "连着滚的算一步");
}

/// 截图时下面的应用收不到鼠标，⌥ 没有别的用处：开关关了也照常放线。
#[test]
fn option_click_places_a_guide_while_capturing_even_when_turned_off() {
    let mut r = capturing();
    r.settings.option_guides = false;
    alt_click(&mut r, (50.0, 30.0));
    assert_eq!(guides(&r), [50.0]);
}

/// 按着 ⌥ 在 `at` 按下，再松开。
fn alt_click(r: &mut Ruler, at: (f32, f32)) {
    r.pointer = Some(Pointer { screen: 0, local: at });
    r.mods = ALT;
    r.overlay_down(0, at, 1, ALT);
    r.mouse_up();
    r.mods = mac::Mods::default();
}

fn guides(r: &Ruler) -> Vec<f32> {
    r.guides.all().map(|g| g.pos).collect()
}

#[test]
fn holding_option_places_a_guide_while_capturing() {
    // 悬停时、选好了（选区里外都行）、画着标注时都能放；选区、标注工具不受影响
    let phases: [fn() -> Ruler; 3] = [
        || {
            let mut r = capturing();
            r.set_phase(Phase::Hover { target: None });
            r
        },
        capturing,
        drawing,
    ];
    for (i, start) in phases.into_iter().enumerate() {
        let mut r = start();
        let annotating = r.capture_annotating();
        alt_click(&mut r, (50.0, 30.0));
        alt_click(&mut r, (600.0, 500.0));
        assert_eq!(guides(&r), [50.0, 600.0], "第 {i} 种");
        assert!(r.capturing() && r.annotations.is_empty());
        assert_eq!(r.capture_annotating(), annotating);
        if i > 0 {
            assert!(matches!(r.region_phase(), Some(Phase::Selected { rect: A, grab: None, .. })), "选区不动");
        }
    }
    // 不按 ⌥：照旧是选区域，不放线
    let mut r = capturing();
    r.overlay_down(0, (600.0, 500.0), 1, mac::Mods::default());
    assert!(guides(&r).is_empty() && matches!(r.region_phase(), Some(Phase::Drawing { .. })));
    // 正框选时 ⌥ 仍是从中心向四周扩
    r.mods = ALT;
    assert!(r.placing_axis().is_none());
}

/// 按着 `mods` 在 `from` 按下、拖到 `to`（不松开）。
fn drag(r: &mut Ruler, from: (f32, f32), to: (f32, f32), mods: mac::Mods) {
    r.pointer = Some(Pointer { screen: 0, local: from });
    r.mods = mods;
    r.overlay_down(0, from, 1, mods);
    r.pointer = Some(Pointer { screen: 0, local: to });
    r.update_region(None);
    r.annotate_drag();
    r.refresh_targets(None);
}

#[test]
fn option_drag_selects_from_the_center_and_places_no_guide() {
    for start in [Phase::Hover { target: None }, capturing().region_phase().unwrap()] {
        let mut r = capturing();
        r.set_phase(start);
        drag(&mut r, (500.0, 500.0), (560.0, 530.0), ALT);
        assert!(r.placement.is_none(), "拖开后不再显示预览线");
        r.mouse_up();
        assert!(
            matches!(r.region_phase(), Some(Phase::Selected { rect: (440.0, 470.0, 120.0, 60.0), .. })),
            "{:?}",
            r.region_phase()
        );
        assert!(guides(&r).is_empty());
    }
}

#[test]
fn option_click_places_the_guide_on_release_even_if_the_hand_shakes() {
    let mut r = capturing();
    drag(&mut r, (600.0, 500.0), (602.0, 502.0), ALT);
    assert!(guides(&r).is_empty(), "还没松开");
    assert_eq!(r.placement.map(|p| p.pos), Some(600.0), "预览线停在按下处");
    r.mods = mac::Mods::default(); // 先松 ⌥ 再松鼠标也算
    r.mouse_up();
    assert_eq!(guides(&r), [600.0]);
    assert!(r.drag.is_none() && matches!(r.region_phase(), Some(Phase::Selected { rect: A, .. })));

    // 松开前 Esc、右键：不放，也不退出截图、不动选区
    for cancel in [
        (|r: &mut Ruler| {
            r.apply(Command::Escape);
        }) as fn(&mut Ruler),
        |r| r.region_right_click(),
    ] {
        let mut r = capturing();
        drag(&mut r, (600.0, 500.0), (600.0, 500.0), ALT);
        cancel(&mut r);
        r.mouse_up();
        assert!(guides(&r).is_empty() && r.capturing());
        assert!(matches!(r.region_phase(), Some(Phase::Selected { rect: A, .. })));
    }
}

#[test]
fn option_drag_on_a_guide_moves_it_and_draws_when_annotating() {
    let mut r = capturing();
    let id = r.guides.add("d", Axis::Vertical, 600.0);
    drag(&mut r, (600.0, 500.0), (650.0, 500.0), ALT);
    assert_eq!(r.drag, Some(id), "贴着线：拖的是线");
    r.mouse_up();
    assert!(matches!(r.region_phase(), Some(Phase::Selected { rect: A, .. })));

    // 画着标注：和不按 ⌥ 一样是画，选区不动
    let mut r = drawing();
    drag(&mut r, (30.0, 20.0), (80.0, 50.0), ALT);
    r.mouse_up();
    assert_eq!((r.annotations.len(), guides(&r).len()), (1, 0));
    assert!(matches!(r.region_phase(), Some(Phase::Selected { rect: A, .. })));
}

#[test]
fn guides_placed_while_capturing_share_undo_with_drawings_and_leave_one_step() {
    let mut r = capturing();
    r.guides.add("d", Axis::Vertical, 900.0);
    alt_click(&mut r, (50.0, 30.0));
    r.checkpoint(); // 又画了一笔
    r.annotations.extend(marks(1));
    r.apply(Command::Undo);
    assert_eq!((r.annotations.len(), guides(&r)), (0, vec![900.0, 50.0]), "先撤后画的");
    r.apply(Command::Undo);
    assert_eq!(guides(&r), [900.0]);
    r.apply(Command::Redo);
    assert_eq!(guides(&r), [900.0, 50.0]);
    alt_click(&mut r, (300.0, 30.0));
    r.exit_region_capture();
    assert_eq!(guides(&r), [900.0, 50.0, 300.0], "退出后线还在");
    assert!(r.undo());
    assert_eq!(guides(&r), [900.0], "退出后一步回到截图前");

    // 放了又撤掉：不多出一个没反应的步骤
    let mut r = capturing();
    alt_click(&mut r, (50.0, 30.0));
    r.apply(Command::Undo);
    r.exit_region_capture();
    assert!(!r.undo());
}

#[test]
fn keys_act_on_the_guide_picked_while_capturing() {
    let mut r = capturing();
    alt_click(&mut r, (50.0, 30.0));
    r.on_key(Command::Arrow(1, 0, false), true);
    assert_eq!(guides(&r), [51.0]);
    assert!(matches!(r.region_phase(), Some(Phase::Selected { rect: A, .. })), "方向键动的是线");
    r.apply(Command::Escape);
    assert!(r.capturing() && r.selected.is_none(), "Esc 先取消选中");
    r.on_key(Command::Arrow(1, 0, false), true);
    assert_eq!(guides(&r), [51.0], "没选中线时动的是选区");
    alt_click(&mut r, (51.0, 30.0));
    assert_eq!(guides(&r).len(), 1, "贴着线是选中它，不叠一条");
    r.apply(Command::DeleteSelected);
    assert!(guides(&r).is_empty() && r.capturing());
}

#[test]
fn hidden_markings_are_neither_shown_nor_placed_while_capturing() {
    let mut r = capturing();
    r.guides.add("d", Axis::Vertical, 900.0);
    let line = |r: &Ruler| {
        let prims = crate::scene::overlay_scene(r, 0).prims;
        prims.iter().any(|p| matches!(p, crate::scene::Prim::Line { .. }))
    };
    assert!(line(&r));
    r.region.as_mut().unwrap().was_visible = false;
    assert!(!line(&r), "截不进去的就不显示");
    assert!(!crate::scene::overlay_scene(&r, 0).buttons.is_empty(), "工具条照常");
    alt_click(&mut r, (50.0, 30.0));
    assert_eq!(guides(&r), [900.0]);
}

#[test]
fn whole_screen_last_area_and_arrow_keys() {
    let selected = |r: &Ruler| match r.region_phase() {
        Some(Phase::Selected { rect, .. }) => rect,
        other => panic!("{other:?}"),
    };
    let mut r = capturing();
    r.set_phase(Phase::Hover { target: None });
    r.on_key(Command::CaptureLast, true);
    assert!(matches!(r.region_phase(), Some(Phase::Hover { .. })), "还没截过：只提示");
    assert!(r.toast_text().is_some());
    r.last_region = Some(("d".into(), A));
    r.on_key(Command::CaptureLast, true);
    assert_eq!(selected(&r), A);
    r.on_key(Command::Arrow(1, 0, true), true);
    assert_eq!(selected(&r).0, A.0 + 10.0);
    r.on_key(Command::CaptureScreen, true);
    assert_eq!(selected(&r), (0.0, 0.0, 1512.0, 982.0));
    r.on_key(Command::CaptureCancel, true);
    assert!(!r.capturing());
}

#[test]
fn magnifier_hides_once_an_area_is_selected() {
    use crate::ruler::Pointer;
    let mut r = capturing();
    r.pointer = Some(Pointer { screen: 0, local: (300.0, 300.0) });
    assert!(r.loupe_in_the_way(), "选好了就别挡着画面");
    let grab = Grab {
        hit: BoxHit::Resize { left: true, top: false, right: false, bottom: false },
        from: A,
        press: (10.0, 30.0),
        moved: true,
        what: T::new("区域", "Area"),
    };
    r.set_phase(Phase::Selected { screen: 0, rect: A, what: T::new("区域", "Area"), grab: Some(grab) });
    assert!(!r.loupe_in_the_way(), "拖边时要对准像素");
    r.set_phase(Phase::Hover { target: None });
    assert!(!r.loupe_in_the_way());
    r.on_key(Command::ToggleLoupe, true);
    assert!(r.capturing() && !r.settings.loupe_on(), "截图里按 Z 只关放大镜");
}

#[test]
fn capture_text_and_copy_starts_only_once_from_a_link() {
    let mut r = capturing();
    assert!(!r.capturing_ocr_copy());
    r.region = Some(RegionCapture { ocr: true, ocr_copy: true, ..region() });
    assert!(r.capturing_ocr_copy() && r.region_ocr());
}
