use super::super::card::develop;
use super::super::layout::layout;
use super::*;

const SCREEN: Rect = Rect::new(0.0, 0.0, 1512.0, 982.0);

/// 一根绳和它该是的样子；屏幕按 60Hz 刷新。
struct Line {
    stage: Stage,
    prints: Vec<(ImageId, Print)>,
    at: Option<(f32, f32)>,
    folded: bool,
    shown: bool,
    hand: Option<Hand>,
}

fn print() -> Print {
    Print::new((300.0, 200.0), develop(300, 200, &[90; 300 * 200 * 4], 1.0).unwrap())
}

fn hand(at: (f32, f32)) -> Option<Hand> {
    Some(Hand { at, free: true, moving_line: false })
}

impl Line {
    fn new(n: usize) -> Self {
        let prints = (0..n).map(|_| (ImageId::fresh(), print())).collect();
        let (at, folded, shown, hand) = (None, false, true, None);
        let mut line = Self { stage: Stage::default(), prints, at, folded, shown, hand };
        line.settle(300.0);
        line
    }

    fn layout(&self) -> LineLayout {
        let cards: Vec<_> = self.prints.iter().map(|(id, p)| (*id, p.card.paper)).collect();
        layout(&cards, (SCREEN.w, SCREEN.h), 32.0, None, self.at, self.folded)
    }

    fn frame(&mut self) -> LineFrame {
        let line = self.shown.then(|| (self.layout(), SCREEN));
        self.stage.sync(line, self.prints.iter().map(|(id, p)| (*id, p)));
        self.stage.step(1.0 / 60.0, self.hand);
        self.stage.frame()
    }

    /// 走 `n` 帧。看得见的照片一帧里挪动超过 `jump` 点就算跳了一下。
    fn run(&mut self, n: usize, jump: f32) -> LineFrame {
        let mut last = self.stage.frame();
        for _ in 0..n {
            let next = self.frame();
            for (a, b) in last.photos.iter().flat_map(|a| Some((a, next.photos.iter().find(|b| b.key == a.key)?))) {
                let far = (a.at.0 - b.at.0).hypot(a.at.1 - b.at.1);
                let faded = a.alpha.max(b.alpha) < 0.1;
                assert!(faded || far < jump, "{:?} 一帧里跳了 {far} 点：{:?} → {:?}", a.key, a.at, b.at);
            }
            last = next;
        }
        last
    }

    /// 走到停下为止。
    fn settle(&mut self, jump: f32) -> LineFrame {
        for _ in 0..60 * 8 {
            let frame = self.run(1, jump);
            if !self.stage.stirs(self.hand) {
                // 之后每个 tick 还会交一次同样的样子：不能又被叫醒
                let line = self.shown.then(|| (self.layout(), SCREEN));
                self.stage.sync(line, self.prints.iter().map(|(id, p)| (*id, p)));
                assert!(!self.stage.stirs(self.hand), "没有变化却又动起来了");
                return frame;
            }
        }
        panic!("八秒了还停不下来");
    }

    fn center(&self, i: usize) -> (f32, f32) {
        let r = self.layout().photos[i].rect;
        (r.x + r.w / 2.0, r.y + r.h / 2.0)
    }
}

fn at_of(f: &LineFrame, id: ImageId) -> (f32, f32) {
    f.photos.iter().find(|p| p.key == PhotoKey::Hung(id)).expect("画出来了").at
}

#[test]
fn everything_ends_exactly_where_the_layout_says() {
    let mut line = Line::new(4);
    for (at, folded) in [(None, false), (Some((400.0, 500.0)), false), (Some((400.0, 500.0)), true)] {
        (line.at, line.folded) = (at, folded);
        let frame = line.settle(110.0);
        for h in line.layout().photos.iter().rev().take(3) {
            let at = at_of(&frame, h.id);
            let lean = if folded { 3.0 } else { 0.1 };
            assert!((at.0 - h.rect.x - h.rect.w / 2.0).abs() < lean && (at.1 - h.rect.y).abs() < 0.1, "{at:?} {h:?}");
        }
    }
    assert!(!line.stage.stirs(hand((1400.0, 900.0))), "停稳后光标在远处动，不用刷新");
    assert!(line.stage.stirs(hand((400.0, 520.0))), "靠近了要刷新");
}

/// 任何时候反悔都从当前的样子接着走。
#[test]
fn changing_your_mind_halfway_never_jumps() {
    let mut line = Line::new(5);
    for n in [3, 7, 12, 20, 5] {
        line.folded = !line.folded;
        line.run(n, 40.0);
    }
    for n in [2, 6, 3, 9] {
        line.shown = !line.shown;
        line.run(n, 40.0);
    }
    line.shown = true;
    line.settle(40.0);
    for n in [4, 10, 6] {
        line.at = Some((300.0 + 60.0 * n as f32, 200.0));
        line.run(n, 110.0);
    }
    line.settle(110.0);
}

#[test]
fn hidden_line_leaves_nothing_on_screen() {
    let mut line = Line::new(3);
    line.shown = false;
    let frame = line.settle(40.0);
    assert!(frame.photos.is_empty() && frame.clips.is_empty() && frame.rope.is_empty() && frame.badge.is_none());
    assert_eq!(line.stage.hit(line.center(1)), None);
}

