use super::super::*;

pub const SHRINE_ITEMS: &[&str] = &[
    "Strawberry",
    "Pineapple",
    "Blueberry",
    "BlueExtract",
    "CausticWax",
    "Enzymes",
    "FieldDice",
    "Glitter",
    "Glue",
    "Gumdrops",
    "HardWax",
    "LoadedDice",
    "MoonCharms",
    "Oil",
    "PurplePotion",
    "RedExtract",
    "SmoothDice",
    "SoftWax",
    "StarJelly",
    "Sunflower",
    "SwirledWax",
    "TropicalDrink",
    "Turpentine",
    "CloudVial",
    "AntPass",
];

pub const PRINTER_ITEMS: &[&str] = &["Basic", "Silver", "Gold", "Diamond", "Mythic"];

const SHRINE_PERIOD: i64 = 3600;
const PRINTER_PERIOD: i64 = 3600;

fn due(cfg: &Config, section: &str, check: &str, last: &str, period: i64, now: i64) -> bool {
    cfg.get_bool(section, check, false)
        && now.saturating_sub(cfg.get_int(section, last, 1)) > period
}

fn shrine_slot(cfg: &Config, rotation: usize) -> Option<(usize, &str, u32, Option<u32>)> {
    (0..2)
        .map(|offset| (rotation.saturating_sub(1) + offset) % 2 + 1)
        .find_map(|slot| {
            let item = cfg
                .get("Shrine", &format!("ShrineItem{slot}"))
                .unwrap_or("None");
            let amount = cfg
                .get_int("Shrine", &format!("ShrineAmount{slot}"), 0)
                .clamp(0, 999) as u32;
            let index = cfg
                .get("Shrine", &format!("ShrineIndex{slot}"))
                .unwrap_or("1");
            let remaining = if index.eq_ignore_ascii_case("Infinite") || index == "∞" {
                None
            } else {
                Some(index.parse::<u32>().unwrap_or(0))
            };
            (!item.is_empty() && item != "None" && amount > 0 && remaining != Some(0))
                .then_some((slot, item, amount, remaining))
        })
}

impl Engine {
    pub(in crate::engine) fn wind_shrine(&mut self, f: &FieldConfig) -> Result<()> {
        let now = unix();
        if due(
            &self.cfg,
            "Shrine",
            "ShrineCheck",
            "LastShrine",
            SHRINE_PERIOD,
            now,
        ) {
            self.shrine(f)?;
        }
        Ok(())
    }
    pub(super) fn donations(&mut self, f: &FieldConfig) -> Result<()> {
        let now = unix();
        if due(
            &self.cfg,
            "Collect",
            "StickerPrinterCheck",
            "LastStickerPrinter",
            PRINTER_PERIOD,
            now,
        ) {
            self.sticker_printer(f)?;
        }
        Ok(())
    }

