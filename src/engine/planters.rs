use super::growth::GROWTH;
use super::*;
mod plus;
pub use plus::{defaults, PRIORITIES};
const P: &str = "Planters";
pub const TIMES: &[&str] = &[
    "30 mins", "1 hour", "2 hours", "3 hours", "4 hours", "5 hours", "6 hours",
];
pub const ITEMS: &[&str] = &[
    "None",
    "Plastic",
    "Candy",
    "Blue Clay",
    "Red Clay",
    "Tacky",
    "Pesticide",
    "Heat Treated",
    "Hydroponic",
    "Petal",
    "Planter of Plenty",
    "Paper",
    "Ticket",
];

fn interval(cfg: &Config) -> Result<i64> {
    let value = cfg.get("General", "MHarvestInterval").unwrap_or("2 hours");
    let i = TIMES
        .iter()
        .position(|v| *v == value)
        .context("Invalid MHarvestInterval")?;
    Ok(if i == 0 { 1800 } else { i as i64 * 3600 })
}
pub fn item_id(name: &str) -> String {
    if name.eq_ignore_ascii_case("Planter of Plenty") {
        "PlanterOfPlenty".into()
    } else {
        format!("{}Planter", name.replace(' ', ""))
    }
}
fn nectar(field: &str) -> Option<&'static str> {
    Some(match field {
        "Dandelion" | "Bamboo" | "Pine Tree" => "Comforting",
        "Coconut" | "Strawberry" | "Blue Flower" => "Refreshing",
        "Pineapple" | "Sunflower" | "Pumpkin" => "Satisfying",
        "Stump" | "Spider" | "Mushroom" | "Rose" => "Motivating",
        "Pepper" | "Mountain Top" | "Clover" | "Cactus" => "Invigorating",
        _ => return None,
    })
}
#[derive(Debug, Clone)]
struct Plant {
    full: bool,
    slot: usize,
    cycle: usize,
    item: String,
    field: String,
}
#[derive(Debug, PartialEq, Clone, Copy)]
enum Placement {
    Placed,
    Missing,
    Occupied,
    Limit,
    Outside,
    Unconfirmed,
}

fn notice(area: &crate::image::Image, assets: &Assets) -> Result<Option<Placement>> {
    for (name, outcome) in [
        ("3planters", Placement::Limit),
        ("planteralready", Placement::Occupied),
        ("standing", Placement::Outside),
    ] {
        let template = assets.get(name).context("Missing planter notice")?;
        if find(area, template, 0, 0, 0, 0, 30).is_some() {
            return Ok(Some(outcome));
        }
    }
    Ok(None)
}

