//! 绳子的抖动：一根两头固定、有阻尼的弦，只算竖直方向偏离停稳形状多少（逻辑点）。
//! 沿绳的位置用「第几段」表示，0 是左边的木扣，`SEGMENTS` 是右边的。

pub const SEGMENTS: usize = 32;
/// 绷得多紧（决定波传得多快：一秒约 125 段，来回一趟半秒）、相邻两点相对抖动和整体抖动各耗散多快。
const TENSION: f32 = 15_600.0;
const RUB: f32 = 40.0;
const AIR: f32 = 5.0;

#[derive(Clone, Debug)]
pub struct Rope {
    off: [f32; SEGMENTS + 1],
    speed: [f32; SEGMENTS + 1],
}

impl Default for Rope {
    fn default() -> Self {
        Self { off: [0.0; SEGMENTS + 1], speed: [0.0; SEGMENTS + 1] }
    }
}

impl Rope {
    /// `dt` 不能超过约 5ms，否则发散（调用方按 1/480 秒走）。
    pub fn step(&mut self, dt: f32) {
        let bend = |v: &[f32; SEGMENTS + 1], i: usize| v[i - 1] + v[i + 1] - 2.0 * v[i];
        let mut push = [0.0; SEGMENTS + 1];
        for (i, p) in push.iter_mut().enumerate().take(SEGMENTS).skip(1) {
            *p = TENSION * bend(&self.off, i) + RUB * bend(&self.speed, i) - AIR * self.speed[i];
        }
        for i in 1..SEGMENTS {
            self.speed[i] += push[i] * dt;
            self.off[i] += self.speed[i] * dt;
        }
    }

    /// 在 `at` 处拨一下（点/秒，向下为正），带动左右各约两段。
    pub fn strike(&mut self, at: f32, speed: f32) {
        for (i, v) in self.speed.iter_mut().enumerate().take(SEGMENTS).skip(1) {
            let d = (i as f32 - at) / 1.6;
            *v += speed * (-d * d).exp();
        }
    }

    /// 木扣带着整根绳动了：绳子跟不上，留在后面一点。
    pub fn lag(&mut self, speed: f32) {
        self.speed[1..SEGMENTS].iter_mut().for_each(|v| *v -= speed);
    }

    /// 把 `at` 处按在 `to`（手拉着照片，照片拉着绳）：每走一步都要按一次，松手就从这里弹回去。
    pub fn hold(&mut self, at: f32, to: f32) {
        let at = at.clamp(1.0, SEGMENTS as f32 - 1.0);
        let i = (at as usize).min(SEGMENTS - 2);
        let near = at - i as f32;
        let (a, b) = (1.0 - near, near);
        let share = (to - self.at(at)) / (a * a + b * b);
        for (i, weight) in [(i, a), (i + 1, b)] {
            self.off[i] += share * weight;
            self.speed[i] = 0.0;
        }
        self.off[SEGMENTS] = 0.0;
    }

    /// `at` 处偏离多少。
    pub fn at(&self, at: f32) -> f32 {
        let at = at.clamp(0.0, SEGMENTS as f32);
        let i = (at as usize).min(SEGMENTS - 1);
        let t = at - i as f32;
        self.off[i] * (1.0 - t) + self.off[i + 1] * t
    }

    /// `at` 处的坡度：往右走一段，下降多少点。
    pub fn slope(&self, at: f32) -> f32 {
        self.at(at + 0.5) - self.at(at - 0.5)
    }

    /// 停了就归零：不留下看不见的抖动让画面一直刷新。`held`：手还拉着，绷着不动也算停。
    pub fn rest(&mut self, held: bool) -> bool {
        let quiet = self.speed.iter().all(|v| v.abs() < 0.6) && (held || self.off.iter().all(|v| v.abs() < 0.03));
        if quiet && !held {
            *self = Self::default();
        }
        quiet
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 1.0 / 480.0;

    #[test]
    fn a_struck_rope_waves_then_settles() {
        let mut rope = Rope::default();
        rope.strike(12.0, 560.0);
        let mut deepest: f32 = 0.0;
        for _ in 0..480 {
            rope.step(DT);
            deepest = deepest.max(rope.off.iter().fold(0.0, |a: f32, b| a.max(b.abs())));
        }
        assert!((3.0..14.0).contains(&deepest), "一眼看得见，又不至于甩飞：{deepest}");
        assert!(!rope.clone().rest(false), "一秒后还在轻轻晃");
        for _ in 0..480 * 3 {
            rope.step(DT);
        }
        assert!(rope.rest(false), "四秒内停下");
        assert_eq!(rope.at(12.3), 0.0);
    }

    #[test]
    fn a_held_rope_makes_a_tent_and_snaps_back() {
        let mut rope = Rope::default();
        for _ in 0..480 * 3 {
            rope.step(DT);
            rope.hold(10.4, 40.0);
        }
        assert!(rope.clone().rest(true) && !rope.clone().rest(false), "拉着不动就停住，也不会弹回去");
        assert!((rope.at(10.4) - 40.0).abs() < 0.5);
        // 两边都是直的：离得一半远，偏一半
        assert!((rope.at(5.2) - 20.0).abs() < 1.5, "{}", rope.at(5.2));
        assert!((rope.at(21.2) - 20.0).abs() < 1.5, "{}", rope.at(21.2));
        assert_eq!((rope.at(0.0), rope.at(SEGMENTS as f32)), (0.0, 0.0), "两头不动");
        let mut top: f32 = 0.0;
        for _ in 0..240 {
            rope.step(DT);
            top = top.min(rope.at(10.4));
        }
        assert!(top < -5.0, "松手弹过头：{top}");
    }

    #[test]
    fn hard_knocks_never_blow_up() {
        let mut rope = Rope::default();
        for i in 0..480 * 4 {
            if i % 40 == 0 {
                rope.strike((i % 37) as f32, 900.0);
                rope.lag(-300.0);
            }
            rope.step(DT);
            assert!(rope.off.iter().all(|v| v.is_finite() && v.abs() < 200.0));
        }
    }
}
