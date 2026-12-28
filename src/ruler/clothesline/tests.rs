use super::*;
use crate::model::store::Saved;
use crate::ruler::{Pointer, Screen};
use crate::scene::line::PhotoKey;
use crate::ui_event::UiEvent;

fn developed() -> card::Developed {
    card::develop(600, 400, &[9; 600 * 400 * 4], 2.0).unwrap()
}

/// 挂着 `n` 张 300×200 的截图；没有动画（`set_line_still`），文件都不存在，不碰用户的目录。
fn ruler(n: u64) -> Ruler {
    let mut r = Ruler::new(Saved::default(), None);
    r.screens.push(Screen::for_test("main", mac::Rect { x: 0.0, y: 0.0, w: 1512.0, h: 982.0 }, 2.0));
    r.set_line_still(true);
    let (tx, rx) = mpsc::channel();
    for i in 0..n {
        let hung_at = SystemTime::UNIX_EPOCH + Duration::from_secs(i);
        let path = PathBuf::from(format!("/nonexistent/{i}.png"));
        tx.send(News::Restored { path, size: (300.0, 200.0), scale: 2.0, developed: developed(), hung_at }).unwrap();
    }
    r.clothesline.channel = Some((tx, rx));
    settle(&mut r);
    r
}

fn add_second_screen(r: &mut Ruler) {
    let frame = mac::Rect { x: 1512.0, y: 0.0, w: 1920.0, h: 1080.0 };
    r.screens.push(Screen::for_test("second", frame, 1.0));
}

/// 光标停着不动，走一帧。
fn frame(r: &mut Ruler) -> LineStep {
    let at = r.pointer.map_or((-1000.0, -1000.0), |p| r.on_all_screens(p.screen, p.local));
    r.poll_clothesline();
    r.animate_line(1.0 / 60.0, (at.0 as f64, at.1 as f64), false)
}

/// 光标停着不动，等绳上的东西都停下来。
fn settle(r: &mut Ruler) {
    let busy = (0..60 * 12).take_while(|_| frame(r).moving).count();
    assert!(busy < 60 * 12, "一直停不下来");
}

fn center(r: Rect) -> (f32, f32) {
    (r.x + r.w / 2.0, r.y + r.h / 2.0)
}

fn point_on(r: &mut Ruler, screen: usize, local: (f32, f32)) {
    r.pointer = Some(Pointer { screen, local });
    settle(r);
    r.sync_click_through();
}

fn point(r: &mut Ruler, local: (f32, f32)) {
    point_on(r, 0, local);
}

fn down(r: &mut Ruler, at: (f32, f32)) {
    point(r, at);
    assert!(!r.screens[0].click_through, "要接得到点击");
    r.handle(UiEvent::Down { screen: 0, at, clicks: 1, mods: Default::default() });
}

fn click(r: &mut Ruler, at: (f32, f32)) {
    down(r, at);
    r.handle(UiEvent::Up);
    settle(r);
}

/// 从 `from` 按住拖到 `screen` 屏的 `to`，还没松手。
fn drag(r: &mut Ruler, from: (f32, f32), screen: usize, to: (f32, f32)) {
    down(r, from);
    point_on(r, screen, to);
}

fn release(r: &mut Ruler) {
    r.handle(UiEvent::Up);
    settle(r);
}

fn line(r: &Ruler) -> LineLayout {
    r.clothesline(0).unwrap()
}

/// 绳子上没有照片挡着的一点：左边绳头进来一点。
fn rope_point(r: &Ruler) -> (f32, f32) {
    let x = line(r).left() + 12.0;
    (x, line(r).rope_y(x))
}

fn ids(r: &Ruler) -> Vec<ImageId> {
    r.clothesline.photos.iter().map(|p| p.id).collect()
}

/// 画面里挂着的（或拿在手里的）这张照片。
fn drawn(r: &Ruler, id: ImageId) -> crate::scene::line::PhotoPose {
    r.line_frame().photos.into_iter().find(|p| p.key == PhotoKey::Hung(id)).expect("画出来了")
}

