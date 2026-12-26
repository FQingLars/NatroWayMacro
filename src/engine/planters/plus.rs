use super::*;
use crate::config::Section;

#[cfg(test)]
mod tests {
    use super::*;
    fn config() -> Config {
        let mut cfg = Config::default();
        cfg.ensure_defaults();
        cfg.set(P, "PlanterMode", "2");
        cfg
    }
    #[test]
    fn read_buff_bar() {
        let mut img = crate::image::Image::solid(10, 48, [0; 4]);
        for (x, color) in COLORS.iter().enumerate() {
            for y in 4..4 + [38, 19, 10, 1, 0][x] {
                let i = (y * 10 + x) * 4;
                img.data[i..i + 3].copy_from_slice(color);
            }
        }
        assert_eq!(levels(&img), [99.99, 50., 26., 3., 0.]);
    }
    #[test]
    fn priority_balance_and_limits() {
        let mut cfg = config();
        let first = select(&cfg, 1, "Rose", [0.; 5], &[]).unwrap();
        assert_eq!(nectar(&first.field), Some("Comforting"));
        let fallback = select(&cfg, 1, "Rose", [0.; 5], &[first.item.clone()]).unwrap();
        assert_ne!(first.item, fallback.item);
        let other = select(&cfg, 1, "Rose", [0.; 5], &[first.field.clone()]).unwrap();
        assert_ne!(first.field, other.field);
        save(&mut cfg, &first, [0.; 5], 1000).unwrap();
        let second = select(&cfg, 2, "Rose", [0.; 5], &[]).unwrap();
        assert_ne!(first.field, second.field);
        assert_ne!(first.item, second.item);
        cfg.set(P, "MaxAllowedPlanters", "1");
        assert!(select(&cfg, 2, "Rose", [0.; 5], &[]).is_none());
        let mut cfg = config();
        let low = select(&cfg, 1, "Rose", [90., 85., 83., 95., 50.], &[]).unwrap();
        assert_eq!(nectar(&low.field), Some("Invigorating"));
        for i in 1..=5 {
            cfg.set(P, &format!("n{i}priority"), "None");
        }
        assert!(select(&cfg, 1, "Rose", [0.; 5], &[]).is_none());
    }
    #[test]
    fn full_prevents_auto_recovery() {
        let mut cfg = config();
        cfg.set(P, "HarvestFullGrown", "1");
        cfg.set(P, "AutomaticHarvestInterval", "1");
        cfg.set(P, "PlanterManualCycle1", "5");
        let plant = select(&cfg, 1, "Rose", [0.; 5], &[]).unwrap();
        save(&mut cfg, &plant, [0.; 5], 100).unwrap();
        let end = 100 + (plant.growth().unwrap().2 * 3600.).floor() as i64;
        optimize(&mut cfg, [99.99; 5], "Rose", 200);
        assert_eq!(cfg.get_int(P, "PlanterHarvestTime1", 0), end);
        assert_eq!(cfg.get_int(P, "PlanterManualCycle1", 0), 5);
        cfg.set(P, "HarvestFullGrown", "0");
        optimize(&mut cfg, [99.99; 5], "Rose", 200);
        assert!(harvest_due(&cfg, 1, 200).is_some());
        assert_eq!(automatic(0., 80., 1., 6.), 1.);
        assert_eq!(automatic(0., 80., 2., 6.), 6.);
        assert_eq!(automatic(100., 80., 2., 6.), 0.375);
    }
    #[test]
    fn timed_sync_and_sipping() {
        let mut cfg = config();
        cfg.set(P, "GatherFieldSipping", "1");
        cfg.set(P, "PlanterHarvestTime2", "1234");
        let p = select(&cfg, 1, "Dandelion", [0.; 5], &[]).unwrap();
        assert_eq!(p.field, "Dandelion");
        save(&mut cfg, &p, [0.; 5], 1000).unwrap();
        assert_eq!(cfg.get_int(P, "PlanterHarvestTime1", 0), 1234);
        assert_ne!(
            nectar(&select(&cfg, 3, "Dandelion", [0.; 5], &[]).unwrap().field),
            Some("Comforting")
        );
    }
}

pub const PRIORITIES: &[&str] = &[
    "Comforting",
    "Motivating",
    "Satisfying",
    "Refreshing",
    "Invigorating",
    "None",
];
const COLORS: [[u8; 3]; 5] = [
    [126, 158, 179],
    [147, 125, 179],
    [179, 152, 167],
    [120, 179, 117],
    [179, 89, 81],
];
const FIELDS: [&[&str]; 5] = [
    &["Dandelion", "Bamboo", "Pine Tree"],
    &["Stump", "Spider", "Mushroom", "Rose"],
    &["Pineapple", "Sunflower", "Pumpkin"],
    &["Coconut", "Strawberry", "Blue Flower"],
    &["Pepper", "Mountain Top", "Clover", "Cactus"],
];