fn selected(cfg: &Config, slot: usize, excluded: &[String]) -> Option<Plant> {
    let section = format!("Slot {slot}");
    if cfg
        .get(&section, &format!("MSlot{slot}Cycle1Field"))
        .is_none_or(|v| v.is_empty() || v == "None")
    {
        return None;
    }
    let start = cfg
        .get_int(P, &format!("PlanterManualCycle{slot}"), 1)
        .clamp(1, 9) as usize;
    for offset in 0..9 {
        let cycle = (start - 1 + offset) % 9 + 1;
        let prefix = format!("MSlot{slot}Cycle{cycle}");
        let read = |key: &str| cfg.get(&section, &format!("{prefix}{key}")).unwrap_or("");
        let field = read("Field");
        let name = read("Planter");
        if nectar(field).is_none() || !ITEMS[1..].iter().any(|v| v.eq_ignore_ascii_case(name)) {
            continue;
        }
        let item = item_id(name);
        if excluded.iter().any(|v| v == field || v == &item) {
            continue;
        }
        if (1..=3).any(|s| {
            cfg.get(P, &format!("PlanterName{s}"))
                .is_some_and(|n| n.eq_ignore_ascii_case(&item))
                || cfg.get(P, &format!("PlanterField{s}")) == Some(field)
        }) {
            continue;
        }
        if !matches!(read("AutoFull"), "" | "Timed" | "Full") {
            return None;
        }
        return Some(Plant {
            full: read("AutoFull") == "Full",
            slot,
            cycle,
            item,
            field: field.to_owned(),
        });
    }
    None
}
impl Plant {
    fn glitter_due(&self, cfg: &Config, now: i64, at_planting: bool) -> bool {
        let s = self.slot;
        let remaining = cfg
            .get_int(P, &format!("PlanterHarvestTime{s}"), 0)
            .saturating_sub(now);
        self.cycle != 0
            && remaining > 0
            && cfg.get_bool(P, &format!("PlanterGlitterC{s}"), false)
            && cfg.get_int(P, &format!("PlanterGlitter{s}"), 0) == 0
            && !cfg.get_bool(P, &format!("PlanterHarvestNow{s}"), false)
            && !cfg.get_bool(P, &format!("MPlanterHold{s}"), false)
            && now.saturating_sub(cfg.get_int("Boost", "LastGlitter", 0)) >= 900
            && (at_planting
                || (self.full
                    && self
                        .growth()
                        .is_ok_and(|(_, _, hours)| remaining >= (1800. * hours).round() as i64)))
    }
    fn record_glitter(&self, cfg: &mut Config, now: i64) {
        let key = format!("PlanterHarvestTime{}", self.slot);
        let remaining = cfg.get_int(P, &key, now).saturating_sub(now).max(0);
        cfg.set("Boost", "LastGlitter", now.to_string());
        cfg.set(P, &format!("PlanterGlitter{}", self.slot), now.to_string());
        let shortened = (i128::from(remaining) * 3 / 4) as i64;
        cfg.set(P, &key, (now + shortened).to_string());
    }
    fn recover(&self, cfg: &mut Config, in_inventory: bool) -> bool {
        if !in_inventory {
            return false;
        }
        let s = self.slot;
        let prefix = format!("MSlot{s}Cycle{}", self.cycle);
        let section = format!("Slot {s}");
        let advance = self.cycle != 0
            && cfg.get(&section, &format!("{prefix}Field")) == Some(self.field.as_str())
            && cfg
                .get(&section, &format!("{prefix}Planter"))
                .is_some_and(|name| item_id(name).eq_ignore_ascii_case(&self.item));
        let mut cleared = self.clone();
        if !advance {
            cleared.cycle = 0;
        }
        cleared.save(cfg, None);
        true
    }
    fn protected(&self, cfg: &Config) -> bool {
        self.full && !cfg.get_bool(P, &format!("PlanterHarvestNow{}", self.slot), false)
    }
    fn growth(&self) -> Result<(f64, f64, f64)> {
        GROWTH
            .iter()
            .find(|r| r.0 == self.field)
            .and_then(|r| r.1.iter().find(|v| v.0.eq_ignore_ascii_case(&self.item)))
            .map(|&(_, n, g, h)| (n, g, h))
            .context("Unknown planter growth time")
    }
    fn save(&self, cfg: &mut Config, harvest: Option<i64>) {
        let s = self.slot;
        let planted = harvest.is_some();
        let glitter = planted
            && self.cycle != 0
            && cfg.get_bool(
                &format!("Slot {s}"),
                &format!("MSlot{s}Cycle{}Glitter", self.cycle),
                false,
            );
        let cycle = if planted {
            self.cycle
        } else {
            self.cycle % 9 + 1
        };
        for (key, value) in [
            (
                "PlanterName",
                if planted { self.item.as_str() } else { "None" },
            ),
            (
                "PlanterField",
                if planted { self.field.as_str() } else { "None" },
            ),
            (
                "PlanterNectar",
                if planted {
                    nectar(&self.field).unwrap_or("None")
                } else {
                    "None"
                },
            ),
            ("PlanterHarvestNow", "0"),
            ("MPlanterHold", "0"),
            ("MPlanterSmoking", "0"),
            ("PlanterGlitterC", if glitter { "1" } else { "0" }),
            ("PlanterGlitter", "0"),
            (
                "PlanterHarvestFull",
                if !planted {
                    ""
                } else if self.full {
                    "Full"
                } else {
                    "Timed"
                },
            ),
            ("PlanterEstPercent", "0"),
        ] {
            cfg.set(P, &format!("{key}{s}"), value);
        }
        cfg.set(
            P,
            &format!("PlanterHarvestTime{s}"),
            harvest.unwrap_or(2147483647).to_string(),
        );
        if self.cycle != 0 {
            cfg.set(P, &format!("PlanterManualCycle{s}"), cycle.to_string());
        }
    }
}
fn puff(cfg: &Config, s: usize) -> bool {
    cfg.get_int(P, "PlanterMode", 0) == 1
        && cfg.get_bool(P, "MPuffModeA", false)
        && cfg.get_bool(P, &format!("MPuffMode{s}"), false)
        && !cfg.get_bool(P, &format!("PlanterHarvestNow{s}"), false)
}
fn reset_hold(cfg: &mut Config, s: usize) {
    let empty = cfg
        .get(P, &format!("PlanterField{s}"))
        .is_none_or(|v| matches!(v, "" | "None"));
    if empty || !puff(cfg, s) {
        for key in ["MPlanterHold", "MPlanterSmoking"] {
            cfg.set(P, &format!("{key}{s}"), "0");
        }
    }
    if empty {
        cfg.set(P, &format!("PlanterHarvestNow{s}"), "0");
    }
}
pub(super) fn gather_interrupt(cfg: &Config, now: i64) -> bool {
    (1..=3).any(|s| {
        cfg.get_bool(P, &format!("MPlanterGather{s}"), false) && harvest_due(cfg, s, now).is_some()
    })
}