#[test]
fn only_photos_take_the_mouse_and_other_tools_hide_the_line() {
    let mut r = ruler(3);
    let at = center(line(&r).photos[1].rect);
    point(&mut r, at);
    assert!(!r.screens[0].click_through);
    point(&mut r, (700.0, 600.0));
    assert!(r.screens[0].click_through, "别处照常穿透");
    r.set_tool(Tool::Measure);
    settle(&mut r);
    assert!(r.clothesline(0).is_none(), "测量时不挡东西");
    assert_eq!(r.line_frame().photos, [], "画面上也没有了");
    assert_eq!(r.line_hit(0, at), None);
}

/// ⌃⌥L 藏的是标注，绳子照常挂着、照常能点能拖；哪怕藏之前停在会收走绳子的工具里。
#[test]
fn hiding_markings_leaves_the_line_alone() {
    for tool in [Tool::Pointer, Tool::Annotate] {
        let mut r = ruler(3);
        r.set_tool(tool);
        r.apply(crate::platform::hotkeys::Command::ToggleVisible);
        assert!(!r.visible);
        settle(&mut r);
        assert!(r.clothesline(0).is_some(), "{tool:?}");
        assert_eq!(r.line_frame().photos.len(), 3);
        point(&mut r, (700.0, 600.0));
        assert!(r.screens[0].click_through, "别处照常穿透");
        let before = line(&r);
        let from = rope_point(&r);
        drag(&mut r, from, 0, (from.0 - 200.0, from.1 + 300.0));
        release(&mut r);
        assert_eq!(line(&r).at, (before.at.0 - 200.0, before.at.1 + 300.0));
        let remove = center(layout::remove_button(line(&r).photos[0].rect));
        click(&mut r, remove);
        assert_eq!(r.hung_count(), 2);
    }
}

/// 点开一张后还在叠加工具里，光标停在绳上时放大镜会盖住照片的提示。
#[test]
fn loupe_stays_off_the_photos() {
    let mut r = ruler(3);
    let region = crate::model::snap::Region { x0: 0, y0: 0, w: 1, h: 1, px: vec![[0; 3]] };
    let at = center(line(&r).photos[1].rect);
    point(&mut r, (700.0, 600.0));
    r.update_loupe(Some(&region));
    assert!(r.loupe.is_some());
    point(&mut r, at);
    r.update_loupe(Some(&region));
    assert!(r.loupe.is_none());
}

#[test]
fn remove_and_fold_buttons() {
    let mut r = ruler(3);
    let first = line(&r).photos[0];
    click(&mut r, center(layout::remove_button(first.rect)));
    assert_eq!(r.hung_count(), 2);
    assert!(!ids(&r).contains(&first.id));
    let knob = center(line(&r).button());
    click(&mut r, knob);
    assert!(line(&r).folded);
    let stack = center(line(&r).button());
    assert_eq!(r.line_hit(0, stack), Some(LineHit::Fold), "整沓都是按钮");
    click(&mut r, stack);
    assert!(!line(&r).folded);
}

#[test]
fn dragging_the_rope_or_its_button_moves_the_line() {
    for by_button in [false, true] {
        let mut r = ruler(3);
        let before = line(&r);
        let from = if by_button { center(before.button()) } else { rope_point(&r) };
        drag(&mut r, from, 0, (from.0 - 200.0, from.1 + 300.0));
        assert!(r.line_dragging() && !r.screens[0].click_through);
        release(&mut r);
        let after = line(&r);
        assert_eq!(after.at, (before.at.0 - 200.0, before.at.1 + 300.0));
        for (a, b) in after.photos.iter().zip(&before.photos) {
            let moved = (a.rect.x - b.rect.x + 200.0).abs() + (a.rect.y - b.rect.y - 300.0).abs();
            assert!(moved < 0.01, "照片跟着走：{:?} {:?}", a.rect, b.rect);
        }
        assert!(!r.settings.clothesline_folded, "拖木扣不算点它");
        let at = r.settings.clothesline_at.clone().unwrap();
        assert_eq!((at.display.as_str(), at.x, at.y), ("main", after.at.0, after.at.1));
    }
}

