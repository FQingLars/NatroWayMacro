//! Movespeed detection (buff bar OCR) and movement duration calculation,
//! ported from NatroMacro's lib/Walk.ahk.

use crate::assets::Assets;
use crate::capture::Frame;
use crate::image::{image_search, Image};
use anyhow::Result;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub fn frame_image(frame: &Frame) -> Image {
    Image::new(
        frame.width as usize,
        frame.height as usize,
        frame.data.clone(),
    )
}

pub fn crop_frame(frame: &Frame, x: i32, y: i32, w: usize, h: usize) -> Image {
    let mut data = vec![0; w * h * 4];
    let left = x.max(0) as usize;
    let right = (x as i64 + w as i64).clamp(0, frame.width as i64) as usize;
    if right > left {
        for row in 0..h {
            let sy = y as i64 + row as i64;
            if !(0..frame.height as i64).contains(&sy) {
                continue;
            }
            let src = (sy as usize * frame.width as usize + left) * 4;
            let dst = (row * w + (-i64::from(x)).max(0) as usize) * 4;
            let n = (right - left) * 4;
            data[dst..dst + n].copy_from_slice(&frame.data[src..src + n]);
        }
    }
    Image::new(w, h, data)
}

/// Compute base movespeed and the hasty guard / gifted hasty flags from the
/// configured unbuffed movespeed.
pub fn movespeed_params(ms: f64) -> (f64, bool, bool) {
    // Work in thousandths so decimal INI values cannot fall just below a
    // multiple through floating point rounding.
    let m = (ms * 1000.).round() as i64;
    let both = m % 1265 == 0 || (m + 5) % 1265 == 0;
    let hasty_guard = both || m % 1100 == 0;
    let gifted_hasty = both || m % 1150 == 0;
    let divisor = if both {
        1.265
    } else if hasty_guard {
        1.1
    } else if gifted_hasty {
        1.15
    } else {
        1.0
    };
    let base = (ms / divisor).round();
    (base, hasty_guard, gifted_hasty)
}

#[derive(Debug)]
pub struct Movement {
    pub speed: f64,
    pub haste: i32,
    pub coconut: bool,
    pub plus: bool,
    pub oil: bool,
    pub smoothie: bool,
    pub bear: bool,
}

/// Read effective speed and temporary bonuses from the same frame.
pub fn movement(
    frame: &Frame,
    assets: &Assets,
    ms: f64,
    offset_y: i32,
    haste_cap: f64,
) -> Option<Movement> {
    let area = crop_frame(
        frame,
        0,
        offset_y + 48,
        frame.width as usize,
        (30usize).min(frame.height as usize),
    );
    let haste_bm = assets.get("pbmhaste")?;
    let melody_bm = assets.get("pbmmelody")?;
    let mut x: i32 = 0;
    let mut haste: i32 = 0;
    let mut x1: i32 = 0;
    let mut y1: i32 = 0;
    for _ in 0..3 {
        let res = image_search(&area, &haste_bm, x, 14, 0, 0, 0, None, 6, 1);
        if res.len() != 1 {
            break;
        }
        let (px, py) = (res[0].0 as i32, res[0].1 as i32);
        let melody = image_search(
            &area,
            &melody_bm,
            px + 2,
            0,
            px + (2 * py - 24).max(16),
            py,
            12,
            None,
            1,
            1,
        );
        if melody.is_empty() {
            haste += 1;
            if haste == 1 {
                x1 = px;
                y1 = py;
            }
        }
        x = px + 2 * py - 14;
    }
    let coconut_haste = haste == 2;
    if haste > 0 {
        for i in 1..=9i32 {
            let digit = 10 - i;
            let found = assets
                .buff_chars
                .get(digit as usize)
                .and_then(|o| o.as_ref())
                .map(|bm| {
                    !image_search(
                        &area,
                        bm,
                        x1 + 2 * y1 - 44,
                        (y1 - 18).max(0),
                        x1 + 2 * y1 - 14,
                        y1 - 1,
                        0,
                        None,
                        1,
                        1,
                    )
                    .is_empty()
                })
                .unwrap_or(false);
            if found {
                haste = if i == 9 { 10 } else { 10 - i };
                break;
            }
            if i == 9 {
                haste = 1;
            }
        }
    }
    let found = |name: &str, var: u32| -> bool {
        assets
            .get(name)
            .map(|bm| !image_search(&area, &bm, 0, 25, 0, 27, var, None, 2, 1).is_empty())
            .unwrap_or(false)
    };
    let haste_plus = found("pbmhasteplus", 0);
    let oil = found("pbmoil", 4);
    let smoothie = found("pbmsmoothie", 4);
    let mut bear = false;
    for b in [
        "Brown", "Black", "Panda", "Polar", "Gummy", "Science", "Mother",
    ] {
        if found(&format!("pbmbear{}", b.to_ascii_lowercase()), 8) {
            bear = true;
            break;
        }
    }
    let (base, hasty_guard, gifted_hasty) = movespeed_params(ms);
    let v = (base + if coconut_haste { 10.0 } else { 0.0 } + if bear { 4.0 } else { 0.0 })
        * if hasty_guard { 1.1 } else { 1.0 }
        * if gifted_hasty { 1.15 } else { 1.0 }
        * (1.0 + ((haste as f64) - haste_cap).max(0.0) * 0.1)
        * if haste_plus { 2.0 } else { 1.0 }
        * if oil { 1.2 } else { 1.0 }
        * if smoothie { 1.25 } else { 1.0 };
    Some(Movement {
        speed: v,
        haste,
        coconut: coconut_haste,
        plus: haste_plus,
        oil,
        smoothie,
        bear,
    })
}

