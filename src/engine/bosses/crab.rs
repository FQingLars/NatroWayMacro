use super::*;

// Each pair consists of fourteen two-tile strafes in each direction.
fn phase(i: usize) -> (f64, &'static str, u64) {
    match i {
        0 => (4., "w", 500),
        61 => (6.5, "s", 24000),
        _ => {
            let j = i - 1;
            let right = (j / 15) % 2 == 1;
            let step = j % 15;
            let deadline = 500 + 310 * (j / 15 * 14 + step) as u64;
            if step == 0 {
                (1., if right { "s" } else { "w" }, deadline)
            } else {
                (
                    2.,
                    if right { "d" } else { "a" },
                    if i == 60 { 19000 } else { deadline },
                )
            }
        }
    }
}
impl Engine {
    pub(super) fn crab(&mut self, f: &FieldConfig) -> Result<bool> {
        let mut seen = false;
        for attempt in 1..=6 {
            self.boss_reset()?;
            self.ctl.report(format!("Coconut Crab · {attempt}/6"));
            self.run_script(&scripts::source(&self.cfg, "paths/gtf-coconut")?, f)?;
            self.input.key_press("sc002");
            self.moving(1400., &["d"], true)?;
            self.moving(1000., &["s"], true)?;
            if !self.search_boss(250.)? {
                continue;
            }
            seen = true;
            let start = Instant::now();
            if !self.cfg.get_bool("Settings", "DisableToolUse", false) {
                self.input.mouse_down("left");
            }
            let mut last_seen = start;
            'attack: loop {
                self.hotbar("Attacking")?;
                let cycle = Instant::now();
                let mut offset = 0f64;
                for i in 0..=61 {
                    let (tiles, key, deadline) = phase(i);
                    self.steps(&[(tiles, key)])?;
                    match key {
                        "a" => offset += tiles,
                        "d" => offset -= tiles,
                        _ => (),
                    }
                    loop {
                        if self.boss_message("crab", 70)? {
                            self.input.mouse_up("left");
                            self.input.send_string("{sc149 2}");
                            let distance = offset - 21.;
                            self.steps(&[(distance.abs(), if distance > 0. { "d" } else { "a" })])?;
                            if i == 0 || i == 61 {
                                self.steps(&[(4., "w")])?;
                            }
                            for side in ["d", "a", "d", "a", "d", "a"] {
                                self.boss_loot(9., 4, side)?;
                            }
                            return Ok(true);
                        }
                        if start.elapsed().as_secs() >= 900 {
                            return self.retry_boss("CocoCrab", 1800);
                        }
                        if self.boss_health(false)? {
                            last_seen = Instant::now();
                        }
                        if last_seen.elapsed().as_secs() >= 10 {
                            break 'attack;
                        }
                        let remaining =
                            Duration::from_millis(deadline).saturating_sub(cycle.elapsed());
                        if remaining.is_zero() {
                            break;
                        }
                        self.wait(remaining.as_secs_f64().min(0.1) * 1000.)?;
                    }
                }
            }
            self.input.mouse_up("left");
        }
        self.retry_boss("CocoCrab", if seen { 1800 } else { 7200 })
    }
}
#[test]
fn cycle() {
    let moves: Vec<_> = (0..=61).map(phase).collect();
    assert!(moves.windows(2).all(|p| p[0].2 <= p[1].2));
    for k in ["a", "d"] {
        assert_eq!(moves.iter().filter(|m| m.1 == k).count(), 28);
    }
    assert_eq!(moves[61].2, 24000);
}
