//! 每块显示器一个覆盖窗口的 NSH 根组件：订阅这块屏的 `Scene`，画出来；鼠标事件原样转成 `UiEvent`
//! 交给模型（落到哪个按钮、哪个标签由模型判断）。
//!
//! 运行时生成的图（冻结的截屏、设计稿、差异图）是画布下面的图片元素，按 `ImageId` 一图一个：
//! id 还在就沿用同一个元素（像素只交给 NSH 一次），id 从场景里消失元素就删掉，NSH 的图片缓存随之释放。
//! 场景里的图总是排在其他图元前面（`scene::overlay_scene`），所以图在下、画布在上和场景的前后顺序一致。
//!
//! 工具条、说明、toast 这些浮着的界面淡入淡出（`ui::fade`）：有东西在动时屏幕每刷新一次重画一次，停了就不再画。

use std::time::Instant;

use nsh_core::element::{ImageSrc, SignalEquals, signal_with, stored};
use nsh_core::keymap::Modifiers;
use nsh_core::prelude::*;

use crate::bridge::{self, Feed};
use crate::model::geom::{self, Rect};
use crate::model::images::{ImageId, Rgba as Pixels};
use crate::platform::mac::Mods;
use crate::scene::{Prim, Scene};
use crate::ui::fade::Fades;
use crate::ui::paint;
use crate::ui_event::{UiEvent, WheelDelta};

#[derive(Clone, PartialEq, Props)]
pub struct OverlayProps {
    /// 屏幕序号（`Ruler::screens` 的下标）。
    pub screen: u32,
    /// 屏幕的逻辑尺寸和缩放比例。
    pub width: f32,
    pub height: f32,
    pub scale: f32,
    /// 这块屏的通道（`bridge::register`）。
    pub feed: u32,
}

/// 一张要显示的图。比较时像素只比指针（同一份 `Arc`），不逐字节比。
#[derive(Clone, PartialEq)]
struct Picture {
    id: ImageId,
    rect: Rect,
    opacity: f32,
    angle: f32,
    pixels: Pixels,
}

fn pictures(scene: &Scene) -> Vec<Picture> {
    scene
        .prims
        .iter()
        .filter_map(|p| match p {
            Prim::Image { rect, image, opacity, angle } => Some(Picture {
                id: image.id,
                rect: *rect,
                opacity: *opacity,
                angle: *angle,
                pixels: image.rgba.clone(),
            }),
            _ => None,
        })
        .collect()
}

/// NSH 的图片源：像素数和尺寸对不上（`ImageSrc::rgba` 会 panic）时 None。
fn source(px: &Pixels) -> Option<ImageSrc> {
    let len = px.w as usize * px.h as usize * 4;
    if px.w == 0 || px.h == 0 || px.px.len() != len {
        log::error!("图片像素数和尺寸对不上：{px:?}");
        return None;
    }
    Some(ImageSrc::rgba(px.w, px.h, px.px.clone()))
}

pub fn cursor(c: geom::Cursor) -> Cursor {
    match c {
        geom::Cursor::Arrow => Cursor::Default,
        geom::Cursor::Crosshair => Cursor::Crosshair,
        geom::Cursor::OpenHand => Cursor::Grab,
        geom::Cursor::ClosedHand => Cursor::Grabbing,
        geom::Cursor::ResizeLeftRight => Cursor::ColResize,
        geom::Cursor::ResizeUpDown => Cursor::RowResize,
        geom::Cursor::ResizeNwse => Cursor::NwseResize,
        geom::Cursor::ResizeNesw => Cursor::NeswResize,
    }
}

pub fn mods(m: Modifiers) -> Mods {
    Mods { ctrl: m.ctrl, alt: m.alt, shift: m.shift, cmd: m.cmd }
}

