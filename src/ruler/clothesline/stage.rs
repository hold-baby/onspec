//! 晾衣绳怎么动：绳子是一根有阻尼的弦，照片是夹在上面的摆，飞、落、放大、收放都由弹簧带着走。
//! 纯计算，坐标是全局逻辑点；屏幕每刷新一次走一步（`run_loop`），`frame` 给出该画成什么样。
//!
//! 停稳后的位置由 `layout` 定，这里只管怎么过去；都到位了（`settled`）就不再刷新，不耗电。

use std::f32::consts::{PI, TAU};

use super::LineHit;
use super::card::{Card, Print};
use super::layout::{HANG, LineLayout, MAGNIFY, ROPE_REACH, remove_button};
use super::rope::{Rope, SEGMENTS};
use super::spring::{Spring, mix, mix2, overshoot, ramp};
use crate::model::geom::Rect;
use crate::model::images::{Image, ImageId};
use crate::scene::line::{Badge, ClipPose, Knob, LineFrame, PhotoKey, PhotoPose, RemoveButton, Spark};

/// 模拟的步长（秒）：绳子上的波传得快，步子大了会发散。
const STEP: f32 = 1.0 / 480.0;
/// 两帧隔得再久也只当过了这么久（系统卡了一下、屏幕刚亮）。
const LONGEST: f32 = 0.05;

/// 放大波及光标两边多远。
const REACH: f32 = 165.0;
/// 藏起来时绳子往上收多少。
const RISE: f32 = 26.0;
/// 木扣平时、长成按钮时的直径。
const KNOB: f32 = 13.0;
const KNOB_GROWN: f32 = 26.0;

/// 刚按下截图：相纸从选区四周冒出来用多久；图到了之后亮多久再起飞。
const SNAP: f32 = 0.15;
const HOLD: f32 = 0.07;
const FLASH: f32 = 0.2;
const SHINE: f32 = 0.42;
/// 起飞时相纸在屏幕上的白边：上左右、下。
const MARGIN: f32 = 10.0;
const CHIN: f32 = 26.0;
/// 夹子从上面落下来咬住用多久。
const BITE: f32 = 0.12;
/// 火花亮多久。
const SPARK: f32 = 0.34;

/// 照片自然摆动的快慢（角频率）和阻尼：约 1.1 秒一个来回。
const SWING: f32 = 6.9;
const SWING_DAMPING: f32 = 0.19;
/// 夹子每秒快 1 点，照片每秒多甩几度。
const INERTIA: f32 = 0.085;
/// 再怎么甩也不超过这么多度。
const WILDEST: f32 = 21.0;
/// 拉到离绳子多远时夹子崩开；到了手里的照片多大、多久浮起来。
const POP: f32 = 44.0;
const HELD: f32 = 1.22;
const RAISE: f32 = 0.18;
/// 放到屏幕上：长到原大用多久；屏幕上的那份画出来以后，隔一两帧开始淡掉、淡多久。
const GROW: f32 = 0.38;
const HAND_OVER: f32 = 0.24;
const HAND_OVER_AFTER: f32 = 0.05;

/// 收起时从上往下数第几张：偏多少度、横向错开多少、扇形张开时再偏再错开多少。
const STACKED: [(f32, f32, f32, f32); 3] =
    [(-3.0, 0.0, -3.0, -1.0), (7.0, 2.0, 10.0, 11.0), (-9.0, -2.0, -11.0, -11.0)];

/// 光标这一刻在哪、能不能碰绳上的东西。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hand {
    pub at: (f32, f32),
    /// 空着手：没在拖别的，也没有框开着。
    pub free: bool,
    /// 正拖着整根绳。
    pub moving_line: bool,
}

/// 光标附近把照片放大、把两边推开。光标底下那一点不动，所以放大前后指着的是同一张。
#[derive(Clone, Copy, Debug)]
struct Lens {
    at: f32,
    /// 正中多放大几倍。
    gain: f32,
    /// 左右两边各让出几成：挨着屏幕边时少推一点，不推出去。
    room: (f32, f32),
}

impl Lens {
    /// 离光标 `d` 的地方被推开多远（放大一倍时）：近处撑开，`REACH` 以外整体平移。
    fn bulge(d: f32) -> f32 {
        let t = (d.abs() / REACH).min(1.0);
        (REACH * (t / 2.0 + (PI * t).sin() / TAU)).copysign(d)
    }

    fn map(&self, x: f32) -> f32 {
        let d = x - self.at;
        x + self.gain * Self::bulge(d) * if d < 0.0 { self.room.0 } else { self.room.1 }
    }
}

/// 整根绳这一刻的几何，算照片位置时共用。
#[derive(Clone, Copy, Debug)]
struct Span {
    mid: f32,
    left: f32,
    right: f32,
    top: f32,
    sag: f32,
    lens: Lens,
    /// 绳子短的时候抖得也小。
    slack: f32,
    fan: f32,
}

impl Span {
    /// 第几段。
    fn along(&self, x: f32) -> f32 {
        ((x - self.left) / (self.right - self.left).max(1.0)).clamp(0.0, 1.0) * SEGMENTS as f32
    }

    fn rest_y(&self, x: f32) -> f32 {
        let t = 2.0 * self.along(x) / SEGMENTS as f32 - 1.0;
        self.top + self.sag * (1.0 - t * t)
    }

    fn y(&self, rope: &Rope, x: f32) -> f32 {
        self.rest_y(x) + rope.at(self.along(x)) * self.slack
    }

    /// 绳子在 `x` 处的坡度（度，右边低为正）。
    fn slope(&self, rope: &Rope, x: f32) -> f32 {
        let run = (self.right - self.left).max(1.0) / SEGMENTS as f32;
        let t = 2.0 * self.along(x) / SEGMENTS as f32 - 1.0;
        let rest = -4.0 * self.sag * t / (self.right - self.left).max(1.0);
        (rest + rope.slope(self.along(x)) * self.slack / run).atan().to_degrees()
    }
}

/// 要去的样子：离绳子正中多远、缩放、歪多少、看不看得见、有没有夹子。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Aim {
    x: f32,
    size: f32,
    lean: f32,
    seen: f32,
    pegged: bool,
    /// 叠在收起的那一沓里。
    stacked: bool,
    /// 收起后悬停时：再横着错开多少、再歪多少。
    fan: (f32, f32),
}

/// 从屏幕上那块地方飞过来的途中。
#[derive(Clone, Debug)]
struct Flight {
    from: Rect,
    /// 起飞前先缩一点点：截整屏时相纸的白边才露得出来。
    tuck: f32,
    /// 相纸冒出来多久了、图到了多久、起飞多久、一共飞多久。
    age: f32,
    lit: Option<f32>,
    air: Option<f32>,
    secs: f32,
    at: (f32, f32),
    v: (f32, f32),
}

impl Flight {
    fn new(from: Rect, tuck: f32) -> Self {
        let at = (from.x + from.w / 2.0, from.y + from.h / 2.0);
        Self { from, tuck, age: 0.0, lit: None, air: None, secs: 0.5, at, v: (0.0, 0.0) }
    }

    fn progress(&self) -> f32 {
        self.air.map_or(0.0, |t| (t / self.secs).min(1.0))
    }

    /// 走到了路的几分之几：起步利落，到绳子跟前还带着速度。
    fn glide(t: f32) -> f32 {
        const START: f32 = 0.3;
        const END: f32 = 0.5;
        let (t2, t3) = (t * t, t * t * t);
        (t3 - 2.0 * t2 + t) * START + (3.0 * t2 - 2.0 * t3) + (t3 - t2) * END
    }

    /// 缩小走在前头：先收成一张小照片，再往绳上飞，不挡着屏幕。
    fn shrink(t: f32) -> f32 {
        1.0 - (1.0 - t).powf(2.3)
    }