    fn shrine(&mut self, f: &FieldConfig) -> Result<()> {
        let current = self.cfg.get_int("Shrine", "ShrineRot", 1).clamp(1, 2) as usize;
        let Some((slot, item, amount, remaining)) = shrine_slot(&self.cfg, current) else {
            self.cfg.set("Shrine", "ShrineCheck", "0");
            self.cfg.write()?;
            return Ok(());
        };

        let item = item.to_owned();
        let route = scripts::source(&self.cfg, "paths/gtc-windshrine")?;
        for attempt in 1..=2 {
            self.reset()?;
            self.ctl
                .report(format!("Traveling: Wind Shrine · {attempt}/2"));
            self.run_script(&route, f)?;
            self.wait(250.)?;
            if !self.e_prompt()? {
                continue;
            }
            self.moving(100., &["e"], true)?;
            self.wait(2100.)?;
            let frame = self.frame()?;
            let cx = frame.width as f64 * 0.515;
            let cy = frame.height as f64 * 0.535;
            self.input.click_at(
                frame.width as f64 / 2.,
                frame.height as f64 * 0.74 - 5.,
                "left",
            );
            self.wait(300.)?;

            let key = format!(
                "shrine/{}",
                item.to_ascii_lowercase().replace([' ', '-'], "")
            );
            let template = self
                .assets
                .get(&key)
                .with_context(|| format!("missing shrine bitmap: {key}"))?;
            let mut found = false;
            for _ in 0..60 {
                self.wait(150.)?;
                let screen = self.frame()?;
                let area = walk::crop_frame(&screen, cx as i32 - 250, cy as i32 - 100, 500, 300);
                if find(&area, template, 0, 0, 0, 0, 2).is_some() {
                    found = true;
                    break;
                }
                self.input.click_at(cx + 157., cy - 45., "left");
            }
            if !found {
                continue;
            }
            for _ in 1..amount {
                self.input.click_at(cx + 157., cy + 40., "left");
                self.wait(35.)?;
            }
            self.wait(300.)?;
            self.input.click_at(cx - 72., cy + 116., "left");
            self.stamp_shrine(slot, remaining)?;
            self.wait(2000.)?;
            for _ in 0..500 {
                let screen = self.frame()?;
                let top = screen.height * 2 / 3;
                let area = walk::crop_frame(
                    &screen,
                    screen.width as i32 / 2 - 50,
                    top as i32,
                    100,
                    (screen.height - top) as usize,
                );
                let Some((_, row)) = find(
                    &area,
                    self.assets.get("dialog").context("shrine dialog")?,
                    0,
                    0,
                    0,
                    0,
                    10,
                ) else {
                    break;
                };
                let y = top as f64 + row as f64;
                self.input
                    .click_at(frame.width as f64 / 2., y - 15., "left");
                self.wait(150.)?;
            }
            self.ctl.report("Collected: Wind Shrine");
            self.wait(500.)?;
            self.steps(&[
                (7., "d w"),
                (10., "w"),
                (10., "w d"),
                (7., "s"),
                (2., "d"),
                (3.75, "s"),
                (3., "a"),
            ])?;
            for _ in 0..4 {
                self.steps(&[(5., "a"), (1.5, "s"), (5., "d"), (1.5, "s")])?
            }
            for _ in 0..2 {
                self.steps(&[(15., "a"), (1., "w"), (15., "d"), (1., "w")])?
            }
            self.steps(&[(15., "a")])?;
            for _ in 0..4 {
                self.steps(&[(1.5, "w"), (5., "d"), (1.5, "w"), (5., "a")])?
            }
            return Ok(());
        }
        self.cfg.set("Shrine", "LastShrine", unix().to_string());
        self.cfg.write()
    }

    fn stamp_shrine(&mut self, slot: usize, remaining: Option<u32>) -> Result<()> {
        if let Some(left) = remaining {
            self.cfg.set(
                "Shrine",
                &format!("ShrineIndex{slot}"),
                left.saturating_sub(1).to_string(),
            );
        }
        self.cfg
            .set("Shrine", "ShrineRot", (slot % 2 + 1).to_string());
        self.cfg.set("Shrine", "LastShrine", unix().to_string());
        if shrine_slot(&self.cfg, slot % 2 + 1).is_none() {
            self.cfg.set("Shrine", "ShrineCheck", "0");
        }
        self.cfg.write()
    }