#[test]
fn a_new_photo_flies_in_while_the_others_make_room() {
    let mut line = Line::new(3);
    let (first, before) = (line.prints[0].0, at_of(&line.stage.frame(), line.prints[0].0));
    let id = ImageId::fresh();
    let blank = Print { picture: None, ..print() };
    line.prints.push((id, blank));
    line.stage.take_off(id, Rect::new(200.0, 600.0, 300.0, 200.0));
    let waiting = line.run(40, 40.0);
    assert_eq!(at_of(&waiting, id), (350.0, 700.0), "画面没到，等在选区上");
    assert!(at_of(&waiting, first).0 < before.0 - 40.0, "别的先让出位置");

    let picture = Image::new(design_rgba());
    line.stage.expose(id, picture);
    line.prints[3].1 = print();
    let mut highest: f32 = 1000.0;
    let mut bitten = 0;
    while line.stage.stirs(None) {
        let frame = line.run(1, 140.0);
        highest = highest.min(at_of(&frame, id).1);
        bitten += std::mem::take(&mut line.stage.tapped) as usize;
    }
    let seat = line.layout().photos[3].rect;
    assert!(highest < seat.y - 4.0, "冲过一点再被夹住：{highest} {}", seat.y);
    assert_eq!(bitten, 1, "夹住时敲一下，只敲一下");
}

fn design_rgba() -> crate::model::images::Rgba {
    crate::model::images::Rgba { w: 300, h: 200, px: vec![90; 300 * 200 * 4].into() }
}

/// 放大后光标底下还是那一张：指哪张点哪张。
#[test]
fn magnifying_keeps_the_photo_under_the_cursor() {
    for n in [1, 3, 8] {
        let mut line = Line::new(n);
        for i in 0..n {
            let r = line.layout().photos[i].rect;
            for u in [0.15, 0.5, 0.8] {
                let at = (r.x + r.w * u, r.y + r.h * 0.6);
                line.hand = hand(at);
                let frame = line.settle(60.0);
                assert_eq!(line.stage.hit(at), Some(LineHit::Photo(line.prints[i].0)), "{n} 张里的第 {i} 张");
                let photo = frame.photos.iter().find(|p| p.key == PhotoKey::Hung(line.prints[i].0)).unwrap();
                assert!(photo.scale > 1.2, "{}", photo.scale);
            }
        }
        line.hand = None;
        let frame = line.settle(60.0);
        assert!(frame.photos.iter().all(|p| p.scale == 1.0), "光标走了就缩回去");
    }
}

#[test]
fn magnified_photos_stay_on_screen_at_its_edges() {
    let mut line = Line::new(4);
    for (x, i) in [(0.0, 0), (SCREEN.w, 3)] {
        (line.at, line.hand) = (Some((x, 200.0)), None);
        line.settle(140.0);
        line.hand = hand(line.center(i));
        let frame = line.settle(60.0);
        for p in &frame.photos {
            let half = p.paper.0 * p.scale / 2.0;
            assert!(p.at.0 - half >= -1.0 && p.at.0 + half <= SCREEN.w + 1.0, "{:?} {half}", p.at);
        }
        let ends = [frame.rope[0].0, frame.rope[SEGMENTS].0];
        assert!(ends.iter().all(|x| (0.0..=SCREEN.w).contains(x)), "{ends:?}");
    }
}

#[test]
fn the_knob_grows_into_a_button_when_the_cursor_comes_near() {
    let mut line = Line::new(3);
    let knob = |f: &LineFrame| f.knobs[1];
    assert_eq!((knob(&line.stage.frame()).size, knob(&line.stage.frame()).icon), (KNOB, 0.0));
    let l = line.layout();
    line.hand = hand((l.right() + 10.0, l.at.1 + 30.0));
    let frame = line.settle(40.0);
    assert_eq!((knob(&frame).size, knob(&frame).icon), (KNOB_GROWN, 1.0));
    assert_eq!(line.stage.hit((l.right(), l.at.1)), Some(LineHit::Fold));
}

/// 轻轻拉：绳子跟着拉长；再远一点夹子崩开，照片到了手里。
#[test]
fn a_pulled_photo_stretches_the_rope_until_the_clip_pops() {
    let mut line = Line::new(3);
    let (id, from) = (line.prints[1].0, line.center(1));
    line.hand = hand(from);
    line.settle(60.0);
    line.stage.pick_up(id, from);
    let low = |f: &LineFrame| f.rope.iter().map(|p| p.1).fold(0.0, f32::max);
    let flat = low(&line.stage.frame());
    line.hand = hand((from.0, from.1 + 30.0));
    let pulled = line.settle(60.0);
    assert!(line.stage.clipped(id) && low(&pulled) > flat + 15.0, "{} {flat}", low(&pulled));
    assert_eq!(at_of(&pulled, id), (from.0, from.1 + 30.0), "光标捏着的那一点不动");
    assert!(!line.stage.stirs(line.hand) && line.stage.stirs(hand((from.0, from.1 + 31.0))));

    line.stage.tapped = false;
    line.hand = hand((from.0 + 20.0, from.1 + 120.0));
    line.frame();
    assert!(!line.stage.clipped(id) && line.stage.tapped);
    line.hand = hand((700.0, 800.0));
    let loose = line.settle(600.0);
    assert!((low(&loose) - line.layout().at.1 - SAG_AT_REST).abs() < 0.5, "绳子弹回去了：{}", low(&loose));
    assert_eq!(at_of(&loose, id), (700.0, 800.0));

    line.stage.put_back(id);
    line.hand = None;
    let back = line.settle(140.0);
    let seat = line.layout().photos[1].rect;
    assert!((at_of(&back, id).1 - seat.y).abs() < 0.1);
}