    /// 从选区正中到 `to`（夹子的位置），最后一段总是从下往上。
    fn path(&self, t: f32, to: (f32, f32)) -> (f32, f32) {
        let from = (self.from.x + self.from.w / 2.0, self.from.y + self.from.h / 2.0);
        let far = (to.0 - from.0).hypot(to.1 - from.1);
        let below = (to.0, to.1 + (0.45 * far).clamp(90.0, 260.0));
        let aside = (from.0 + (to.0 - from.0) * 0.12, from.1 - 0.1 * far);
        let s = Self::glide(t);
        let (a, b, c) = (mix2(from, aside, s), mix2(aside, below, s), mix2(below, to, s));
        mix2(mix2(a, b, s), mix2(b, c, s), s)
    }
}

/// 手里拿着的一张。
#[derive(Clone, Copy, Debug)]
struct Grip {
    /// 捏在纸上哪里（宽、高的几分之几）。
    at: (f32, f32),
    /// 夹子崩开多久了；没崩开时拉着绳子走。
    free: Option<f32>,
}

#[derive(Clone, Debug)]
enum State {
    Hanging,
    Flying(Flight),
    Held(Grip),
}

/// 照片上的夹子。
#[derive(Clone, Copy, Debug)]
struct Peg {
    /// 0 张着悬在上面，1 咬住。
    on: f32,
    squash: Spring,
    seen: Spring,
}

/// 绳上的一张照片。
#[derive(Clone, Debug)]
struct Actor {
    id: ImageId,
    print: Print,
    /// 飞的时候画的原图。
    big: Option<Image>,
    aim: Aim,
    /// 还要等多久才动身：收放时一张接一张。
    wait: f32,
    x: Spring,
    size: Spring,
    seen: Spring,
    /// 离挂好的位置还差多少：刚落下、放回来的途中不为零。
    drop: (Spring, Spring),
    angle: Spring,
    pitch: Spring,
    twist: Spring,
    hover: Spring,
    peg: Peg,
    /// 刚截的、刚扔回来的：夹住时热闹一点。
    lively: bool,
    /// 一道高光正扫过照片（刚复制了它），扫了多久。
    glint: Option<f32>,
    state: State,
    /// 上一步夹子在哪、多快、绳子多斜。
    ride: Option<Ride>,
    /// 摆停时的角度、前后倾、左右倾。
    poise: (f32, f32, f32),
}

#[derive(Clone, Copy, Debug)]
struct Ride {
    at: (f32, f32),
    v: (f32, f32),
    slope: f32,
}

/// 夹住照片的地方，和此刻放大到几倍。
#[derive(Clone, Copy, Debug)]
struct Seat {
    x: f32,
    y: f32,
    scale: f32,
}

/// 离开了绳子的一张：正落下去，或正在长到原大。
#[derive(Clone, Debug)]
struct Loose {
    pose: PhotoPose,
    motion: Motion,
}

#[derive(Clone, Debug)]
enum Motion {
    Falling {
        v: (f32, f32),
        spin: f32,
        age: f32,
    },
    Growing {
        from: Box<PhotoPose>,
        to: Rect,
        age: f32,
        /// 屏幕上的那份已经画出来了：这份淡出了多久（负的是还在等）。
        leaving: Option<f32>,
    },
}

/// 崩飞的夹子。
#[derive(Clone, Copy, Debug)]
struct Stray {
    pose: ClipPose,
    v: (f32, f32),
    spin: f32,
    age: f32,
}

#[derive(Default)]
pub struct Stage {
    /// 系统开了「减弱动态效果」：不飞、不摆、不放大，直接就位。
    still: bool,
    /// 要的样子（全局坐标）和绳所在的屏；藏着时为 None，藏的途中按 `line` 画。
    shown_goal: bool,
    line: Option<LineLayout>,
    screen: Option<Rect>,
    mid: Spring,
    top: Spring,
    half: Spring,
    sag: Spring,
    shown: Spring,
    fold: Spring,
    rope: Rope,
    zoom: Spring,
    /// 放大的正中跟着光标的 x。
    focus: f32,
    want: Want,
    /// 木扣长成按钮、收起的那沓扇形张开、张数跳一下。
    near: Spring,
    fan: Spring,
    bump: Spring,
    hot: Option<LineHit>,
    actors: Vec<Actor>,
    loose: Vec<Loose>,
    strays: Vec<Stray>,
    sparks: Vec<((f32, f32), f32)>,
    /// 等着起飞的：照片一挂上就从这里出发。
    departures: Vec<(ImageId, Rect)>,
    hand: Option<Hand>,
    hand_v: (f32, f32),
    next: u64,
    /// 都停下了，画面不会再变。
    quiet: bool,
    /// 夹住、崩开了：给触控板一下反馈。
    pub tapped: bool,
}

/// 光标决定的几样东西要去哪。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Want {
    zoom: f32,
    near: f32,
    fan: f32,
    focus: f32,
}

/// 每张照片天生歪一点点，不会一排都笔直。
fn lean_of(id: ImageId) -> f32 {
    let h = id.0.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 40;
    let lean = 0.7 + 1.0 * (h & 0xFF) as f32 / 255.0;
    if h & 0x100 == 0 { lean } else { -lean }
}

/// 几分之几处：纸转了、放大了之后，离支点多远。
fn arm(card: Card, from: (f32, f32), to: (f32, f32), scale: f32, angle: f32) -> (f32, f32) {
    let (dx, dy) = ((to.0 - from.0) * card.paper.0 * scale, (to.1 - from.1) * card.paper.1 * scale);
    let (sin, cos) = angle.to_radians().sin_cos();
    (dx * cos - dy * sin, dx * sin + dy * cos)
}

const PIN: (f32, f32) = (0.5, 0.0);

impl Actor {
    fn new(id: ImageId, print: Print, aim: Aim, state: State) -> Self {
        Self {
            id,
            print,
            big: None,
            aim,
            wait: 0.0,
            x: Spring::at(aim.x),
            size: Spring::at(aim.size),
            seen: Spring::at(0.0),
            drop: Default::default(),
            angle: Spring::at(aim.lean),
            pitch: Spring::default(),
            twist: Spring::default(),
            hover: Spring::default(),
            peg: Peg { on: 0.0, squash: Spring::default(), seen: Spring::at(1.0) },
            lively: false,
            glint: None,
            state,
            ride: None,
            poise: (aim.lean, 0.0, 0.0),
        }
    }

    fn seat(&self, span: &Span, rope: &Rope) -> Seat {
        let middle = span.mid + self.x.x + span.fan * self.aim.fan.0;
        let half = self.print.card.paper.0 * self.size.x / 2.0;
        let (l, r) = (span.lens.map(middle - half), span.lens.map(middle + half));
        let x = (l + r) / 2.0;
        Seat { x, y: span.y(rope, x), scale: self.size.x * (r - l) / (2.0 * half).max(0.01) }
    }

    /// 没摆动时纸占的地方。
    fn rect(&self, seat: Seat) -> Rect {
        let (w, h) = (self.print.card.paper.0 * seat.scale, self.print.card.paper.1 * seat.scale);
        Rect::new(seat.x + self.drop.0.x - w / 2.0, seat.y + HANG + self.drop.1.x, w, h)
    }

    /// 不算光标底下的放大，要多大。绳子还拉着的那张保持拿起时的样子：自己缩小会把夹子扯开。
    fn want_size(&self) -> f32 {
        match self.state {
            State::Held(Grip { free: None, .. }) => self.size.x,
            State::Held(_) => HELD,
            State::Hanging | State::Flying(_) => self.aim.size,
        }
    }

    fn hanging(&self) -> bool {
        matches!(self.state, State::Hanging)
    }

    /// 能不能碰：挂稳了、图也有了。
    fn touchable(&self) -> bool {
        self.hanging() && self.print.picture.is_some() && self.aim.seen > 0.0 && self.drop.1.x.abs() < 40.0
    }

