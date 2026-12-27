use super::*;
mod cave;
mod crab;
mod stump;
pub(super) use stump::active_honey;

pub const LIST: [(&str, &str, i64); 5] = [
    ("TunnelBear", "Tunnel Bear", 172800),
    ("KingBeetle", "King Beetle", 86400),
    ("StumpSnail", "Stump Snail", 345600),
    ("Commando", "Commando Chick", 1800),
    ("CocoCrab", "Coconut Crab", 129600),
];

pub fn defaults(section: &mut crate::config::Section) {
    for (key, _, _) in LIST {
        section
            .entry(format!("{key}Check"))
            .or_insert_with(|| "0".into());
        section
            .entry(format!("Last{key}"))
            .or_insert_with(|| "1".into());
    }
    for (key, val) in [
        ("KingBeetleAmuletMode", "1"),
        ("ShellAmuletMode", "1"),
        ("KingBeetleBabyCheck", "0"),
        ("TunnelBearBabyCheck", "0"),
        ("SnailTime", "15"),
        ("ChickTime", "15"),
        ("InputSnailHealth", "100"),
        ("InputChickHealth", "100"),
        ("ChickLevel", "10"),
    ] {
        section.entry(key.into()).or_insert_with(|| val.into());
    }
}

fn delay(cfg: &Config, seconds: i64) -> i64 {
    seconds * (100 - cfg.get_int("Collect", "MonsterRespawnTime", 0).clamp(0, 40)) / 100
}
fn ready(cfg: &Config, key: &str, seconds: i64) -> Option<i64> {
    cfg.get_bool("Collect", &format!("{key}Check"), false)
        .then(|| {
            cfg.get_int("Collect", &format!("Last{key}"), 1)
                .saturating_add(delay(cfg, seconds) + 1)
        })
}
pub(super) fn next(cfg: &Config) -> Option<i64> {
    LIST.iter()
        .filter_map(|&(key, _, secs)| ready(cfg, key, secs))
        .min()
}

impl Engine {
    fn search_boss(&self, interval: f64) -> Result<bool> {
        for _ in 0..20 {
            if self.boss_health(false)? {
                return Ok(true);
            }
            self.wait(interval)?;
        }
        Ok(false)
    }
    fn boss_reset(&self) -> Result<()> {
        self.reset()?;
        self.wait((50 - self.cfg.get_int("Settings", "HiveBees", 50).clamp(30, 50)) as f64 * 1000.)
    }
    fn retry_boss(&mut self, key: &str, wait: i64) -> Result<bool> {
        let (_, _, period) = LIST.iter().find(|b| b.0 == key).context("unknown boss")?;
        self.cfg.set(
            "Collect",
            &format!("Last{key}"),
            (unix() - delay(&self.cfg, *period) + wait).to_string(),
        );
        self.ctl
            .report(format!("{key}: повтор через {} мин", wait / 60));
        Ok(false)
    }
    fn boss_loot(&self, length: f64, count: usize, key: &str) -> Result<()> {
        for _ in 0..count {
            self.steps(&[(length, "w"), (1.5, key), (length, "s"), (1.5, key)])?;
        }
        Ok(())
    }
    pub(super) fn bosses(&mut self, f: &FieldConfig) -> Result<()> {
        for (key, label, seconds) in LIST {
            if !ready(&self.cfg, key, seconds).is_some_and(|t| t <= unix()) {
                continue;
            }
            self.check()?;
            let last = format!("Last{key}");
            let before = self.cfg.get_int("Collect", &last, 1);
            self.ctl.report(format!("Boss: {label}"));
            let result = match key {
                "CocoCrab" => self.crab(f),
                "Commando" | "StumpSnail" => self.stump(f, key == "StumpSnail"),
                _ => self.cave(f, key == "TunnelBear"),
            };
            self.input.release_all();
            if result? {
                self.ctl.stats.lock().unwrap().bosses += 1;
                let total = self
                    .cfg
                    .get_int("Status", "TotalBossKills", 0)
                    .saturating_add(1);
                self.cfg.set("Status", "TotalBossKills", total.to_string());
                self.cfg.set(
                    "Status",
                    "SessionBossKills",
                    self.ctl.stats.lock().unwrap().bosses.to_string(),
                );
                self.cfg.set("Collect", &last, unix().to_string());
            } else if self.cfg.get_int("Collect", &last, 1) == before {
                self.cfg.set(
                    "Collect",
                    &last,
                    (unix() - delay(&self.cfg, seconds) + seconds.min(7200)).to_string(),
                );
            }
            self.cfg.save_if_dirty()?;
        }
        Ok(())
    }
    fn boss_health(&self, damaged_only: bool) -> Result<bool> {
        let frame = self.frame()?;
        Ok(combat::health_bar(
            &frame.data,
            frame.width as usize,
            damaged_only,
        ))
    }
    fn boss_message(&self, name: &str, tolerance: u32) -> Result<bool> {
        let frame = self.frame()?;
        let w = frame.width.min(480);
        let h = frame.height.min(350);
        let area = walk::crop_frame(
            &frame,
            (frame.width - w) as i32,
            (frame.height - h) as i32,
            w as usize,
            h as usize,
        );
        Ok(find(
            &area,
            self.assets.get(name).context("boss notification")?,
            0,
            0,
            0,
            0,
            tolerance,
        )
        .is_some())
    }
    fn baby_love(&self) -> Result<bool> {
        let frame = self.frame()?;
        let area = walk::crop_frame(&frame, 0, self.offset + 45, frame.width as usize, 50);
        Ok(find(
            &area,
            self.assets.get("blove").context("Baby Love")?,
            0,
            0,
            0,
            0,
            25,
        )
        .is_some())
    }
    fn boss_amulet(&self, mode: i64) -> Result<bool> {
        for attempt in 0..10 {
            let Some((x, y)) = self.amulet()? else {
                return Ok(attempt > 0);
            };
            self.input.mouse_up("left");
            ensure!(
                mode == 1,
                "Выберите амулет вручную в Sober. Макрос остановлен."
            );
            self.input.click_at(x, y, "left");
            self.wait(300.)?;
        }
        ensure!(self.amulet()?.is_none(), "Не удалось подтвердить Keep Old");
        Ok(true)
    }
}
#[test]
fn timers() {
    let mut cfg = Config::load("/dev/null").unwrap();
    cfg.ensure_defaults();
    assert_eq!(next(&cfg), None);
    cfg.set("Collect", "KingBeetleCheck", "1");
    cfg.set("Collect", "MonsterRespawnTime", "40");
    assert_eq!(next(&cfg), Some(51842));
    cfg.set("Collect", "CommandoCheck", "1");
    assert_eq!(next(&cfg), Some(1082));
    cfg.set("Collect", "BugrunInterruptCheck", "1");
    assert_eq!(
        combat::gather_limit(&cfg, 1080, Duration::from_secs(30)),
        Duration::from_secs(2)
    );
}
