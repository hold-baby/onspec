//! 弹簧和几条缓动曲线。

/// 一根弹簧：位置和速度。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spring {
    pub x: f32,
    pub v: f32,
}

impl Spring {
    pub fn at(x: f32) -> Self {
        Self { x, v: 0.0 }
    }

    /// 朝 `to` 走 `dt` 秒：`pace` 是角频率（越大越快），`damping` 是阻尼比（1 不回弹，越小晃得越久）。
    pub fn pull(&mut self, to: f32, pace: f32, damping: f32, dt: f32) {
        self.v += ((to - self.x) * pace * pace - 2.0 * damping * pace * self.v) * dt;
        self.x += self.v * dt;
    }

    /// 差不到 `eps` 又几乎不动了就算到了：直接停在 `to`。
    pub fn rest(&mut self, to: f32, eps: f32) -> bool {
        let there = (self.x - to).abs() < eps && self.v.abs() < eps * 12.0;
        if there {
            *self = Self::at(to);
        }
        there
    }
}

pub fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

pub fn mix2(a: (f32, f32), b: (f32, f32), t: f32) -> (f32, f32) {
    (mix(a.0, b.0, t), mix(a.1, b.1, t))
}

/// `from` 到 `to` 之间从 0 平滑地升到 1。
pub fn ramp(v: f32, from: f32, to: f32) -> f32 {
    let t = ((v - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// 先冲过头再收回来（0→1，中途约 1.1）。
pub fn overshoot(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0) - 1.0;
    1.0 + t * t * (2.7 * t + 1.7)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn springs_arrive_and_stop() {
        for damping in [0.16, 0.6, 1.0] {
            let mut s = Spring::at(100.0);
            let mut steps = 0;
            while !s.rest(3.0, 0.02) {
                s.pull(3.0, 12.0, damping, 1.0 / 480.0);
                steps += 1;
                assert!(steps < 480 * 8 && s.x.is_finite(), "{damping}：{s:?}");
            }
            assert_eq!(s, Spring::at(3.0));
        }
    }

    #[test]
    fn curves_start_and_end_where_they_should() {
        assert_eq!((ramp(-1.0, 0.0, 2.0), ramp(1.0, 0.0, 2.0), ramp(9.0, 0.0, 2.0)), (0.0, 0.5, 1.0));
        assert!(overshoot(0.0).abs() < 1e-5 && (overshoot(1.0) - 1.0).abs() < 1e-5);
        assert!(overshoot(0.6) > 1.0);
    }
}