    fn step(
        &mut self,
        h: f32,
        span: &Span,
        rope: &mut Rope,
        hand: Option<&Hand>,
        hand_v: (f32, f32),
        notes: &mut Notes,
    ) {
        self.wait -= h;
        self.glint = self.glint.map(|t| t + h).filter(|t| *t < SHINE);
        if self.wait <= 0.0 {
            self.x.pull(self.aim.x, 13.0, 0.74, h);
            self.size.pull(self.want_size(), 15.0, 0.8, h);
            // 收起时先滑到最上面几张底下，再不见
            let there = (self.x.x - self.aim.x).abs() < 26.0;
            let on = |yes: bool| if yes || !there { 1.0 } else { 0.0 };
            let hidden = self.aim.seen <= 0.0 && !self.aim.stacked;
            self.seen.pull(if hidden { 0.0 } else { on(self.aim.seen > 0.0) }, 24.0, 1.0, h);
            self.peg.seen.pull(if hidden { 0.0 } else { on(self.aim.pegged) }, 26.0, 1.0, h);
        }
        self.peg.squash.pull(0.0, 34.0, 0.34, h);
        let seat = self.seat(span, rope);
        match self.state {
            State::Hanging => self.hang(h, seat, span, rope, hand, hand_v, notes),
            State::Flying(_) => self.fly(h, seat),
            State::Held(grip) => self.follow(h, grip, seat.x, span, rope, hand, hand_v, notes),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn hang(
        &mut self,
        h: f32,
        seat: Seat,
        span: &Span,
        rope: &mut Rope,
        hand: Option<&Hand>,
        hand_v: (f32, f32),
        notes: &mut Notes,
    ) {
        let biting = self.peg.on >= 1.0;
        let (pace, damping): (f32, f32) = if biting { (26.0, 0.85) } else { (19.0, 0.6) };
        if self.wait <= 0.0 {
            self.drop.0.pull(0.0, pace, damping.max(0.74), h);
            self.drop.1.pull(0.0, pace, damping, h);
        }
        let close = self.drop.0.x.abs() < 14.0 && self.drop.1.x.abs() < 16.0;
        if !biting && close && self.wait <= 0.0 && self.aim.seen > 0.0 {
            self.peg.on += h / BITE;
            if self.peg.on >= 1.0 {
                self.peg.on = 1.0;
                self.bite(seat, span, rope, notes);
            }
        }

        // 夹子带着纸走，纸跟不上：横着加速时往后甩，绳子一颠纸就扑一下
        let at = (seat.x + self.drop.0.x, seat.y + self.drop.1.x);
        let slope = span.slope(rope, seat.x);
        if let Some(last) = self.ride {
            let v = ((at.0 - last.at.0) / h, (at.1 - last.at.1) / h);
            // 正看着的、叠着的少甩一点
            let give = INERTIA * (1.0 - 0.65 * self.hover.x.clamp(0.0, 1.0)) * if self.aim.stacked { 0.6 } else { 1.0 };
            self.angle.v += give * (v.0 - last.v.0).clamp(-90.0, 90.0);
            self.pitch.v += 0.11 * (v.1 - last.v.1).clamp(-90.0, 90.0);
            self.angle.x += 0.3 * (slope - last.slope).clamp(-3.0, 3.0);
            self.ride = Some(Ride { at, v, slope });
        } else {
            self.ride = Some(Ride { at, v: (0.0, 0.0), slope });
        }

        let mut damping = mix(SWING_DAMPING, 0.6, self.hover.x.clamp(0.0, 1.0));
        let (mut pitch, mut twist) = (0.0, 0.0);
        if let Some(hand) = hand.filter(|h| h.free) {
            let r = self.rect(seat);
            if r.contains(hand.at) {
                let (u, v) = ((hand.at.0 - r.x) / r.w, (hand.at.1 - r.y) / r.h);
                // 光标扫过去把纸拨动；停下来看时，纸面朝光标微微倾着
                self.angle.v -= 0.2 * hand_v.0.clamp(-1500.0, 1500.0) * v * h;
                damping += 0.1;
                twist = 9.0 * (u - 0.5) * self.hover.x;
                pitch = -8.0 * (v - 0.5) * self.hover.x;
            }
        }
        let lean = mix(self.aim.lean + span.fan * self.aim.fan.1, 0.0, self.hover.x) + slope * 0.35;
        self.poise = (lean, pitch, twist);
        self.angle.pull(lean, SWING, damping, h);
        // 越接近极限越推不动，不会一下撞停
        let strain = (self.angle.x / WILDEST).abs().min(1.2).powi(4);
        self.angle.v = self.angle.v.clamp(-260.0, 260.0) * (1.0 - 9.0 * strain * h);
        self.pitch.pull(pitch, 8.2, damping + 0.08, h);
        self.pitch.x = self.pitch.x.clamp(-32.0, 32.0);
        self.twist.pull(twist, 9.4, damping + 0.06, h);
        self.twist.x = self.twist.x.clamp(-36.0, 36.0);
    }

    /// 夹子咬住：绳子一沉，照片晃开。
    fn bite(&mut self, seat: Seat, span: &Span, rope: &mut Rope, notes: &mut Notes) {
        self.peg.squash.v = 9.0;
        let away = if seat.x < span.mid { 1.0 } else { -1.0 };
        if self.lively {
            rope.strike(span.along(seat.x), 520.0);
            self.angle.v += away * 52.0;
            self.twist.v += away * 110.0;
            notes.sparks.push((seat.x, seat.y));
            notes.tapped = true;
        } else {
            rope.strike(span.along(seat.x), 230.0);
            self.angle.v += away * 24.0;
        }
        self.lively = false;
    }

    fn fly(&mut self, h: f32, seat: Seat) {
        let ready = self.big.is_some() || self.print.picture.is_some();
        let State::Flying(f) = &mut self.state else { return };
        self.seen.x = if self.aim.seen > 0.0 { 1.0 } else { self.seen.x };
        f.age += h;
        if ready {
            f.lit = Some(f.lit.unwrap_or(0.0) + h);
        }
        let to = (seat.x, seat.y + HANG);
        match &mut f.air {
            None if f.age >= SNAP && f.lit.is_some_and(|t| t >= HOLD) => {
                f.air = Some(0.0);
                f.secs = (0.36 + (to.0 - f.at.0).hypot(to.1 - f.at.1) / 3400.0).clamp(0.44, 0.68);
            }
            None => {}
            Some(t) => *t += h,
        }
        if f.air.is_none() {
            return;
        }
        let t = f.progress();
        let at = f.path(t, to);
        let v = ((at.0 - f.at.0) / h, (at.1 - f.at.1) / h);
        (f.at, f.v) = (at, v);
        // 往哪边飞就往哪边倾，快到时放平
        let calm = 1.0 - ramp(t, 0.7, 1.0);
        self.angle.pull((v.0 * 0.011).clamp(-15.0, 15.0) * calm, 17.0, 0.75, h);
        self.pitch.pull((-v.1 * 0.017).clamp(-10.0, 26.0) * calm, 17.0, 0.8, h);
        self.twist.pull((v.0 * 0.012).clamp(-18.0, 18.0) * calm, 15.0, 0.8, h);
        if t >= 1.0 {
            self.land(v);
        }
    }

    /// 到了绳上：带着余速往上冲一点，夹子跟着落下来。
    fn land(&mut self, v: (f32, f32)) {
        self.state = State::Hanging;
        self.big = None;
        self.ride = None;
        self.peg.on = 0.0;
        self.lively = true;
        self.drop =
            (Spring { x: 0.0, v: v.0.clamp(-260.0, 260.0) * 0.5 }, Spring { x: 0.0, v: v.1.clamp(-430.0, 200.0) });
    }

    #[allow(clippy::too_many_arguments)]
    fn follow(
        &mut self,
        h: f32,
        grip: Grip,
        seat: f32,
        span: &Span,
        rope: &mut Rope,
        hand: Option<&Hand>,
        hand_v: (f32, f32),
        notes: &mut Notes,
    ) {
        let Some(hand) = hand else { return };
        // 往哪边拖就往哪边甩，手停下就垂直
        self.angle.pull((hand_v.0 * 0.014).clamp(-20.0, 20.0), 13.0, 0.5, h);
        self.pitch.pull((-hand_v.1 * 0.010).clamp(-14.0, 14.0), 13.0, 0.6, h);
        self.twist.pull((hand_v.0 * 0.008).clamp(-14.0, 14.0), 13.0, 0.6, h);
        self.poise = Default::default();
        self.ride = None;
        if let Some(t) = grip.free {
            self.state = State::Held(Grip { free: Some(t + h), ..grip });
            return;
        }
        let top = self.held_top(grip, hand.at);
        let pulled = top.1 - span.rest_y(top.0);
        let aside = (top.0 - seat).abs();
        let inside = span.left + 8.0 < top.0 && top.0 < span.right - 8.0;
        if pulled.abs() > POP || aside > 2.0 * POP || !inside {
            self.state = State::Held(Grip { free: Some(0.0), ..grip });
            self.peg.on = 0.0;
            let side = if hand_v.0 < 0.0 { 1.0 } else { -1.0 };
            notes.strays.push(Stray {
                pose: ClipPose {
                    at: top,
                    angle: 0.0,
                    scale: (1.0, 1.0),
                    alpha: 1.0,
                    paint: self.print.paint,
                    above: 0,
                },
                v: (side * 130.0, -300.0),
                spin: side * 620.0,
                age: 0.0,
            });
            notes.tapped = true;
            return;
        }
        rope.hold(span.along(top.0), pulled / span.slack);
    }

    /// 手在 `hand` 时，夹子夹着的地方在哪。
    fn held_top(&self, grip: Grip, hand: (f32, f32)) -> (f32, f32) {
        let pin = arm(self.print.card, grip.at, PIN, self.size.x, self.angle.x);
        (hand.0 + pin.0, hand.1 + pin.1 - HANG)
    }

    fn settled(&mut self, hovered: bool) -> bool {
        let there = [
            self.x.rest(self.aim.x, 0.05),
            self.size.rest(self.want_size(), 0.002),
            self.seen.rest(self.aim.seen, 0.004),
            self.peg.seen.rest(if self.aim.pegged { 1.0 } else { 0.0 }, 0.004),
            self.peg.squash.rest(0.0, 0.004),
            self.hover.rest(if hovered { 1.0 } else { 0.0 }, 0.004),
            self.drop.0.rest(0.0, 0.04),
            self.drop.1.rest(0.0, 0.04),
            // 差这么一点在屏幕上不到半个像素：看不出还在晃，就不接着刷新了
            self.angle.rest(self.poise.0, 0.1),
            self.pitch.rest(self.poise.1, 0.25),
            self.twist.rest(self.poise.2, 0.25),
        ];
        let placed = match self.state {
            State::Hanging => self.wait <= 0.0 && (self.peg.on >= 1.0 || self.aim.seen <= 0.0),
            State::Flying(_) => false,
            State::Held(grip) => grip.free.is_none_or(|t| t >= RAISE),
        };
        placed && self.glint.is_none() && there.iter().all(|t| *t)
    }
}

/// 一步里发生的事，走完再处理。
#[derive(Default)]
struct Notes {
    sparks: Vec<(f32, f32)>,
    strays: Vec<Stray>,
    tapped: bool,
}

impl Aim {
    fn of(line: &LineLayout, id: ImageId) -> Self {
        let Some(i) = line.photos.iter().position(|h| h.id == id) else {
            // 屏太窄挂不下的旧照片：停在绳子左头，看不见
            return Self { x: -line.half, size: 1.0, ..Self::default() };
        };
        let hung = line.photos[i];
        if !line.folded {
            let x = hung.rect.x + hung.rect.w / 2.0 - line.at.0;
            let lean = lean_of(id);
            return Self { x, size: hung.scale, lean, seen: 1.0, pegged: true, ..Self::default() };
        }
        let rank = line.photos.len() - 1 - i;
        let (lean, x, fan_lean, fan_x) = STACKED[rank.min(STACKED.len() - 1)];
        let seen = if rank < STACKED.len() { 1.0 } else { 0.0 };
        Self { x, size: hung.scale, lean, seen, pegged: rank == 0, stacked: true, fan: (fan_x, fan_lean) }
    }

    /// 整根绳藏起来了：照片、夹子就地淡掉，飞着的也是。
    fn gone(self) -> Self {
        Self { seen: 0.0, pegged: false, stacked: false, ..self }
    }
}

impl Stage {
    pub fn set_still(&mut self, still: bool) {
        self.still = still;
    }

    /// 要的样子：绳在哪（全局坐标；None 是藏着）、绳所在的屏、挂着哪几张（从旧到新）。每帧、每个 tick 都可以调。
    pub fn sync<'a>(&mut self, line: Option<(LineLayout, Rect)>, prints: impl Iterator<Item = (ImageId, &'a Print)>) {
        let showing = line.is_some();
        if showing != self.shown_goal {
            self.quiet = false;
        }
        let mut dealt = false;
        if let Some((line, screen)) = line {
            let hidden = !self.shown_goal && self.shown.x < 0.05;
            let moving = self.hand.is_some_and(|h| h.moving_line);
            let elsewhere = self.screen != Some(screen) && !moving;
            if self.line.is_none() || hidden || elsewhere {
                // 从藏着到出现、换到了另一块屏：直接在那里放下来，不从老地方飞过去
                self.mid = Spring::at(line.at.0);
                self.top = Spring::at(line.at.1);
                self.half = Spring::at(line.half);
                self.sag = Spring::at(line.sag);
                self.fold = Spring::at(if line.folded { 1.0 } else { 0.0 });
                self.shown = Spring::at(0.0);
                self.rope = Rope::default();
                self.rope.lag(-150.0);
                self.quiet = false;
                for a in self.actors.iter_mut().filter(|a| a.hanging()) {
                    a.aim = Aim::of(&line, a.id);
                    (a.x, a.size) = (Spring::at(a.aim.x), Spring::at(a.aim.size));
                    (a.angle, a.pitch, a.twist) = (Spring::at(a.aim.lean), Spring::default(), Spring::default());
                    a.ride = None;
                }
            }
            dealt = self.line.as_ref().is_some_and(|old| old.folded != line.folded);
            if self.line.as_ref() != Some(&line) {
                self.quiet = false;
            }
            (self.line, self.screen) = (Some(line), Some(screen));
        }
        self.shown_goal = showing;
        let Some(line) = self.line.clone() else { return };

        let mut old = std::mem::take(&mut self.actors);
        let mut fresh = 0;
        for (id, print) in prints {
            let aim = Aim::of(&line, id);
            let aim = if showing { aim } else { aim.gone() };
            if let Some(i) = old.iter().position(|a| a.id == id) {
                let mut a = old.remove(i);
                if a.print != *print {
                    a.print = print.clone();
                    self.quiet = false;
                }
                if a.aim != aim {
                    if dealt {
                        // 收起时远的先动，展开时先发远的：都是一张接一张
                        a.wait = 0.05 * (1.0 - (aim.x - a.aim.x).abs() / line.half.max(a.aim.x.abs()).max(1.0));
                    }
                    if a.aim.stacked && !aim.stacked && aim.seen > 0.0 {
                        // 原来压在最底下看不见的：从那一沓下面抽出来，不是凭空变出来
                        (a.seen, a.peg.seen) = (Spring::at(1.0), Spring::at(1.0));
                    }
                    a.aim = aim;
                    self.quiet = false;
                }
                self.actors.push(a);
                continue;
            }
            self.quiet = false;
            let leaving = self.departures.iter().position(|(d, _)| *d == id).map(|i| self.departures.remove(i).1);
            let mut a = Actor::new(id, print.clone(), aim, State::Hanging);
            match leaving {
                Some(from) if !self.still && showing => {
                    // 几乎占满整块屏时先缩进来一点，白边才看得见
                    let full = self.screen.is_some_and(|s| from.w > 0.86 * s.w && from.h > 0.8 * s.h);
                    a.state = State::Flying(Flight::new(from, if full { 0.93 } else { 1.0 }));
                    a.angle = Spring::default();
                    self.bump.v += 7.0;
                }
                _ if self.still => a.peg.on = 1.0,
                _ => {
                    // 一张接一张从上面夹上去
                    a.drop.1 = Spring::at(-44.0);
                    a.wait = 0.1 + 0.055 * fresh as f32;
                    fresh += 1;
                }
            }
            self.actors.push(a);
        }
        self.departures.clear();
    }