#[component]
pub fn OverlayRoot(props: OverlayProps) -> impl IntoElement {
    let OverlayProps { screen, width, height, scale, feed } = props;
    let Some(Feed::Overlay { scenes: mut rx, events }) = bridge::feed(feed) else {
        log::error!("覆盖层 {screen} 拿不到通道 {feed}");
        return view().into_element();
    };
    let (screen, size) = (screen as usize, (width, height));
    // 主线程只在内容变了时才发，这里不再比较
    let scene = signal_with(rx.borrow_and_update().clone(), SignalEquals::Never);
    let fades = stored(Fades::new(scene.get_untracked()));
    // 每画一帧加一：浓淡变了，场景没变，画布也要重画
    let beat = signal(0u32);
    let running = stored(false);
    let calm = computed(reduce_motion);
    spawn(async move {
        while rx.changed().await.is_ok() {
            let next = rx.borrow_and_update().clone();
            let moving = fades.with(|f| {
                f.update(next.clone(), next.still || calm.get_untracked());
                f.moving()
            });
            scene.set(next);
            if moving && !running.replace(true) {
                spawn(async move {
                    // 上一帧不知道是什么时候，第一步按 60Hz 算
                    let mut last: Option<Instant> = None;
                    loop {
                        let now = next_frame().await;
                        let dt = last.map_or(1.0 / 60.0, |t| now.saturating_duration_since(t).as_secs_f32());
                        last = Some(now);
                        let moving = fades.with(|f| f.step(dt));
                        beat.update(|n| *n = n.wrapping_add(1));
                        if !moving {
                            break;
                        }
                    }
                    running.replace(false);
                });
            }
        }
    });
    let shown = computed(move || scene.with(|s| pictures(s)));
    let looks = computed(move || scene.with(|s| s.cursor));

    let images = each(
        move || shown.get(),
        |p: &Picture| p.id,
        |item, _| {
            let first = item.get_untracked();
            let Some(src) = source(&first.pixels) else { return view().into_element() };
            image(src)
                .absolute()
                .left(move || px(item.get().rect.x))
                .top(move || px(item.get().rect.y))
                .w(move || px(item.get().rect.w))
                .h(move || px(item.get().rect.h))
                .opacity(move || item.get().opacity)
                // 这个接口收弧度（实测；传度数会转过头）
                .rotate(move || item.get().angle.to_radians())
                .object_fit(ResizeMode::Stretch)
                .into_element()
        },
    );
    let drawing = canvas(move || {
        beat.get();
        scene.with(|_| fades.with(|f| paint::layers(f.layers(), size, scale)))
    })
    .absolute()
    .top(px(0.0))
    .left(px(0.0))
    .size_full();

    let (down, up, right, middle, wheel) = (events.clone(), events.clone(), events.clone(), events.clone(), events);
    view()
        .size_full()
        .style_with(move |s| s.cursor(cursor(looks.get())))
        .child(images)
        .child(drawing)
        .on_press_down(move |e: &PressEvent| {
            down.send(UiEvent::Down {
                screen,
                at: (e.position.x.0, e.position.y.0),
                clicks: e.clicks as usize,
                mods: mods(e.modifiers),
            })
        })
        // 不用 on_press_up：光标一动 NSH 就把「按下」当成结束了（拖动开始时就报松开），拖动要等真正松开左键
        .on_mouse_up(move |e: &MouseEvent| {
            match e.button {
                Some(MouseButton::Left) => up.send(UiEvent::Up),
                // 中键没有单独的按下事件，松开时算一次
                Some(MouseButton::Middle) => {
                    middle.send(UiEvent::Middle { screen, at: (e.position.x.0, e.position.y.0) })
                }
                _ => {}
            }
        })
        .on_context_menu(move |e: &ContextMenuEvent| {
            right.send(UiEvent::Right { screen, at: (e.position.x.0, e.position.y.0) })
        })
        // NSH 的滚动量是「内容偏移」方向（向下为正），模型要的是 AppKit 原值（向上为正）
        .on_wheel(move |e: &WheelEvent| {
            let mods = mods(e.modifiers);
            // 按住 ⇧ 时 macOS 把鼠标滚轮改成横向滚动
            let along = |x: f32, y: f32| if y == 0.0 && mods.shift { -x } else { -y };
            let delta = match e.delta {
                nsh_core::WheelDelta::Points(p) => WheelDelta::Points(along(p.x.0, p.y.0)),
                nsh_core::WheelDelta::Lines(l) => WheelDelta::Lines(along(l.x, l.y)),
            };
            wheel.send(UiEvent::Wheel { delta, mods })
        })
        .into_element()
}