const SAG_AT_REST: f32 = 10.0;

#[test]
fn a_removed_photo_falls_away_and_the_rest_close_up() {
    let mut line = Line::new(3);
    let id = line.prints.remove(1).0;
    line.stage.fall(id);
    let falling = line.run(6, 60.0);
    assert_eq!(falling.photos.len(), 3, "还在往下掉");
    assert!(falling.photos.iter().all(|p| p.key != PhotoKey::Hung(id)));
    assert_eq!(falling.clips.len(), 3, "夹子也弹开了");
    let frame = line.settle(200.0);
    assert_eq!((frame.photos.len(), frame.clips.len()), (2, 2));
}

/// 夹子、角标只压着挂着的照片：飞过来的整屏截图、拿在手里的那张从它们前面过去。
#[test]
fn clips_stay_behind_whatever_passes_in_front_of_them() {
    let top = |f: &LineFrame, id| {
        let last = f.photos.len() - 1;
        assert_eq!(f.photos[last].key, PhotoKey::Hung(id), "它在最上面");
        last
    };
    for folded in [false, true] {
        let mut line = Line::new(3);
        line.folded = folded;
        line.settle(110.0);
        let id = ImageId::fresh();
        line.prints.push((id, print()));
        line.stage.take_off(id, SCREEN);
        line.stage.expose(id, Image::new(design_rgba()));
        let mut passed = 0;
        loop {
            let frame = line.run(1, 300.0);
            if !line.stage.actors.iter().any(|a| matches!(a.state, State::Flying(_))) {
                break;
            }
            let below = top(&frame, id);
            assert!(folded || frame.clips.len() == 3, "{:?}", frame.clips);
            assert!(frame.clips.iter().all(|c| c.above <= below), "{below} {:?}", frame.clips);
            assert!(frame.badge.is_none_or(|b| b.above <= below));
            passed += 1;
        }
        assert!(passed > 20, "{passed}");
        let frame = line.settle(110.0);
        assert!(frame.badge.is_none_or(|b| b.above == frame.photos.len()));
        if !folded {
            assert_eq!(frame.clips.iter().map(|c| c.above).collect::<Vec<_>>(), [1, 2, 3, 4], "各夹各的");
        }
    }
    let mut line = Line::new(3);
    let (id, from) = (line.prints[0].0, line.center(0));
    line.hand = hand(from);
    line.stage.pick_up(id, from);
    let frame = line.run(3, 60.0);
    assert!(line.stage.clipped(id));
    let last = frame.clips.iter().map(|c| c.above).max();
    assert_eq!(last, Some(top(&frame, id) + 1), "还夹着就跟着一起到最上面");
}

/// 开着「减弱动态效果」：一帧到位，不飞、不摆、不放大。
#[test]
fn reduced_motion_puts_everything_in_place_at_once() {
    let mut line = Line::new(3);
    line.stage.set_still(true);
    let id = ImageId::fresh();
    line.prints.push((id, print()));
    line.stage.take_off(id, Rect::new(200.0, 600.0, 300.0, 200.0));
    line.hand = hand(line.center(0));
    let frame = line.frame();
    assert!(!line.stage.stirs(line.hand));
    for h in line.layout().photos {
        let p = frame.photos.iter().find(|p| p.key == PhotoKey::Hung(h.id)).unwrap();
        assert!((p.at.0 - h.rect.x - h.rect.w / 2.0).abs() < 0.01 && p.scale == 1.0);
    }
    assert_eq!(line.stage.place(id, Rect::new(500.0, 400.0, 300.0, 200.0)), None, "直接出现在屏幕上");
}

/// 快速扫过、乱晃：不发散，停手后照样停下来。
#[test]
fn wild_waving_stays_tame() {
    let mut line = Line::new(6);
    let l = line.layout();
    for i in 0..60 * 4 {
        let t = i as f32 / 60.0;
        line.hand = hand((l.at.0 + l.half * (t * 9.0).sin(), l.at.1 + 40.0 + 60.0 * (t * 23.0).sin()));
        let frame = line.frame();
        for p in &frame.photos {
            assert!(p.angle.abs() < 32.0 && p.pitch.abs() <= 32.0 && p.twist.abs() <= 36.0, "{p:?}");
        }
        assert!(frame.rope.iter().all(|p| (p.1 - l.at.1).abs() < 60.0));
    }
    line.hand = None;
    line.settle(60.0);
}