    /// 接下来挂上的 `id` 从屏幕上的 `from`（全局）飞过来。
    pub fn take_off(&mut self, id: ImageId, from: Rect) {
        self.departures.push((id, from));
        self.quiet = false;
    }

    /// 原图到了：飞的途中画它。
    pub fn expose(&mut self, id: ImageId, big: Image) {
        if let Some(a) = self.actors.iter_mut().find(|a| a.id == id && !a.hanging()) {
            a.big = Some(big);
            self.quiet = false;
        }
    }

    fn span(&self) -> Span {
        let (left, right) = (self.mid.x - self.half.x.max(8.0), self.mid.x + self.half.x.max(8.0));
        let mut lens = Lens { at: self.focus, gain: (MAGNIFY - 1.0) * self.zoom.x.max(0.0), room: (1.0, 1.0) };
        if let Some(s) = self.screen.filter(|_| lens.gain > 0.0) {
            let edge = KNOB_GROWN / 2.0 + 5.0;
            // 往两边推出去的不能超过屏幕边还剩的地方
            let share = |end: f32, room: f32| {
                let push = lens.gain * Lens::bulge(end - lens.at).abs();
                if push > 0.01 { (room.max(0.0) / push).min(1.0) } else { 1.0 }
            };
            lens.room = (share(left, left - s.x - edge), share(right, s.x + s.w - edge - right));
        }
        Span {
            mid: self.mid.x,
            left: lens.map(left),
            right: lens.map(right),
            top: self.top.x - (1.0 - self.shown.x) * RISE,
            sag: self.sag.x,
            lens,
            slack: ((right - left) / 420.0).clamp(0.18, 1.0),
            fan: self.fan.x,
        }
    }

