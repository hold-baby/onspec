//! 覆盖层上浮着的界面（`scene::Float`：工具条、面板、放大镜、说明、toast）的淡入淡出，
//! 和上面按钮底色、描边的渐变。
//!
//! 覆盖层是一整块画布，NSH 的样式过渡管不到里面的图元，所以在这里自己一帧一帧算：来了新场景调 `update`，
//! 动画没停时每帧调 `step`，画的时候按 `layers` 交出来的顺序和浓淡画。只管数值，不碰界面框架。

use std::borrow::Cow;
use std::ops::Range;
use std::sync::Arc;

use crate::scene::{Border, Button, Color, FloatId, Prim, Scene};

/// 每过这么久（秒），离目标的差距缩到原来的 1/e：大约 0.15 秒走完。
const TAU: f32 = 0.035;
/// 差距小于这么多就算到了。
const CLOSE: f32 = 0.01;

/// 一块屏的覆盖层上所有浮着的界面眼下的浓淡。
pub struct Fades {
    scene: Arc<Scene>,
    floats: Vec<Fade>,
}

struct Fade {
    id: FloatId,
    /// 内容在哪个场景的哪一段。正在淡出的，留着它最后出现的那个场景。
    scene: Arc<Scene>,
    prims: Range<usize>,
    /// 当前的场景里有它；没有的正在淡出。
    here: bool,
    alpha: f32,
    /// 上面各个按钮眼下的颜色，按先后排。
    tints: Vec<Tint>,
}

/// 一个按钮的底色和描边，预乘过 alpha：没有就是全透明，这样「没有底」和「浅底」之间也能渐变，颜色不会发黑。
#[derive(Clone, Copy, PartialEq)]
struct Tint {
    bg: [f32; 4],
    ring: [f32; 4],
}

impl Fades {
    /// 覆盖层刚打开：有什么都直接显示。
    pub fn new(scene: Arc<Scene>) -> Self {
        let mut fades = Self { scene: scene.clone(), floats: Vec::new() };
        fades.update(scene, true);
        fades
    }

    /// 换成新的场景。`still`：立刻到位，正在淡出的马上拿掉。截图时一定要这样，不然残影会被截进图里。
    pub fn update(&mut self, next: Arc<Scene>, still: bool) {
        let mut before = std::mem::take(&mut self.floats);
        for float in &next.floats {
            let want = tints(&next.prims[float.prims.clone()]);
            let known = before.iter().position(|f| f.id == float.id).map(|i| before.remove(i));
            let (alpha, tints) = match known {
                _ if still => (1.0, want),
                None => (0.0, want),
                // 按钮多了少了，对不上号，颜色就直接换
                Some(f) if f.tints.len() != want.len() => (f.alpha, want),
                Some(f) => (f.alpha, f.tints),
            };
            let (scene, prims) = (next.clone(), float.prims.clone());
            self.floats.push(Fade { id: float.id, scene, prims, here: true, alpha, tints });
        }
        if !still {
            self.floats.extend(before.into_iter().map(|f| Fade { here: false, ..f }));
        }
        self.scene = next;
    }

    /// 过了 `dt` 秒。返回还有没有东西在动。
    pub fn step(&mut self, dt: f32) -> bool {
        let k = 1.0 - (-dt / TAU).exp();
        for f in &mut self.floats {
            f.alpha = toward(f.alpha, if f.here { 1.0 } else { 0.0 }, k);
            if f.here {
                let want = tints(&f.scene.prims[f.prims.clone()]);
                for (now, want) in f.tints.iter_mut().zip(want) {
                    now.bg = std::array::from_fn(|i| toward(now.bg[i], want.bg[i], k));
                    now.ring = std::array::from_fn(|i| toward(now.ring[i], want.ring[i], k));
                }
            }
        }
        self.floats.retain(|f| f.here || f.alpha > 0.0);
        self.moving()
    }

    /// 还有没到位的：要接着一帧一帧画。
    pub fn moving(&self) -> bool {
        self.floats.iter().any(|f| !f.here || f.alpha < 1.0 || f.tints != tints(&f.scene.prims[f.prims.clone()]))
    }

