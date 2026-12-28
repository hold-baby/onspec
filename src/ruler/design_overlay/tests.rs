use super::*;
use crate::ruler::DesignButton;

fn ruler_with_screen() -> Ruler {
    let mut r = Ruler::new(Default::default(), None);
    let frame = mac::Rect { x: 0.0, y: 0.0, w: 800.0, h: 600.0 };
    let mut screen = crate::ruler::Screen::for_test("main", frame, 2.0);
    screen.top_safe = 32.0;
    r.screens.push(screen);
    r
}

/// 存档里只有一张时取它。
fn only(r: &Ruler) -> SavedDesign {
    let mut saved = r.saved_designs();
    assert_eq!(saved.len(), 1);
    saved.remove(0)
}

fn restoring(saved: SavedDesign, rx: mpsc::Receiver<Decoded>) -> Vec<Restoring> {
    vec![Restoring { saved, z: 0, rx }]
}

#[test]
fn hiding_overlay_releases_clicks_and_reentry_shows_the_image() {
    use crate::platform::hotkeys::Command;
    let mut r = ruler_with_screen();
    r.designs = vec![DesignState::with_diff_for_test("main")];
    for command in [Command::ToggleEdit, Command::SelectTool(Tool::Overlay)] {
        r.set_tool(Tool::Overlay);
        r.start_design_drag(0, (12.0, 21.0));
        assert!(r.design_load.drag.is_some());
        r.toggle_design();
        assert!(!r.editing() && r.design_load.drag.is_none());
        assert!(!r.nudge_design(1, 0, false));
        r.start_design_drag(0, (12.0, 21.0));
        assert!(r.design_load.drag.is_none());
        r.apply(command);
        assert_eq!(r.tool, Tool::Overlay);
        assert!(only(&r).visible);
    }
}

#[test]
fn idle_capture_is_not_a_missing_permission() {
    let mut r = ruler_with_screen();
    assert!(r.can_read_pixels(true), "闲置，开了就会启动");
    assert!(!r.can_read_pixels(false));
    r.capture = crate::ruler::CaptureState::Unavailable(crate::msg!("没授权", "No permission"));
    assert!(!r.can_read_pixels(true));
}

fn pinned() -> Ruler {
    let mut r = ruler_with_screen();
    let mut saved = DesignState::with_diff_for_test("main").saved();
    (saved.x, saved.y) = (100.0, 100.0);
    r.designs = vec![DesignState::new(saved, design::to_rgba(RgbaImage::new(300, 200)), 0)];
    r.set_tool(Tool::Overlay);
    r
}

fn point(r: &mut Ruler, local: (f32, f32)) {
    r.pointer = Some(crate::ruler::Pointer { screen: 0, local });
    r.track_design_hover();
    r.sync_click_through();
}

fn press(r: &mut Ruler, button: DesignButton) {
    let bar = r.design_bar(0).expect("按钮条显示着");
    let at = bar.buttons.iter().find(|(_, b)| *b == button).unwrap().0;
    let at = (at.x + at.w / 2.0, at.y + at.h / 2.0);
    point(r, at);
    assert!(!r.screens[0].click_through, "按钮要接得到点击");
    r.handle(crate::ui_event::UiEvent::Down { screen: 0, at, clicks: 1, mods: Default::default() });
}

#[test]
fn overlay_tool_only_takes_the_mouse_over_the_image() {
    let mut r = pinned();
    point(&mut r, (200.0, 250.0));
    assert!(!r.screens[0].click_through);
    r.leave_design_on_outside_press();
    assert_eq!(r.tool, Tool::Overlay, "点在图上不退出");
    point(&mut r, (600.0, 500.0));
    assert!(r.screens[0].click_through, "图外的点击交给下面的应用");
    r.leave_design_on_outside_press();
    assert_eq!(r.tool, Tool::Pointer, "点图外后键盘也还给应用");
    assert!(!r.designs.is_empty(), "图还钉着");
    assert!(r.design_bar(0).is_none(), "光标不在图上时不显示按钮");
    point(&mut r, (200.0, 250.0));
    assert!(r.screens[0].click_through, "指针工具下图本身仍穿透");
    assert!(r.design_bar(0).is_some());
}

#[test]
fn close_button_removes_the_design_in_both_tools() {
    for tool in [Tool::Overlay, Tool::Pointer] {
        let mut r = pinned();
        r.set_tool(tool);
        point(&mut r, (200.0, 250.0));
        press(&mut r, DesignButton::Close);
        assert!(r.designs.is_empty());
        assert_eq!(r.tool, Tool::Pointer);
        r.sync_click_through();
        assert!(r.screens[0].click_through);
    }
}