    fn knob_rect(span: &Span) -> Rect {
        Rect::new(span.right - 14.0, span.top - 14.0, 28.0, 28.0)
    }

    /// `at` 处是绳上的什么；飞着的、拿在手里的、还没挂稳的不算。
    pub fn hit(&self, at: (f32, f32)) -> Option<LineHit> {
        let line = self.line.as_ref().filter(|_| self.shown_goal)?;
        if line.folded {
            return line.button().contains(at).then_some(LineHit::Fold);
        }
        let span = self.span();
        if Self::knob_rect(&span).contains(at) {
            return Some(LineHit::Fold);
        }
        // 已经指着的那张优先：两张挨得近时不来回跳
        let pointed = self.pointed();
        let first = self.actors.iter().filter(|a| Some(a.id) == pointed);
        for a in first.chain(self.actors.iter().rev().filter(|a| Some(a.id) != pointed)).filter(|a| a.touchable()) {
            let r = a.rect(a.seat(&span, &self.rope));
            if r.contains(at) {
                let remove = remove_button(r).contains(at);
                return Some(if remove { LineHit::Remove(a.id) } else { LineHit::Photo(a.id) });
            }
        }
        let on = span.left <= at.0 && at.0 <= span.right && (span.y(&self.rope, at.0) - at.1).abs() <= ROPE_REACH;
        on.then_some(LineHit::Rope)
    }

    fn pointed(&self) -> Option<ImageId> {
        match self.hot {
            Some(LineHit::Photo(id) | LineHit::Remove(id)) => Some(id),
            _ => None,
        }
    }

    /// 光标在绳子和照片下沿之间：要不要放大。按放大前的位置比，边界不会跟着放大跑。
    fn in_strip(&self, line: &LineLayout, (x, y): (f32, f32)) -> bool {
        if x < line.left() - 14.0 || x > line.right() + 14.0 {
            return false;
        }
        let (span, loose) = (self.span(), if self.zoom.x > 0.3 { 6.0 } else { 0.0 });
        let away = |a: &Actor| (self.mid.x + a.x.x - x).abs() - a.print.card.paper.0 / 2.0;
        let nearest = self.actors.iter().filter(|a| a.touchable()).min_by(|a, b| away(a).total_cmp(&away(b)));
        let Some(a) = nearest else { return false };
        let below = if away(a) <= 8.0 + loose {
            HANG + a.print.card.paper.1 * a.seat(&span, &self.rope).scale + 4.0 + loose
        } else {
            14.0
        };
        let rope = span.y(&self.rope, x);
        (rope - 14.0..=rope + below).contains(&y)
    }

    /// 停着的画面会不会因为光标到了 `hand` 而变。
    pub fn stirs(&self, hand: Option<Hand>) -> bool {
        if !self.quiet {
            return true;
        }
        if hand == self.hand {
            return false;
        }
        let near = |hand: Option<Hand>| {
            hand.is_some_and(|h| self.line.as_ref().is_some_and(|l| self.shown_goal && l.near(h.at)))
        };
        self.holding()
            || near(hand)
            || (near(self.hand) && self.want != Want { focus: self.want.focus, ..Want::default() })
    }

    /// 手里拿着一张（不管夹子崩没崩开）。
    fn holding(&self) -> bool {
        self.actors.iter().any(|a| matches!(a.state, State::Held(_)))
    }

    /// 走 `dt` 秒。
    pub fn step(&mut self, dt: f32, hand: Option<Hand>) {
        let dt = dt.clamp(0.0, LONGEST);
        self.feel(dt, hand);
        self.steer();
        if self.still {
            self.jump();
            return;
        }
        let steps = (dt / STEP).ceil().max(1.0);
        for _ in 0..steps as usize {
            self.substep(dt / steps);
        }
        self.sweep();
        self.quiet = self.rest();
    }

    /// 光标走到哪、多快；飞快划过绳子时拨它一下。
    fn feel(&mut self, dt: f32, hand: Option<Hand>) {
        let mut v = (0.0, 0.0);
        if let (Some(a), Some(b)) = (self.hand, hand)
            && dt > 0.0
        {
            v = ((b.at.0 - a.at.0) / dt, (b.at.1 - a.at.1) / dt);
            let span = self.span();
            let side = |at: (f32, f32)| at.1 - span.y(&self.rope, at.0);
            let across = side(a.at) * side(b.at) < 0.0 && span.left < b.at.0 && b.at.0 < span.right;
            if across && b.free && !b.moving_line && self.shown_goal && v.1.abs() > 150.0 {
                self.rope.strike(span.along(b.at.0), (v.1 * 0.24).clamp(-260.0, 260.0));
            }
        }
        self.hand_v = mix2(self.hand_v, v, 1.0 - (-dt / 0.028).exp());
        self.hand = hand;
    }

    fn steer(&mut self) {
        let free = self.hand.filter(|h| h.free && !self.holding() && !h.moving_line);
        self.hot = free.and_then(|h| self.hit(h.at));
        let mut want = Want { focus: self.want.focus, ..Want::default() };
        if let Some(line) = self.line.as_ref().filter(|_| self.shown_goal) {
            let moving = self.hand.is_some_and(|h| h.moving_line);
            if line.folded {
                want.fan = if self.hot == Some(LineHit::Fold) { 1.0 } else { 0.0 };
            } else {
                want.near = if moving || free.is_some_and(|h| line.near(h.at)) { 1.0 } else { 0.0 };
                if let Some(h) = free.filter(|h| self.in_strip(line, h.at)) {
                    (want.zoom, want.focus) = (1.0, h.at.0);
                    if self.zoom.x < 0.02 {
                        self.focus = h.at.0;
                    }
                }
            }
        }
        self.want = want;
    }