#[test]
fn the_line_stays_on_screen_and_snaps_back_home() {
    let mut r = ruler(3);
    let home = line(&r);
    let from = rope_point(&r);
    for to in [(-500.0, -500.0), (3000.0, 3000.0)] {
        drag(&mut r, from, 0, to);
        let b = line(&r).bounds();
        assert!(b.x >= 0.0 && b.y >= 0.0 && b.x + b.w <= 1512.0 && b.y + b.h <= 982.0, "{b:?}");
        r.apply(crate::platform::hotkeys::Command::Escape);
        settle(&mut r);
        assert_eq!(r.settings.clothesline_at, None, "Esc 放回原位");
    }
    drag(&mut r, from, 0, (from.0, from.1 + 200.0));
    release(&mut r);
    assert!(r.settings.clothesline_at.is_some());
    let from = rope_point(&r);
    drag(&mut r, from, 0, (from.0 + 6.0, from.1 - 195.0));
    release(&mut r);
    assert_eq!(r.settings.clothesline_at, None, "拖回默认位置附近就是默认位置");
    assert_eq!(line(&r), home);
}

#[test]
fn the_line_can_move_to_another_screen_and_comes_home_when_it_is_unplugged() {
    let mut r = ruler(2);
    add_second_screen(&mut r);
    let from = rope_point(&r);
    drag(&mut r, from, 1, (900.0, 500.0));
    release(&mut r);
    assert!(r.clothesline(0).is_none() && r.clothesline(1).is_some());
    assert_eq!(r.line_home(), 1, "动画跟着那块屏的刷新走");
    r.screens.pop();
    assert_eq!(line(&r), r.line_at(0, None));
    assert!(r.settings.clothesline_at.is_some(), "接回来还在那块屏上");
}

/// 绳子在屏幕中间时，松在它上方的照片是放到屏幕上，不是挂回去。
#[test]
fn a_photo_goes_back_only_when_dropped_at_the_line() {
    let mut r = ruler(2);
    r.settings.clothesline_at = Some(LineAt { display: "main".into(), x: 756.0, y: 500.0 });
    settle(&mut r);
    let hung = line(&r).photos[0];
    let at = |local| Pointer { screen: 0, local };
    assert!(r.back_on_line(hung.id, at(center(hung.rect))));
    for away in [(756.0, 200.0), (100.0, 550.0), (756.0, hung.rect.y + hung.rect.h + 12.0)] {
        assert!(!r.back_on_line(hung.id, at(away)), "{away:?}");
    }
}

/// 只扯下来一点点、夹子还没崩开就松手：弹回去，不算放到屏幕上。
#[test]
fn a_photo_still_clipped_springs_back() {
    let mut r = ruler(2);
    r.set_line_still(false);
    let hung = line(&r).photos[0];
    let from = (center(hung.rect).0, hung.rect.y + hung.rect.h - 6.0);
    down(&mut r, from);
    r.pointer = Some(Pointer { screen: 0, local: (from.0, from.1 + 24.0) });
    frame(&mut r);
    assert!(r.clothesline.stage.clipped(hung.id), "绳子只是被拉长了");
    r.handle(UiEvent::Up);
    assert!(r.toast_text().is_none() && r.clothesline.copies.is_empty(), "没有往屏幕上放");
    r.pointer = Some(Pointer { screen: 0, local: (700.0, 700.0) });
    settle(&mut r);
    assert_eq!((r.hung_count(), line(&r).photos[0].id), (2, hung.id));
}

#[test]
fn right_clicking_the_rope_or_button_hides_the_line_but_keeps_hanging() {
    for by_button in [false, true] {
        let mut r = ruler(2);
        let at = if by_button { center(line(&r).button()) } else { rope_point(&r) };
        point(&mut r, at);
        r.handle(UiEvent::Right { screen: 0, at });
        settle(&mut r);
        assert!(r.clothesline(0).is_none() && r.toast_text().is_some());
        assert!(r.line_ticket(0, None).is_some() && r.hung_count() == 2, "截图照样往上挂");
        r.sync_click_through();
        assert!(r.screens[0].click_through);
        r.settings.clothesline_folded = true;
        r.set_line_shown(true);
        assert_eq!((line(&r).photos.len(), line(&r).folded), (2, false), "再显示时是展开的");
    }
}

#[test]
fn option_places_guides_over_the_rope() {
    let mut r = ruler(2);
    let at = rope_point(&r);
    assert_eq!(r.line_hit(0, at), Some(LineHit::Rope));
    r.mods.alt = true;
    assert_eq!(r.line_hit(0, at), None);
}