#[test]
fn move_button_drags_from_the_pointer_tool() {
    let mut r = pinned();
    r.set_tool(Tool::Pointer);
    point(&mut r, (200.0, 250.0));
    press(&mut r, DesignButton::Move);
    assert_eq!(r.tool, Tool::Overlay);
    let from = r.pointer.unwrap().local;
    point(&mut r, (from.0 + 40.0, from.1 + 30.0));
    assert!(!r.screens[0].click_through, "拖动中一直接管");
    r.drag_design();
    let d = &r.designs[0];
    assert_eq!((d.x, d.y), (140.0, 130.0));
}

/// 右边再接一块 1x 的屏。
fn add_second_screen(r: &mut Ruler) {
    let frame = mac::Rect { x: 800.0, y: 0.0, w: 1000.0, h: 700.0 };
    r.screens.push(crate::ruler::Screen::for_test("second", frame, 1.0));
}

fn images_on(r: &Ruler, screen: usize) -> usize {
    let scene = crate::scene::overlay_scene(r, screen);
    scene.prims.iter().filter(|p| matches!(p, crate::scene::Prim::Image { .. })).count()
}

#[test]
fn dragging_an_image_to_another_screen_takes_it_there() {
    let mut r = pinned();
    add_second_screen(&mut r);
    point(&mut r, (200.0, 250.0));
    r.start_design_drag(0, (200.0, 250.0));
    let d = &mut r.designs[0];
    (d.difference, d.diff_input) = (true, Some((false, 7, 100.0, 100.0, 1.0)));
    r.pointer = Some(crate::ruler::Pointer { screen: 1, local: (30.0, 300.4) });
    r.sync_click_through();
    assert!(!r.screens[1].click_through, "拖动中每块屏都接管");
    r.drag_design();
    let d = &r.designs[0];
    assert_eq!((d.display.as_str(), d.x, d.y), ("second", -70.0, 150.0), "还是抓着同一个点，按新屏的像素对齐");
    assert!(d.diff_input.is_none(), "差异图要在新屏上重算");
    assert_eq!((images_on(&r, 0), images_on(&r, 1)), (0, 1), "图画在光标所在的屏");
    // 松手后还能接着拖，也能拖回去
    r.design_load.drag = None;
    r.start_design_drag(1, (30.0, 300.0));
    r.pointer = Some(crate::ruler::Pointer { screen: 0, local: (400.0, 300.0) });
    r.drag_design();
    let d = &r.designs[0];
    assert_eq!((d.display.as_str(), d.x, d.y), ("main", 300.0, 150.0));
    assert_eq!((images_on(&r, 0), images_on(&r, 1)), (1, 0));
}

#[test]
fn an_image_dropped_on_another_screen_loads_there() {
    let mut r = ruler_with_screen();
    add_second_screen(&mut r);
    r.load_design_at("bundle/icon/AppIcon-1024.png".into(), Some((1, (40.0, 50.0))), false);
    r.poll_pending_design();
    r.design_load.worker.take().unwrap().join().unwrap();
    r.poll_pending_design();
    let d = &r.designs[0];
    assert_eq!((d.display.as_str(), d.x, d.y), ("second", 40.0, 50.0));
    assert_eq!((images_on(&r, 0), images_on(&r, 1)), (0, 1));
}

/// 按住 ⌥，光标在 `at`；和真实的一轮轮询一样先算目标再决定要不要接管鼠标。
fn hold_option(r: &mut Ruler, at: (f32, f32)) {
    r.mods.alt = true;
    r.pointer = Some(crate::ruler::Pointer { screen: 0, local: at });
    r.refresh_targets(None);
    r.sync_click_through();
}

fn option_click(r: &mut Ruler, at: (f32, f32)) {
    let mods = mac::Mods { alt: true, ..Default::default() };
    r.handle(crate::ui_event::UiEvent::Down { screen: 0, at, clicks: 1, mods });
    r.handle(crate::ui_event::UiEvent::Up);
}