    fn substep(&mut self, h: f32) {
        if let Some(line) = &self.line {
            let moving = self.hand.is_some_and(|h| h.moving_line);
            // 拖着整根绳时木扣要跟手，照片自己会落在后面
            let (pace, damping) = if moving { (62.0, 1.0) } else { (16.0, 0.82) };
            let before = self.top.v;
            self.mid.pull(line.at.0, pace, damping, h);
            self.top.pull(line.at.1, pace, damping, h);
            self.half.pull(line.half, 13.5, 0.78, h);
            self.sag.pull(line.sag, 12.0, 0.8, h);
            self.fold.pull(if line.folded { 1.0 } else { 0.0 }, 14.0, 0.95, h);
            self.rope.lag((self.top.v - before).clamp(-120.0, 120.0) * 0.5);
        }
        if self.shown_goal {
            self.shown.pull(1.0, 17.0, 0.7, h);
        } else {
            self.shown.pull(0.0, 26.0, 1.0, h);
        }
        self.zoom.pull(self.want.zoom, 15.0, 0.95, h);
        self.near.pull(self.want.near, 18.0, 0.7, h);
        self.fan.pull(self.want.fan, 17.0, 0.6, h);
        self.bump.pull(0.0, 20.0, 0.32, h);
        self.focus += (self.want.focus - self.focus) * (1.0 - (-h / 0.016).exp());
        self.rope.step(h);

        let (span, hovered) = (self.span(), self.pointed());
        let mut notes = Notes::default();
        for a in &mut self.actors {
            a.hover.pull(if hovered == Some(a.id) { 1.0 } else { 0.0 }, 16.0, 0.9, h);
            a.step(h, &span, &mut self.rope, self.hand.as_ref(), self.hand_v, &mut notes);
        }
        self.sparks.iter_mut().for_each(|s| s.1 += h);
        self.sparks.extend(notes.sparks.into_iter().map(|at| (at, 0.0)));
        self.strays.append(&mut notes.strays);
        self.tapped |= notes.tapped;
        for s in &mut self.strays {
            s.age += h;
            s.v.1 += 1900.0 * h;
            s.pose.at = (s.pose.at.0 + s.v.0 * h, s.pose.at.1 + s.v.1 * h);
            s.pose.angle += s.spin * h;
            s.pose.alpha = 1.0 - ramp(s.age, 0.2, 0.5);
        }
        self.loose.iter_mut().for_each(|l| l.step(h));
    }

    /// 走完一帧：放完的收掉。
    fn sweep(&mut self) {
        self.sparks.retain(|s| s.1 < SPARK);
        self.strays.retain(|s| s.age < 0.5);
        self.loose.retain(|l| l.pose.alpha > 0.0);
    }

    fn rest(&mut self) -> bool {
        let (hovered, holding, want) = (self.pointed(), self.holding(), self.want);
        let idle = self.loose.is_empty() && self.strays.is_empty() && self.sparks.is_empty();
        let Some(line) = &self.line else { return idle };
        if !self.shown_goal && self.shown.rest(0.0, 0.004) {
            // 已经看不见了：剩下的晃动不用算完，再出现时从头来
            return idle;
        }
        let there = [
            self.mid.rest(line.at.0, 0.04),
            self.top.rest(line.at.1, 0.04),
            self.half.rest(line.half, 0.04),
            self.sag.rest(line.sag, 0.04),
            self.shown.rest(if self.shown_goal { 1.0 } else { 0.0 }, 0.004),
            self.fold.rest(if line.folded { 1.0 } else { 0.0 }, 0.004),
            self.zoom.rest(want.zoom, 0.004),
            self.near.rest(want.near, 0.004),
            self.fan.rest(want.fan, 0.004),
            self.bump.rest(0.0, 0.004),
            self.rope.rest(holding),
            (self.focus - want.focus).abs() < 0.05,
            // 手一停，拿着的照片还要荡回垂直
            !holding || self.hand_v.0.hypot(self.hand_v.1) < 2.0,
        ];
        let mut quiet = there.iter().all(|t| *t);
        for a in &mut self.actors {
            quiet &= a.settled(hovered == Some(a.id));
        }
        quiet && idle
    }

    /// 不要动画：全部直接到位；拿在手里的仍然跟着光标。
    fn jump(&mut self) {
        let one = |on: bool| Spring::at(if on { 1.0 } else { 0.0 });
        if let Some(line) = &self.line {
            (self.mid, self.top) = (Spring::at(line.at.0), Spring::at(line.at.1));
            (self.half, self.sag) = (Spring::at(line.half), Spring::at(line.sag));
            self.fold = one(line.folded);
        }
        self.shown = one(self.shown_goal);
        (self.zoom, self.fan, self.bump) = Default::default();
        self.near = Spring::at(self.want.near);
        self.rope = Rope::default();
        self.loose.clear();
        self.strays.clear();
        self.sparks.clear();
        let hovered = self.pointed();
        for a in &mut self.actors {
            (a.x, a.size, a.seen) = (Spring::at(a.aim.x), Spring::at(a.aim.size), Spring::at(a.aim.seen));
            (a.angle, a.pitch, a.twist) = (Spring::at(a.aim.lean), Spring::default(), Spring::default());
            a.hover = one(hovered == Some(a.id));
            a.drop = Default::default();
            a.wait = 0.0;
            a.peg = Peg { on: 1.0, squash: Spring::default(), seen: one(a.aim.pegged) };
            match &mut a.state {
                State::Flying(_) => a.state = State::Hanging,
                State::Held(grip) => {
                    grip.free = Some(RAISE);
                    (a.angle, a.size) = (Spring::default(), Spring::at(HELD));
                }
                State::Hanging => {}
            }
        }
        self.quiet = true;
    }

    /// 从绳上拿起 `id`，捏着 `at` 那一点。
    pub fn pick_up(&mut self, id: ImageId, at: (f32, f32)) {
        let span = self.span();
        let rope = &self.rope;
        if let Some(a) = self.actors.iter_mut().find(|a| a.id == id) {
            let seat = a.seat(&span, rope);
            let r = a.rect(seat);
            let part = |v: f32, from: f32, long: f32| ((v - from) / long.max(1.0)).clamp(0.0, 1.0);
            a.state = State::Held(Grip { at: (part(at.0, r.x, r.w), part(at.1, r.y, r.h)), free: None });
            // 拿起来的那一刻多大就多大，不跟着别的照片缩回去
            a.size = Spring::at(seat.scale);
            (a.drop, a.wait) = Default::default();
            self.quiet = false;
        }
    }

    /// 松手放回绳上：从手里的位置荡回去，再夹住。
    pub fn put_back(&mut self, id: ImageId) {
        let (span, hand, v) = (self.span(), self.hand, self.hand_v);
        let Some(a) = self.actors.iter_mut().find(|a| a.id == id) else { return };
        let State::Held(grip) = a.state else { return };
        let seat = a.seat(&span, &self.rope);
        if let Some(hand) = hand {
            let top = a.held_top(grip, hand.at);
            let from = (top.0 - seat.x, top.1 - seat.y);
            a.drop = (Spring { x: from.0, v: v.0 * 0.5 }, Spring { x: from.1, v: v.1 * 0.5 });
        }
        // 从手里的大小接着变
        a.size.x *= a.size.x / seat.scale;
        a.state = State::Hanging;
        a.lively = grip.free.is_some();
        a.peg.on = if a.lively { 0.0 } else { 1.0 };
        a.ride = None;
        self.quiet = false;
    }

    /// 手里的这张还夹在绳上（只是把绳子拉长了）。
    pub fn clipped(&self, id: ImageId) -> bool {
        self.actors.iter().any(|a| a.id == id && matches!(a.state, State::Held(Grip { free: None, .. })))
    }

    /// 一道高光扫过 `id`，轻轻晃一下：复制好了。
    pub fn glint(&mut self, id: ImageId) {
        if let Some(a) = self.actors.iter_mut().find(|a| a.id == id && !self.still) {
            a.glint = Some(0.0);
            a.pitch.v += 90.0;
            self.quiet = false;
        }
    }

