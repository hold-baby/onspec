//! 参考线跟着窗口走：用 CGWindowList 读别的应用的窗口（窗口号、所属应用、标题、位置），
//! 以及跟随平移、重启后找回窗口的纯计算（有单测）。
//!
//! 读窗口位置不需要授权；读窗口标题从 macOS 10.15 起需要屏幕录制授权（Onspec 本来就要），
//! 没授权时标题为空，找回窗口退化为「同一应用只有一个窗口时才认」。

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_core_foundation::CFRetained;
use objc2_core_graphics::{CGWindowListCopyWindowInfo, CGWindowListOption, kCGNullWindowID};
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString};

use crate::model::guides::{Anchor, Axis, quantize};
use crate::platform::mac::Rect;

/// 一个窗口。`bounds` 是全局坐标（主屏左上为原点，y 向下，逻辑点），和 `mac::Rect` 同一套。
#[derive(Clone, Debug, PartialEq)]
pub struct WinInfo {
    pub id: u32,
    pub pid: i32,
    pub app: String,
    pub title: String,
    /// 0 是普通应用窗口；菜单栏、Dock、Onspec 自己的覆盖层和工具栏都在更高的层。
    pub layer: i64,
    pub bounds: Rect,
    pub onscreen: bool,
    pub alpha: f64,
}

/// 当前屏幕上的窗口，从前到后排列。
pub fn on_screen() -> Vec<WinInfo> {
    read(CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements, kCGNullWindowID)
        .unwrap_or_default()
}

/// 所有窗口，包括最小化、在别的桌面上的：找回窗口时要看全，否则原窗口最小化时会错认同名的另一个。
pub fn all() -> Vec<WinInfo> {
    read(CGWindowListOption::ExcludeDesktopElements, kCGNullWindowID).unwrap_or_default()
}

/// 按窗口号查一个窗口：`Some(None)` 是窗口已关闭；外层 None 是这次查询失败（WindowServer 返回空），
/// 不能当成窗口关了。最小化、在别的桌面上的窗口 `onscreen` 为 false。
pub fn by_id(id: u32) -> Option<Option<WinInfo>> {
    read(CGWindowListOption::OptionIncludingWindow, id).map(|ws| ws.into_iter().find(|w| w.id == id))
}

fn read(option: CGWindowListOption, relative: u32) -> Option<Vec<WinInfo>> {
    let list = CGWindowListCopyWindowInfo(option, relative)?;
    // SAFETY: CFArray 与 NSArray 免费桥接；CGWindowList 返回的元素都是 CFDictionary（即 NSDictionary），
    // `list` 在本函数内一直持有，引用不会悬空。
    let array: &NSArray<NSDictionary<NSString, AnyObject>> = unsafe { CFRetained::as_ptr(&list).cast().as_ref() };
    Some(array.iter().filter_map(|d| parse(&d)).collect())
}

fn parse(d: &NSDictionary<NSString, AnyObject>) -> Option<WinInfo> {
    let get = |key: &str| d.objectForKey(&NSString::from_str(key));
    let number = |key: &str| get(key).and_then(|v| v.downcast::<NSNumber>().ok());
    let text = |key: &str| get(key).and_then(|v| v.downcast::<NSString>().ok()).map(|s| s.to_string());
    let bounds = get("kCGWindowBounds")?;
    // SAFETY: kCGWindowBounds 的值是 CGRect 的字典表示（X / Y / Width / Height 四个 NSNumber）。
    let bounds: Retained<NSDictionary<NSString, AnyObject>> = unsafe { Retained::cast_unchecked(bounds) };
    let side = |key: &str| {
        bounds
            .objectForKey(&NSString::from_str(key))
            .and_then(|v| v.downcast::<NSNumber>().ok())
            .map(|n| n.doubleValue())
    };
    Some(WinInfo {
        id: number("kCGWindowNumber")?.unsignedIntValue(),
        pid: number("kCGWindowOwnerPID")?.intValue(),
        app: text("kCGWindowOwnerName").unwrap_or_default(),
        title: text("kCGWindowName").unwrap_or_default(),
        layer: number("kCGWindowLayer").map_or(0, |n| n.longLongValue()),
        bounds: Rect { x: side("X")?, y: side("Y")?, w: side("Width")?, h: side("Height")? },
        onscreen: number("kCGWindowIsOnscreen").is_some_and(|n| n.boolValue()),
        alpha: number("kCGWindowAlpha").map_or(1.0, |n| n.doubleValue()),
    })
}

/// 光标下最上面的普通窗口，排除 Onspec 自己（`own_pid`）和菜单栏、Dock 这些高层窗口。
pub fn under(windows: &[WinInfo], point: (f64, f64), own_pid: i32) -> Option<&WinInfo> {
    windows.iter().find(|w| w.layer == 0 && w.pid != own_pid && w.alpha > 0.0 && w.bounds.contains(point))
}

