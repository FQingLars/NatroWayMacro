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
    let m = ms * 1000.0;
    let both = (m % 1265.0).abs() < 1e-6 || (((ms + 0.005) * 1000.0).round() % 1265.0).abs() < 1e-6;
    let hasty_guard = both || (m % 1100.0).abs() < 0.00001;
    let gifted_hasty = both || (m % 1150.0).abs() < 0.00001;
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

/// Detect the current effective movespeed from the buff bar. Returns
/// `None` if no frame is available yet.
pub fn detect_movespeed(
    frame: &Frame,
    assets: &Assets,
    ms: f64,
    offset_y: i32,
    haste_cap: f64,
) -> Option<f64> {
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
    Some(v)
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
    // AHK uses QueryPerformanceCounter frequency (10 MHz on Windows); units
    // cancel out as long as we use the same clock for speed*v and time.
    // Here: time in seconds, distance target = tiles * 4 studs,
    // d = freq // 8, in studs.
    let target = tiles * 4.0;
    let mut covered = 0.125;
    let mut last_t = Instant::now();
    let mut last_v = get_frame()
        .and_then(|f| detect_movespeed(&f, assets, ms, offset_y, haste_cap))
        .unwrap_or(ms.max(1.0));
    while covered < target {
        if cancel() {
            anyhow::bail!(crate::ahk::CANCEL_ERR);
        }
        std::thread::sleep(Duration::from_millis(15));
        let now = Instant::now();
        let dt = (now - last_t).as_secs_f64();
        last_t = now;
        let v = get_frame()
            .and_then(|f| detect_movespeed(&f, assets, ms, offset_y, haste_cap))
            .unwrap_or(last_v);
        covered += (last_v + v) / 2.0 * dt;
        last_v = v;
    }
    Ok(())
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