fn harvest_due(cfg: &Config, s: usize, now: i64) -> Option<Plant> {
    let get = |key: &str| cfg.get(P, &format!("{key}{s}")).unwrap_or("");
    let flag = |key: &str| cfg.get_bool(P, &format!("{key}{s}"), false);
    let plus = cfg.get_int(P, "PlanterMode", 1) == 2;
    if !plus
        && (!matches!(get("PlanterHarvestFull"), "Timed" | "Full")
            || (flag("MPlanterHold") && !flag("PlanterHarvestNow")))
    {
        return None;
    }
    let time = get("PlanterHarvestTime").parse::<i64>().ok()?;
    let item = get("PlanterName");
    let field = get("PlanterField");
    if (!flag("PlanterHarvestNow") && (time <= 0 || time > now))
        || nectar(field).is_none()
        || !ITEMS[1..]
            .iter()
            .any(|n| item_id(n).eq_ignore_ascii_case(item))
    {
        return None;
    }
    Some(Plant {
        full: if plus {
            cfg.get_bool(P, "HarvestFullGrown", false)
        } else {
            get("PlanterHarvestFull") == "Full"
        },
        slot: s,
        field: field.into(),
        item: item.into(),
        cycle: if plus {
            0
        } else {
            cfg.get_int(P, &format!("PlanterManualCycle{s}"), 1)
                .clamp(1, 9) as usize
        },
    })
}

pub(super) fn gather_field(cfg: &mut Config, base: &FieldConfig) -> Option<FieldConfig> {
    let mode = cfg.get_int(P, "PlanterMode", 0);
    let manual = mode == 1 && cfg.get_bool(P, "MPlanterGatherA", false);
    if !manual && !(mode == 2 && cfg.get_bool(P, "GotoPlanterField", false)) {
        return None;
    }
    let last = cfg.get_int(P, "LastPlanterGatherSlot", 3).clamp(1, 3);
    for i in 0..3 {
        let s = if manual { (last + i) % 3 + 1 } else { 3 - i };
        if manual
            && (!cfg.get_bool(P, &format!("MPlanterGather{s}"), false)
                || cfg.get_bool(P, &format!("MPlanterHold{s}"), false))
        {
            continue;
        }
        let name = cfg.get_or(P, &format!("PlanterField{s}"), "None");
        if nectar(&name).is_none() {
            continue;
        }
        if manual {
            cfg.set(P, "LastPlanterGatherSlot", s.to_string());
        }
        let mut temp = cfg.clone();
        crate::field_defaults::apply(&mut temp, base.slot, &name);
        return Some(temp.field_slot(base.slot));
    }
    None
}