/// 钉住图后停在叠加工具里：⌥ 放线在图上、图外都要能用。
#[test]
fn option_places_guides_while_an_image_is_pinned() {
    for at in [(200.0, 250.0), (600.0, 500.0)] {
        let mut r = pinned();
        hold_option(&mut r, at);
        assert!(r.placement.is_some_and(|p| p.pos == at.0), "预览线跟着光标");
        assert!(!r.screens[0].click_through, "要接得到点击");
        r.leave_design_on_outside_press();
        option_click(&mut r, at);
        assert_eq!(r.guides.on_display("main").map(|g| g.pos).collect::<Vec<_>>(), [at.0]);
        assert!(r.design_load.drag.is_none(), "没有顺带拖图");
        assert_eq!((r.tool, r.toast_text()), (Tool::Overlay, None), "放完还在叠加工具里");
        // 贴着刚放的线：⌥ 能抓它，松开 ⌥ 就轮到图了
        hold_option(&mut r, at);
        assert!(r.hover.is_some() && r.placement.is_none());
        r.mods.alt = false;
        r.refresh_targets(None);
        r.sync_click_through();
        assert!(r.hover.is_none() && r.placement.is_none());
        assert_eq!(r.screens[0].click_through, at == (600.0, 500.0), "图外的点击又交给下面的应用");
    }
}

#[test]
fn option_does_not_start_a_guide_while_dragging_the_image_or_with_control() {
    let mut r = pinned();
    hold_option(&mut r, (200.0, 250.0));
    assert!(r.placement.is_some());
    r.mods.ctrl = true;
    r.refresh_targets(None);
    assert!(r.placement.is_none(), "⌃⌥ 是全局快捷键");
    r.mods.ctrl = false;
    r.start_design_drag(0, (200.0, 250.0));
    r.refresh_targets(None);
    assert!(r.placement.is_none(), "正拖着图");
}

#[test]
fn option_guides_show_the_magnifier_beside_the_image_only() {
    let mut r = pinned();
    r.settings.set_loupe_on(true);
    let region = crate::model::snap::Region { x0: 0, y0: 0, w: 1, h: 1, px: vec![[0; 3]] };
    for (alt, at, shown) in
        [(true, (600.0, 500.0), true), (true, (200.0, 250.0), false), (false, (600.0, 500.0), false)]
    {
        hold_option(&mut r, at);
        r.mods.alt = alt;
        r.update_loupe(Some(&region));
        assert_eq!(r.loupe.is_some(), shown, "⌥ {alt} {at:?}");
    }
}

#[test]
fn hiding_overlay_during_capture_preserves_selection_and_releases_clicks_after_exit() {
    let mut r = ruler_with_screen();
    r.designs = vec![DesignState::with_diff_for_test("main")];
    r.set_tool(Tool::Overlay);
    r.select_region_for_test(0, (1.0, 2.0, 30.0, 40.0));
    r.apply(crate::platform::hotkeys::Command::ToggleDesign);
    assert!(r.capturing());
    assert!(!only(&r).visible);
    r.exit_region_capture();
    assert!(!r.editing());
}

#[test]
fn manual_failure_explains_the_cause_and_preserves_the_old_design() {
    use crate::i18n::{Lang, with_lang};
    use std::io::ErrorKind;
    for (kind, zh, en) in [
        (ErrorKind::NotFound, "找不到", "not found"),
        (ErrorKind::PermissionDenied, "权限", "permission"),
        (ErrorKind::InvalidData, "损坏", "damaged"),
    ] {
        for (lang, reason) in [(Lang::Zh, zh), (Lang::En, en)] {
            let mut r = ruler_with_screen();
            r.designs = vec![DesignState::with_diff_for_test("main")];
            let err = anyhow::Error::new(image::ImageError::IoError(kind.into())).context("broken.png");
            request(&mut r, "broken.png").send(Err(err)).unwrap();
            with_lang(lang, || r.poll_pending_design());
            assert!(r.toast_text().unwrap().contains(reason), "{:?}", r.toast_text());
            assert_eq!(only(&r).path, PathBuf::from("design.png"));
        }
    }
}

#[test]
fn restoring_a_damaged_image_does_not_report_a_missing_file() {
    let mut r = ruler_with_screen();
    let (tx, rx) = mpsc::channel();
    r.design_load.pending = restoring(DesignState::with_diff_for_test("main").saved(), rx);
    tx.send(Err(std::io::Error::from(std::io::ErrorKind::InvalidData).into())).unwrap();
    r.poll_pending_design();
    assert!(r.toast_text().unwrap().contains("损坏"));
    assert!(r.saved_designs().is_empty());
}

#[test]
fn manual_load_waits_for_poll_before_replacing_design() {
    let mut r = ruler_with_screen();
    r.designs = vec![DesignState::with_diff_for_test("main")];
    r.load_design("bundle/icon/AppIcon-1024.png".into());
    assert_eq!(only(&r).path, PathBuf::from("design.png"));
    r.poll_pending_design();
    r.design_load.worker.take().unwrap().join().unwrap();
    assert_eq!(only(&r).path, PathBuf::from("design.png"));
    r.poll_pending_design();
    assert_eq!(r.designs[0].image.rgba.w, 1024);
    assert_eq!(r.tool, Tool::Overlay);
}