struct Travel {
    remaining: f64,
    speed: f64,
    last: Instant,
}

impl Travel {
    fn new(tiles: f64, speed: f64, start: Instant) -> Self {
        // Walk.ahk starts at freq // 8, i.e. 1/8 stud.
        Self {
            remaining: tiles * 4. - 0.125,
            speed,
            last: start,
        }
    }

    fn sample(&mut self, at: Instant, speed: f64) {
        let dt = at.saturating_duration_since(self.last).as_secs_f64();
        self.remaining -= (self.speed + speed) * 0.5 * dt;
        self.speed = speed;
        self.last = self.last.max(at);
    }

    fn delay(&self, now: Instant) -> Duration {
        let left =
            self.remaining / self.speed - now.saturating_duration_since(self.last).as_secs_f64();
        Duration::from_secs_f64(left.clamp(0., 0.006))
    }
}

/// Port of Walk.ahk's `Walk(n, hasteCap)`: blocks until the character has moved
/// `tiles` tiles (4 studs per tile), compensating for buffs in real time using
/// monotonic time. `cancel` is polled to allow stopping.
pub fn walk_tiles(
    tiles: f64,
    haste_cap: f64,
    new_walk: bool,
    ms: f64,
    offset_y: i32,
    get_frame: &dyn Fn() -> Option<Arc<Frame>>,
    assets: &Assets,
    cancel: &dyn Fn() -> bool,
) -> Result<()> {
    if tiles <= 0.0 {
        return Ok(());
    }
    if !new_walk {
        // Legacy: HyperSleep(4000 / MoveSpeedNum * n)
        let total = Duration::from_secs_f64(4.0 / ms.max(1.0) * tiles);
        if !sleep_cancellable(total, cancel) {
            anyhow::bail!(crate::ahk::CANCEL_ERR);
        }
        return Ok(());
    }
    anyhow::ensure!(
        haste_cap.is_finite() && haste_cap >= 0.,
        "invalid haste cap"
    );
    let start = Instant::now();
    let mut travel = Travel::new(tiles, ms.max(1.), start);
    let mut seq = None;
    loop {
        if travel.delay(Instant::now()).is_zero() {
            return Ok(());
        }
        if cancel() {
            anyhow::bail!(crate::ahk::CANCEL_ERR);
        }
        if let Some(frame) = get_frame().filter(|f| seq != Some(f.seq)) {
            let speed =
                movement(&frame, assets, ms, offset_y, haste_cap).map_or(travel.speed, |m| m.speed);
            if seq.is_none() {
                travel.speed = speed;
            } else {
                travel.sample(frame.captured_at, speed);
            }
            seq = Some(frame.seq);
        }
        // Charge time spent reading the HUD to the current move. Never
        // sleep for a full polling period when the end is closer.
        let delay = travel.delay(Instant::now());
        if delay.is_zero() {
            return Ok(());
        }
        std::thread::sleep(delay);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "wall clock measurement; run with --release --ignored --nocapture"]
    fn movement_timing() {
        let assets = Assets::load(std::path::Path::new(".")).unwrap();
        let frame = Arc::new(Frame {
            width: 1920,
            height: 78,
            seq: 1,
            captured_at: Instant::now(),
            data: vec![0; 1920 * 78 * 4],
        });
        for tiles in [0.25, 1., 5.] {
            let target = (tiles * 4. - 0.125) / 29.;
            let mut errors = Vec::new();
            for _ in 0..5 {
                let t = Instant::now();
                walk_tiles(
                    tiles,
                    0.,
                    true,
                    29.,
                    0,
                    &|| Some(frame.clone()),
                    &assets,
                    &|| false,
                )
                .unwrap();
                errors.push((t.elapsed().as_secs_f64() - target) * 1000.);
            }
            errors.sort_by(f64::total_cmp);
            println!(
                "{tiles} tiles: target {:.3}ms; median error {:+.3}ms, max {:+.3}ms",
                target * 1000.,
                errors[2],
                errors[4]
            );
        }
    }

    #[test]
    fn precise_stop_and_frame_time() {
        let t = Instant::now();
        let mut path = Travel::new(1.03125, 20., t);
        assert_eq!(path.delay(t), Duration::from_millis(6));
        assert_eq!(
            path.delay(t + Duration::from_millis(197)),
            Duration::from_millis(3)
        );
        // 0.1s at mean speed 30 leaves one stud, 25ms at 40.
        path.sample(t + Duration::from_millis(100), 40.);
        assert_eq!(
            path.delay(t + Duration::from_millis(124)),
            Duration::from_millis(1)
        );
        assert!(path.delay(t + Duration::from_millis(126)).is_zero());
    }

    #[test]
    fn permanent_bonuses() {
        assert_eq!(movespeed_params(29.), (29., false, false));
        assert_eq!(movespeed_params(31.90), (29., true, false));
        assert_eq!(movespeed_params(33.35), (29., false, true));
        assert_eq!(movespeed_params(36.68), (29., true, true));
    }

    #[test]
    fn synthetic_buff_bar() {
        let a = Assets::load(std::path::Path::new(".")).unwrap();
        let mut f = Frame {
            width: 400,
            height: 100,
            seq: 1,
            captured_at: Instant::now(),
            data: vec![0; 400 * 100 * 4],
        };
        fn paste(f: &mut Frame, x: usize, y: usize, b: &Image) {
            for row in 0..b.height {
                let i = ((48 + y + row) * 400 + x) * 4;
                let w = b.width * 4;
                f.data[i..i + w].copy_from_slice(&b.data[row * w..(row + 1) * w]);
            }
        }
        let read = |f: &Frame, cap| movement(f, &a, 29., 0, cap).unwrap();
        assert_eq!(read(&f, 0.).speed, 29.);
        paste(&mut f, 50, 26, a.get("pbmhaste").unwrap());
        assert_eq!(read(&f, 0.).haste, 1);
        paste(&mut f, 63, 10, a.buff_chars[5].as_ref().unwrap());
        assert_eq!(read(&f, 0.).haste, 5);
        assert_eq!(read(&f, 5.).speed, 29.);
        paste(&mut f, 100, 26, a.get("pbmhaste").unwrap());
        paste(&mut f, 150, 26, a.get("pbmhasteplus").unwrap());
        paste(&mut f, 200, 26, a.get("pbmoil").unwrap());
        paste(&mut f, 250, 26, a.get("pbmsmoothie").unwrap());
        paste(&mut f, 310, 26, a.get("pbmbearbrown").unwrap());
        let m = read(&f, 2.);
        assert!(
            m.coconut && m.bear && m.plus && m.oil && m.smoothie,
            "{m:?}"
        );
        assert!((m.speed - 43. * 1.3 * 2. * 1.2 * 1.25).abs() < 1e-6);
    }
}

pub fn sleep_cancellable(dur: Duration, cancel: &dyn Fn() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < dur {
        if cancel() {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10).min(dur.saturating_sub(start.elapsed())));
    }
    true
}

/// Cancellation helper shared between engine and host.
#[derive(Clone, Default)]
pub struct CancelFlag(pub Arc<AtomicBool>);
impl CancelFlag {
    pub fn new() -> Self {
        Self(Arc::new(AtomicBool::new(false)))
    }
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }
    pub fn reset(&self) {
        self.0.store(false, Ordering::SeqCst);
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}