#[test]
fn right_click_copies_the_photo_and_leaves_it_hanging() {
    let mut r = ruler(2);
    let path = std::env::temp_dir().join(format!("onspec-copy-{}.png", std::process::id()));
    std::fs::write(&path, b"png").unwrap();
    r.clothesline.photos[0].path = Some(path.clone());
    let photos = line(&r).photos;
    let mut right = |i: usize| {
        let at = center(photos[i].rect);
        point(&mut r, at);
        r.handle(UiEvent::Right { screen: 0, at });
        (r.toast_text().map(str::to_owned), r.hung_count(), r.tool, r.line_grabbed())
    };
    let copied = right(0);
    let missing = right(1);
    std::fs::remove_file(path).unwrap();
    assert_eq!(copied, (Some(crate::tr!("已复制这张截图", "Capture copied").to_owned()), 2, Tool::Pointer, false));
    assert!(missing.0.is_some() && missing.0 != copied.0, "文件不在了要说出来：{missing:?}");
}

#[test]
fn dragging_follows_the_cursor_and_dropping_back_keeps_it_hanging() {
    let mut r = ruler(2);
    let hung = line(&r).photos[0];
    let at = center(hung.rect);
    down(&mut r, at);
    settle(&mut r);
    assert!(!r.line_dragging(), "没动就不算拖");
    point(&mut r, (at.0 + 60.0, at.1 + 300.0));
    let held = drawn(&r, hung.id);
    assert_eq!(held.at, (at.0 + 60.0, at.1 + 300.0));
    assert!((held.anchor.0 - 0.5).abs() < 0.01 && (held.anchor.1 - 0.5).abs() < 0.01, "捏着按下去的那一点");
    assert!(!r.screens[0].click_through, "拖动中一直接管");
    point(&mut r, at);
    release(&mut r);
    assert!(!r.line_dragging());
    assert_eq!((r.hung_count(), r.toast_text()), (2, None), "拖回绳上什么都不做");
    let back = drawn(&r, hung.id);
    assert_eq!((back.at.0, back.anchor), (center(hung.rect).0, (0.5, 0.0)), "重新夹好了");
}

#[test]
fn a_photo_dragged_to_another_screen_shows_there() {
    let mut r = ruler(2);
    add_second_screen(&mut r);
    let hung = line(&r).photos[0];
    drag(&mut r, center(hung.rect), 1, (500.0, 400.0));
    assert!(!r.screens[1].click_through, "拖到的那块屏也接管");
    assert_eq!(drawn(&r, hung.id).at, (1512.0 + 500.0, 400.0), "全局坐标：画在第二块屏上");
}

#[test]
fn oldest_photo_falls_off_when_the_line_is_full() {
    let r = ruler(MAX_HUNG as u64 + 2);
    assert_eq!(r.hung_count(), MAX_HUNG);
    assert_eq!(r.clothesline.photos[0].path, Some(PathBuf::from("/nonexistent/2.png")));
}

#[test]
fn unopened_line_never_writes_files() {
    let mut r = ruler(0);
    r.clothesline.channel = None;
    assert!(r.line_ticket(0, None).is_none());
}

const REGION: RectPt = (200.0, 500.0, 300.0, 200.0);

/// 开着动画，刚开始截 `REGION`。
fn capturing(n: u64) -> (Ruler, Ticket, ImageId) {
    let mut r = ruler(n);
    r.set_line_still(false);
    let ticket = r.line_ticket(0, Some((REGION, 0.0))).unwrap();
    let id = *ids(&r).last().unwrap();
    (r, ticket, id)
}

fn send(r: &Ruler, news: News) {
    r.clothesline.channel.as_ref().unwrap().0.send(news).unwrap();
}

/// 图片那一块在屏幕上占的地方（不算倾斜）。
fn picture_rect(p: &crate::scene::line::PhotoPose) -> Rect {
    let at = |v: f32, from: f32, long: f32, at: f32| at + (v - from * long) * p.scale;
    let (x, y) = (at(p.window.x, p.anchor.0, p.paper.0, p.at.0), at(p.window.y, p.anchor.1, p.paper.1, p.at.1));
    Rect::new(x, y, p.window.w * p.scale, p.window.h * p.scale)
}