#[test]
fn restored_design_moves_to_available_screen() {
    let mut r = ruler_with_screen();
    let (tx, rx) = mpsc::channel();
    r.design_load.pending = restoring(DesignState::with_diff_for_test("gone").saved(), rx);
    tx.send(Ok(design::to_rgba(RgbaImage::new(4, 2)))).unwrap();
    r.poll_pending_design();
    let saved = only(&r);
    assert_eq!(saved.display, "main");
    assert_eq!((saved.x, saved.y), (0.0, 32.0));
}

#[test]
fn a_pin_still_exporting_joins_a_newer_open() {
    let mut r = ruler_with_screen();
    let (tx, rx) = mpsc::channel();
    r.export = ExportStage::Pinning { rx, screen: 0, at: (10.0, 20.0) };
    r.load_design("new.png".into());
    tx.send(Ok(pin_path("late.png"))).unwrap();
    r.poll_export();
    let queued: Vec<_> = r.design_load.manual.iter().map(|m| m.saved.path.clone()).collect();
    assert_eq!(queued, [PathBuf::from("new.png"), pin_path("late.png")], "两张都要叠上，谁也不顶掉谁");
}

#[test]
fn rapid_requests_wait_for_the_worker_and_only_decode_the_latest() {
    let mut r = ruler_with_screen();
    let (tx, rx) = mpsc::channel();
    r.design_load.worker = Some(std::thread::spawn(move || {
        let _ = rx.recv();
    }));
    for path in ["one.png", "two.png"] {
        r.load_design(path.into());
        r.poll_pending_design();
        assert_eq!(r.design_load.manual.len(), 1, "设计稿只叠最后选的那张");
        assert!(r.design_load.manual[0].rx.is_none());
        assert_eq!(r.design_load.manual[0].saved.path, PathBuf::from(path));
    }
    tx.send(()).unwrap();
    r.design_load.worker.take().unwrap().join().unwrap();
    r.poll_pending_design();
    assert!(r.design_load.manual[0].rx.is_some());
}

fn request(r: &mut Ruler, path: &str) -> mpsc::Sender<Decoded> {
    let (tx, rx) = mpsc::channel();
    let mut saved = DesignState::with_diff_for_test("main").saved();
    saved.path = path.into();
    let request = ManualLoad { saved, spread: true, tool: r.tool, visible: r.visible, rx: Some(rx) };
    r.design_load.manual = VecDeque::from([request]);
    tx
}

fn pixels() -> Decoded {
    Ok(design::to_rgba(RgbaImage::new(4, 2)))
}

#[test]
fn newest_request_wins_over_restore_and_late_results() {
    let mut r = ruler_with_screen();
    let (restore, rx) = mpsc::channel();
    r.design_load.pending = restoring(DesignState::with_diff_for_test("main").saved(), rx);
    let old = request(&mut r, "old.png");
    let latest = request(&mut r, "new.png");
    restore.send(pixels()).unwrap();
    r.poll_pending_design();
    assert!(r.designs.is_empty());
    latest.send(pixels()).unwrap();
    r.poll_pending_design();
    assert!(old.send(pixels()).is_err());
    r.poll_pending_design();
    assert_eq!(only(&r).path, PathBuf::from("new.png"));
    assert!(r.design_load.pending.is_empty());
}

#[test]
fn failure_preserves_restore_and_removal_discards_pending_result() {
    let mut r = ruler_with_screen();
    let (restore, rx) = mpsc::channel();
    let saved = DesignState::with_diff_for_test("main").saved();
    r.design_load.pending = restoring(saved.clone(), rx);
    request(&mut r, "broken.png").send(Err(anyhow::anyhow!("bad image"))).unwrap();
    r.poll_pending_design();
    assert_eq!(only(&r), saved);
    restore.send(pixels()).unwrap();
    r.poll_pending_design();
    assert_eq!(r.designs[0].saved(), saved);
    let late = request(&mut r, "later.png");
    r.remove_designs();
    assert!(late.send(pixels()).is_err());
    r.poll_pending_design();
    assert!(r.saved_designs().is_empty());
}