    /// 从绳上（或手里）的这张变出一份，长到屏幕上的 `to`；返回它的编号，屏幕上画出来以后用 `hand_over` 交接。
    /// 拿在手里的那张交出去了，绳上重新夹一张。
    pub fn place(&mut self, id: ImageId, to: Rect) -> Option<u64> {
        if self.still {
            self.put_back(id);
            return None;
        }
        let from = self.pose_of(id)?;
        let key = self.fresh();
        let mut from = PhotoPose { key: PhotoKey::Loose(key), remove: None, ..from };
        from.caption_alpha = 0.0;
        let motion = Motion::Growing { from: Box::new(from.clone()), to, age: 0.0, leaving: None };
        self.loose.push(Loose { pose: from, motion });
        let a = self.actors.iter_mut().find(|a| a.id == id)?;
        if matches!(a.state, State::Held(_)) {
            a.state = State::Hanging;
            (a.seen, a.size) = (Spring::at(0.0), Spring::at(a.aim.size));
            a.drop = (Spring::default(), Spring::at(-40.0));
            (a.peg.on, a.wait, a.ride) = (0.0, 0.16, None);
            (a.angle, a.pitch, a.twist) = (Spring::at(a.aim.lean), Spring::default(), Spring::default());
        } else {
            // 撕走了一份：纸扑一下
            a.pitch.v -= 170.0;
        }
        self.quiet = false;
        Some(key)
    }

    /// 长到原大了（或者已经没有它了）。
    pub fn grown(&self, key: u64) -> bool {
        self.loose
            .iter()
            .find(|l| l.pose.key == PhotoKey::Loose(key))
            .is_none_or(|l| matches!(&l.motion, Motion::Growing { age, .. } if *age >= GROW))
    }

    fn growing(&mut self, key: u64) -> Option<&mut Loose> {
        self.quiet = false;
        self.loose.iter_mut().find(|l| l.pose.key == PhotoKey::Loose(key))
    }

    /// 屏幕上那份的原图和真正的位置定下来了（和别的钉图错开了一点）：换成清楚的，往那里长。
    pub fn aim_copy(&mut self, key: u64, at: Rect, picture: &Image) {
        let Some(l) = self.growing(key) else { return };
        if let Motion::Growing { from, to, .. } = &mut l.motion {
            *to = at;
            from.picture = Some(picture.clone());
        }
    }

    /// 屏幕上的那份画出来了：这份慢慢淡掉。它一直不透明，所以看起来是照片化进了屏幕，不会闪。
    pub fn hand_over(&mut self, key: u64) {
        let Some(l) = self.growing(key) else { return };
        if let Motion::Growing { leaving, .. } = &mut l.motion {
            leaving.get_or_insert(-HAND_OVER_AFTER);
        }
    }

    /// 摘掉（或挤掉）`id`：夹子松开，照片掉下去。之后模型里就没有它了。
    pub fn fall(&mut self, id: ImageId) {
        let pose = self.pose_of(id);
        let span = self.span();
        let Some(i) = self.actors.iter().position(|a| a.id == id) else { return };
        let a = self.actors.remove(i);
        self.quiet = false;
        let Some(mut pose) = pose.filter(|p| !self.still && self.shown.x > 0.3 && p.alpha > 0.1) else { return };
        let seat = a.seat(&span, &self.rope);
        let side = if self.next.is_multiple_of(2) { 1.0 } else { -1.0 };
        if a.peg.on > 0.3 && a.peg.seen.x > 0.5 {
            let clip = ClipPose {
                at: (seat.x, seat.y),
                angle: 0.0,
                scale: (1.0, 1.0),
                alpha: 1.0,
                paint: a.print.paint,
                above: 0,
            };
            self.strays.push(Stray { pose: clip, v: (-side * 60.0, -260.0), spin: -side * 420.0, age: 0.0 });
            self.rope.strike(span.along(seat.x), -330.0);
        }
        pose.key = PhotoKey::Loose(self.fresh());
        pose.remove = None;
        pose.caption_alpha = 0.0;
        let v = match a.state {
            State::Held(_) => (self.hand_v.0 * 0.6, self.hand_v.1 * 0.6),
            _ => (side * 46.0, -110.0),
        };
        let motion = Motion::Falling { v, spin: side * 70.0 + a.angle.v * 0.3, age: 0.0 };
        self.loose.push(Loose { pose, motion });
    }

