use super::*;
use crate::bugs::{Bug, BUGS};

// Each monster group shares a cooldown, even when it spans several fields.
fn ready_at(cfg: &Config, bug: &Bug) -> Option<i64> {
    cfg.get_bool("Collect", bug.check, false)
        .then(|| respawn(cfg, bug))
        .flatten()
}
pub(super) fn respawn(cfg: &Config, bug: &Bug) -> Option<i64> {
    if cfg.get_int("Settings", "HiveBees", 50) < bug.bees {
        return None;
    }
    let reduction = cfg.get_int("Collect", "MonsterRespawnTime", 0).clamp(0, 40);
    let delay = bug.cooldown * (100 - reduction) / 100;
    Some(
        cfg.get_int("Collect", bug.last, 1)
            .saturating_add(delay + 1),
    )
}

pub(super) fn gather_limit(cfg: &Config, now: i64, duration: Duration) -> Duration {
    if !cfg.get_bool("Collect", "BugrunInterruptCheck", false)
        || !cfg.priority_list().iter().any(|t| t == "Bugrun")
    {
        return duration;
    }
    BUGS.iter()
        .filter_map(|b| ready_at(cfg, b))
        .chain(super::bosses::next(cfg))
        .min()
        .map(|t| duration.min(Duration::from_secs(t.saturating_sub(now).max(0) as u64)))
        .unwrap_or(duration)
}

// nm_HealthDetection uses a vertical run of four identical pixels, either
// green (remaining HP) or dark red (damage). Probe every fourth row first.
fn health_visible(rgba: &[u8], width: usize) -> bool {
    health_bar(rgba, width, false)
}
pub(super) fn health_bar(rgba: &[u8], width: usize, damaged_only: bool) -> bool {
    if width == 0 {
        return false;
    }
    let stride = width * 4;
    let height = rgba.len() / stride;
    for y in (3..height).step_by(4) {
        let row = y * stride;
        for (x, pixel) in rgba[row..row + stride].chunks_exact(4).enumerate() {
            let color = &pixel[..3];
            if (damaged_only || color != [31, 231, 68]) && color != [107, 19, 26] {
                continue;
            }
            let matches = |r: usize| {
                let i = r * stride + x * 4;
                &rgba[i..i + 3] == color
            };
            let above = (y - 3..y).rev().take_while(|&r| matches(r)).count();
            if above == 3
                || (y + 1..height.min(y + 4))
                    .take_while(|&r| matches(r))
                    .count()
                    + above
                    >= 3
            {
                return true;
            }
        }
    }
    false
}

impl Engine {
    fn wait_health(&mut self, visible: bool) -> Result<bool> {
        let mut consecutive = 0;
        let mut previous = None;
        let timeout = if visible { 3 } else { 60 };
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(timeout) {
            if !visible {
                self.hotbar("Attacking")?;
            }
            self.check()?;
            let frame = self.frame()?;
            if previous != Some(frame.seq) {
                previous = Some(frame.seq);
                if health_visible(&frame.data, frame.width as usize) == visible {
                    consecutive += 1;
                    if visible || consecutive >= 10 {
                        return Ok(true);
                    }
                } else {
                    consecutive = 0;
                }
            }
            self.wait(150.)?;
        }
        Ok(false)
    }