pub fn defaults(section: &mut Section) {
    let mut add = |k: String, v: &str| {
        section.entry(k).or_insert_with(|| v.into());
    };
    for (key, value) in [
        ("MaxAllowedPlanters", "3"),
        ("HarvestInterval", "2"),
        ("GatherPlanterLoot", "1"),
    ] {
        add(key.into(), value);
    }
    for (i, min) in ["70", "80", "80", "80", "40"].iter().enumerate() {
        add(format!("n{}priority", i + 1), PRIORITIES[i]);
        add(format!("n{}minPercent", i + 1), min);
    }
    for (i, name) in ITEMS[1..].iter().enumerate() {
        add(
            format!("{}Check", item_id(name)),
            if i < 6 { "1" } else { "0" },
        );
    }
    for &field in FIELDS.iter().flat_map(|f| f.iter()) {
        add(
            field_key(field),
            if matches!(
                field,
                "Bamboo" | "Coconut" | "Mountain Top" | "Mushroom" | "Pumpkin" | "Stump"
            ) {
                "0"
            } else {
                "1"
            },
        );
    }
}
fn field_key(field: &str) -> String {
    format!("{}FieldCheck", field.replace(' ', ""))
}

// Each nectar buff has a 38-pixel vertical fill indicator.
fn levels(area: &crate::image::Image) -> [f64; 5] {
    let mut result = [0.; 5];
    for (pos, p) in area.data.chunks_exact(4).take(121 * area.width).enumerate() {
        if let Some(i) = COLORS.iter().position(|c| *c == p[..3]) {
            if result[i] != 0. {
                continue;
            }
            let count = area.data[pos * 4..]
                .chunks_exact(4)
                .step_by(area.width)
                .take(38)
                .take_while(|v| v[..3] == COLORS[i])
                .count();
            result[i] = (count as f64 * 100. / 38.).round().min(99.99);
        }
    }
    result
}