#[test]
fn loading_does_not_cancel_a_new_capture_or_override_a_tool_change() {
    let mut r = ruler_with_screen();
    request(&mut r, "new.png").send(pixels()).unwrap();
    r.select_region_for_test(0, (1.0, 1.0, 20.0, 20.0));
    r.poll_pending_design();
    assert!(r.region.is_some() && r.designs.is_empty());
    r.region = None;
    r.tool = Tool::Vertical;
    r.poll_pending_design();
    assert!(!r.designs.is_empty());
    assert_eq!(r.tool, Tool::Vertical);
}

#[test]
fn relocation_waits_for_screens_and_keeps_the_new_position_after_reconnect() {
    let mut r = ruler_with_screen();
    let main = r.screens.pop().unwrap();
    r.designs = vec![DesignState::with_diff_for_test("external")];
    assert!(!r.relocate_design());
    let mut second = crate::ruler::Screen::for_test("second", main.frame, 1.0);
    second.frame.x = 800.0;
    second.top_safe = 24.0;
    r.toolbar.frame = Some(mac::Rect { x: 900.0, y: 50.0, w: 80.0, h: 40.0 });
    r.screens.extend([main, second]);
    assert!(r.relocate_design());
    let saved = only(&r);
    assert_eq!(saved.display, "second");
    assert_eq!((saved.x, saved.y), (0.0, 24.0));
    assert!(r.designs[0].current_diff().is_none());
    assert!(r.saving.dirty_at.is_some());
    r.screens.reverse();
    r.screens.push(crate::ruler::Screen::for_test("external", r.screens[1].frame, 1.0));
    assert!(!r.relocate_design());
    assert_eq!(r.saved_designs(), [saved]);
}

impl DesignState {
    /// 单测用：叠在 `display` 上 (10, 20) 处的 4×2 设计稿，半透明，差异模式开着、差异图已算好。
    pub(crate) fn with_diff_for_test(display: &str) -> Self {
        let saved = SavedDesign {
            path: PathBuf::from("design.png"),
            display: display.into(),
            x: 10.0,
            y: 20.0,
            scale: 1.0,
            opacity: 0.5,
            visible: true,
            difference: true,
        };
        let mut design = DesignState::new(saved, design::to_rgba(RgbaImage::new(4, 2)), 0);
        let image = Image::new(Rgba { w: 4, h: 2, px: vec![0; 32].into() });
        design.diff = Some(DiffImage { image, rect: (10.0, 20.0, 4.0, 2.0), source: (10.0, 20.0, 1.0) });
        design
    }
}

#[test]
fn new_capture_session_discards_difference_cache() {
    let saved = SavedDesign {
        path: PathBuf::from("design.png"),
        display: "display".into(),
        x: 0.0,
        y: 0.0,
        scale: 1.0,
        opacity: 1.0,
        visible: true,
        difference: true,
    };
    let mut design = DesignState::new(saved, design::to_rgba(RgbaImage::new(1, 1)), 0);
    design.diff_input = Some((false, 1, 0.0, 0.0, 1.0));
    design.diff_at = Some(Instant::now());
    design.diff_pixels = 42;
    design.diff = Some(DiffImage { image: design.image.clone(), rect: (0.0, 0.0, 1.0, 1.0), source: (0.0, 0.0, 1.0) });
    design.invalidate_capture();
    assert!(design.diff.is_none());
    assert!(design.current_diff().is_none());
    assert!(design.diff_input.is_none(), "新会话首帧序号相同时也必须重新计算");
    assert!(design.diff_at.is_none());
    assert_eq!(design.diff_pixels, 0);
}

fn pin_path(name: &str) -> PathBuf {
    export::pins_dir().expect("有 HOME").join(name)
}

/// 把 `pinned` 的图换成钉图（在 pins 目录里）。
fn pin() -> Ruler {
    let mut r = pinned();
    r.designs[0].path = pin_path("pin.png");
    point(&mut r, (200.0, 150.0));
    r
}

#[test]
fn esc_or_double_click_closes_a_pin_but_not_an_opened_design() {
    use crate::platform::hotkeys::Command;
    let double = |r: &mut Ruler| {
        let at = (200.0, 150.0);
        r.handle(crate::ui_event::UiEvent::Down { screen: 0, at, clicks: 2, mods: Default::default() });
    };
    let mut r = pin();
    r.apply(Command::Escape);
    assert!(r.designs.is_empty());
    let mut r = pin();
    double(&mut r);
    assert!(r.designs.is_empty());
    let mut r = pin();
    r.apply(Command::CloseDesign);
    assert!(r.designs.is_empty());

    let mut r = pinned();
    point(&mut r, (200.0, 150.0));
    double(&mut r);
    assert!(!r.designs.is_empty(), "设计稿文件双击不关");
    r.apply(Command::Escape);
    assert!(!r.designs.is_empty());
    assert_eq!(r.tool, Tool::Pointer);
}