    /// 从后往前要画的各段图元和浓淡。正在淡出的垫在浮着的界面最下面，不盖住新来的。
    pub fn layers(&self) -> Vec<(Cow<'_, [Prim]>, f32)> {
        let prims = &self.scene.prims;
        let mut out = Vec::new();
        let mut leaving = self.floats.iter().filter(|f| !f.here).map(|f| (f.painted(), f.alpha)).peekable();
        let mut from = 0;
        for f in self.floats.iter().filter(|f| f.here) {
            out.push((Cow::Borrowed(&prims[from..f.prims.start]), 1.0));
            out.extend(leaving.by_ref());
            out.push((f.painted(), f.alpha));
            from = f.prims.end;
        }
        out.push((Cow::Borrowed(&prims[from..]), 1.0));
        out.extend(leaving);
        out.retain(|(prims, _)| !prims.is_empty());
        out
    }
}

impl Fade {
    /// 它的图元，按钮换成眼下的颜色。
    fn painted(&self) -> Cow<'_, [Prim]> {
        let prims = &self.scene.prims[self.prims.clone()];
        if self.tints == tints(prims) {
            return Cow::Borrowed(prims);
        }
        let mut tints = self.tints.iter();
        let paint = |p: &Prim| match p {
            Prim::Button(b) => {
                let Some(tint) = tints.next() else { return p.clone() };
                let border = b.border.map(|border| Border { color: straight(tint.ring), ..border });
                Prim::Button(Button { bg: Some(straight(tint.bg)), border, ..b.clone() })
            }
            _ => p.clone(),
        };
        Cow::Owned(prims.iter().map(paint).collect())
    }
}

fn tints(prims: &[Prim]) -> Vec<Tint> {
    let of = |c: Option<Color>| c.map_or([0.0; 4], |c| [c.r * c.a, c.g * c.a, c.b * c.a, c.a]);
    let buttons = prims.iter().filter_map(|p| if let Prim::Button(b) = p { Some(b) } else { None });
    buttons.map(|b| Tint { bg: of(b.bg), ring: of(b.border.map(|border| border.color)) }).collect()
}

fn straight([r, g, b, a]: [f32; 4]) -> Color {
    if a <= 0.0 { Color::rgba(0) } else { Color { r: r / a, g: g / a, b: b / a, a } }
}