/// 重启或切换方案后按「应用名 + 标题」找回窗口：恰好一个匹配才认，宁可不绑也不绑错。
/// 标题为空（没有屏幕录制授权或窗口没标题）时，这个应用只有一个普通窗口才认。
pub fn rematch(app: &str, title: &str, windows: &[WinInfo], own_pid: i32) -> Option<u32> {
    let mut found = windows
        .iter()
        .filter(|w| w.layer == 0 && w.alpha > 0.0 && w.pid != own_pid && w.app == app)
        .filter(|w| title.is_empty() || w.title == title);
    let first = found.next()?;
    found.next().is_none().then_some(first.id)
}

/// 线所在的显示器：key、全局位置、缩放。
pub struct Display<'a> {
    pub key: &'a str,
    pub frame: Rect,
    pub scale: f32,
}

/// 跟随的结果：线该在哪块屏的什么位置，以及（可能重算过的）到窗口边的偏移。
#[derive(Clone, Debug, PartialEq)]
pub struct Followed {
    pub display: String,
    pub pos: f32,
    pub offset: f32,
}

fn edge(axis: Axis, r: Rect) -> f64 {
    match axis {
        Axis::Vertical => r.x,
        Axis::Horizontal => r.y,
    }
}

/// 窗口现在在 `win`，线现在在 (`display`, `pos`)：算出线该去哪。返回 None 表示线落在所有显示器之外，暂时隐藏。
///
/// - 线的当前值和 `anchor.synced` 不同：线被用户挪过，按当前位置重算偏移，不把线拽回去。
/// - 窗口换了屏：线跟着换屏（按窗口中线上的那一点落在哪块屏判断）。
pub fn follow(
    axis: Axis,
    display: &str,
    pos: f32,
    anchor: &Anchor,
    win: Rect,
    displays: &[Display],
) -> Option<Followed> {
    let current = displays.iter().find(|d| d.key == display);
    let moved = anchor.synced.as_ref().is_none_or(|(d, p)| d != display || *p != pos);
    let offset = match current {
        Some(d) if moved => (edge(axis, d.frame) + pos as f64 - edge(axis, win)) as f32,
        _ => anchor.offset,
    };
    let global = edge(axis, win) + offset as f64;
    let probe = match axis {
        Axis::Vertical => (global, win.y + win.h / 2.0),
        Axis::Horizontal => (win.x + win.w / 2.0, global),
    };
    // 正好压在屏幕右 / 下边界上的线也算这块屏（Rect::contains 不含右下边）
    let target = displays.iter().find(|d| d.frame.contains(probe)).or_else(|| {
        displays.iter().find(|d| {
            let f = d.frame;
            probe.0 >= f.x && probe.0 <= f.x + f.w && probe.1 >= f.y && probe.1 <= f.y + f.h
        })
    })?;
    let local = quantize((global - edge(axis, target.frame)) as f32, target.scale);
    Some(Followed { display: target.key.to_owned(), pos: local, offset })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect {
        Rect { x, y, w, h }
    }

    fn win(id: u32, pid: i32, app: &str, title: &str, layer: i64, bounds: Rect) -> WinInfo {
        WinInfo { id, pid, app: app.into(), title: title.into(), layer, bounds, onscreen: true, alpha: 1.0 }
    }

    fn anchor(offset: f32, synced: (&str, f32)) -> Anchor {
        Anchor { window: 7, app: "App".into(), title: String::new(), offset, synced: Some((synced.0.into(), synced.1)) }
    }

    const LEFT: Display = Display { key: "L", frame: Rect { x: 0.0, y: 0.0, w: 1512.0, h: 982.0 }, scale: 2.0 };
    const RIGHT: Display = Display { key: "R", frame: Rect { x: 1512.0, y: -200.0, w: 1920.0, h: 1080.0 }, scale: 1.0 };

    #[test]
    fn under_skips_own_and_high_layer_windows() {
        let ws = vec![
            win(1, 99, "Onspec", "", 101, rect(0.0, 0.0, 2000.0, 2000.0)),
            win(2, 99, "Onspec", "", 0, rect(0.0, 0.0, 2000.0, 2000.0)),
            win(3, 5, "Dock", "", 20, rect(0.0, 0.0, 2000.0, 2000.0)),
            win(4, 6, "Safari", "a", 0, rect(100.0, 100.0, 400.0, 300.0)),
            win(5, 7, "Finder", "b", 0, rect(0.0, 0.0, 1000.0, 800.0)),
        ];
        assert_eq!(under(&ws, (150.0, 150.0), 99).map(|w| w.id), Some(4), "从前到后取第一个普通窗口");
        assert_eq!(under(&ws, (900.0, 700.0), 99).map(|w| w.id), Some(5));
        assert_eq!(under(&ws, (1500.0, 1500.0), 99), None);
    }

    #[test]
    fn rematch_needs_exactly_one_candidate() {
        let ws = vec![
            win(1, 5, "Safari", "Docs", 0, rect(0.0, 0.0, 10.0, 10.0)),
            win(2, 5, "Safari", "News", 0, rect(0.0, 0.0, 10.0, 10.0)),
            win(3, 6, "Notes", "", 0, rect(0.0, 0.0, 10.0, 10.0)),
            win(4, 6, "Notes", "", 25, rect(0.0, 0.0, 10.0, 10.0)),
        ];
        assert_eq!(rematch("Safari", "News", &ws, 99), Some(2));
        assert_eq!(rematch("Safari", "", &ws, 99), None, "没标题时同应用两个窗口，不猜");
        assert_eq!(rematch("Notes", "", &ws, 99), Some(3), "高层窗口不算");
        assert_eq!(rematch("Safari", "Mail", &ws, 99), None);
        assert_eq!(rematch("Notes", "", &ws, 6), None, "不绑自己的窗口");
    }

    #[test]
    fn guide_moves_with_window() {
        // 竖线在 L 屏 x=150，窗口左边原来在 100，偏移 50；窗口右移 80
        let a = anchor(50.0, ("L", 150.0));
        let f = follow(Axis::Vertical, "L", 150.0, &a, rect(180.0, 100.0, 600.0, 400.0), &[LEFT, RIGHT]).unwrap();
        assert_eq!(f, Followed { display: "L".into(), pos: 230.0, offset: 50.0 });
        // 横线
        let a = anchor(24.5, ("L", 124.5));
        let f = follow(Axis::Horizontal, "L", 124.5, &a, rect(0.0, 300.0, 600.0, 400.0), &[LEFT]).unwrap();
        assert_eq!(f.pos, 324.5);
    }

    #[test]
    fn user_moved_guide_keeps_its_new_place() {
        // 跟随逻辑上次写的是 150，用户拖到了 170：偏移按 170 重算，线不被拽回 150
        let a = anchor(50.0, ("L", 150.0));
        let f = follow(Axis::Vertical, "L", 170.0, &a, rect(100.0, 100.0, 600.0, 400.0), &[LEFT]).unwrap();
        assert_eq!((f.pos, f.offset), (170.0, 70.0));
    }

    #[test]
    fn guide_changes_screen_with_window() {
        let a = anchor(50.0, ("L", 150.0));
        // 窗口拖到右边那块屏：x=1600，线在全局 1650，右屏内 138
        let f = follow(Axis::Vertical, "L", 150.0, &a, rect(1600.0, 0.0, 600.0, 400.0), &[LEFT, RIGHT]).unwrap();
        assert_eq!(f, Followed { display: "R".into(), pos: 138.0, offset: 50.0 });
        // 右屏 1x：位置按右屏的缩放对齐到整点
        let a = anchor(50.5, ("L", 150.5));
        let f = follow(Axis::Vertical, "L", 150.5, &a, rect(1600.0, 0.0, 600.0, 400.0), &[LEFT, RIGHT]).unwrap();
        assert_eq!((f.display.as_str(), f.pos), ("R", 139.0));
    }

    #[test]
    fn guide_off_all_screens_is_hidden() {
        let a = anchor(50.0, ("L", 150.0));
        assert_eq!(follow(Axis::Vertical, "L", 150.0, &a, rect(-900.0, 100.0, 600.0, 400.0), &[LEFT]), None);
        // 压在屏幕最右边界上的线照样显示
        let f = follow(Axis::Vertical, "L", 150.0, &a, rect(1462.0, 100.0, 600.0, 400.0), &[LEFT]).unwrap();
        assert_eq!(f.pos, 1512.0);
    }

    #[test]
    fn unplugged_display_keeps_offset() {
        // 线所在的屏不在了，没法判断线有没有被挪过：沿用原偏移
        let a = anchor(50.0, ("gone", 10.0));
        let f = follow(Axis::Vertical, "gone", 99.0, &a, rect(100.0, 100.0, 600.0, 400.0), &[LEFT]).unwrap();
        assert_eq!((f.display.as_str(), f.pos, f.offset), ("L", 150.0, 50.0));
    }

    /// 只读系统查询：打印当前屏幕上的普通窗口，确认 CGWindowList 字段解析对。`cargo test window_list -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn window_list_smoke() {
        let ws = on_screen();
        for w in ws.iter().filter(|w| w.layer == 0) {
            println!("{w:?}");
        }
        assert!(!ws.is_empty());
        let first = ws.iter().find(|w| w.layer == 0).unwrap();
        assert_eq!(by_id(first.id).flatten().map(|w| w.id), Some(first.id));
    }
}