#[test]
fn wheel_zooms_the_image_around_the_pointer_and_option_wheel_fades_it() {
    let mut r = pin();
    // Retina 屏上的原始大小：100%
    r.designs[0].scale = 2.0;
    point(&mut r, (150.0, 150.0));
    let before = r.designs[0].saved();
    let wheel = |r: &mut Ruler, up: bool, alt: bool| {
        let delta = crate::ui_event::WheelDelta::Lines(if up { 1.0 } else { -1.0 });
        r.handle(crate::ui_event::UiEvent::Wheel { delta, mods: mac::Mods { alt, ..Default::default() } });
    };
    for _ in 0..3 {
        wheel(&mut r, true, false);
    }
    let d = &r.designs[0];
    assert!(d.scale < before.scale, "放大：一个逻辑点对应的像素变少");
    // 光标下的那个像素还在光标下
    let at = |d: &DesignState| ((150.0 - d.x) * d.scale, (150.0 - d.y) * d.scale);
    let was = ((150.0 - before.x) * before.scale, (150.0 - before.y) * before.scale);
    assert!((at(d).0 - was.0).abs() < 2.0 && (at(d).1 - was.1).abs() < 2.0, "{:?} {was:?}", at(d));
    for _ in 0..3 {
        wheel(&mut r, false, false);
    }
    assert_eq!(r.designs[0].scale, before.scale, "滚回去正好是原来的大小");
    wheel(&mut r, false, true);
    let faded = r.designs[0].opacity;
    assert!(faded < before.opacity);
    assert_eq!(r.designs[0].scale, before.scale);
    // 按住 ⌥ 时图外也接管鼠标（放线），在那里滚动不该动图
    hold_option(&mut r, (600.0, 500.0));
    wheel(&mut r, false, true);
    assert_eq!(r.designs[0].opacity, faded);
}

/// 钉上一张 100×80 的图，走完整的载入流程。
fn add_pin(r: &mut Ruler, name: &str, at: Option<(f32, f32)>) -> ImageId {
    r.load_design_at(pin_path(name), Some((0, at.unwrap_or((300.0, 200.0)))), at.is_none());
    let (tx, rx) = mpsc::channel();
    let request = r.design_load.manual.back_mut().unwrap();
    (request.rx, request.saved.scale) = (Some(rx), 1.0);
    tx.send(Ok(design::to_rgba(RgbaImage::new(100, 80)))).unwrap();
    r.poll_pending_design();
    r.current_design().unwrap().id()
}

fn ids(r: &Ruler) -> Vec<ImageId> {
    r.designs.iter().map(DesignState::id).collect()
}

fn mouse(r: &mut Ruler, at: (f32, f32), clicks: usize) {
    point(r, at);
    r.handle(crate::ui_event::UiEvent::Down { screen: 0, at, clicks, mods: Default::default() });
}

#[test]
fn pins_add_up_and_never_hide_each_other_exactly() {
    let mut r = ruler_with_screen();
    let all = [add_pin(&mut r, "a.png", None), add_pin(&mut r, "b.png", None), add_pin(&mut r, "c.png", None)];
    assert_eq!(ids(&r), all);
    assert_eq!(images_on(&r, 0), 3);
    let at: Vec<_> = r.designs.iter().map(|d| (d.x, d.y)).collect();
    assert_eq!(at, [(300.0, 200.0), (324.0, 224.0), (348.0, 248.0)], "没挑位置的错开");
    add_pin(&mut r, "d.png", Some((300.0, 200.0)));
    assert_eq!((r.designs[3].x, r.designs[3].y), (300.0, 200.0), "用户放在哪就是哪");
    assert_eq!(r.saved_designs().len(), 4, "重启后都在");
}

#[test]
fn quick_clicks_on_the_clothesline_queue_every_pin_once() {
    let mut r = ruler_with_screen();
    for name in ["a.png", "b.png", "a.png"] {
        r.load_design_at(pin_path(name), Some((0, (0.0, 0.0))), true);
    }
    let queued: Vec<_> = r.design_load.manual.iter().map(|m| m.saved.path.clone()).collect();
    assert_eq!(queued, [pin_path("b.png"), pin_path("a.png")]);
}

