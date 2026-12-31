use crate::model::guides::Axis;
use crate::model::measure::Unit;
use crate::model::store::Saved;
use crate::platform::hotkeys::Command;
use crate::platform::mac;
use crate::ruler::measuring::MeasureBox;
use crate::ruler::{Pointer, Ruler, Screen, Tool};
use crate::scene::gaps::{GapLabel, layout};
use crate::scene::{Prim, overlay_scene};
use crate::ui_event::UiEvent;

const KEY: &str = "screen-0";

fn ruler(tool: Tool) -> Ruler {
    let mut r = Ruler::new(Saved::default(), None);
    r.screens.push(Screen::for_test(KEY, mac::Rect { x: 0.0, y: 0.0, w: 1512.0, h: 982.0 }, 2.0));
    r.settings.unit = Unit::Pt;
    r.settings.snap = false;
    r.tool = tool;
    r
}

fn move_to(r: &mut Ruler, local: (f32, f32)) {
    r.pointer = Some(Pointer { screen: 0, local });
    r.refresh_targets(None);
}

fn press(r: &mut Ruler, at: (f32, f32), alt: bool) {
    r.mods.alt = alt;
    move_to(r, at);
    r.handle(UiEvent::Down { screen: 0, at, clicks: 1, mods: mac::Mods { alt, ..Default::default() } });
}

fn click(r: &mut Ruler, at: (f32, f32)) {
    press(r, at, false);
    r.handle(UiEvent::Up);
}

/// 按住距离的数字拖 (dx, dy)，松开。
fn drag_number(r: &mut Ruler, gap: &GapLabel, (dx, dy): (f32, f32), alt: bool) {
    let at = center(gap);
    press(r, at, alt);
    move_to(r, (at.0 + dx, at.1 + dy));
    r.drag_gap_label();
    r.handle(UiEvent::Up);
}

fn center(gap: &GapLabel) -> (f32, f32) {
    (gap.rect.x + gap.rect.w / 2.0, gap.rect.y + gap.rect.h / 2.0)
}

fn drawn(r: &Ruler, text: &str) -> bool {
    overlay_scene(r, 0).prims.iter().any(|p| matches!(p, Prim::Label(l) if l.text == text))
}

#[test]
fn the_number_stays_where_the_second_line_was_clicked() {
    let mut r = ruler(Tool::Vertical);
    click(&mut r, (300.0, 700.0));
    click(&mut r, (500.0, 400.0));
    let gaps = layout(&r, 0);
    assert_eq!(gaps.len(), 1);
    assert_eq!((gaps[0].text.as_str(), gaps[0].at), ("200pt", 418.0), "光标下面一点，和正量时的蓝色数字同一处");
    assert!((gaps[0].rect.y - 418.0).abs() < 30.0 && (gaps[0].rect.x + gaps[0].rect.w / 2.0 - 400.0).abs() < 0.1);
    // 点下去之前的蓝色数字也在这里：点完不跳
    let (mut live, place) = (ruler(Tool::Vertical), gaps[0].rect);
    click(&mut live, (300.0, 700.0));
    move_to(&mut live, (500.0, 400.0));
    let live = overlay_scene(&live, 0).hits.into_iter().find(|(_, text)| text == "200pt").expect("正量着");
    assert_eq!((live.0.x, live.0.y), (place.x, place.y));
    // 横线按点击的左右位置标
    let mut r = ruler(Tool::Horizontal);
    click(&mut r, (900.0, 200.0));
    click(&mut r, (600.0, 300.0));
    assert_eq!(layout(&r, 0)[0].at, 618.0);
}

#[test]
fn placing_by_press_and_drag_labels_where_it_is_let_go() {
    let mut r = ruler(Tool::Vertical);
    click(&mut r, (100.0, 200.0));
    click(&mut r, (300.0, 200.0));
    click(&mut r, (600.0, 500.0));
    press(&mut r, (150.0, 700.0), false);
    let id = r.drag.expect("接着拖");
    for x in [250.0, 350.0, 450.0] {
        move_to(&mut r, (x, 640.0));
        r.drag_to(id, None);
    }
    r.handle(UiEvent::Up);
    let at: Vec<f32> = layout(&r, 0).iter().map(|g| g.at).collect();
    assert_eq!(at, [218.0, 658.0, 658.0], "路过的那段不变，两侧的标在松手处");
}