    fn sticker_printer(&mut self, f: &FieldConfig) -> Result<()> {
        let egg = self.cfg.get_or("Collect", "StickerPrinterEgg", "Basic");
        let egg = PRINTER_ITEMS
            .iter()
            .find(|item| item.eq_ignore_ascii_case(&egg))
            .copied()
            .context("Неизвестный тип яйца Sticker Printer")?;
        let route = scripts::source(&self.cfg, "paths/gtc-stickerprinter")?;
        let mut completed = false;
        for attempt in 1..=2 {
            self.reset()?;
            self.ctl
                .report(format!("Traveling: Sticker Printer · {attempt}/2"));
            self.run_script(&route, f)?;
            self.wait(250.)?;
            if !self.e_prompt()? {
                continue;
            }
            self.moving(100., &["e"], true)?;
            self.wait(500.)?;
            let frame = self.frame()?;
            let area = walk::crop_frame(
                &frame,
                frame.width as i32 / 2 + 150,
                frame.height as i32 * 4 / 10 + 160,
                100,
                60,
            );
            if let Some(cooldown) = self.assets.get("stickerprinterCD") {
                if find(&area, cooldown, 0, 0, 0, 0, 10).is_some() {
                    self.ctl.report("Detected: Sticker Printer on cooldown");
                    completed = true;
                    break;
                }
            }
            let x = match egg {
                "Basic" => -95.,
                "Silver" => -40.,
                "Gold" => 15.,
                "Diamond" => 70.,
                _ => 125.,
            };
            self.input.click_at(
                frame.width as f64 / 2. + x,
                frame.height as f64 * 0.4 - 20.,
                "left",
            );
            self.wait(200.)?;
            let frame = self.frame()?;
            let area = walk::crop_frame(
                &frame,
                frame.width as i32 / 2 + 150,
                frame.height as i32 * 4 / 10 + 160,
                100,
                60,
            );
            let confirm = self
                .assets
                .get("stickerprinterConfirm")
                .context("missing printer confirm bitmap")?;
            if find(&area, confirm, 0, 0, 0, 0, 10).is_none() {
                self.cfg.set("Collect", "StickerPrinterCheck", "0");
                self.ctl
                    .report("Error: no eggs left; Sticker Printer disabled");
                break;
            }
            self.input.click_at(
                frame.width as f64 / 2. + 225.,
                frame.height as f64 * 0.4 + 195.,
                "left",
            );
            let mut confirmed = false;
            for _ in 0..16 {
                self.wait(250.)?;
                if let Some((x, y)) = self.button("yes")? {
                    self.input.click_at(x, y, "left");
                    confirmed = true;
                    self.wait(400.)?;
                } else if confirmed {
                    break;
                }
            }
            ensure!(
                confirmed && self.button("yes")?.is_none(),
                "Sticker Printer: проверьте подтверждение"
            );
            self.stamp("StickerPrinter")?;
            self.wait(8000.)?;
            self.ctl
                .report(format!("Collected: Sticker Printer ({egg} Egg)"));
            completed = true;
            break;
        }
        if completed && self.cfg.get_bool("Collect", "StickerPrinterCheck", false) {
            self.cfg
                .set("Collect", "LastStickerPrinter", unix().to_string());
        }
        self.cfg.write()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exported_item_lists_are_nonempty_and_eggs_are_ordered() {
        let assets = Assets::load(std::path::Path::new(".")).unwrap();
        for item in SHRINE_ITEMS {
            assert!(assets.contains(&format!("shrine/{item}")), "{item}")
        }
        for key in ["dialog", "stickerprinterCD", "stickerprinterConfirm"] {
            assert!(assets.contains(key), "{key}")
        }
        assert_eq!(
            PRINTER_ITEMS,
            &["Basic", "Silver", "Gold", "Diamond", "Mythic"]
        );
    }

    #[test]
    fn shrine_selection_skips_empty_and_depleted_slots_and_wraps() {
        let mut cfg = Config::default();
        cfg.set("Shrine", "ShrineItem1", "Blueberry");
        cfg.set("Shrine", "ShrineAmount1", "4");
        cfg.set("Shrine", "ShrineIndex1", "0");
        cfg.set("Shrine", "ShrineItem2", "Treat");
        cfg.set("Shrine", "ShrineAmount2", "2");
        cfg.set("Shrine", "ShrineIndex2", "Infinite");
        assert_eq!(shrine_slot(&cfg, 1), Some((2, "Treat", 2, None)));
        assert_eq!(shrine_slot(&cfg, 2), Some((2, "Treat", 2, None)));
    }

    #[test]
    fn due_respects_enabled_flag_and_strict_period() {
        let mut cfg = Config::default();
        cfg.set("Collect", "StickerPrinterCheck", "1");
        cfg.set("Collect", "LastStickerPrinter", "100");
        assert!(!due(
            &cfg,
            "Collect",
            "StickerPrinterCheck",
            "LastStickerPrinter",
            3600,
            3700
        ));
        assert!(due(
            &cfg,
            "Collect",
            "StickerPrinterCheck",
            "LastStickerPrinter",
            3600,
            3701
        ));
        cfg.set("Collect", "StickerPrinterCheck", "0");
        assert!(!due(
            &cfg,
            "Collect",
            "StickerPrinterCheck",
            "LastStickerPrinter",
            3600,
            9000
        ));
    }
}
