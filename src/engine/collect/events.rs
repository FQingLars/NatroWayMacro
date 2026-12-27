use super::*;
#[derive(Clone, Copy, Default)]
pub(in crate::engine) struct Night {
    confidence: u8,
    until: i64,
    seq: u64,
    checked: bool,
}
fn mondo_due(cfg: &Config, now: i64) -> bool {
    cfg.get_bool("Collect", "MondoBuffCheck", false)
        && now % 3600 < 840
        && now.saturating_sub(cfg.get_int("Collect", "LastMondoBuff", 1)) > 960
        && (cfg.get("Collect", "MondoAction") == Some("Kill")
            || now.saturating_sub(cfg.get_int("Boost", "LastGlitter", 0)) >= 900)
}
impl Engine {
    fn detect_night(&self) -> bool {
        let mut state = self.night.get();
        if state.checked && state.until > unix() {
            return false;
        }
        state.checked = false;
        if state.until > unix() {
            return true;
        }
        let Ok(frame) = self.frame() else {
            return false;
        };
        if state.seq == frame.seq {
            return false;
        }
        state.seq = frame.seq;
        let area = walk::crop_frame(
            &frame,
            0,
            frame.height as i32 / 2,
            frame.width as usize,
            frame.height as usize / 2,
        );
        let seen = |key: &str| {
            self.assets
                .get(key)
                .is_some_and(|bm| find(&area, bm, 0, 0, 0, 0, 4).is_some())
        };
        if (seen("night/snow") || seen("night/grass"))
            && ![
                "day/ground",
                "day/dande",
                "day/stump",
                "day/pa",
                "day/clovb",
                "day/beesmas",
                "day/ant",
            ]
            .into_iter()
            .any(seen)
        {
            state.confidence += 1;
        } else {
            state.confidence = state.confidence.saturating_sub(2)
        }
        if state.confidence >= 6 {
            state.until = unix() + 300;
            state.confidence = 0;
        }
        self.night.set(state);
        state.until > unix()
    }
    pub(in crate::engine) fn collect_interrupt(&self) -> Option<crate::engine::End> {
        use crate::engine::End;
        let now = unix();
        if self.night_due(now) && self.detect_night() {
            return Some(End::Night);
        }
        (mondo_due(&self.cfg, now) || interrupt(&self.cfg, now)).then_some(End::Task)
    }
    fn night_due(&self, now: i64) -> bool {
        (due(&self.cfg, "NightMemoryMatch", 28800, now)
            || crate::engine::vicious::due(&self.cfg, now))
            && self.cfg.priority_list().iter().any(|s| s == "Night")
    }
    pub(in crate::engine) fn night_match(&mut self, f: &FieldConfig) -> Result<()> {
        if !self.night_due(unix()) || !self.detect_night() {
            return Ok(());
        }
        if !self.confirm_night()? {
            self.night.set(Night {
                checked: true,
                until: unix() + 30,
                ..Default::default()
            });
            return Ok(());
        }
        if due(&self.cfg, "NightMemoryMatch", 28800, unix()) {
            self.visit("NightMemoryMatch", f, false)?;
        }
        if crate::engine::vicious::due(&self.cfg, unix()) {
            self.vicious(f)?;
        }
        self.night.set(Night {
            checked: true,
            until: unix() + 300,
            ..Default::default()
        });
        Ok(())
    }
    fn mondo_seen(&self, buff: bool) -> Result<bool> {
        let frame = self.frame()?;
        let (key, area) = if buff {
            (
                "mondobuff",
                walk::crop_frame(&frame, 0, self.offset + 40, frame.width as usize, 70),
            )
        } else {
            (
                "mondo3",
                walk::crop_frame(
                    &frame,
                    frame.width as i32 - 400,
                    frame.height as i32 - 400,
                    400,
                    400,
                ),
            )
        };
        Ok(find(
            &area,
            self.assets.get(key).context("mondo template")?,
            0,
            0,
            0,
            0,
            50,
        )
        .is_some())
    }
    pub(in crate::engine) fn mondo(&mut self, f: &FieldConfig) -> Result<()> {
        if !mondo_due(&self.cfg, unix()) {
            return Ok(());
        }
        if self.mondo_seen(true)? {
            return self.stamp("MondoBuff");
        }
        let code = scripts::source(&self.cfg, "paths/gtp-mountaintop")?;
        self.reset()?;
        self.ctl.report("Mondo · Mountain Top");
        self.run_script(&code, f)?;
        self.steps(&[(14., "d")])?;
        self.input.key_press("sc033");
        let mut found = false;
        let mut absent = 0;
        let mut last = None;
        for i in 0..3600 {
            self.wait(250.)?;
            let frame = self.frame()?;
            if unix() % 3600 >= 900 || (!found && i >= 20) {
                break;
            }
            if last == Some(frame.seq) {
                continue;
            }
            last = Some(frame.seq);
            if combat::health_bar(&frame.data, frame.width as usize, true) {
                if !found {
                    if self.cfg.get("Collect", "MondoAction") != Some("Kill") {
                        self.ctl.report("Mondo · Buff");
                        self.wait(
                            self.cfg.get_int("Collect", "MondoSecs", 120).clamp(1, 900) as f64
                                * 1000.,
                        )?;
                        break;
                    }
                    self.ctl.report("Mondo · Kill");
                    found = true;
                }
                absent = 0;
            } else if found {
                absent += 1
            }
            if found && (absent >= 60 || (i % 4 == 0 && self.mondo_seen(false)?)) {
                self.mondo_loot()?;
                break;
            }
        }
        self.stamp("MondoBuff")
    }
    fn mondo_loot(&self) -> Result<()> {
        let (tc, afc) = match self.cfg.get("Collect", "MondoLootDirection") {
            Some("Ignore") => return Ok(()),
            Some("Left") => ("a", "d"),
            Some("Right") => ("d", "a"),
            _ if self.started.elapsed().subsec_nanos() % 2 == 0 => ("a", "d"),
            _ => ("d", "a"),
        };
        self.ctl.report("Mondo · Loot");
        self.input.key_press("sc033");
        self.steps(&[(7.5, "w d"), (7.5, tc)])?;
        if !self.cfg.get_bool("Settings", "DisableToolUse", false) {
            self.input.mouse_down("left")
        }
        let start = Instant::now();
        let result = (|| -> Result<()> {
            for k in [afc, tc].into_iter().cycle().take(12) {
                for _ in 0..5 {
                    if start.elapsed().as_secs() >= 45 {
                        return Ok(());
                    }
                    self.steps(&[(16., "w"), (1.5, k), (16., "s"), (1.5, k)])?;
                }
            }
            Ok(())
        })();
        self.input.mouse_up("left");
        result
    }
}
#[test]
fn mondo_window() {
    let mut cfg = Config::default();
    cfg.set("Collect", "MondoBuffCheck", "1");
    assert!(mondo_due(&cfg, 3600 + 839));
    assert!(!mondo_due(&cfg, 3600 + 840));
    cfg.set("Boost", "LastGlitter", "3599");
    assert!(!mondo_due(&cfg, 3600));
    cfg.set("Collect", "MondoAction", "Kill");
    assert!(mondo_due(&cfg, 3600));
    cfg.set("Collect", "LastMondoBuff", "3300");
    assert!(!mondo_due(&cfg, 3600));
}