#[test]
fn moving_an_existing_line_leaves_the_number_alone() {
    let mut r = ruler(Tool::Vertical);
    click(&mut r, (300.0, 400.0));
    click(&mut r, (500.0, 400.0));
    press(&mut r, (500.0, 800.0), false);
    let id = r.drag.expect("抓着线");
    move_to(&mut r, (560.0, 800.0));
    r.drag_to(id, None);
    r.handle(UiEvent::Up);
    let gap = &layout(&r, 0)[0];
    assert_eq!((gap.text.as_str(), gap.at), ("260pt", 418.0));
}

#[test]
fn numbers_in_a_row_of_narrow_gaps_never_overlap() {
    for axis in [Axis::Vertical, Axis::Horizontal] {
        let mut r = ruler(Tool::Vertical);
        for i in 0..14 {
            let id = r.guides.add(KEY, axis, 400.0 + 8.0 * i as f32);
            r.guides.label_beside(id, 500.0);
        }
        let gaps = layout(&r, 0);
        assert_eq!(gaps.len(), 13, "一段不少");
        for (i, a) in gaps.iter().enumerate() {
            assert!(gaps[i + 1..].iter().all(|b| !a.rect.overlaps(&b.rect)), "{axis:?} {a:?}");
        }
        assert_eq!(gaps[0].at, 500.0, "第一段留在点击处");
    }
}

#[test]
fn lines_never_clicked_keep_their_number_at_the_screen_edge() {
    let mut r = ruler(Tool::Vertical);
    for (axis, pos) in
        [(Axis::Vertical, 300.0), (Axis::Vertical, 500.0), (Axis::Horizontal, 300.0), (Axis::Horizontal, 500.0)]
    {
        r.guides.add(KEY, axis, pos);
    }
    let gaps = layout(&r, 0);
    assert_eq!(gaps[0].rect.y, r.screens[0].top_safe + 28.0);
    assert_eq!(gaps[1].rect.x, 64.0);
}

#[test]
fn dragging_the_number_slides_it_along_the_line_only() {
    let mut r = ruler(Tool::Vertical);
    click(&mut r, (300.0, 400.0));
    click(&mut r, (500.0, 400.0));
    let gap = layout(&r, 0).remove(0);
    drag_number(&mut r, &gap, (90.0, 150.0), false);
    let moved = layout(&r, 0).remove(0);
    assert_eq!((moved.at, moved.span), (gap.at + 150.0, gap.span), "只沿着线走，线不动");
    assert_eq!(r.guides.all().count(), 2, "没有放新线");
    assert!(r.toast_text().is_none(), "拖动不复制");
    assert!(r.undo());
    assert_eq!(layout(&r, 0)[0].at, gap.at, "能撤销");
}

#[test]
fn clicking_the_number_copies_it() {
    let mut r = ruler(Tool::Vertical);
    click(&mut r, (300.0, 400.0));
    click(&mut r, (500.0, 400.0));
    let gap = layout(&r, 0).remove(0);
    drag_number(&mut r, &gap, (1.0, 1.0), false);
    assert_eq!(layout(&r, 0)[0].at, gap.at, "手抖一点不算拖");
    assert_eq!(r.guides.all().count(), 2);
    assert!(r.toast_text().is_some_and(|t| t.contains("200pt")), "{:?}", r.toast_text());
}

#[test]
fn esc_puts_a_dragged_number_back_without_an_undo_step() {
    let mut r = ruler(Tool::Vertical);
    click(&mut r, (300.0, 400.0));
    click(&mut r, (500.0, 400.0));
    let gap = layout(&r, 0).remove(0);
    let at = center(&gap);
    press(&mut r, at, false);
    move_to(&mut r, (at.0, at.1 + 200.0));
    r.drag_gap_label();
    assert_ne!(layout(&r, 0)[0].at, gap.at);
    r.apply(Command::Escape);
    assert_eq!((layout(&r, 0)[0].at, r.tool), (gap.at, Tool::Vertical));
    r.handle(UiEvent::Up);
    assert!(r.undo());
    assert_eq!(r.guides.all().count(), 1, "上一步是放第二条线，中间没有空步骤");
}

#[test]
fn pointer_tool_grabs_the_number_and_leaves_the_rest_to_other_apps() {
    let mut r = ruler(Tool::Vertical);
    click(&mut r, (300.0, 400.0));
    click(&mut r, (500.0, 400.0));
    r.tool = Tool::Pointer;
    let at = center(&layout(&r, 0)[0]);
    let mut through = |at, ctrl, locked| {
        r.mods.ctrl = ctrl;
        r.settings.guides_locked = locked;
        move_to(&mut r, at);
        r.sync_click_through();
        r.screens[0].click_through
    };
    assert!(!through(at, false, false), "停在数字上：接住");
    assert!(through((at.0, at.1 + 60.0), false, false), "旁边照常穿透");
    assert!(through(at, true, false), "按着 ⌃ 交给下面的应用");
    assert!(through(at, false, true), "锁定后不能拖，也不拦");
}

