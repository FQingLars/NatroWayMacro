use super::*;

// nm_activeHoney: look for the honey indicator, or the alternate HUD
// used by small hives. The snail can spend a long time outside the view.
pub(in crate::engine) fn active_honey(frame: &Frame, offset: i32, bees: i64) -> bool {
    let indicator = |dx: i32, rgb: [u8; 3]| {
        let area = walk::crop_frame(frame, frame.width as i32 / 2 + dx, offset, 71, 35);
        area.data
            .chunks_exact(4)
            .any(|p| (0..3).all(|c| p[c].abs_diff(rgb[c]) <= 20))
    };
    indicator(-90, [255, 226, 128]) || (bees < 25 && indicator(210, [255; 3]))
}

fn lost_target(snail: bool, unseen: Duration, inactive: u32) -> bool {
    if snail {
        unseen >= Duration::from_secs(30) && inactive >= 10
    } else {
        unseen >= Duration::from_secs(10)
    }
}

// Measure contiguous green/red runs, rejecting fully green bars (planters).
fn hp(frame: &Frame, prior: f64) -> Option<f64> {
    let stride = frame.width as usize * 4;
    let mut best = None;
    let mut diff = f64::INFINITY;
    for y in 0..(frame.height as usize).saturating_sub(3) {
        let row = &frame.data[y * stride..(y + 1) * stride];
        let mut green = 0;
        let mut red = 0;
        for (x, p) in row.chunks_exact(4).enumerate() {
            let color = &p[..3];
            if (color == [31, 231, 68] || color == [107, 19, 26])
                && (1..4).all(|i| {
                    let offset = (y + i) * stride + x * 4;
                    &frame.data[offset..offset + 3] == color
                })
            {
                if color[0] == 31 && red == 0 {
                    green += 1;
                    continue;
                }
                if color[0] == 107 {
                    red += 1;
                    continue;
                }
            }
            if green > 0 && red > 0 && green + red >= 10 {
                let pct = green as f64 * 100. / (green + red) as f64;
                if (prior - pct).abs() < diff {
                    diff = (prior - pct).abs();
                    best = Some(pct);
                }
            }
            green = 0;
            red = 0;
        }
    }
    best
}
const SNAIL: &[(f64, &str)] = &[
    (2.5, "d"),
    (2.5, "w"),
    (2.5, "a"),
    (5., "s"),
    (2.5, "a"),
    (2.5, "w"),
    (5., "d"),
    (2.5, "s"),
    (2.5, "a"),
    (5., "w"),
    (2.5, "a"),
    (2.5, "s"),
    (2.5, "d"),
];

fn limit(value: &str) -> Option<Duration> {
    if value.eq_ignore_ascii_case("kill") {
        None
    } else {
        Some(Duration::from_secs(
            value.parse::<u64>().unwrap_or(15).clamp(1, 1440) * 60,
        ))
    }
}