#[test]
fn pinning_the_same_image_again_raises_the_one_on_screen() {
    let mut r = ruler_with_screen();
    let (a, b) = (add_pin(&mut r, "a.png", None), add_pin(&mut r, "b.png", None));
    r.designs[0].opacity = 1.0;
    r.set_tool(Tool::Pointer);
    r.load_design_at(pin_path("a.png"), Some((0, (10.0, 40.0))), true);
    assert!(r.design_load.manual.is_empty());
    assert_eq!((ids(&r), r.tool), (vec![b, a], Tool::Overlay));
    let d = r.current_design().unwrap();
    assert_eq!((d.id(), d.x, d.opacity), (a, 300.0, 1.0), "点一下只是拿到前面，位置和透明度不变");
    r.load_design_at(pin_path("a.png"), Some((0, (10.0, 40.0))), false);
    assert_eq!((r.designs[1].x, r.designs[1].y), (10.0, 40.0), "拖下来的挪到松手的地方");
}

#[test]
fn an_opened_design_replaces_only_the_previous_design() {
    let mut r = ruler_with_screen();
    r.designs = vec![DesignState::with_diff_for_test("main")];
    let pin = add_pin(&mut r, "a.png", None);
    request(&mut r, "new.png").send(pixels()).unwrap();
    r.poll_pending_design();
    assert_eq!(r.designs.len(), 2);
    assert_eq!(r.designs[0].id(), pin, "钉图还在");
    assert_eq!(r.designs[1].path, PathBuf::from("new.png"));
}

#[test]
fn restored_images_keep_their_stacking_whatever_loads_first() {
    let mut r = ruler_with_screen();
    let mut senders = Vec::new();
    for (z, name) in ["a.png", "b.png", "c.png"].into_iter().enumerate() {
        let (tx, rx) = mpsc::channel();
        let mut saved = DesignState::with_diff_for_test("main").saved();
        saved.path = pin_path(name);
        r.design_load.pending.push(Restoring { saved, z: z as u64, rx });
        senders.push(tx);
    }
    let order = r.saved_designs();
    for i in [2, 0, 1] {
        senders[i].send(pixels()).unwrap();
        r.poll_pending_design();
        assert_eq!(r.saved_designs(), order, "读到一半时保存也不丢、不乱");
    }
    assert_eq!(r.designs.len(), 3);
}

#[test]
fn pressing_an_image_raises_it_and_keys_follow_the_pointer() {
    use crate::platform::hotkeys::Command;
    let mut r = ruler_with_screen();
    let (a, b) = (add_pin(&mut r, "a.png", Some((100.0, 100.0))), add_pin(&mut r, "b.png", Some((400.0, 300.0))));
    // 光标移到 a 上：数字键调的是 a，前后次序不变
    point(&mut r, (150.0, 140.0));
    r.apply(Command::Opacity(3));
    assert_eq!((r.designs[0].opacity, r.designs[1].opacity), (0.3, 0.5));
    assert_eq!(ids(&r), [a, b]);
    // 移到图外以后仍是 a
    point(&mut r, (700.0, 500.0));
    r.apply(Command::Arrow(1, 0, true));
    assert_eq!((r.designs[0].x, r.designs[1].x), (110.0, 400.0));
    mouse(&mut r, (150.0, 140.0), 1);
    assert_eq!(ids(&r), [b, a], "按下的拿到最前面");
    point(&mut r, (420.0, 330.0));
    r.drag_design();
    assert_eq!((r.designs[1].x, r.designs[0].x), (380.0, 400.0), "只拖按下的那张");
}

#[test]
fn closing_works_one_image_at_a_time() {
    use crate::platform::hotkeys::Command;
    let mut r = ruler_with_screen();
    let a = add_pin(&mut r, "a.png", Some((100.0, 100.0)));
    let b = add_pin(&mut r, "b.png", Some((100.0, 100.0)));
    let c = add_pin(&mut r, "c.png", Some((400.0, 300.0)));
    mouse(&mut r, (150.0, 140.0), 2);
    assert_eq!((ids(&r), r.tool), (vec![a, c], Tool::Overlay), "双击关掉最前面的那张，别的还能接着操作");
    mouse(&mut r, (150.0, 140.0), 3);
    assert_eq!(ids(&r), [c, a], "连点不会接着关下面那张");
    assert!(!r.designs.iter().any(|d| d.id() == b));
    r.handle(crate::ui_event::UiEvent::Up);
    r.design_load.drag = None;
    r.apply(Command::Escape);
    assert_eq!((ids(&r), r.tool), (vec![c], Tool::Overlay));
    r.apply(Command::CloseDesign);
    assert_eq!((r.designs.len(), r.tool), (0, Tool::Pointer));
}

