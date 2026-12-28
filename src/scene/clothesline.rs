//! 晾衣绳的说明，光标停一会儿才出现。绳子本身画在自己的窗口里（见 `scene::line`），这里只有覆盖层上的提示。

use super::Prim;
use super::annotate::tooltip;
use crate::model::geom::Rect;
use crate::ruler::{LineHit, Ruler, Screen};

/// 光标停着的东西能怎么用。统一放在整根绳下面：绳子的窗口在覆盖层上面，挨着照片会被压住。
pub fn tip(r: &Ruler, index: usize, screen: &Screen) -> Option<Prim> {
    let (line, (hit, x)) = (r.clothesline(index)?, r.line_tip()?);
    let folded;
    let text = match hit {
        LineHit::Remove(_) => crate::tr!("摘掉", "Take down"),
        LineHit::Photo(_) => crate::tr!(
            "点一下放到屏幕上比对，也可以拖下来；右键复制",
            "Click to overlay it on screen, or drag it off; right-click to copy"
        ),
        LineHit::Rope => crate::tr!("拖动换位置，右键隐藏", "Drag to move, right-click to hide"),
        LineHit::Fold if line.folded => {
            folded = crate::trf!(
                "展开挂着的 {} 张截图；拖动换位置，右键隐藏",
                "Show {} hanging captures. Drag to move, right-click to hide",
                r.hung_count()
            );
            &folded
        }
        LineHit::Fold => crate::tr!("收起；拖动换位置，右键隐藏", "Fold away. Drag to move, right-click to hide"),
    };
    let x = match hit {
        LineHit::Photo(id) | LineHit::Remove(id) => {
            line.photos.iter().find(|h| h.id == id).map_or(x, |h| h.rect.x + h.rect.w / 2.0)
        }
        LineHit::Fold => line.button().x + line.button().w / 2.0,
        LineHit::Rope => x,
    };
    Some(tooltip(text, Rect { x, w: 0.0, ..line.reach() }, screen, false))
}