#[test]
fn a_capture_takes_off_from_where_it_was_taken_and_lands_on_the_line() {
    let (mut r, ticket, id) = capturing(2);
    for _ in 0..12 {
        frame(&mut r);
    }
    let blank = drawn(&r, id);
    assert!(blank.picture.is_none(), "画面没到之前是空相纸，露出后面真实的屏幕");
    let (at, want) = (picture_rect(&blank), Rect::new(REGION.0, REGION.1, REGION.2, REGION.3));
    for (a, b) in [(at.x, want.x), (at.y, want.y), (at.w, want.w), (at.h, want.h)] {
        assert!((a - b).abs() < 1.0, "空相纸正好框住选区：{at:?}");
    }

    let shot = export::Shot { rgba: vec![9; 600 * 400 * 4].into(), w: 600, h: 400 };
    ticket.develop(&shot, 2.0);
    frame(&mut r);
    let lit = drawn(&r, id);
    assert_eq!(lit.picture.as_ref().map(|i| (i.rgba.w, i.rgba.h)), Some((600, 400)), "飞的是原图，不是缩略图");
    assert!(lit.flash > 0.0, "快门闪一下");
    assert_eq!(r.line_hit(0, center(at)), None, "飞着的点不到");

    settle(&mut r);
    let (landed, seat) = (drawn(&r, id), line(&r).photos[2]);
    assert!((landed.at.0 - center(seat.rect).0).abs() < 0.1 && (landed.at.1 - seat.rect.y).abs() < 0.1);
    assert_eq!(r.line_hit(0, center(seat.rect)), Some(LineHit::Photo(id)));

    // 还没存好：点了没反应，也不会丢
    assert!(r.clothesline.photos[2].path.is_none());
    click(&mut r, center(seat.rect));
    assert_eq!((r.hung_count(), r.toast_text()), (3, None));
    send(&r, News::Stored { id, path: "/nonexistent/new.png".into() });
    std::mem::forget(ticket);
    frame(&mut r);
    assert!(r.clothesline.photos[2].path.is_some());
}

/// 从截图界面按下确认：界面一收，空相纸就从选区冒出来，绳子也回来等着它。
#[test]
fn confirming_a_selection_sends_its_photo_flying() {
    let mut r = ruler(1);
    r.set_line_still(false);
    r.select_region_for_test(0, REGION);
    // 画面是空的：就算真去编码也只会失败，不会往用户的目录里写
    r.freeze_for_test(export::Shot { rgba: Vec::new().into(), w: 0, h: 0 });
    settle(&mut r);
    assert_eq!(r.line_frame().photos, [], "选区域时绳子收走");
    // 有参考线要一起截：任务停在等覆盖层重画那一步
    r.guides.add("main", crate::model::guides::Axis::Vertical, 900.0);
    r.confirm_default();
    assert!(!r.capturing() && r.exporting());
    for _ in 0..12 {
        frame(&mut r);
    }
    assert_eq!((r.hung_count(), r.line_frame().photos.len()), (2, 2));
    let at = picture_rect(&drawn(&r, *ids(&r).last().unwrap()));
    assert!((at.x - REGION.0).abs() < 1.0 && (at.y - REGION.1).abs() < 1.0, "{at:?}");
}

/// 截屏失败、任务作废（显示器拔了）：凭据没用掉就没了，空相纸掉下去，不留在绳上。
#[test]
fn a_failed_capture_drops_its_blank_paper() {
    let (mut r, ticket, id) = capturing(2);
    frame(&mut r);
    drop(ticket);
    settle(&mut r);
    assert_eq!(r.hung_count(), 2);
    assert!(!ids(&r).contains(&id) && r.line_frame().photos.len() == 2);
}

#[test]
fn captures_made_while_the_line_is_away_hang_when_it_returns() {
    let mut r = ruler(1);
    r.set_tool(Tool::Measure);
    let ticket = r.line_ticket(0, Some((REGION, 0.0))).unwrap();
    assert_eq!(r.hung_count(), 1, "绳子没露面，不先占位置");
    ticket.develop(&export::Shot { rgba: vec![9; 600 * 400 * 4].into(), w: 600, h: 400 }, 2.0);
    settle(&mut r);
    assert_eq!((r.hung_count(), r.line_frame().photos.len()), (2, 0));
    r.set_tool(Tool::Pointer);
    settle(&mut r);
    assert_eq!(r.line_frame().photos.len(), 2);
    std::mem::forget(ticket);
}

