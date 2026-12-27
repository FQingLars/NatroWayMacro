use super::*;
mod hotbar;
mod sticker;

pub fn defaults(s: &mut crate::config::Section) {
    for (k, v) in [
        ("BoostChaserCheck", "0"),
        ("CoconutBoosterCheck", "0"),
        ("MountainTopBoosterCheck", "1"),
        ("StickerStackCheck", "0"),
        ("LastStickerStack", "1"),
        ("StickerStackItem", "Tickets"),
        ("StickerStackMode", "0"),
        ("StickerStackTimer", "900"),
        ("StickerStackHive", "0"),
        ("StickerStackCub", "0"),
        ("StickerStackVoucher", "0"),
        ("AutoFieldBoostActive", "0"),
        ("AutoFieldBoostRefresh", "12.5"),
        ("AFBFieldEnable", "0"),
        ("AFBHoursLimitEnable", "0"),
        ("AFBHoursLimit", "0.01"),
        ("FieldLastBoosted", "1"),
        ("FieldLastBoostedBy", "None"),
        ("FieldNextBoostedBy", "None"),
        ("FieldBoostStacks", "0"),
        ("LastGlitter", "1"),
        ("LastWhirligig", "1"),
        ("LastMicroConverter", "1"),
        ("LastEnzymes", "1"),
        ("AFBdiceUsed", "0"),
        ("AFBglitterUsed", "0"),
    ] {
        s.entry(k.into()).or_insert_with(|| v.into());
    }
    for item in ["Dice", "Glitter"] {
        for (k, v) in [
            ("Enable", "0"),
            ("Hotbar", "None"),
            ("LimitEnable", "1"),
            ("Limit", "1"),
        ] {
            s.entry(format!("AFB{item}{k}")).or_insert_with(|| v.into());
        }
    }
    for i in 2..=7 {
        for (k, v) in [
            ("HotbarWhile", "Never"),
            ("HotbarTime", "900"),
            ("HotbarMax", "0"),
            ("LastHotkey", "1"),
        ] {
            s.entry(format!("{k}{i}")).or_insert_with(|| v.into());
        }
    }
}