#[test]
fn hide_and_remove_act_on_every_image() {
    use crate::ruler::ToolbarAction;
    let mut r = ruler_with_screen();
    add_pin(&mut r, "a.png", None);
    add_pin(&mut r, "b.png", None);
    r.toggle_design();
    assert_eq!((images_on(&r, 0), r.tool), (0, Tool::Pointer));
    r.toggle_design();
    assert_eq!(images_on(&r, 0), 2);
    r.toolbar_action(ToolbarAction::RemoveDesigns);
    assert!(r.saved_designs().is_empty());
}

#[test]
fn the_bar_is_off_the_image_and_opens_only_from_it() {
    let mut r = pin();
    r.set_tool(Tool::Pointer);
    let image = r.designs[0].rect();
    point(&mut r, (200.0, 150.0));
    let bar = r.design_bar(0).expect("停在图上就显示").rect;
    assert!(bar.y + bar.h <= image.y, "在图外");
    let on_bar = (bar.x + bar.w / 2.0, bar.y + bar.h / 2.0);
    point(&mut r, (on_bar.0, (bar.y + bar.h + image.y) / 2.0));
    assert!(r.design_bar(0).is_some(), "移过中间的缝时还在");
    point(&mut r, on_bar);
    assert!(!r.screens[0].click_through);
    point(&mut r, (700.0, 500.0));
    assert!(r.design_bar(0).is_none());
    point(&mut r, on_bar);
    assert!(r.design_bar(0).is_none() && r.screens[0].click_through, "没先碰到图，这里的点击归下面的应用");
}

#[test]
fn a_bar_over_another_image_keeps_its_own() {
    let mut r = ruler_with_screen();
    let a = add_pin(&mut r, "a.png", Some((300.0, 200.0)));
    // 铺在后面、把 a 四周都占满的一张
    let mut saved = r.designs[0].saved();
    (saved.path, saved.x, saved.y) = (pin_path("big.png"), 0.0, 0.0);
    r.designs.insert(0, DesignState::new(saved, design::to_rgba(RgbaImage::new(790, 590)), 0));
    point(&mut r, (350.0, 240.0));
    assert_eq!(r.current_design().unwrap().id(), a);
    press(&mut r, DesignButton::Close);
    assert_eq!(r.designs.len(), 1);
    assert_eq!(r.designs[0].path, pin_path("big.png"), "关的是 a，不是按钮条下面的那张");
}

#[test]
fn a_screen_sized_image_shows_its_bar_only_near_the_corner() {
    let mut r = pin();
    let mut saved = r.designs[0].saved();
    (saved.x, saved.y) = (0.0, 0.0);
    r.designs = vec![DesignState::new(saved, design::to_rgba(RgbaImage::new(800, 600)), 0)];
    for tool in [Tool::Overlay, Tool::Pointer] {
        r.set_tool(tool);
        point(&mut r, (300.0, 300.0));
        assert!(r.design_bar(0).is_none(), "不挡图");
        point(&mut r, (780.0, 50.0));
        assert!(r.design_bar(0).is_some(), "移到右上角才出来");
        press(&mut r, DesignButton::Fainter);
    }
    assert_eq!(r.designs[0].opacity, 0.3);
}

#[test]
fn opacity_can_be_changed_from_the_bar_in_both_tools() {
    for tool in [Tool::Overlay, Tool::Pointer] {
        let mut r = pin();
        r.set_tool(tool);
        point(&mut r, (200.0, 150.0));
        press(&mut r, DesignButton::Stronger);
        assert_eq!((r.designs[0].opacity, r.tool), (0.6, tool), "点按钮不换工具");
        press(&mut r, DesignButton::Fainter);
        let (scale, up) = (r.designs[0].scale, crate::ui_event::WheelDelta::Lines(1.0));
        r.handle(crate::ui_event::UiEvent::Wheel { delta: up, mods: Default::default() });
        assert_eq!((r.designs[0].opacity, r.designs[0].scale), (0.6, scale), "在按钮条上滚是调透明度");
    }
}

#[test]
fn unplugged_images_do_not_pile_up() {
    let mut r = ruler_with_screen();
    r.designs = vec![DesignState::with_diff_for_test("gone"), DesignState::with_diff_for_test("gone")];
    assert!(r.relocate_design());
    let at: Vec<_> = r.designs.iter().map(|d| (d.x, d.y)).collect();
    assert_eq!(at, [(0.0, 32.0), (24.0, 56.0)]);
}