/// 存好之前就摘掉了：晚到的文件要删掉，不然重启后它又挂回来。
#[test]
fn a_photo_taken_down_before_it_was_stored_leaves_no_file() {
    let (mut r, ticket, id) = capturing(1);
    std::mem::forget(ticket);
    r.take_down(id);
    let path = std::env::temp_dir().join(format!("onspec-late-{}.png", std::process::id()));
    std::fs::write(&path, b"png").unwrap();
    send(&r, News::Stored { id, path: path.clone() });
    frame(&mut r);
    assert!(!path.exists());
    assert_eq!(r.hung_count(), 1);
}

/// 新的一张存好了才挤掉最旧的：没存成的话旧的不能白掉。
#[test]
fn the_oldest_makes_room_only_once_the_new_one_is_stored() {
    let (mut r, ticket, id) = capturing(MAX_HUNG as u64);
    let oldest = ids(&r)[0];
    frame(&mut r);
    assert!(ids(&r).contains(&oldest));
    send(&r, News::Stored { id, path: "/nonexistent/new.png".into() });
    std::mem::forget(ticket);
    frame(&mut r);
    assert_eq!(r.hung_count(), MAX_HUNG);
    assert!(!ids(&r).contains(&oldest) && ids(&r).contains(&id));
}

/// 点了第一张：`pin` 是它在 pins 目录里的那份，落在 `TO`。
const TO: Rect = Rect::new(600.0, 400.0, 300.0, 200.0);

fn laying_down(chosen: bool) -> (Ruler, PathBuf) {
    let mut r = ruler(2);
    r.set_line_still(false);
    let (id, pin) = (ids(&r)[0], PathBuf::from("/nonexistent/pins/Onspec-pin-20261225-101112@2x.png"));
    r.fly_to_screen(id, pin.clone(), 0, TO, chosen);
    (r, pin)
}

/// 后台读完了，叠到了屏幕上。
fn loaded(r: &mut Ruler, pin: &std::path::Path) {
    r.design_load = Default::default();
    let mut d = DesignState::with_diff_for_test("main");
    (d.path, d.x, d.y, d.visible) = (pin.to_path_buf(), TO.x, TO.y, true);
    r.designs.push(d);
}

fn overlay_images(r: &Ruler) -> usize {
    let scene = crate::scene::overlay_scene(r, 0);
    scene.prims.iter().filter(|p| matches!(p, crate::scene::Prim::Image { .. })).count()
}

fn copies(r: &Ruler) -> Vec<f32> {
    let loose = |p: &crate::scene::line::PhotoPose| matches!(p.key, PhotoKey::Loose(_));
    r.line_frame().photos.iter().filter(|p| loose(p)).map(|p| p.alpha).collect()
}

/// 从绳上长到屏幕上：到位之前只有飞着的这份，到位后换成真正叠上去的，中间不会两份都没有。
#[test]
fn a_clicked_photo_grows_onto_the_screen_then_becomes_the_pinned_image() {
    let (mut r, pin) = laying_down(false);
    frame(&mut r);
    assert_eq!((copies(&r).len(), overlay_images(&r)), (1, 0));
    assert!(r.busy(), "要赶在刚好到位时交接");
    loaded(&mut r, &pin);
    frame(&mut r);
    assert_eq!(overlay_images(&r), 0, "读出来了，但还没到位");
    assert!(r.design_bar(0).is_none(), "按钮条也等它到位");
    let mut frames = 0;
    while overlay_images(&r) == 0 {
        assert_eq!(copies(&r).len(), 1, "交接之前一直有一份");
        frame(&mut r);
        frames += 1;
        assert!(frames < 60);
    }
    assert_eq!(copies(&r).len(), 1, "先画上真正的那张，这份再淡掉");
    settle(&mut r);
    assert_eq!((copies(&r).len(), overlay_images(&r), r.hung_count()), (0, 1, 2));
}

#[test]
fn a_photo_that_cannot_be_opened_does_not_linger_on_screen() {
    let (mut r, _) = laying_down(false);
    frame(&mut r);
    assert_eq!(copies(&r).len(), 1);
    // 读不了：从队里拿掉，屏幕上没有它
    r.design_load = Default::default();
    settle(&mut r);
    assert!(copies(&r).is_empty() && r.clothesline.copies.is_empty());
}

