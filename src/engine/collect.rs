use super::*;
pub mod blender;
pub mod donation;
pub(super) mod memory;
pub use memory::ITEMS as MATCH_ITEMS;
mod events;
pub(super) use events::Night;

fn seasonal(name: &str) -> bool {
    matches!(
        name,
        "Stockings"
            | "Wreath"
            | "Feast"
            | "Gingerbread"
            | "SnowMachine"
            | "Candles"
            | "Samovar"
            | "LidArt"
            | "GummyBeacon"
            | "RBPDelevel"
            | "WinterMemoryMatch"
    )
}
pub fn beesmas(cfg: &Config, now: i64) -> bool {
    cfg.get_int("Settings", "EnableBeesmasTime", 0) > now
}
pub(super) fn allowed(cfg: &Config, name: &str, now: i64) -> bool {
    (!seasonal(name) || beesmas(cfg, now))
        && !(name == "CoconutDis"
            && cfg.get_bool("Boost", "CoconutBoosterCheck", false)
            && cfg.get_bool("Boost", "BoostChaserCheck", false))
}
fn route(name: &str) -> String {
    name.replace("MemoryMatch", "mm").to_ascii_lowercase()
}
fn interrupt(cfg: &Config, now: i64) -> bool {
    let winter = cfg.get_bool("Collect", "BeesmasGatherInterruptCheck", false);
    let memory = cfg.get_bool("Collect", "MemoryMatchInterruptCheck", false);
    COLLECT.iter().any(|&(name, delay)| {
        ((winter && seasonal(name) && name != "Wreath")
            || (memory && name.ends_with("MemoryMatch") && name != "NightMemoryMatch"))
            && due(cfg, name, delay, now)
    })
}
impl Engine {
    fn stamp(&mut self, name: &str) -> Result<()> {
        self.cfg
            .set("Collect", &format!("Last{name}"), unix().to_string());
        self.cfg.save_if_dirty()
    }
    fn press_e(&self) -> Result<bool> {
        if !self.e_prompt()? {
            return Ok(false);
        }
        self.moving(100., &["e"], true)?;
        self.ctl.stats.lock().unwrap().collected += 1;
        Ok(true)
    }
    pub(super) fn steps(&self, moves: &[(f64, &str)]) -> Result<()> {
        for &(tiles, keys) in moves {
            self.moving(tiles, &keys.split_whitespace().collect::<Vec<_>>(), false)?;
        }
        Ok(())
    }
    pub(super) fn amulet(&self) -> Result<Option<(f64, f64)>> {
        let frame = self.frame()?;
        let x = frame.width as i32 / 2 - 250;
        let area = walk::crop_frame(&frame, x, 0, 500, frame.height as usize);
        Ok(find(
            &area,
            self.assets.get("keep").context("keep")?,
            0,
            0,
            0,
            0,
            2,
        )
        .map(|(i, j)| ((x + i as i32 + 10) as f64, (j + 10) as f64)))
    }
    fn ant_challenge(&self) -> Result<()> {
        self.steps(&[(12., "w d"), (4., "w")])?;
        self.wait(500.)?;
        for round in 0..2 {
            if self.press_e()? {
                self.ctl.report("Ant Challenge");
                self.wait(500.)?;
                self.input.key_press("sc002");
                self.steps(&[(9., "s"), (3., "d w"), (1., "w")])?;
                self.input.mouse_down("left");
                let result = (|| -> Result<()> {
                    for _ in 0..300 {
                        self.wait(1000.)?;
                        if let Some((x, y)) = self.amulet()? {
                            self.input.mouse_up("left");
                            self.ctl.report("Ant Amulet: Keep");
                            self.input.click_at(x, y, "left");
                            self.wait(500.)?;
                            ensure!(self.amulet()?.is_none(), "Ant: закройте окно амулета");
                            break;
                        }
                    }
                    Ok(())
                })();
                self.input.mouse_up("left");
                return result;
            }
            if round != 0
                || !self.cfg.get_bool("Collect", "AntPassBuyCheck", false)
                || !self.visible("passnone")?
            {
                break;
            }
            self.steps(&[(6., "a"), (10., "s a")])?;
            self.wait(200.)?;
            if !self.press_e()? {
                break;
            }
            self.wait(500.)?;
            self.steps(&[(10., "w d"), (6., "d")])?;
            self.wait(200.)?;
        }
        Ok(())
    }
    fn glue_entry(&self) -> Result<bool> {
        let pos = self.locate_item("gumdrops")?;
        if let Some(y) = pos {
            self.drag_inventory(y, self.frame()?.as_ref())?;
        }
        self.inventory(false)?;
        if pos.is_none() {
            return Ok(false);
        }
        self.wait(500.)?;
        self.steps(&[(6., "w")])?;
        self.wait(500.)?;
        Ok(true)
    }
    pub(super) fn collect(&mut self, f: &FieldConfig) -> Result<()> {
        for &(name, delay) in COLLECT {
            if name == "AntPass" {
                self.blender(f)?;
            }
            if matches!(name, "NightMemoryMatch" | "Wreath") || !due(&self.cfg, name, delay, unix())
            {
                continue;
            }
            self.visit(name, f, false)?;
        }
        self.donations(f)
    }
    fn visit(&mut self, name: &str, f: &FieldConfig, from_clock: bool) -> Result<()> {
        self.collect_visit(name, f, from_clock, false)
    }
    pub(super) fn quest_ant(&mut self, f: &FieldConfig) -> Result<()> {
        self.collect_visit("AntPass", f, false, true)
    }
    fn collect_visit(
        &mut self,
        name: &str,
        f: &FieldConfig,
        from_clock: bool,
        quest: bool,
    ) -> Result<()> {
        let path = route(name);
        let memory = name.ends_with("MemoryMatch");
        if memory && self.amulet()?.is_some() {
            bail!("Memory Match: закройте окно амулета")
        }
        let code = scripts::source(&self.cfg, &format!("paths/gtc-{path}"))?;
        let challenge = quest
            || name == "AntPass"
                && self
                    .cfg
                    .get_or("Collect", "AntPassAction", "Pass")
                    .eq_ignore_ascii_case("Challenge");
        for attempt in 1..=if name == "Wreath" { 1 } else { 2 } {
            let shortcut = from_clock && attempt == 1;
            if name != "Wreath" && !shortcut {
                self.reset()?;
                if challenge {
                    self.wait(18000.)?;
                }
            }
            self.ctl.report(format!("Collect: {name} · {attempt}"));
            if shortcut {
                self.wait(500.)?;
                self.input.key_down("w");
                self.walk(6.5, 0.)?;
                self.moving(100., &["sc039"], true)?;
                self.walk(6.5, 0.)?;
                self.input.key_up("w");
                self.steps(&[(24.5, "d"), (3., "w")])?;
            } else {
                self.run_script(&code, f)?;
            }
            self.wait(250.)?;
            if name == "GlueDis" && !self.glue_entry()? {
                continue;
            }
            let pass = matches!(name, "AntPass" | "RoboPass");
            let full = pass && self.visible("passfull")?;
            let cooldown = pass && self.visible("passcooldown")?;
            let pressed = !full && !cooldown && self.press_e()?;
            if !pressed && !full && !cooldown {
                continue;
            }
            if !memory {
                self.stamp(name)?;
            }
            if full {
                self.ctl.report(format!("{name}: 10/10"));
            }
            if cooldown {
                self.ctl.report(format!("{name}: cooldown"));
            }
            if memory {
                self.wait(1500.)?;
                let result = self.memory_match(&path);
                if matches!(result, Ok(false)) {
                    self.defer_match(name)?;
                    self.ctl.report(format!(
                        "{name}: после E не найден заголовок игры · повтор через 5 мин"
                    ));
                } else {
                    self.stamp(name)?;
                    result?;
                }
            } else if challenge {
                // A normal Collect run can satisfy the quest earlier in this rotation.
                self.cfg.set("Quests", "LastQuestAnt", unix().to_string());
                self.cfg.save_if_dirty()?;
                self.wait(500.)?;
                self.ant_challenge()?;
                self.cfg.set("Quests", "LastQuestAnt", unix().to_string());
                self.cfg.save_if_dirty()?;
            } else if name == "Clock" && due(&self.cfg, "Stockings", 3580, unix()) {
                self.visit("Stockings", f, true)?;
            } else {
                self.loot_collect(name)?;
            }
            return Ok(());
        }
        self.ctl.stats.lock().unwrap().missed += 1;
        if memory {
            self.defer_match(name)?;
            self.ctl.report(format!(
                "{name}: не найдено приглашение E · повтор через 5 мин"
            ));
        } else if name != "Wreath" {
            self.stamp(name)?
        }
        Ok(())
    }
    fn defer_match(&mut self, name: &str) -> Result<()> {
        let delay = COLLECT
            .iter()
            .find(|(k, _)| *k == name)
            .context("Memory Match cooldown")?
            .1;
        self.cfg.set(
            "Collect",
            &format!("Last{name}"),
            (unix() - delay + 300).to_string(),
        );
        self.cfg.save_if_dirty()
    }
    pub(super) fn wreath(&mut self, f: &FieldConfig) -> Result<()> {
        if due(&self.cfg, "Wreath", 1800, unix()) {
            self.visit("Wreath", f, false)?;
            self.steps(&[(4., "s"), (12., "w d"), (24., "a"), (6., "s a")])?;
        }
        Ok(())
    }
    fn loot_collect(&mut self, name: &str) -> Result<()> {
        match name {
            "Stockings" => {
                self.wait(500.)?;
                self.steps(&[(8., "w"), (2.5, "s"), (3., "d")])?;
                for key in ["d", "a"] {
                    self.moving(500., &["sc039"], true)?;
                    let start = Instant::now();
                    self.steps(&[(3., key)])?;
                    self.wait((600. - start.elapsed().as_secs_f64() * 1000.).max(0.))?;
                    if key == "d" {
                        self.steps(&[(9., "a")])?
                    }
                }
                self.steps(&[(6., "d")])
            }
            "Wreath" | "Feast" | "Samovar" | "LidArt" => {
                let (pause, width, gap, count) = match name {
                    "Wreath" => (4000., 6., 1.25, 3),
                    "Feast" => (3000., 5., 1.5, 2),
                    "Samovar" => (5000., 6., 1.25, 3),
                    _ => (5000., 4.5, 1.25, 2),
                };
                self.wait(pause)?;
                let (a, b, c) = if name == "Wreath" {
                    self.steps(&[(1., "s"), (4.5, "s a"), (1., "a")])?;
                    ("w", "s", "d")
                } else {
                    self.steps(&[(if name == "Samovar" { 4. } else { 3. }, "w d")])?;
                    if name != "LidArt" {
                        self.steps(&[(1., "d")])?
                    }
                    ("s", "w", "a")
                };
                for _ in 0..count {
                    self.steps(&[(width, a), (gap, c), (width, b), (gap, c)])?
                }
                self.steps(&[(width, a)])
            }
            "Candles" => {
                self.wait(4000.)?;
                self.steps(&[(4., "w"), (6., "d"), (10., "a")])
            }
            "SnowMachine" | "Honeystorm" => {
                if name == "SnowMachine" {
                    self.steps(&[(18., "a"), (7., "d"), (11., "w"), (2., "a")])?;
                    self.wait(1000.)?;
                    if self.cfg.get_bool("Collect", "HoneystormCheck", false) && self.press_e()? {
                        self.stamp("Honeystorm")?;
                    }
                }
                if !self.cfg.get_bool("Settings", "DisableToolUse", false) {
                    self.input.mouse_down("left")
                }
                let result = (|| -> Result<()> {
                    self.steps(&[(11., "w")])?;
                    for _ in 0..2 {
                        for k in ["w", "s"] {
                            for _ in 0..3 {
                                self.steps(&[(20., "a"), (3., k), (20., "d"), (3., k)])?;
                            }
                            if k == "w" {
                                self.steps(&[(1.5, "w")])?
                            }
                        }
                    }
                    Ok(())
                })();
                self.input.mouse_up("left");
                result
            }
            "RoyalJellyDis" => self.wait(10500.),
            "GlueDis" => self.wait(1000.),
            "Gingerbread" => self.wait(3000.),
            _ => self.wait(500.),
        }
    }
}