fn enabled(cfg: &Config, k: &str) -> bool {
    cfg.get_bool("Boost", k, false)
}
fn age(cfg: &Config, k: &str, now: i64) -> i64 {
    now.saturating_sub(cfg.get_int("Boost", k, 1))
}
fn used(item: &str) -> &'static str {
    if item == "Dice" {
        "AFBdiceUsed"
    } else {
        "AFBglitterUsed"
    }
}
pub fn conflict(cfg: &Config) -> bool {
    let mut previous = None;
    for item in ["Dice", "Glitter"] {
        if !enabled(cfg, &format!("AFB{item}Enable")) {
            continue;
        }
        let n = cfg.get_int("Boost", &format!("AFB{item}Hotbar"), 0);
        if !(2..=7).contains(&n)
            || previous == Some(n)
            || cfg
                .get("Boost", &format!("HotbarWhile{n}"))
                .is_some_and(|s| !s.eq_ignore_ascii_case("Never"))
        {
            return true;
        }
        previous = Some(n);
    }
    false
}
fn slot(cfg: &Config, item: &str) -> Option<i64> {
    let n = cfg.get_int("Boost", &format!("AFB{item}Hotbar"), 0);
    if !(2..=7).contains(&n)
        || !enabled(cfg, &format!("AFB{item}Enable"))
        || cfg
            .get("Boost", &format!("HotbarWhile{n}"))
            .is_some_and(|s| !s.eq_ignore_ascii_case("Never"))
    {
        return None;
    }
    if cfg.get_bool("Boost", &format!("AFB{item}LimitEnable"), true)
        && cfg.get_int("Boost", used(item), 0).max(0)
            >= cfg.get_int("Boost", &format!("AFB{item}Limit"), 1)
    {
        return None;
    }
    Some(n)
}
fn refresh_due(cfg: &Config, field: &str, now: i64) -> bool {
    let elapsed = age(cfg, "FieldLastBoosted", now);
    cfg.get("Boost", "BoostField").is_some_and(|s| s != field)
        || elapsed < 0
        || elapsed as f64
            >= cfg
                .get_f64("Boost", "AutoFieldBoostRefresh", 12.5)
                .clamp(8., 15.)
                * 60.
}
fn choose(cfg: &Config, field: &str, now: i64, active: bool) -> Option<(&'static str, i64)> {
    if conflict(cfg) {
        return None;
    }
    let dice = slot(cfg, "Dice");
    let glitter = slot(cfg, "Glitter");
    let last_dice = cfg
        .get("Boost", "FieldLastBoostedBy")
        .is_some_and(|s| s.eq_ignore_ascii_case("dice"))
        && age(cfg, "FieldLastBoosted", now) < 900
        && cfg.get("Boost", "BoostField").is_none_or(|s| s == field);
    if !active && !(last_dice && glitter.is_some()) && age(cfg, "LastDice", now) >= 3 {
        if let Some(n) = dice {
            return Some(("Dice", n));
        }
    }
    if age(cfg, "LastGlitter", now) >= 900 && (dice.is_none() || last_dice || active) {
        return glitter.map(|n| ("Glitter", n));
    }
    None
}
fn stacks(field: &str) -> i64 {
    match field {
        "Blue Flower" | "Mushroom" | "Sunflower" | "Dandelion" => 3,
        "Spider" | "Clover" | "Pineapple" => 2,
        _ => 1,
    }
}
impl Engine {
    pub(super) fn has_boost(&self, field: &str) -> Result<bool> {
        let frame = self.frame()?;
        let bar = walk::crop_frame(&frame, 0, self.offset + 36, frame.width as usize, 38);
        Ok([0, 1].into_iter().any(|variant| {
            self.assets
                .group("boost", &format!("{}{variant}", field.replace(' ', "")))
                .is_some_and(|icon| boost_icon(&bar, icon))
        }))
    }
    fn auto_due(&mut self, field: &str) -> Result<bool> {
        if !enabled(&self.cfg, "AutoFieldBoostActive") || enabled(&self.cfg, "BoostChaserCheck") {
            return Ok(false);
        }
        if enabled(&self.cfg, "AFBHoursLimitEnable")
            && self.started.elapsed().as_secs_f64()
                >= self.cfg.get_f64("Boost", "AFBHoursLimit", 0.01) * 3600.
        {
            self.cfg.set("Boost", "AutoFieldBoostActive", "0");
            self.cfg.write()?;
            self.ctl.report("Auto Field Boost: достигнут лимит времени");
            return Ok(false);
        }
        Ok(refresh_due(&self.cfg, field, unix()))
    }
    fn boosted(&mut self, field: &str, source: &str, amount: i64) -> Result<()> {
        let now = unix();
        let old = if self.cfg.get("Boost", "BoostField") == Some(field)
            && (0..900).contains(&age(&self.cfg, "FieldLastBoosted", now))
        {
            self.cfg.get_int("Boost", "FieldBoostStacks", 0).clamp(0, 4)
        } else {
            0
        };
        self.cfg.set("Boost", "BoostField", field);
        self.cfg.set("Boost", "FieldLastBoosted", now.to_string());
        self.cfg.set("Boost", "FieldLastBoostedBy", source);
        self.cfg.set(
            "Boost",
            "FieldBoostStacks",
            (old + amount).min(4).to_string(),
        );
        let next = if source == "dice" && slot(&self.cfg, "Glitter").is_some() {
            "glitter"
        } else if slot(&self.cfg, "Dice").is_some() {
            "dice"
        } else if slot(&self.cfg, "Glitter").is_some() {
            "glitter"
        } else {
            "None"
        };
        self.cfg.set("Boost", "FieldNextBoostedBy", next);
        self.ctl.report(format!("Boost: {field} · {source}"));
        self.cfg.write()
    }
    pub(super) fn auto_booster(&mut self, f: &FieldConfig) -> Result<()> {
        if !self.auto_due(&f.name)? || !enabled(&self.cfg, "AFBFieldEnable") {
            return Ok(());
        }
        if let Some((name, fields)) = BOOSTERS
            .into_iter()
            .find(|(_, fields)| fields.contains(&f.name.as_str()))
        {
            if unix().saturating_sub(self.cfg.get_int("Collect", &format!("Last{name}Boost"), 1))
                > 2700
                && !self.has_boost(&f.name)?
            {
                self.use_booster(f, name, fields)?;
                if self.has_boost(&f.name)? {
                    let source = match name {
                        "Red" => "rbooster",
                        "Blue" => "bbooster",
                        _ => "mbooster",
                    };
                    self.boosted(&f.name, source, stacks(&f.name))?;
                }
            }
        }
        Ok(())
    }
    pub(super) fn auto_items(&mut self, f: &FieldConfig) -> Result<()> {
        if !self.auto_due(&f.name)? {
            return Ok(());
        }
        let active = self.has_boost(&f.name)?;
        if active
            && (self.cfg.get("Boost", "BoostField") != Some(&f.name)
                || age(&self.cfg, "FieldLastBoosted", unix()) >= 900)
        {
            return self.boosted(&f.name, "external", 1);
        }
        let Some((item, n)) = choose(&self.cfg, &f.name, unix(), active) else {
            return Ok(());
        };
        if self.e_prompt()? || self.button("yes")?.is_some() {
            return Ok(());
        }
        self.check()?;
        let count = self
            .cfg
            .get_int("Boost", used(item), 0)
            .max(0)
            .saturating_add(1);
        self.cfg.set("Boost", used(item), count.to_string());
        self.cfg
            .set("Boost", &format!("Last{item}"), unix().to_string());
        if slot(&self.cfg, item).is_none() {
            self.cfg.set("Boost", &format!("AFB{item}Enable"), "0");
            if !enabled(&self.cfg, "AFBFieldEnable")
                && !enabled(&self.cfg, "AFBDiceEnable")
                && !enabled(&self.cfg, "AFBGlitterEnable")
            {
                self.cfg.set("Boost", "AutoFieldBoostActive", "0");
            }
        }
        // Reserve the attempt before sending input, including on pause or disconnect.
        self.cfg.write()?;
        self.ctl.report(format!("Boost: {item} · {n} · #{count}"));
        self.input.key_press(&n.to_string());
        self.input.check()?;
        self.wait(2000.)?;
        if self.has_boost(&f.name)? {
            self.boosted(&f.name, &item.to_ascii_lowercase(), 1)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn conflicting_hotbar_never_spends() {
        let mut c = Config::default();
        c.ensure_defaults();
        for item in ["Dice", "Glitter"] {
            c.set("Boost", &format!("AFB{item}Enable"), "1");
            c.set("Boost", &format!("AFB{item}Hotbar"), "3");
        }
        assert_eq!(choose(&c, "Rose", 5000, false), None);
        c.set("Boost", "AFBDiceHotbar", "4");
        c.set("Boost", "HotbarWhile4", "Always");
        assert_eq!(choose(&c, "Rose", 5000, true), None);
    }
    #[test]
    fn item_rotation() {
        let mut c = Config::default();
        c.ensure_defaults();
        for (k, v) in [
            ("AFBDiceEnable", "1"),
            ("AFBGlitterEnable", "1"),
            ("AFBDiceHotbar", "2"),
            ("AFBGlitterHotbar", "3"),
        ] {
            c.set("Boost", k, v);
        }
        assert_eq!(choose(&c, "Rose", 5000, false), Some(("Dice", 2)));
        c.set("Boost", "FieldLastBoosted", "5000");
        c.set("Boost", "FieldLastBoostedBy", "dice");
        assert!(!refresh_due(&c, "Rose", 5749));
        assert!(refresh_due(&c, "Rose", 5750));
        assert_eq!(choose(&c, "Rose", 5750, true), Some(("Glitter", 3)));
        c.set("Boost", "LastGlitter", "5100");
        assert_eq!(choose(&c, "Rose", 5750, true), None);
        c.set("Boost", "AFBdiceUsed", "1");
        assert_eq!(choose(&c, "Rose", 5901, false), None);
        assert_eq!(choose(&c, "Rose", 6000, false), Some(("Glitter", 3)));
    }
    #[test]
    fn coconut_priority() {
        let mut c = Config::default();
        for k in ["CoconutBoosterCheck", "BoostChaserCheck"] {
            c.set("Boost", k, "1");
        }
        c.set("Collect", "CoconutDisCheck", "1");
        c.set("Boost", "FieldBooster1", "Blue");
        assert_eq!(next_booster(&c, None, 20000).unwrap().0, "Coconut");
        c.set("Collect", "LastCoconutDis", "20000");
        assert!(next_booster(&c, None, 20900).is_none());
        assert_eq!(next_booster(&c, None, 20901).unwrap().0, "Blue");
        assert!(!due(&c, "CoconutDis", 14400, 40000));
    }
}