fn progress(data: &[u8], width: usize) -> Option<f64> {
    if width == 0 {
        return None;
    }
    let stride = width * 4;
    let height = data.len() / stride;
    for y in 0..height.saturating_sub(7) {
        let column = |x: usize, c: [u8; 3], n: usize| {
            (0..n).all(|r| {
                let p = (y + r) * stride + x * 4;
                data[p..p + 3] == c
            })
        };
        let mut x = 0;
        while x < width {
            if !column(x, [134, 213, 112], 8) {
                x += 1;
                continue;
            }
            let start = x;
            while x < width && column(x, [134, 213, 112], 2) {
                x += 1;
            }
            let end = x;
            while x < width && column(x, [86, 120, 72], 8) {
                x += 1;
            }
            if x > end && x - start >= 10 {
                return Some((end - start) as f64 / (x - start) as f64);
            }
        }
    }
    None
}
impl Engine {
    pub(super) fn update_growth(&mut self, field: &str, rejected: bool) -> Result<()> {
        let mode = self.cfg.get_int(P, "PlanterMode", 0);
        for s in 1..=3 {
            let full = match mode {
                1 => self.cfg.get(P, &format!("PlanterHarvestFull{s}")) == Some("Full"),
                2 => self.cfg.get_bool(P, "HarvestFullGrown", false),
                _ => false,
            };
            if !full || self.cfg.get(P, &format!("PlanterField{s}")) != Some(field) {
                continue;
            }
            let key = format!("PlanterHarvestTime{s}");
            let Some(plant) = harvest_due(&self.cfg, s, i64::MAX) else {
                continue;
            };
            let duration = plant.growth()?.2 * 3600.;
            if !plant.protected(&self.cfg) {
                continue;
            }
            let expected = 1. - (self.cfg.get_int(P, &key, 0) as f64 - unix() as f64) / duration;
            self.input.send_string("{sc149 4}");
            let estimate = (|| -> Result<Option<f64>> {
                let mut reference = expected;
                let mut seq = None;
                for _ in 0..5 {
                    self.wait(200.)?;
                    let f = self.frame()?;
                    if seq == Some(f.seq) {
                        continue;
                    }
                    seq = Some(f.seq);
                    if let Some(value) = progress(&f.data, f.width as usize) {
                        if (value - reference).abs() <= 0.10 {
                            return Ok(Some(value));
                        }
                        reference = value;
                        self.wait(2000.)?;
                    }
                }
                Ok(None)
            })();
            self.input.send_string("{sc151 4}");
            let remaining = match estimate? {
                Some(p) => {
                    self.ctl
                        .report(format!("Full · {field} · {:.0}%", 100. * p));
                    ((1. - p) * duration).round() as i64
                }
                None if rejected => {
                    self.ctl
                        .report("Full: рост не распознан, повтор через 5 мин");
                    300
                }
                None => continue,
            };
            let delay = if rejected {
                remaining.max(1)
            } else {
                remaining.max(0)
            };
            self.cfg.set(P, &key, (unix() + delay).to_string());
            self.cfg.write()?;
        }
        Ok(())
    }
    fn inventory_open(&self) -> Result<bool> {
        let frame = self.frame()?;
        let strip = walk::crop_frame(&frame, 0, self.offset + 72, 350, 80);
        Ok(find(
            &strip,
            self.assets.get("itemmenu").context("itemmenu")?,
            0,
            0,
            0,
            0,
            2,
        )
        .is_some())
    }
    pub(super) fn inventory(&self, open: bool) -> Result<()> {
        for _ in 0..3 {
            if self.inventory_open()? == open {
                return Ok(());
            }
            self.input.click_at(30., (self.offset + 120) as f64, "left");
            self.input.move_to(350., (self.offset + 100) as f64);
            self.wait(500.)?;
        }
        ensure!(
            self.inventory_open()? == open,
            "Inventory did not change state"
        );
        Ok(())
    }
    pub(super) fn button(&self, key: &str) -> Result<Option<(f64, f64)>> {
        let frame = self.frame()?;
        let (x, y) = (frame.width as i32 / 2 - 250, frame.height as i32 / 2 - 52);
        let area = walk::crop_frame(&frame, x, y, 500, 150);
        let yes = self.assets.get(key).context("planter dialog")?;
        Ok(find(&area, yes, 0, 0, 0, 0, 2).map(|(i, j)| {
            (
                (x + (i + yes.width / 2) as i32) as f64,
                (y + (j + yes.height / 2) as i32) as f64,
            )
        }))
    }
    fn dialog(&self) -> Result<Option<(f64, f64)>> {
        self.button("yes")
    }
    fn confirm_plant(&self) -> Result<()> {
        for _ in 0..30 {
            self.wait(100.)?;
            if let Some((x, y)) = self.dialog()? {
                self.input.click_at(x, y, "left");
                self.input.move_to(350., (self.offset + 100) as f64);
                self.wait(600.)?;
                ensure!(
                    self.dialog()?.is_none(),
                    "Planter confirmation still visible"
                );
                return Ok(());
            }
        }
        bail!("Planter confirmation missing; check the game and planter slot")
    }
    fn planting_notice(&self, frame: &Frame) -> Result<Option<Placement>> {
        let (x, y) = (frame.width / 2, frame.height / 2);
        let area = walk::crop_frame(
            frame,
            x as i32,
            y as i32,
            (frame.width - x) as usize,
            (frame.height - y) as usize,
        );
        notice(&area, &self.assets)
    }
    fn placement_result(&self) -> Result<Placement> {
        for _ in 0..30 {
            self.wait(100.)?;
            if let Some(result) = self.planting_notice(self.frame()?.as_ref())? {
                return Ok(result);
            }
            if let Some((x, y)) = self.dialog()? {
                self.input.click_at(x, y, "left");
                self.input.move_to(350., (self.offset + 100) as f64);
                let clicked = Instant::now();
                let mut fresh = false;
                for _ in 0..12 {
                    self.wait(100.)?;
                    let frame = self.frame()?;
                    if frame.captured_at <= clicked {
                        continue;
                    }
                    fresh |= frame.captured_at.duration_since(clicked) >= Duration::from_secs(1);
                    if let Some(result) = self.planting_notice(&frame)? {
                        return Ok(result);
                    }
                }
                ensure!(
                    self.dialog()?.is_none(),
                    "Planter confirmation still visible"
                );
                return Ok(if fresh {
                    Placement::Placed
                } else {
                    Placement::Unconfirmed
                });
            }
        }
        Ok(Placement::Unconfirmed)
    }
    pub(super) fn locate_item(&self, item: &str) -> Result<Option<f64>> {
        let icon = self.assets.get(item).context("missing planter bitmap")?;
        let marker = self
            .assets
            .get("item")
            .context("missing inventory marker")?;
        let top = self.offset + 150;
        self.inventory(true)?;
        self.input.move_to(30., (top + 50) as f64);
        for step in 0..70 {
            self.wait(160.)?;
            let frame = self.frame()?;
            let height = frame.height as i32 - top;
            ensure!(height >= 100, "Inventory too small");
            let area = walk::crop_frame(&frame, 0, top, 306, height as usize);
            ensure!(
                find(&area, marker, 0, 0, 6, 0, 2).is_some(),
                "Inventory not visible"
            );
            if let Some((_, y)) = find(&area, icon, 0, 0, 0, height - 50, 10) {
                return Ok(Some((top + y as i32 + 40) as f64));
            }
            if step == 4 {
                for _ in 0..100 {
                    self.input.wheel("down", 1);
                    self.wait(50.)?;
                }
            } else {
                self.input.wheel("up", 1);
            }
        }
        Ok(None)
    }
    fn place_item(&self, item: &str) -> Result<Placement> {
        let Some(y) = self.locate_item(item)? else {
            return Ok(Placement::Missing);
        };
        ensure!(
            self.dialog()?.is_none(),
            "Unexpected prompt before planting"
        );
        let frame = self.frame()?;
        if self.planting_notice(&frame)?.is_some() {
            return Ok(Placement::Unconfirmed);
        }
        self.drag_inventory(y, &frame)?;
        self.placement_result()
    }
    pub(super) fn drag_inventory(&self, y: f64, frame: &Frame) -> Result<()> {
        self.input.move_to(30., y);
        self.wait(100.)?;
        self.input.mouse_down("left");
        self.input
            .move_to_smooth(frame.width as f64 / 2., frame.height as f64 / 2., 75.);
        self.input.mouse_up("left");
        Ok(())
    }
    fn use_glitter(&mut self, plant: &Plant, f: &FieldConfig, at_planting: bool) -> Result<()> {
        if !plant.glitter_due(&self.cfg, unix(), at_planting) {
            return Ok(());
        }
        if !at_planting {
            self.planter_travel(plant, f)?;
        }
        let Some(y) = self.locate_item("glitter")? else {
            self.ctl.report("Glitter не найден в инвентаре");
            return self.inventory(false);
        };
        let frame = self.frame()?;
        if plant.glitter_due(&self.cfg, unix(), at_planting)
            && self.dialog()?.is_none()
            && self.planting_notice(&frame)?.is_none()
        {
            self.drag_inventory(y, &frame)?;
            // Save before a cancellable wait: a pause must not repeat a consumable.
            plant.record_glitter(&mut self.cfg, unix());
            self.cfg.write()?;
            self.ctl
                .report(format!("Glitter · {} · слот {}", plant.field, plant.slot));
            self.wait(500.)?;
        }
        self.inventory(false)
    }
    fn planter_travel(&mut self, plant: &Plant, f: &FieldConfig) -> Result<()> {
        let mut field = f.clone();
        field.name = plant.field.clone();
        let path = scripts::source(&self.cfg, &format!("paths/gtp-{}", field.path_name()))?;
        self.reset()?;
        self.ctl.report(format!(
            "Planter {} · {} · {}",
            plant.slot, plant.field, plant.item
        ));
        self.run_script(&path, &field)?;
        self.wait(500.)
    }
    pub(super) fn planters(&mut self, f: &FieldConfig) -> Result<()> {
        let mode = self.cfg.get_int(P, "PlanterMode", 0);
        if !matches!(mode, 1 | 2) {
            return Ok(());
        }
        let auto = mode == 2;
        if auto {
            let levels = self.nectar_levels()?;
            plus::optimize(&mut self.cfg, levels, &f.name, unix());
        }
        for s in 1..=3 {
            if !auto {
                reset_hold(&mut self.cfg, s);
                self.cfg.save_if_dirty()?;
            }
            if !auto
                && self
                    .cfg
                    .get(&format!("Slot {s}"), &format!("MSlot{s}Cycle1Field"))
                    .is_none_or(|v| v.is_empty() || v == "None")
            {
                continue;
            }
            let Some(plant) = harvest_due(&self.cfg, s, unix()) else {
                if !auto {
                    if let Some(growing) = harvest_due(&self.cfg, s, i64::MAX) {
                        self.use_glitter(&growing, f, false)?;
                    }
                }
                continue;
            };
            let mut found = false;
            for _ in 0..2 {
                self.planter_travel(&plant, f)?;
                for _ in 0..5 {
                    if self.e_prompt()? {
                        found = true;
                        break;
                    }
                    self.wait(200.)?;
                }
                if found {
                    break;
                }
            }
            if !found {
                self.ctl
                    .report(format!("Слот {s}: нет E, проверяю инвентарь"));
                let present = self.locate_item(&plant.item)?.is_some();
                self.inventory(false)?;
                if plant.recover(&mut self.cfg, present) {
                    self.cfg.write()?;
                    self.ctl
                        .report(format!("Слот {s} освобождён: {} в инвентаре", plant.item));
                } else {
                    self.ctl
                        .report(format!("Слот {s} сохранён: {} не найден", plant.item));
                }
                continue;
            }
            ensure!(
                self.dialog()?.is_none() && self.button("no")?.is_none(),
                "Unexpected prompt before harvest"
            );
            if puff(&self.cfg, s) {
                self.update_growth(&plant.field, false)?;
                if harvest_due(&self.cfg, s, unix()).is_some() {
                    self.cfg.set(P, &format!("MPlanterHold{s}"), "1");
                    self.cfg.write()?;
                    self.ctl.report(format!(
                        "Puff Mode · слот {s} · {} · сбор отложен",
                        plant.field
                    ));
                }
                continue;
            }
            let protected = plant.protected(&self.cfg);
            let mut rejected = false;
            self.moving(100., &["e"], true)?;
            for _ in 0..50 {
                self.wait(100.)?;
                if protected {
                    if let Some((x, y)) = self.button("no")? {
                        self.input.click_at(x, y, "left");
                        self.input.move_to(350., (self.offset + 100) as f64);
                        self.wait(500.)?;
                        ensure!(
                            self.button("no")?.is_none() && self.dialog()?.is_none(),
                            "Full: dialog still visible"
                        );
                        rejected = true;
                        break;
                    }
                } else if self.dialog()?.is_some() {
                    self.confirm_plant()?;
                    break;
                }
            }
            if rejected {
                self.update_growth(&plant.field, true)?;
                continue;
            }
            ensure!(
                self.dialog()?.is_none() && self.button("no")?.is_none(),
                "Unresolved harvest prompt"
            );
            ensure!(!self.e_prompt()?, "Harvest not confirmed");
            plant.save(&mut self.cfg, None);
            self.cfg.write()?;
            if self.cfg.get_bool(
                P,
                if auto {
                    "GatherPlanterLoot"
                } else {
                    "MGatherPlanterLoot"
                },
                true,
            ) {
                self.wait(1000.)?;
                if auto {
                    self.moving(7., &["s", "d"], false)?;
                } else {
                    self.moving(
                        1500. * (1800. / self.speed).round() / 100.,
                        &["s", "d"],
                        true,
                    )?;
                }
                for _ in 0..5 {
                    for key in ["w", "s"] {
                        self.moving(9., &[key], false)?;
                        self.moving(1.5, &["a"], false)?;
                    }
                }
            }
            if auto && self.cfg.get_bool(P, "ConvertFullBagHarvest", false) && self.pack()? >= 95 {
                let mut field = f.clone();
                field.name = plant.field.clone();
                let path = scripts::source(&self.cfg, &format!("paths/wf-{}", field.path_name()))?;
                self.run_script(&path, &field)?;
                self.convert()?;
            }
        }
        let mut excluded = Vec::new();
        for s in 1..=3 {
            if self
                .cfg
                .get(P, &format!("PlanterField{s}"))
                .unwrap_or("None")
                != "None"
                || self
                    .cfg
                    .get(P, &format!("PlanterName{s}"))
                    .unwrap_or("None")
                    != "None"
            {
                continue;
            }
            loop {
                let levels = if auto { self.nectar_levels()? } else { [0.; 5] };
                let choice = if auto {
                    plus::select(&self.cfg, s, &f.name, levels, &excluded)
                } else {
                    selected(&self.cfg, s, &excluded)
                };
                let Some(plant) = choice else {
                    break;
                };
                let seconds = if plant.full {
                    (plant.growth()?.2 * 3600.).round() as i64
                } else if auto {
                    0
                } else {
                    interval(&self.cfg)?
                };
                let mut result = Placement::Outside;
                for _ in 0..2 {
                    self.planter_travel(&plant, f)?;
                    result = self.place_item(&plant.item)?;
                    if result != Placement::Outside {
                        break;
                    }
                    self.inventory(false)?;
                    self.ctl
                        .report(format!("Слот {s}: персонаж вне поля {}", plant.field));
                }
                if result != Placement::Placed {
                    self.inventory(false)?;
                    match result {
                        Placement::Limit => {
                            if auto {
                                let limit =
                                    self.cfg.get_int(P, "MaxAllowedPlanters", 3).clamp(1, 3) - 1;
                                self.cfg.set(P, "MaxAllowedPlanters", limit.to_string());
                                self.cfg.write()?;
                                self.ctl.report(format!("Уже установлены 3 плантатора. Лимит Planters+ снижен до {limit}"));
                            } else {
                                self.ctl.report("Уже установлены 3 плантатора");
                            }
                            return Ok(());
                        }
                        Placement::Occupied => {
                            self.ctl.report(format!("Поле {} уже занято", plant.field));
                            excluded.push(plant.field);
                        }
                        Placement::Missing => {
                            self.ctl.report(format!("Не найден: {}", plant.item));
                            excluded.push(plant.item);
                        }
                        Placement::Outside => break,
                        Placement::Unconfirmed => {
                            self.ctl.report(format!("Слот {s}: посадка не подтверждена, пропускаю посадки до следующего обхода"));
                            return Ok(());
                        }
                        Placement::Placed => unreachable!(),
                    }
                    continue;
                }
                if auto {
                    plus::save(&mut self.cfg, &plant, levels, unix())?;
                } else {
                    let mut end = unix() + seconds;
                    for other in 1..=3 {
                        let t = self
                            .cfg
                            .get_int(P, &format!("PlanterHarvestTime{other}"), 0);
                        if !plant.full && t < end && t > end - 300 {
                            end = t;
                        }
                    }
                    plant.save(&mut self.cfg, Some(end));
                }
                self.cfg.write()?;
                if !auto {
                    self.use_glitter(&plant, f, true)?;
                }
                self.inventory(false)?;
                break;
            }
        }
        Ok(())
    }
}