#[test]
fn all_routes_and_prompts() {
    let cfg = Config::default();
    for &(name, _) in COLLECT {
        scripts::source(&cfg, &format!("paths/gtc-{}", route(name))).unwrap();
    }
    let assets = Assets::load(std::path::Path::new(".")).unwrap();
    for (item, _) in MATCH_ITEMS {
        for i in 1..=2 {
            assert!(assets.contains(&format!("MM{item}{i}")), "{item}{i}")
        }
    }
    for key in [
        "MMBorder",
        "MMEmptyTile",
        "MMTitle",
        "MMTitleWide",
        "Chances1",
        "gumdrops",
        "passnone",
        "passcooldown",
        "passfull",
        "keep",
        "mondobuff",
        "mondo3",
        "night/grass",
        "night/snow",
    ] {
        assert!(assets.contains(key), "{key}");
    }
}
#[test]
fn seasonal_interrupts() {
    let mut c = Config::default();
    for k in ["WinterMemoryMatchCheck", "MemoryMatchInterruptCheck"] {
        c.set("Collect", k, "1")
    }
    assert!(!interrupt(&c, 20000));
    c.set("Settings", "EnableBeesmasTime", "30000");
    assert!(interrupt(&c, 20000));
    c.set("Collect", "LastWinterMemoryMatch", "20000");
    assert!(!interrupt(&c, 20001));
    c.set("Collect", "BeesmasGatherInterruptCheck", "1");
    c.set("Collect", "WreathCheck", "1");
    assert!(!interrupt(&c, 20001));
    c.set("Collect", "GummyBeaconCheck", "1");
    c.set("Settings", "EnableBeesmasTime", "40000");
    assert!(interrupt(&c, 30000));
    c.set("Settings", "MoveMethod", "Walk");
    assert!(!interrupt(&c, 30000));
}