#[test]
fn an_already_pinned_photo_stays_visible_when_clicked_again() {
    let mut r = ruler(2);
    r.set_line_still(false);
    let (id, pin) = (ids(&r)[0], PathBuf::from("/nonexistent/pins/a.png"));
    loaded(&mut r, &pin);
    r.fly_to_screen(id, pin, 0, TO, false);
    frame(&mut r);
    assert_eq!((copies(&r).len(), overlay_images(&r)), (1, 1), "原来那张一直在");
}

/// 说明停一会儿才出来，在整根绳下面（绳子的窗口盖在覆盖层上面）；截图那一帧不画。
#[test]
fn tips_wait_until_the_cursor_rests_and_stay_clear_of_the_photos() {
    let mut r = ruler(3);
    let at = center(line(&r).photos[1].rect);
    point(&mut r, at);
    assert_eq!(r.line_tip(), None, "刚扫过时不闪一串提示");
    let rest = |r: &mut Ruler| {
        if let Some((_, Some(since))) = &mut r.clothesline.over {
            *since -= TIP_AFTER;
        }
        frame(r);
    };
    rest(&mut r);
    assert!(matches!(r.line_tip(), Some((LineHit::Photo(_), _))));
    let tips = |r: &Ruler| {
        let scene = crate::scene::overlay_scene(r, 0);
        let tip = |p: &crate::scene::Prim| match p {
            crate::scene::Prim::Label(l) if l.h > 20.0 => Some(l.y),
            _ => None,
        };
        scene.prims.iter().filter_map(tip).collect::<Vec<_>>()
    };
    let reach = line(&r).reach();
    assert!(tips(&r)[0] >= reach.y + reach.h);
    r.start_export_for_test(0);
    assert!(tips(&r).is_empty());
    r.export = Default::default();
    r.toast("Copied");
    assert_eq!(tips(&r).len(), 1, "toast 在说话：同一个地方不叠两条");
    let rope = rope_point(&r);
    point(&mut r, rope);
    assert_eq!(r.line_tip(), None, "换了一样东西，重新等");
    rest(&mut r);
    assert!(r.line_tip().is_some());
    r.handle(UiEvent::Down { screen: 0, at: rope, clicks: 1, mods: Default::default() });
    r.handle(UiEvent::Up);
    rest(&mut r);
    assert_eq!(r.line_tip(), None, "动过手了，不再说明");
}

#[test]
fn toasts_and_labels_move_out_from_under_the_photos() {
    let mut r = ruler(4);
    let line = line(&r).bounds();
    let covered = Rect::new(line.x + 40.0, line.y + 10.0, 200.0, 26.0);
    let under = r.clear_of_line(0, covered);
    assert!(under.y >= line.y + line.h);
    let photo = center(self::line(&r).photos[1].rect);
    point(&mut r, photo);
    let further = r.clear_of_line(0, covered);
    assert!(further.y >= under.y + 40.0, "照片放大了，再往下让");
    point(&mut r, (700.0, 700.0));
    let aside = Rect::new(4.0, 900.0, 200.0, 26.0);
    assert_eq!(r.clear_of_line(0, aside), aside);
    r.guides.add("main", crate::model::guides::Axis::Vertical, line.x + line.w / 2.0);
    let scene = crate::scene::overlay_scene(&r, 0);
    let labels: Vec<_> = scene
        .prims
        .iter()
        .filter_map(|p| match p {
            crate::scene::Prim::Label(l) => Some(l.y),
            _ => None,
        })
        .collect();
    assert!(!labels.is_empty() && labels.iter().all(|y| *y >= line.y + line.h), "{labels:?} {line:?}");
}

#[test]
fn captions_follow_the_unit_and_show_when_it_was_taken() {
    let mut r = ruler(1);
    r.clothesline.photos[0].path = Some("/x/Onspec-pin-20261225-101112@2x.png".into());
    r.clothesline.captioned = None;
    frame(&mut r);
    let caption = |r: &Ruler| r.clothesline.photos[0].print.caption.clone();
    assert_eq!(caption(&r), ("300pt × 200pt".into(), "10:11".into()));
    r.settings.unit = Unit::Px;
    frame(&mut r);
    assert_eq!(caption(&r).0, "600px × 400px");
}