impl Engine {
    fn estimate_hp(&mut self, prefix: &str, elapsed: Duration) -> Result<bool> {
        let key = format!("Input{prefix}Health");
        let prior = self.cfg.get_f64("Collect", &key, 100.);
        let mut readings = Vec::new();
        let mut prev = None;
        for _ in 0..5 {
            let frame = self.frame()?;
            if prev != Some(frame.seq) {
                if let Some(value) = hp(&frame, prior) {
                    readings.push(value);
                }
                prev = Some(frame.seq);
            }
            self.wait(70.)?;
        }
        if readings.len() < 3 {
            return Ok(false);
        }
        let mean = readings.iter().sum::<f64>() / readings.len() as f64;
        if prior - mean < 2.5 || readings.iter().any(|v| (v - mean).abs() > 1.) {
            return Ok(false);
        }
        let eta = elapsed.as_secs_f64() * mean / (prior - mean) / 60.;
        self.cfg.set("Collect", &key, format!("{mean:.2}"));
        self.cfg.save_if_dirty()?;
        self.ctl
            .report(format!("{prefix}: {mean:.1}% HP · осталось ≈ {eta:.1} мин"));
        Ok(true)
    }
    fn enter_commando(&self) -> Result<bool> {
        self.ramp()?;
        if self
            .cfg
            .get_or("Settings", "MoveMethod", "Cannon")
            .eq_ignore_ascii_case("Walk")
        {
            self.steps(&[(44.75, "s a"), (42.5, "a"), (8.5, "s"), (22.5, "a")])?;
            self.input.send_string("{sc033 2}");
            self.steps(&[(27., "w"), (12., "a w"), (11., "w")])?;
        } else {
            self.cannon()?;
            self.moving(100., &["e"], true)?;
            self.wait(400.)?;
            self.input.send_string("{a down}{w down}");
            self.wait(1050.)?;
            self.input.send_string("{space 2}");
            self.wait(5850.)?;
            self.input.key_up("w");
            self.wait(750.)?;
            self.input.send_string("{space}{sc033 2}");
            self.wait(1500.)?;
            self.input.key_up("a");
            self.steps(&[(4., "s"), (4.5, "a")])?;
        }
        for step in [(10., "a"), (6., "d"), (2., "a"), (7., "w")] {
            self.steps(&[step])?;
            self.wait(50.)?;
        }
        let n = if self.speed < 34. { 6. } else { 5. };
        for distance in [n - 0.5, n, n, n, 6.].into_iter().enumerate() {
            self.wait(750.)?;
            if distance.0 == 4 {
                self.steps(&[(1., "w")])?;
            }
            self.moving(50., &["space"], true)?;
            self.steps(&[(distance.1, "w")])?;
        }
        self.wait(750.)?;
        for _ in 0..5 {
            self.steps(&[(5., "w")])?;
            self.wait(50.)?;
            self.steps(&[(9., "s")])?;
            self.wait(4000.)?;
            self.moving(50., &["space"], true)?;
            self.steps(&[(0.5, "s")])?;
            self.wait(1500.)?;
            if !self.boss_message("chickfled", 50)? {
                self.input.send_string("{sc017 4}");
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub(super) fn stump(&mut self, f: &FieldConfig, snail: bool) -> Result<bool> {
        let (key, prefix) = if snail {
            ("StumpSnail", "Snail")
        } else {
            ("Commando", "Chick")
        };
        let timeout = limit(&self.cfg.get_or("Collect", &format!("{prefix}Time"), "15"));
        let supreme = self
            .cfg
            .get_or("Settings", "SprinklerType", "Supreme")
            .eq_ignore_ascii_case("Supreme");
        for attempt in 1..=2 {
            self.ctl.report(format!("{key} · {attempt}/2"));
            if snail {
                self.boss_reset()?;
                self.run_script(&scripts::source(&self.cfg, "paths/gtf-stump")?, f)?;
            } else {
                self.reset()?;
                if !self.enter_commando()? {
                    continue;
                }
            }
            if !self.search_boss(if snail { 150. } else { 250. })? {
                self.ctl
                    .report(format!("{key}: при прибытии не найдена полоса HP"));
                continue;
            }
            self.ctl.report(format!("Атака: {key}"));
            if snail {
                self.steps(&[(1., "w")])?;
                self.input.key_press("sc002");
                self.wait(250.)?;
                self.input.send_string("{sc149 2}");
                self.wait(250.)?;
                if !self.cfg.get_bool("Settings", "DisableToolUse", false) {
                    self.input.mouse_down("left");
                }
            }
            let start = Instant::now();
            let mut last_seen = start;
            let mut last_update = start;
            let mut sampled = start;
            let mut last_check = start;
            let mut inactive = 0u32;
            let mut warned = false;
            let mut step = 0;
            loop {
                self.hotbar("Attacking")?;
                let won = if snail {
                    self.boss_amulet(self.cfg.get_int("Collect", "ShellAmuletMode", 1))?
                } else {
                    self.boss_message("chickdead", 50)?
                };
                if won {
                    if snail {
                        self.input.send_string("{sc151 2}");
                    }
                    self.ctl.report(format!("{key}: победа"));
                    self.cfg
                        .set("Collect", &format!("Input{prefix}Health"), "100");
                    return Ok(true);
                }
                if timeout.is_some_and(|t| start.elapsed() >= t) {
                    self.ctl.report(format!("{key}: истёк лимит боя"));
                    return self.retry_boss(key, 1800);
                }
                if last_check.elapsed() >= Duration::from_millis(500) {
                    last_check = Instant::now();
                    if self.boss_health(false)? {
                        last_seen = last_check;
                        if warned {
                            self.ctl.report(format!("{key}: HP снова видна"));
                            warned = false;
                        }
                    }
                    if snail {
                        let frame = self.frame()?;
                        inactive = if active_honey(
                            &frame,
                            self.offset,
                            self.cfg.get_int("Settings", "HiveBees", 50),
                        ) {
                            0
                        } else {
                            inactive.saturating_add(1)
                        };
                        if last_seen.elapsed().as_secs() >= 10 && !warned {
                            self.ctl.report("Stump Snail: HP вне кадра, продолжаю бой");
                            warned = true;
                        }
                        if warned && (self.visible("makehoney")? || self.visible("colhey")?) {
                            self.ctl.report("Stump Snail: персонаж снова у улья");
                            return self.retry_boss(key, 1800);
                        }
                    }
                    if lost_target(snail, last_seen.elapsed(), inactive) {
                        self.ctl.report(if snail {
                            "Stump Snail: пропали HP и индикатор мёда"
                        } else {
                            "Commando: потеряна полоса HP"
                        });
                        return self.retry_boss(key, 1800);
                    }
                }
                if last_update.elapsed().as_secs() >= 60 {
                    if self.estimate_hp(prefix, sampled.elapsed())? {
                        sampled = Instant::now();
                    }
                    last_update = Instant::now();
                }
                if snail && supreme {
                    self.steps(&[SNAIL[step]])?;
                    step = (step + 1) % SNAIL.len();
                    if step == 0 {
                        self.drift()?;
                    }
                } else {
                    self.wait(250.)?;
                }
            }
        }
        Ok(false)
    }
}
#[test]
fn snail_out_of_view_keeps_fighting() {
    assert!(!lost_target(true, Duration::from_secs(11), 20));
    assert!(!lost_target(true, Duration::from_secs(600), 0));
    assert!(!lost_target(true, Duration::from_secs(31), 9));
    assert!(lost_target(true, Duration::from_secs(31), 10));
    assert!(lost_target(false, Duration::from_secs(10), 0));
}

#[test]
fn honey_hud_regions() {
    let mut f = Frame {
        width: 800,
        height: 100,
        data: vec![0; 320000],
        seq: 1,
        captured_at: Instant::now(),
    };
    let i = (42 * 800 + 610) * 4;
    f.data[i..i + 3].fill(255);
    assert!(active_honey(&f, 8, 24));
    assert!(!active_honey(&f, 8, 25));
    let i = (8 * 800 + 310) * 4;
    f.data[i..i + 3].copy_from_slice(&[235, 206, 148]);
    assert!(active_honey(&f, 8, 49));
    assert!(!active_honey(&f, 9, 49));
}
#[test]
fn hp_bar() {
    let mut f = Frame {
        width: 21,
        height: 4,
        data: vec![0; 21 * 4 * 4],
        seq: 1,
        captured_at: Instant::now(),
    };
    for p in f.data.chunks_exact_mut(4) {
        p[..3].copy_from_slice(&[31, 231, 68]);
    }
    assert_eq!(hp(&f, 100.), None);
    for row in f.data.chunks_exact_mut(84) {
        for p in row[60..80].chunks_exact_mut(4) {
            p[..3].copy_from_slice(&[107, 19, 26]);
        }
        row[80..].fill(0);
    }
    assert_eq!(hp(&f, 100.), Some(75.));
}
#[test]
fn limits() {
    assert_eq!(limit("Kill"), None);
    assert_eq!(limit(""), Some(Duration::from_secs(900)));
    assert_eq!(limit("30"), Some(Duration::from_secs(1800)));
}
