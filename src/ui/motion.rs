//! 动效：设置窗、欢迎窗、工具栏共用的时长、曲线和过渡。
//!
//! 样式过渡要求元素还是原来那个：`dynamic` 重做时按位置和种类沿用原来的元素，所以整页重画也照样过渡；
//! 会增减、换位置的行要给 `key`，否则新的一行会从占了同一位置的旧行渐变过来。
//!
//! 系统开着「减弱动态效果」时 NSH 自己让样式过渡、布局动画和 `Motion` 一步到位，用的地方不用判断。

use nsh_core::prelude::*;
use nsh_core::{LayoutAnimation, LayoutCurve, LayoutTransition};

/// 颜色、浓淡变化的时长（毫秒）：悬停、按下、选中。短到不拖慢操作，长到看得出是渐变。
pub const FAST: f32 = 120.0;

/// 换了一页内容时淡入的时长。
const ARRIVE: f32 = 180.0;

/// 从一处滑到另一处用的弹簧：开关的圆点、分段按钮的选中块、侧栏的选中行。约四分之一秒到位，几乎不过冲。
pub fn glide() -> Spring {
    Spring::new(260.0).damping_ratio(0.88)
}

/// 选中块滑到另一个选项上（`View::follow_transition`）。
pub fn slide() -> LayoutTransition {
    LayoutTransition::spring(glide())
}

/// 行增减、变高变矮：别的行滑到新位置，新来的淡入，走掉的更快地淡出，不和新来的叠在一起太久。
pub fn rearrange() -> LayoutAnimation {
    LayoutAnimation {
        create: Some(LayoutTransition::new(LayoutCurve::EaseOut, ARRIVE)),
        update: Some(slide()),
        delete: Some(LayoutTransition::new(LayoutCurve::EaseOut, FAST * 0.6)),
    }
}

/// 只有来的淡入、走的淡出，留下的不动。
pub fn come_and_go() -> LayoutAnimation {
    let fade = Some(LayoutTransition::new(LayoutCurve::EaseOut, ARRIVE));
    LayoutAnimation { create: fade, update: None, delete: fade }
}

/// 换上来的内容从下面几点的地方淡入。不从全透明开始：那样旧内容一走，中间会空一帧，看着像闪了一下。
pub fn arrive(m: &Motion) {
    let spec = MotionSpec::new(KeyframeTiming::new(ARRIVE).easing(Easing::EaseOut))
        .values(MotionChannel::Opacity, [0.35, 1.0])
        .values(MotionChannel::TranslateY, [6.0, 0.0]);
    // 先摆到起点：等动画自己的第一帧才摆的话，新内容会先整个亮一下
    for (channel, start) in spec.start_values() {
        m.value(channel).set(start);
    }
    let _ = m.play(spec);
}

/// 换了个图标：从小一点、淡一点的样子弹到位。
pub fn swap(m: &Motion) {
    let spec = MotionSpec::new(KeyframeTiming::new(ARRIVE).easing(Easing::EaseOut))
        .values(MotionChannel::Opacity, [0.3, 1.0])
        .values(MotionChannel::Scale, [0.75, 1.0]);
    for (channel, start) in spec.start_values() {
        m.value(channel).set(start);
    }
    let _ = m.play(spec);
}

/// 样式变了就渐变过去。
pub trait Eased: Styled {
    /// 颜色变化渐变：悬停、按下、选中。
    fn eased(self) -> Self {
        self.transition_colors().duration(FAST).ease_out()
    }

    /// 连浓淡、缩放、阴影一起渐变。
    fn eased_all(self) -> Self {
        self.transition().duration(FAST).ease_out()
    }
}

impl<T: Styled> Eased for T {}