#[test]
fn puff_hold_release_and_reset() {
    let mut cfg = Config::default();
    cfg.set(P, "PlanterMode", "1");
    cfg.set("Slot 1", "MSlot1Cycle1Field", "Rose");
    cfg.set("Slot 1", "MSlot1Cycle1Planter", "Candy");
    let plant = selected(&cfg, 1, &[]).unwrap();
    plant.save(&mut cfg, Some(500));
    cfg.set(P, "MPuffModeA", "1");
    cfg.set(P, "MPuffMode1", "1");
    assert!(puff(&cfg, 1));
    assert!(!puff(&cfg, 2));
    assert!(harvest_due(&cfg, 1, 500).is_some());
    cfg.set(P, "MPlanterHold1", "1");
    reset_hold(&mut cfg, 1);
    assert!(harvest_due(&cfg, 1, 500).is_none());
    cfg.set(P, "PlanterHarvestNow1", "1");
    reset_hold(&mut cfg, 1);
    assert!(!puff(&cfg, 1));
    assert!(harvest_due(&cfg, 1, 400).is_some());
    assert!(!cfg.get_bool(P, "MPlanterHold1", true));
    plant.save(&mut cfg, None);
    assert!(!cfg.get_bool(P, "PlanterHarvestNow1", true));
    cfg.set(P, "MPuffModeA", "0");
    cfg.set(P, "MPlanterHold1", "1");
    reset_hold(&mut cfg, 1);
    assert!(!cfg.get_bool(P, "MPlanterHold1", true));
}
#[test]
fn glitter_cooldown_and_deferred_full() {
    let mut cfg = Config::default();
    cfg.set("Slot 1", "MSlot1Cycle1Field", "Bamboo");
    cfg.set("Slot 1", "MSlot1Cycle1Planter", "Hydroponic");
    let mut plant = selected(&cfg, 1, &[]).unwrap();
    plant.save(&mut cfg, Some(5003));
    assert!(!plant.glitter_due(&cfg, 1000, true));
    cfg.set("Slot 1", "MSlot1Cycle1Glitter", "1");
    plant.save(&mut cfg, Some(5003));
    assert!(plant.glitter_due(&cfg, 1000, true));
    assert!(!plant.glitter_due(&cfg, 1000, false));
    plant.record_glitter(&mut cfg, 1000);
    assert_eq!(cfg.get_int(P, "PlanterHarvestTime1", 0), 4002);
    assert!(!plant.glitter_due(&cfg, 1900, true));
    plant.full = true;
    plant.save(&mut cfg, Some(1900 + 15714));
    assert!(!plant.glitter_due(&cfg, 1899, false));
    assert!(plant.glitter_due(&cfg, 1900, false));
    assert!(!plant.glitter_due(&cfg, 1901, false));
    cfg.set(P, "PlanterHarvestNow1", "1");
    assert!(!plant.glitter_due(&cfg, 1900, true));
}
#[test]
fn recovery_requires_inventory_and_respects_edited_cycles() {
    let mut cfg = Config::default();
    cfg.set("Slot 1", "MSlot1Cycle1Field", "Rose");
    cfg.set("Slot 1", "MSlot1Cycle1Planter", "Candy");
    let plant = selected(&cfg, 1, &[]).unwrap();
    plant.save(&mut cfg, Some(99));
    cfg.set(P, "PlanterHarvestNow1", "1");
    cfg.set(P, "PlanterEstPercent1", "37");
    cfg.set(P, "PlanterName2", "PlasticPlanter");
    let mut edited = cfg.clone();
    let old = cfg.sections.clone();
    assert!(!plant.recover(&mut cfg, false));
    assert_eq!(cfg.sections, old);
    assert!(plant.recover(&mut cfg, true));
    for (key, value) in [
        ("PlanterName1", "None"),
        ("PlanterField1", "None"),
        ("PlanterNectar1", "None"),
        ("PlanterHarvestTime1", "2147483647"),
        ("PlanterEstPercent1", "0"),
        ("PlanterHarvestNow1", "0"),
        ("PlanterManualCycle1", "2"),
        ("PlanterName2", "PlasticPlanter"),
    ] {
        assert_eq!(cfg.get(P, key), Some(value));
    }
    edited.set("Slot 1", "MSlot1Cycle1Field", "Bamboo");
    assert!(plant.recover(&mut edited, true));
    assert_eq!(edited.get(P, "PlanterManualCycle1"), Some("1"));
}
#[test]
fn placement_notices() {
    let assets = Assets::load(&crate::config::resolve_base_dir()).unwrap();
    for (name, expected) in [
        ("3planters", Placement::Limit),
        ("planteralready", Placement::Occupied),
        ("standing", Placement::Outside),
    ] {
        let image = assets.get(name).unwrap().crop(-7, -3, 300, 90);
        assert_eq!(notice(&image, &assets).unwrap(), Some(expected));
    }
    let blank = crate::image::Image::solid(300, 90, [0; 4]);
    assert_eq!(notice(&blank, &assets).unwrap(), None);
}
#[test]
fn full_cycle_and_early_prompt() {
    let mut cfg = Config::default();
    cfg.set("Slot 1", "MSlot1Cycle1Field", "Bamboo");
    cfg.set("Slot 1", "MSlot1Cycle1Planter", "Hydroponic");
    cfg.set("Slot 1", "MSlot1Cycle1AutoFull", "Full");
    let plant = selected(&cfg, 1, &[]).unwrap();
    let due = (plant.growth().unwrap().2 * 3600.).round() as i64;
    assert_eq!(due, 31428);
    plant.save(&mut cfg, Some(due));
    assert!(harvest_due(&cfg, 1, due - 1).is_none());
    assert!(harvest_due(&cfg, 1, due).unwrap().protected(&cfg));
    cfg.set(P, "PlanterHarvestNow1", "1");
    assert!(!harvest_due(&cfg, 1, due - 1).unwrap().protected(&cfg));
}
#[test]
fn progress_requires_both_colors() {
    let mut data = vec![0; 30 * 10 * 4];
    for x in 3..23 {
        for y in 2..10 {
            let p = (y * 30 + x) * 4;
            data[p..p + 3].copy_from_slice(if x < 8 {
                &[134, 213, 112]
            } else {
                &[86, 120, 72]
            });
        }
    }
    assert_eq!(progress(&data, 30), Some(0.25));
    assert_eq!(progress(&data[..30 * 9 * 4], 30), None);
}
#[test]
fn gather_rotation_preserves_settings() {
    let mut cfg = Config::default();
    cfg.ensure_defaults();
    let base = cfg.field_slot(1);
    cfg.set(P, "PlanterMode", "2");
    cfg.set(P, "GotoPlanterField", "1");
    cfg.set(P, "PlanterField1", "Rose");
    cfg.set(P, "PlanterField3", "Pine Tree");
    assert_eq!(gather_field(&mut cfg, &base).unwrap().name, "Pine Tree");
    cfg.set(P, "PlanterMode", "1");
    for key in ["MPlanterGatherA", "MPlanterGather1", "MPlanterGather3"] {
        cfg.set(P, key, "1");
    }
    for expected in ["Rose", "Pine Tree", "Rose"] {
        assert_eq!(gather_field(&mut cfg, &base).unwrap().name, expected);
    }
    assert_eq!(cfg.field_slot(1).name, base.name);
}
#[test]
fn inventory_templates() {
    let assets = Assets::load(&crate::config::resolve_base_dir()).unwrap();
    assert_eq!(assets.get("glitter").unwrap().width, 206);
    for key in ["yes", "no", "itemmenu", "item"] {
        assert!(assets.contains(key), "{key}");
    }
    for name in &ITEMS[1..] {
        assert!(assets.contains(&item_id(name)), "{name}");
    }
}
#[test]
fn rotate_and_hold() {
    let mut cfg = Config::default();
    for (cycle, item, field) in [
        (1, "Candy", "Rose"),
        (2, "Plastic", "Pine Tree"),
        (3, "Paper", "Bamboo"),
    ] {
        cfg.set("Slot 1", &format!("MSlot1Cycle{cycle}Field"), field);
        cfg.set("Slot 1", &format!("MSlot1Cycle{cycle}Planter"), item);
    }
    assert_eq!(
        selected(&cfg, 1, &["Rose".into(), "PlasticPlanter".into()])
            .unwrap()
            .cycle,
        3
    );
    cfg.set(P, "PlanterName2", "CandyPlanter");
    cfg.set(P, "PlanterField3", "Pine Tree");
    let plant = selected(&cfg, 1, &[]).unwrap();
    assert_eq!(plant.cycle, 3);
    plant.save(&mut cfg, Some(1234));
    assert!(harvest_due(&cfg, 1, 1233).is_none());
    assert!(harvest_due(&cfg, 1, 1234).is_some());
    cfg.set(P, "PlanterHarvestFull1", "Full");
    assert!(harvest_due(&cfg, 1, 1235).unwrap().full);
    cfg.set(P, "MPlanterHold1", "1");
    assert!(harvest_due(&cfg, 1, 1235).is_none());
    plant.save(&mut cfg, None);
    cfg.set(P, "PlanterName2", "None");
    assert_eq!(selected(&cfg, 1, &[]).unwrap().cycle, 1);
}