fn toward(now: f32, want: f32, k: f32) -> f32 {
    let next = now + (want - now) * k;
    if (want - next).abs() < CLOSE { want } else { next }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::geom::Rect;
    use crate::scene::{Glyph, Label, Weight, rect};

    const FRAME: f32 = 1.0 / 60.0;

    fn label(text: &str) -> Prim {
        let (bg, fg) = (Color::rgb(0), Color::rgb(0xFFFFFF));
        let text = text.to_owned();
        let weight = Weight::Normal;
        Prim::Label(Label {
            x: 0.0,
            y: 0.0,
            h: 20.0,
            min_w: 0.0,
            pad_x: 6.0,
            radius: 4.0,
            bg,
            fg,
            size: 12.0,
            weight,
            text,
        })
    }

    fn button(bg: Option<Color>) -> Prim {
        let rect = Rect::new(0.0, 0.0, 28.0, 28.0);
        Prim::Button(Button { rect, radius: 6.0, bg, border: None, glyph: Glyph::None })
    }

    fn background() -> Prim {
        rect(0.0, 0.0, 1.0, 1.0, Color::rgb(0xFF0000))
    }

    /// 一条普通图元，上面浮着 `floats`。
    fn scene(floats: &[(FloatId, Prim)]) -> Arc<Scene> {
        let mut s = Scene { prims: vec![background()], ..Scene::default() };
        floats.iter().for_each(|(id, p)| s.float_one(*id, Some(p.clone())));
        Arc::new(s)
    }

    /// 走到停下，返回用了多少帧。
    fn settle(f: &mut Fades) -> usize {
        (1..100).find(|_| !f.step(FRAME)).expect("总会停下")
    }

    fn drawn(f: &Fades) -> Vec<(Vec<Prim>, f32)> {
        f.layers().into_iter().map(|(p, a)| (p.into_owned(), a)).collect()
    }

    #[test]
    fn a_new_float_fades_in_and_then_stops() {
        let mut f = Fades::new(scene(&[]));
        assert!(!f.moving());
        f.update(scene(&[(FloatId::Chrome, label("已复制"))]), false);
        assert_eq!(drawn(&f), [(vec![background()], 1.0), (vec![label("已复制")], 0.0)]);
        f.step(FRAME);
        let alpha = drawn(&f)[1].1;
        assert!(alpha > 0.2 && alpha < 0.6, "{alpha}");
        let frames = settle(&mut f);
        assert!((6..=15).contains(&frames), "{frames} 帧");
        assert_eq!(drawn(&f)[1].1, 1.0);
        assert!(!f.moving());
    }

    #[test]
    fn a_float_that_is_gone_keeps_its_last_content_until_it_has_faded() {
        let mut f = Fades::new(scene(&[(FloatId::Chrome, label("已复制"))]));
        assert!(!f.moving(), "打开时就有的直接显示");
        f.update(scene(&[]), false);
        f.step(FRAME);
        let layers = drawn(&f);
        assert_eq!(layers[1].0, [label("已复制")]);
        assert!(layers[1].1 < 1.0 && layers[1].1 > 0.0);
        settle(&mut f);
        assert_eq!(drawn(&f), [(vec![background()], 1.0)]);
    }

    /// 淡出到一半又回来：从眼下的浓淡接着变，不从头来。
    #[test]
    fn a_float_that_comes_back_continues_from_where_it_was() {
        let on = || scene(&[(FloatId::Loupe, label("放大镜"))]);
        let mut f = Fades::new(on());
        f.update(scene(&[]), false);
        f.step(FRAME);
        let before = drawn(&f)[1].1;
        f.update(on(), false);
        assert_eq!(drawn(&f)[1].1, before);
    }

    #[test]
    fn new_text_in_the_same_float_replaces_the_old_at_once() {
        let mut f = Fades::new(scene(&[(FloatId::CaptureTip, label("撤销"))]));
        f.update(scene(&[(FloatId::CaptureTip, label("重做"))]), false);
        assert!(!f.moving());
        assert_eq!(drawn(&f)[1], (vec![label("重做")], 1.0));
    }

    /// 覆盖层的窗口会被截进图里：截图那一帧不能留着淡出到一半的东西。
    #[test]
    fn nothing_lingers_in_a_still_scene() {
        let mut f = Fades::new(scene(&[(FloatId::Chrome, label("已复制"))]));
        f.update(scene(&[]), false);
        f.step(FRAME);
        assert!(f.moving());
        f.update(scene(&[]), true);
        assert!(!f.moving());
        assert_eq!(drawn(&f), [(vec![background()], 1.0)]);
        // 正在淡入的也立刻到位
        let mut f = Fades::new(scene(&[]));
        f.update(scene(&[(FloatId::Chrome, label("x"))]), false);
        f.update(scene(&[(FloatId::Chrome, label("x"))]), true);
        assert_eq!(drawn(&f)[1].1, 1.0);
    }

    #[test]
    fn button_backgrounds_blend_without_turning_dark() {
        let blue = Color::rgb(0x0A84FF);
        let mut f = Fades::new(scene(&[(FloatId::Panel, button(None))]));
        f.update(scene(&[(FloatId::Panel, button(Some(blue)))]), false);
        f.step(FRAME);
        let layers = drawn(&f);
        let [Prim::Button(b)] = &layers[1].0[..] else { panic!("{layers:?}") };
        let bg = b.bg.expect("有底色");
        assert!(bg.a > 0.2 && bg.a < 0.6, "{bg:?}");
        assert!((bg.b - blue.b).abs() < 1e-3 && (bg.g - blue.g).abs() < 1e-3, "色相不变，只是淡：{bg:?}");
        settle(&mut f);
        assert_eq!(drawn(&f)[1].0, [button(Some(blue))]);
    }

    /// 淡出的垫在新来的下面；普通图元的先后不变。
    #[test]
    fn floats_that_are_leaving_stay_below_the_new_ones() {
        let mut f = Fades::new(scene(&[(FloatId::Panel, label("旧"))]));
        f.update(scene(&[(FloatId::Chrome, label("新"))]), false);
        f.step(FRAME);
        let order: Vec<Prim> = drawn(&f).into_iter().flat_map(|(p, _)| p).collect();
        assert_eq!(order, [background(), label("旧"), label("新")]);
    }
}