    fn fresh(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    fn pose_of(&self, id: ImageId) -> Option<PhotoPose> {
        let span = self.span();
        self.actors.iter().find(|a| a.id == id).map(|a| self.pose(a, &span))
    }

    fn pose(&self, a: &Actor, span: &Span) -> PhotoPose {
        let seat = a.seat(span, &self.rope);
        let card = a.print.card;
        let hover = a.hover.x.clamp(0.0, 1.0);
        // 离开绳子越远，影子越散
        let away = ramp(a.drop.0.x.hypot(a.drop.1.x), 0.0, 40.0);
        let base = PhotoPose {
            key: PhotoKey::Hung(a.id),
            picture: a.print.picture.clone(),
            paper: card.paper,
            window: card.window,
            at: (seat.x + a.drop.0.x, seat.y + HANG + a.drop.1.x),
            anchor: PIN,
            scale: seat.scale * (1.0 + 0.09 * span.fan),
            angle: a.angle.x,
            pitch: a.pitch.x,
            twist: a.twist.x,
            alpha: (a.seen.x * self.shown.x).clamp(0.0, 1.0),
            frame: 1.0,
            lift: (0.4 * hover + 0.3 * span.fan.clamp(0.0, 1.0)).max(away),
            flash: 0.0,
            shine: a.glint.map_or(-1.0, |t| t / SHINE),
            caption: a.print.caption.clone(),
            caption_alpha: hover * ramp(seat.scale, 1.05, 1.4),
            remove: (hover > 0.02)
                .then_some(RemoveButton { shown: hover, hot: self.hot == Some(LineHit::Remove(a.id)) }),
        };
        match &a.state {
            State::Hanging => base,
            State::Held(grip) => PhotoPose {
                at: self.hand.map_or(base.at, |h| h.at),
                anchor: grip.at,
                scale: a.size.x,
                alpha: a.seen.x.clamp(0.0, 1.0),
                lift: mix(0.55, 1.0, grip.free.map_or(0.0, |t| ramp(t, 0.0, RAISE))),
                caption_alpha: 0.0,
                remove: None,
                ..base
            },
            State::Flying(f) => a.flying(f, seat, base),
        }
    }

    /// 此刻该画成什么样。
    pub fn frame(&self) -> LineFrame {
        let mut f = LineFrame::default();
        let span = self.span();
        let alpha = self.shown.x.clamp(0.0, 1.0);
        if self.line.is_some() && alpha > 0.004 {
            f.alpha = alpha;
            f.rope = (0..=SEGMENTS)
                .map(|i| mix(span.left, span.right, i as f32 / SEGMENTS as f32))
                .map(|x| (x, span.y(&self.rope, x)))
                .collect();
            let fold = self.fold.x.clamp(0.0, 1.0);
            let (near, hot) = (self.near.x * (1.0 - fold), self.hot == Some(LineHit::Fold));
            let size = KNOB * mix(1.0, 0.8, fold);
            let grown = size + (KNOB_GROWN - KNOB) * near + if hot { 2.0 * near } else { 0.0 };
            let icon = ramp(near, 0.45, 1.0);
            f.knobs = vec![
                Knob { at: (span.left, span.top), size, icon: 0.0, hot: false, alpha },
                Knob { at: (span.right, span.top), size: grown, icon, hot, alpha },
            ];
            f.badge = self.badge(&span, alpha * ramp(self.fold.x, 0.55, 0.95));
        }
        let pointed = self.pointed();
        let rank = |a: &Actor| match a.state {
            // 还没夹住的（刚飞到、刚放回来）仍在最上面，不从别的照片底下钻过去
            State::Hanging if a.peg.on < 1.0 => 2,
            State::Hanging if pointed == Some(a.id) => 1,
            State::Hanging => 0,
            State::Flying(_) => 3,
            State::Held(_) => 4,
        };
        let mut order: Vec<&Actor> = self.actors.iter().collect();
        order.sort_by_key(|a| rank(a));
        for a in order {
            let pose = self.pose(a, &span);
            if pose.alpha > 0.004 {
                f.photos.push(pose);
            }
            // 夹子紧贴在自己那张上面，后面的照片盖得住它；角标在挂着的这些上面，不压着飞来的
            let above = f.photos.len();
            f.clips.extend(self.clip(a, &span, alpha).map(|c| ClipPose { above, ..c }));
            if matches!(a.state, State::Hanging)
                && let Some(badge) = &mut f.badge
            {
                badge.above = above;
            }
        }
        f.photos.extend(self.loose.iter().map(|l| l.pose.clone()));
        let above = f.photos.len();
        f.clips.extend(self.strays.iter().map(|s| ClipPose { above, ..s.pose }));
        f.sparks = self.sparks.iter().map(|&(at, age)| Spark { at, t: age / SPARK }).collect();
        f
    }

    fn badge(&self, span: &Span, alpha: f32) -> Option<Badge> {
        let top = self.actors.iter().rev().find(|a| a.aim.pegged)?;
        let seat = top.seat(span, &self.rope);
        let (w, h) = (top.print.card.paper.0 * seat.scale, top.print.card.paper.1 * seat.scale);
        Some(Badge {
            at: (seat.x + w / 2.0 + 1.0 + 8.0 * span.fan, seat.y + HANG + h - 3.0 + 3.0 * span.fan),
            count: self.actors.len(),
            scale: (1.0 + self.bump.x).max(0.3),
            alpha,
            above: 0,
        })
        .filter(|b| b.alpha > 0.004)
    }

    fn clip(&self, a: &Actor, span: &Span, alpha: f32) -> Option<ClipPose> {
        let seat = a.seat(span, &self.rope);
        let mut at = (seat.x, seat.y);
        if let State::Held(grip) = a.state {
            at = a.held_top(grip, self.hand.filter(|_| grip.free.is_none())?.at);
        }
        let open = 1.0 - a.peg.on;
        let alpha = alpha * a.peg.seen.x.clamp(0.0, 1.0) * (a.peg.on * 3.0).min(1.0);
        let size = mix(0.84, 1.0, ramp(a.size.x, 0.4, 0.95)) * (1.0 + 0.25 * (seat.scale / a.size.x - 1.0));
        let size = size * (1.0 + 0.55 * open);
        let squash = a.peg.squash.x;
        (alpha > 0.004).then_some(ClipPose {
            at: (at.0, at.1 - 25.0 * open * open),
            angle: span.slope(&self.rope, seat.x) * 0.6 + a.angle.x * 0.25,
            scale: (size * (1.0 + squash), size * (1.0 - squash)),
            alpha,
            paint: a.print.paint,
            above: 0,
        })
    }
}

impl Actor {
    /// 起飞前相纸从选区四周冒出来，途中白边从屏幕上的十来点缩回相纸原来的比例。
    fn flying(&self, f: &Flight, seat: Seat, base: PhotoPose) -> PhotoPose {
        let (t, card) = (f.progress(), self.print.card);
        let q = Flight::shrink(t);
        let born = (f.age / SNAP).min(1.0);
        let start = f.from.w / card.window.w * mix(1.0, f.tuck, ramp(born, 0.0, 1.0));
        let scale = start * (seat.scale / start).powf(q);
        let w = card.window;
        let grow = overshoot(born);
        // 边上这一条：起飞时屏幕上多宽、落下后相纸上多宽
        let side = |at_start: f32, at_end: f32| mix(at_start * grow, at_end * seat.scale, q) / scale;
        let left = side(MARGIN, w.x);
        let top = side(MARGIN, w.y);
        let right = side(MARGIN, card.paper.0 - w.x - w.w);
        let bottom = side(CHIN, card.paper.1 - w.y - w.h);
        let tall = mix(f.from.h / f.from.w * w.w, w.h, q);
        let window = Rect::new(left, top, w.w, tall);
        let paper = (left + w.w + right, top + tall + bottom);
        let middle = ((left + w.w / 2.0) / paper.0, (top + tall / 2.0) / paper.1);
        let lit = f.lit.unwrap_or(0.0);
        PhotoPose {
            // 缩到缩略图够清楚了就换过去：大图缩得太小反而发虚
            picture: self.big.clone().filter(|_| scale > 1.9).or(base.picture).or(self.big.clone()),
            paper,
            window,
            at: f.at,
            anchor: mix2(middle, PIN, q),
            scale,
            alpha: self.seen.x.clamp(0.0, 1.0),
            lift: ramp(t, 0.0, 0.25) * (1.0 - 0.8 * ramp(t, 0.72, 1.0)),
            flash: if f.lit.is_some() { 0.5 * (1.0 - lit / FLASH).max(0.0).powi(2) } else { 0.0 },
            shine: if f.lit.is_some() && lit < SHINE { lit / SHINE } else { -1.0 },
            caption_alpha: 0.0,
            remove: None,
            ..base
        }
    }
}

impl Loose {
    fn step(&mut self, h: f32) {
        let p = &mut self.pose;
        match &mut self.motion {
            Motion::Falling { v, spin, age } => {
                *age += h;
                v.1 += 2300.0 * h;
                p.at = (p.at.0 + v.0 * h, p.at.1 + v.1 * h);
                p.angle += *spin * h;
                // 纸片下落时翻动
                p.twist += (34.0 * (*age * 12.0).sin() - p.twist) * (h * 9.0);
                p.pitch += (30.0 * (*age * 9.0).cos() - 30.0 - p.pitch) * (h * 7.0);
                p.lift = (p.lift + h * 2.0).min(1.0);
                p.alpha = p.alpha.min(1.0 - ramp(*age, 0.2, 0.6));
            }
            Motion::Growing { from, to, age, leaving } => {
                *age += h;
                if let Some(t) = leaving {
                    *t += h;
                }
                let gone = leaving.map_or(0.0, |t| ramp(t, 0.0, HAND_OVER));
                *p = grown(from, *to, (*age / GROW).min(1.0));
                p.alpha *= 1.0 - gone;
            }
        }
    }
}

/// 从绳上的样子长到屏幕上的 `to`，走到了 `t`（0–1）：图片正中走直线，白边半路褪掉。
fn grown(from: &PhotoPose, to: Rect, t: f32) -> PhotoPose {
    let e = 1.0 - (1.0 - t).powi(4);
    let (w, paper) = (from.window, from.paper);
    let end = to.w / w.w;
    let scale = from.scale * (end / from.scale).powf(e);
    let tall = mix(w.h, to.h / end, e);
    let window = Rect { h: tall, ..w };
    let paper = (paper.0, paper.1 + tall - w.h);
    let middle = ((w.x + w.w / 2.0) / paper.0, (w.y + tall / 2.0) / paper.1);
    let start = arm(Card { paper, window }, from.anchor, middle, from.scale, from.angle);
    let start = (from.at.0 + start.0, from.at.1 + start.1);
    let turn = (1.0 - e) * (1.0 - t);
    PhotoPose {
        paper,
        window,
        at: mix2(start, (to.x + to.w / 2.0, to.y + to.h / 2.0), e),
        anchor: middle,
        scale,
        angle: from.angle * turn,
        pitch: from.pitch * turn - 16.0 * (PI * t).sin() * (1.0 - t),
        twist: from.twist * turn,
        alpha: mix(from.alpha, 1.0, ramp(t, 0.0, 0.3)),
        frame: 1.0 - ramp(t, 0.4, 0.9),
        lift: (1.0 - t).max(0.0) * ramp(t, 0.0, 0.1).max(from.lift),
        ..from.clone()
    }
}

#[cfg(test)]
mod tests;