#[test]
fn right_click_on_the_number_does_not_delete_what_is_under_it() {
    let mut r = ruler(Tool::Vertical);
    click(&mut r, (300.0, 400.0));
    click(&mut r, (310.0, 400.0));
    let gap = layout(&r, 0).remove(0);
    let at = (300.0, center(&gap).1);
    assert!(gap.rect.contains(at), "数字比间距宽，盖着线");
    move_to(&mut r, at);
    r.boxes.push(MeasureBox { id: 9, display: KEY.into(), x: 200.0, y: 300.0, w: 300.0, h: 300.0 });
    r.handle(UiEvent::Right { screen: 0, at });
    assert_eq!((r.guides.all().count(), r.boxes.len()), (2, 1), "线和框都还在");
}

#[test]
fn option_drags_the_number_while_capturing() {
    let mut r = ruler(Tool::Vertical);
    click(&mut r, (300.0, 700.0));
    click(&mut r, (500.0, 700.0));
    let region = (250.0, 200.0, 400.0, 300.0);
    r.select_region_for_test(0, region);
    let gap = layout(&r, 0).remove(0);
    drag_number(&mut r, &gap, (0.0, -400.0), true);
    let moved = layout(&r, 0).remove(0);
    assert_eq!(moved.at, gap.at - 400.0);
    assert_eq!(r.capture_frame(0), Some(region), "选区没被拖动");
    assert_eq!(r.guides.all().count(), 2, "没放新线");
    assert!(r.toast_text().is_none());
}

#[test]
fn a_number_in_the_captured_area_is_not_cut_by_its_edge() {
    let mut r = ruler(Tool::Vertical);
    click(&mut r, (300.0, 400.0));
    click(&mut r, (500.0, 400.0));
    let at = layout(&r, 0)[0].at;
    assert!(layout(&r, 0)[0].rect.y < at, "平时在尺寸线上方");
    // 选区上边刚好在尺寸线上面一点：数字改放到线下方
    r.select_region_for_test(0, (300.0, at - 6.0, 200.0, 200.0));
    let gap = layout(&r, 0).remove(0);
    assert_eq!(gap.at, at);
    assert!(gap.rect.y >= at, "{gap:?}");
}

#[test]
fn a_box_label_moves_inside_when_the_capture_hugs_the_box() {
    // 选区的尺寸标签文字一样，画在后面，先找到的是框的
    let label_y = |r: &Ruler| {
        overlay_scene(r, 0).prims.iter().find_map(|p| match p {
            Prim::Label(l) if l.text == "200pt × 100pt" => Some(l.y),
            _ => None,
        })
    };
    let mut r = ruler(Tool::Box);
    r.boxes.push(MeasureBox { id: 9, display: KEY.into(), x: 300.0, y: 300.0, w: 200.0, h: 100.0 });
    assert_eq!(label_y(&r), Some(278.0), "平时在框外");
    r.select_region_for_test(0, (300.0, 300.0, 200.0, 100.0));
    assert_eq!(label_y(&r), Some(304.0), "选区贴着框：放进框里");
    r.select_region_for_test(0, (250.0, 250.0, 300.0, 200.0));
    assert_eq!(label_y(&r), Some(278.0), "外面放得下就还在外面");
}

#[test]
fn numbers_are_part_of_the_screenshot() {
    let mut r = ruler(Tool::Vertical);
    click(&mut r, (300.0, 400.0));
    click(&mut r, (500.0, 400.0));
    r.start_export_for_test(0);
    assert!(drawn(&r, "200pt"));
}

/// 量屏幕边上的边距：数字比间距宽，往屏幕里收，不能不显示。
#[test]
fn a_narrow_gap_at_the_screen_edge_still_has_its_number() {
    for (axis, a, b) in [
        (Axis::Vertical, 0.0, 16.0),
        (Axis::Vertical, 1500.0, 1512.0),
        (Axis::Horizontal, 0.0, 10.0),
        (Axis::Horizontal, 974.0, 982.0),
    ] {
        let mut r = ruler(Tool::Vertical);
        for pos in [a, b] {
            let id = r.guides.add(KEY, axis, pos);
            r.guides.label_beside(id, 500.0);
        }
        let gaps = layout(&r, 0);
        assert_eq!(gaps.len(), 1, "{axis:?} {a}–{b}");
        let rect = gaps[0].rect;
        assert!(rect.x >= 0.0 && rect.x + rect.w <= 1512.0 && rect.y >= 0.0 && rect.y + rect.h <= 982.0, "{rect:?}");
    }
}