    fn encounter(&mut self, bug: &Bug, base: &FieldConfig) -> Result<bool> {
        let mut field = base.clone();
        field.name = bug.field.to_string();
        let path = scripts::source(&self.cfg, &format!("paths/gtf-{}", field.path_name()))?;
        let loot_key = bug.check.replace("Check", "Loot");
        let loot = self
            .cfg
            .get_bool("Collect", &loot_key, false)
            .then(|| ahk::Program::from_json(bug.loot))
            .transpose()?;
        for attempt in 1..=2 {
            self.reset()?;
            let bees = self.cfg.get_int("Settings", "HiveBees", 50).clamp(0, 50);
            self.wait((50 - bees).min(20) as f64 * 1000.)?;
            self.ctl.report(format!(
                "Bugrun: {} · {} · {attempt}/2",
                bug.name, bug.field
            ));
            self.run_script(&path, &field)?;
            if !self.wait_health(true)? {
                continue;
            }
            self.ctl
                .report(format!("Атака: {} · {}", bug.name, bug.field));
            self.input.send_string("{sc149 4}");
            if !self.cfg.get_bool("Settings", "DisableToolUse", false) {
                self.input.mouse_down("left");
            }
            let cleared = self.wait_health(false)?;
            self.input.send_string("{sc151 4}");
            if cleared {
                if let Some(program) = &loot {
                    self.ctl.report(format!("Подбор: {}", bug.field));
                    self.run_script(program, &field)?;
                }
            }
            self.input.release_all();
            return Ok(cleared);
        }
        Ok(false)
    }

    pub(super) fn bugrun(&mut self, base: &FieldConfig) -> Result<()> {
        self.bug_groups(base, None)
    }
    pub(super) fn bug_groups(
        &mut self,
        base: &FieldConfig,
        requested: Option<&[&str]>,
    ) -> Result<()> {
        let now = unix();
        let due: Vec<_> = BUGS
            .iter()
            .filter(|b| {
                match requested {
                    None => ready_at(&self.cfg, b),
                    Some(groups) if groups.contains(&b.check) => respawn(&self.cfg, b),
                    _ => None,
                }
                .is_some_and(|t| t <= now)
            })
            .collect();
        for (i, bug) in due.iter().enumerate() {
            // Clover and Pineapple each host two groups. Use either group's
            // loot preference, but make only one trip to the field.
            if !due[..i].iter().any(|b| b.field == bug.field) {
                let route = due
                    .iter()
                    .copied()
                    .find(|b| {
                        b.field == bug.field
                            && self.cfg.get_bool(
                                "Collect",
                                &b.check.replace("Check", "Loot"),
                                false,
                            )
                    })
                    .unwrap_or(bug);
                let result = self.encounter(route, base);
                self.input.release_all();
                if !result? {
                    self.ctl
                        .report(format!("Bugrun: {} · бой не подтверждён", bug.field));
                }
            }
            // Record attempts only once the entire group has been visited.
            if !due[i + 1..].iter().any(|other| other.last == bug.last) {
                self.cfg.set("Collect", bug.last, unix().to_string());
                self.cfg.write()?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hp_requires_four_matching_pixels() {
        for y in 0..=4 {
            for color in [[31, 231, 68], [107, 19, 26]] {
                let mut data = [0; 8 * 12];
                for row in y..y + 3 {
                    data[row * 12 + 8..row * 12 + 11].copy_from_slice(&color);
                }
                assert!(!health_visible(&data, 3));
                data[(y + 3) * 12 + 8..(y + 3) * 12 + 11].copy_from_slice(&color);
                assert!(health_visible(&data, 3));
            }
        }
    }
    #[test]
    fn respawn_and_gather_interrupt() {
        let mut cfg = Config::default();
        let spider = BUGS
            .iter()
            .find(|b| b.check == "BugrunSpiderCheck")
            .unwrap();
        let limit = Duration::from_secs(2000);
        cfg.set("Collect", spider.check, "1");
        cfg.set("Collect", spider.last, "1000");
        cfg.set("Collect", "MonsterRespawnTime", "40");
        assert_eq!(ready_at(&cfg, spider), Some(2099));
        assert_eq!(gather_limit(&cfg, 1000, limit), limit);
        cfg.set("Collect", "BugrunInterruptCheck", "1");
        assert_eq!(gather_limit(&cfg, 1000, limit).as_secs(), 1099);
        cfg.set("Settings", "HiveBees", "4");
        assert_eq!(gather_limit(&cfg, 1000, limit), limit);
    }
}
