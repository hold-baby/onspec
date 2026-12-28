//! 停稳之后绳和照片各在哪：纯几何，屏幕内坐标（逻辑点）。怎么过去由 `stage` 算。

use super::super::Screen;
use crate::model::geom::Rect;
use crate::model::images::ImageId;
use crate::platform::line_view::REMOVE;

/// 照片之间的空、绳两头比照片多出来的长度、绳子中间下垂多少。
const GAP: f32 = 16.0;
const ROPE_END: f32 = 26.0;
const SAG: f32 = 10.0;
/// 绳离安全区（或工具栏）多远：夹子还要往上冒出一截。
const TOP_GAP: f32 = 18.0;
/// 照片上沿在绳下面多少。
pub const HANG: f32 = 2.0;
/// 右边的木扣（收起按钮）能点的大小。
const BUTTON: f32 = 28.0;
/// 光标底下的照片放大到几倍（见 `stage`）。
pub const MAGNIFY: f32 = 1.75;
/// 离绳子多近算按在绳子上；离整根绳多近木扣才长成按钮、照片才算放回去。
pub const ROPE_REACH: f32 = 5.0;
pub const NEAR: f32 = 24.0;
/// 收起时：叠着的照片最大多大，绳子只剩多长（一半）、垂多少。
const STACK: (f32, f32) = (54.0, 44.0);
const STACK_HALF: f32 = 40.0;
const STACK_SAG: f32 = 3.0;

/// 一张照片停稳后的位置；上沿正中是夹子夹住的地方。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hung {
    pub id: ImageId,
    pub rect: Rect,
    /// 比原大缩小了多少：展开时是 1，收起时叠成一小沓。
    pub scale: f32,
}

/// 画在 `photo` 处的照片，它的 ✕ 在哪（和 `line_view` 画的一致）。
pub fn remove_button(photo: Rect) -> Rect {
    Rect::new(photo.x + photo.w - REMOVE - 3.0, photo.y + 3.0, REMOVE, REMOVE)
}

/// 整根绳停稳后的样子。
#[derive(Clone, Debug, PartialEq)]
pub struct LineLayout {
    /// 绳子正中的 x、两头木扣的 y，已经夹进屏内；和 `LineAt` 同一个含义。
    pub at: (f32, f32),
    /// 木扣离正中多远。
    pub half: f32,
    pub sag: f32,
    pub folded: bool,
    /// 从旧到新；收起时都叠在正中。
    pub photos: Vec<Hung>,
}

impl LineLayout {
    pub fn left(&self) -> f32 {
        self.at.0 - self.half
    }

    pub fn right(&self) -> f32 {
        self.at.0 + self.half
    }

    pub fn rope_y(&self, x: f32) -> f32 {
        let t = ((x - self.at.0) / self.half).clamp(-1.0, 1.0);
        self.at.1 + self.sag * (1.0 - t * t)
    }

    /// 能点的按钮：展开时是右边的木扣，收起时是整沓照片。
    pub fn button(&self) -> Rect {
        if self.folded {
            let tall = self.photos.iter().map(|h| h.rect.h).fold(0.0, f32::max);
            Rect::new(
                self.at.0 - STACK.0 / 2.0 - 5.0,
                self.at.1 - 12.0,
                STACK.0 + 10.0,
                12.0 + self.sag + HANG + tall + 8.0,
            )
        } else {
            Rect::new(self.right() - BUTTON / 2.0, self.at.1 - BUTTON / 2.0, BUTTON, BUTTON)
        }
    }

    /// 绳、照片和按钮合起来占的地方。
    pub fn bounds(&self) -> Rect {
        let b = self.button();
        let photos = self.photos.iter().map(|h| h.rect).flat_map(|r| [(r.x, r.y), (r.x + r.w, r.y + r.h)]);
        let ends = [(self.left(), self.at.1), (self.right(), self.at.1 + self.sag)];
        let (x0, y0, x1, y1) = photos
            .chain(ends)
            .fold((b.x, b.y, b.x + b.w, b.y + b.h), |b, (x, y)| (b.0.min(x), b.1.min(y), b.2.max(x), b.3.max(y)));
        Rect::new(x0, y0, x1 - x0, y1 - y0)
    }

    /// `bounds` 再算上光标底下放大了的照片（收起时是扇形张开的那一沓）。
    pub fn reach(&self) -> Rect {
        let tallest = self.photos.iter().map(|h| h.rect.h).fold(0.0, f32::max);
        let grown = if self.folded { 8.0 } else { tallest * (MAGNIFY - 1.0) };
        let b = self.bounds();
        Rect { h: b.h + grown, ..b }
    }

    pub fn near(&self, at: (f32, f32)) -> bool {
        let b = self.bounds();
        Rect::new(b.x - NEAR, b.y - NEAR, b.w + 2.0 * NEAR, b.h + 2.0 * NEAR).contains(at)
    }

    /// 整体平移，换成全局坐标。
    pub fn shifted(mut self, dx: f32, dy: f32) -> Self {
        self.at = (self.at.0 + dx, self.at.1 + dy);
        for h in &mut self.photos {
            h.rect.x += dx;
            h.rect.y += dy;
        }
        self
    }
}