impl Engine {
    pub(super) fn nectar_levels(&self) -> Result<[f64; 5]> {
        let frame = self.frame()?;
        Ok(levels(&walk::crop_frame(
            &frame,
            0,
            self.offset + 30,
            861,
            159,
        )))
    }
}
fn projected(cfg: &Config, idx: usize, current: f64) -> f64 {
    current
        + (1..=3)
            .filter(|s| cfg.get(P, &format!("PlanterNectar{s}")) == Some(PRIORITIES[idx]))
            .map(|s| cfg.get_f64(P, &format!("PlanterEstPercent{s}"), 0.))
            .sum::<f64>()
}
fn priorities(cfg: &Config) -> impl Iterator<Item = (usize, f64)> + '_ {
    (1..=5).filter_map(|i| {
        let n = cfg.get(P, &format!("n{i}priority"))?;
        let idx = PRIORITIES[..5]
            .iter()
            .position(|v| v.eq_ignore_ascii_case(n))?;
        Some((
            idx,
            cfg.get_f64(P, &format!("n{i}minPercent"), 0.)
                .clamp(0., 100.),
        ))
    })
}
pub(super) fn optimize(cfg: &mut Config, levels: [f64; 5], current: &str, now: i64) {
    if cfg.get_bool(P, "HarvestFullGrown", false) {
        return;
    }
    let auto = cfg.get_bool(P, "AutomaticHarvestInterval", false);
    let sip = cfg.get_bool(P, "GatherFieldSipping", false)
        && !cfg.get_bool(P, "GotoPlanterField", false)
        && cfg.get_bool(P, &field_key(current), false);
    for (idx, _) in priorities(cfg).collect::<Vec<_>>() {
        let n = PRIORITIES[idx];
        let pct = levels[idx];
        let total = projected(cfg, idx, pct);
        let excess = auto && (pct > 99. || (pct > 90. && total > 110.) || total > 120.);
        for s in 1..=3 {
            if cfg.get(P, &format!("PlanterNectar{s}")) != Some(n) {
                continue;
            }
            if excess
                || (sip
                    && nectar(current) == Some(n)
                    && cfg.get(P, &format!("PlanterField{s}")) != Some(current))
            {
                cfg.set(P, &format!("PlanterHarvestTime{s}"), now.to_string());
            }
        }
    }
}
pub(super) fn select(
    cfg: &Config,
    slot: usize,
    current: &str,
    levels: [f64; 5],
    excluded: &[String],
) -> Option<Plant> {
    let used = |key: &str, v: &str| {
        (1..=3).any(|s| {
            cfg.get(P, &format!("Planter{key}{s}"))
                .is_some_and(|x| x.eq_ignore_ascii_case(v))
        })
    };
    let count = (1..=3)
        .filter(|s| {
            cfg.get(P, &format!("PlanterName{s}"))
                .is_some_and(|x| x != "None")
        })
        .count();
    if count >= cfg.get_int(P, "MaxAllowedPlanters", 3).clamp(0, 3) as usize {
        return None;
    }
    let mut order: Vec<_> = priorities(cfg)
        .map(|(i, min)| {
            let total = projected(cfg, i, levels[i]);
            // Fill deficits in priority order, then balance projected levels.
            let rank = if total < min {
                0
            } else if total < 100. {
                1
            } else {
                2
            };
            (i, rank, if rank == 1 { total } else { 0. })
        })
        .collect();
    order.sort_by(|a, b| a.1.cmp(&b.1).then(a.2.total_cmp(&b.2)));
    for (i, _, _) in order {
        let name = PRIORITIES[i];
        let sipping = cfg.get_bool(P, "GatherFieldSipping", false)
            && !cfg.get_bool(P, "GotoPlanterField", false)
            && nectar(current) == Some(name);
        if sipping && used("Nectar", name) {
            continue;
        }
        let mut fields: Vec<_> = FIELDS[i]
            .iter()
            .copied()
            .filter(|f| {
                cfg.get_bool(P, &field_key(f), false)
                    && !used("Field", f)
                    && !excluded.iter().any(|v| v == *f)
            })
            .collect();
        if fields.is_empty() {
            continue;
        }
        let last = cfg.get(P, &format!("Last{name}Field"));
        let next = (fields.iter().position(|&f| Some(f) == last).unwrap_or(0) + 1) % fields.len();
        fields.rotate_left(next);
        if sipping {
            fields.sort_by_key(|&f| f != current);
        }
        for field in fields {
            let rows = GROWTH.iter().find(|r| r.0 == field)?.1;
            for &(item, _, _, _) in rows {
                if cfg.get_bool(P, &format!("{item}Check"), false)
                    && !used("Name", item)
                    && !excluded.iter().any(|m| m == item)
                {
                    return Some(Plant {
                        slot,
                        cycle: 0,
                        field: field.into(),
                        item: item.into(),
                        full: cfg.get_bool(P, "HarvestFullGrown", false),
                    });
                }
            }
        }
    }
    None
}

// ba_SavePlacedPlanter: hours until reaching the threshold or nectar cap.
fn automatic(total: f64, min: f64, bonus: f64, hours: f64) -> f64 {
    let cap = ((100. - total) * 0.24 / bonus).max(0.25);
    let interval = if bonus < 1.2 {
        cap.min(0.5)
    } else if min > total && total <= 90. {
        if total > 0. {
            (min - total + 100. / total * bonus) * 0.24 / bonus
        } else {
            hours
        }
    } else {
        cap
    };
    hours.min(interval.min(cap) * (1. + 1. / bonus))
}
pub(super) fn save(cfg: &mut Config, plant: &Plant, levels: [f64; 5], now: i64) -> Result<()> {
    let (n, g, h) = plant.growth()?;
    let name = nectar(&plant.field).context("Unknown nectar")?;
    let (idx, min) = priorities(cfg)
        .find(|&(i, _)| PRIORITIES[i] == name)
        .context("Missing nectar priority")?;
    let auto = cfg.get_bool(P, "AutomaticHarvestInterval", false);
    let hours = if plant.full {
        h
    } else if auto {
        automatic(projected(cfg, idx, levels[idx]), min, n * g, h)
    } else {
        h.min(cfg.get_int(P, "HarvestInterval", 2).clamp(1, 99) as f64)
    };
    let seconds = (hours * 3600.).floor() as i64;
    let mut end = now + seconds;
    if !plant.full && !auto {
        for s in 1..=3 {
            let time = cfg.get_int(P, &format!("PlanterHarvestTime{s}"), 0);
            if time > now {
                end = end.min(time);
            }
        }
    }
    plant.save(cfg, Some(end));
    cfg.set(P, &format!("Last{name}Field"), &plant.field);
    cfg.set(
        P,
        &format!("PlanterEstPercent{}", plant.slot),
        format!("{:.1}", seconds as f64 * n / 864.),
    );
    Ok(())
}