/// `cards` 从旧到新；放不下时只挂最新的几张。`at` 是用户拖到的位置（夹进屏内）；没拖过时在顶部居中，
/// `toolbar` 是同一块屏上的工具栏，挡着时绳子放到它下面。
pub fn layout(
    cards: &[(ImageId, (f32, f32))],
    (sw, sh): (f32, f32),
    top_safe: f32,
    toolbar: Option<Rect>,
    at: Option<(f32, f32)>,
    folded: bool,
) -> LineLayout {
    let room = sw - 2.0 * (ROPE_END + BUTTON / 2.0 + 8.0);
    let mut width = 0.0;
    let mut first = cards.len();
    while first > 0 {
        let w = cards[first - 1].1.0 + if first == cards.len() { 0.0 } else { GAP };
        if width + w > room {
            break;
        }
        width += w;
        first -= 1;
    }
    let cards = &cards[first..];
    let tallest = cards.iter().map(|c| c.1.1).fold(0.0, f32::max);
    let (half, sag, tall) = if folded {
        (STACK_HALF, STACK_SAG, STACK_SAG + HANG + STACK.1)
    } else {
        (width / 2.0 + ROPE_END, SAG, SAG + HANG + tallest)
    };
    let span = 2.0 * half + BUTTON;
    let (mut cx, mut top) = (sw / 2.0, top_safe + TOP_GAP);
    if let Some((x, y)) = at {
        let side = span / 2.0 + 4.0;
        cx = x.clamp(side, (sw - side).max(side));
        // 展开时给放大的照片留出地方
        let reach = if folded { tall } else { SAG + HANG + tallest * MAGNIFY };
        top = y.clamp(top, (sh - reach - TOP_GAP).max(top));
    } else if let Some(t) = toolbar {
        let across = t.x < (sw + span) / 2.0 && t.x + t.w > (sw - span) / 2.0;
        // 竖放的工具栏很高，让到它下面就到屏幕中间了，不让
        if across && t.h <= 80.0 && t.y < top + tall && t.y + t.h > top {
            top = t.y + t.h + TOP_GAP;
        }
    }
    let mut line = LineLayout { at: (cx, top), half, sag, folded, photos: Vec::with_capacity(cards.len()) };
    let mut x = line.left() + ROPE_END;
    for &(id, (w, h)) in cards {
        let (center, scale) = if folded {
            (cx, (STACK.0 / w).min(STACK.1 / h).min(1.0))
        } else {
            let center = x + w / 2.0;
            x += w + GAP;
            (center, 1.0)
        };
        let (w, h) = (w * scale, h * scale);
        let rect = Rect::new(center - w / 2.0, line.rope_y(center) + HANG, w, h);
        line.photos.push(Hung { id, rect, scale });
    }
    line
}

/// 这块屏（全局坐标）。
pub fn frame(s: &Screen) -> Rect {
    Rect::new(s.frame.x as f32, s.frame.y as f32, s.frame.w as f32, s.frame.h as f32)
}

#[cfg(test)]
mod tests {
    use super::super::MAX_HUNG;
    use super::*;

    fn cards(n: usize) -> Vec<(ImageId, (f32, f32))> {
        (0..n).map(|_| (ImageId::fresh(), (138.0, 104.0))).collect()
    }

    #[test]
    fn photos_stay_on_screen_and_the_newest_win_on_narrow_screens() {
        let all = cards(MAX_HUNG);
        for sw in [800.0, 1024.0, 1512.0, 2560.0] {
            let l = layout(&all, (sw, 900.0), 32.0, None, None, false);
            assert!(!l.photos.is_empty());
            assert_eq!(l.photos.last().unwrap().id, all.last().unwrap().0, "最新的一直在");
            let b = l.bounds();
            assert!(b.x >= 0.0 && b.x + b.w <= sw, "{sw}：{b:?}");
            assert!(l.photos.iter().all(|p| p.rect.y >= 32.0));
            assert!(l.photos.windows(2).all(|w| w[0].rect.x + w[0].rect.w < w[1].rect.x));
        }
    }

    #[test]
    fn rope_moves_below_a_toolbar_in_the_way_only() {
        let c = cards(3);
        let bar = Rect::new(500.0, 40.0, 500.0, 40.0);
        let l = layout(&c, (1512.0, 982.0), 32.0, Some(bar), None, false);
        assert!(l.photos.iter().all(|p| p.rect.y > 80.0));
        assert!(layout(&c, (1512.0, 982.0), 32.0, Some(bar), None, true).button().y > 80.0, "收起后也让开");
        let away = Rect::new(500.0, 700.0, 500.0, 40.0);
        assert_eq!(
            layout(&c, (1512.0, 982.0), 32.0, Some(away), None, false),
            layout(&c, (1512.0, 982.0), 32.0, None, None, false)
        );
    }

    #[test]
    fn folding_stacks_every_photo_in_the_middle_at_the_same_height() {
        let c = cards(5);
        let open = layout(&c, (1512.0, 982.0), 32.0, None, None, false);
        let folded = layout(&c, (1512.0, 982.0), 32.0, None, None, true);
        assert_eq!(open.at, folded.at, "收起后绳子还在原来的高度");
        assert_eq!(folded.photos.len(), 5);
        for h in &folded.photos {
            assert!((h.rect.x + h.rect.w / 2.0 - folded.at.0).abs() < 0.01);
            assert!(folded.button().contains((h.rect.x, h.rect.y)), "整沓都能点");
        }
    }
}
