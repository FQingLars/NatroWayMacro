use super::*;
use crate::image::Image;
mod catalog;

type Task = (usize, &'static str, &'static str);
const Q: &str = "Quests";
const GIVERS: [(&str, &str, usize); 6] = [
    ("Polar", "polar_bear", 3),
    ("Black", "black_bear", 6),
    ("Bucko", "bucko", 2),
    ("Riley", "riley", 2),
    ("Brown", "brown_bear", 5),
    ("Honey", "honeyhunt", 1),
];
#[derive(Default)]
pub(super) struct Plan {
    pub index: Option<usize>,
    pub field: Option<FieldConfig>,
    pub interrupt: Option<i64>,
}

#[derive(Debug, PartialEq, Eq)]
struct Entry {
    title: String,
    pending: Vec<Task>,
    progress: String,
}

fn objective(area: &Image, assets: &Assets) -> Option<&'static str> {
    // Text templates mask out the background. A dark patch alone can
    // otherwise match every glyph at the journal's colour tolerance.
    if !area.data.chunks_exact(4).any(|p| p[1] > 100) {
        return None;
    }
    let seen = |key: &str| {
        assets
            .get(key)
            .is_some_and(|b| find(area, b, 6, 0, 0, 0, 30).is_some())
    };
    let size = [16, 15, 14, 18, 17]
        .into_iter()
        .find(|s| seen(&format!("s{s}collect")))?;
    [
        "Dandelion",
        "Sunflower",
        "Mushroom",
        "Blue Flower",
        "Clover",
        "Strawberry",
        "Spider",
        "Bamboo",
        "Pineapple",
        "Stump",
        "Cactus",
        "Pumpkin",
        "Pine Tree",
        "Rose",
        "Mountain Top",
        "Pepper",
        "Coconut",
        "Red",
        "Blue",
        "White",
    ]
    .into_iter()
    .find(|&name| {
        let suffix = if matches!(name, "Red" | "Blue" | "White") {
            "pollen"
        } else {
            ""
        };
        seen(&format!("s{size}{}{suffix}", name.replace(' ', "")))
    })
}

fn read_entry(page: &Image, assets: &Assets, index: usize, y: usize) -> Option<Entry> {
    let giver = GIVERS[index].0;
    let (_, gap) = find(
        page,
        assets.get("quest/questbargap")?,
        0,
        y as i32,
        0,
        (y + 40) as i32,
        5,
    )?;
    let (title, tasks) = match giver {
        "Honey" => ("Honey Hunt", vec![(1, "Collect", "Honey Tokens")]),
        "Brown" => {
            let mut rows = Vec::new();
            for i in 0..4 {
                let top = gap + 10 + i * 50;
                if top + 40 > page.height {
                    return None;
                }
                let row = page.crop(0, top as i32, 304, 40);
                if find(&row, assets.get("questbarinset")?, 0, 0, 6, 0, 5).is_none() {
                    break;
                }
                rows.push((i + 1, "Collect", objective(&row, assets)?));
            }
            if rows.is_empty() {
                return None;
            }
            ("Brown Bear", rows)
        }
        _ => {
            let (_, name, rows) = catalog::CATALOG.iter().find(|&&(owner, name, _)| {
                owner == giver
                    && assets.group("quest", name).is_some_and(|b| {
                        find(
                            page,
                            b,
                            0,
                            gap.saturating_sub(30) as i32,
                            0,
                            gap as i32,
                            if giver == "Polar" { 10 } else { 100 },
                        )
                        .is_some()
                    })
            })?;
            (*name, rows.to_vec())
        }
    };
    let mut entry = Entry {
        title: title.into(),
        progress: title.into(),
        pending: vec![],
    };
    for (row, action, target) in tasks {
        let top = gap + (row - 1) * 50;
        if top + 50 > page.height {
            return None;
        }
        find(
            page,
            assets.get("quest/questbargap")?,
            0,
            top as i32,
            0,
            (top + 9) as i32,
            5,
        )?;
        let state = match page.pixel(26, top + 15)[..3] {
            [244, 108, 85] | [110, 255, 96] => {
                entry.pending.push((row, action, target));
                "Incomplete"
            }
            [150, 195, 222] | [229, 240, 247] | [27, 42, 53] | [0, 0, 0] => return None,
            _ => "Complete",
        };
        entry
            .progress
            .push_str(&format!("|{action} {target}: {state}"));
    }
    Some(entry)
}

fn destination(name: &str, bees: i64) -> Option<&str> {
    Some(match name {
        "Red" if bees >= 35 => "Pepper",
        "Red" if bees >= 15 => "Rose",
        "Red" if bees >= 5 => "Strawberry",
        "Red" => "Mushroom",
        "Blue" if bees >= 15 => "Pine Tree",
        "Blue" if bees >= 5 => "Bamboo",
        "Blue" => "Blue Flower",
        "White" if bees >= 10 => "Pineapple",
        "White" if bees >= 5 => "Spider",
        "White" => "Sunflower",
        "Any" | "Honey Tokens" => return None,
        field => field,
    })
}

fn gather(cfg: &Config, entry: &Entry) -> Option<FieldConfig> {
    let target = entry
        .pending
        .iter()
        .filter(|(_, action, t)| *action == "Collect" && !matches!(*t, "Any" | "Honey Tokens"))
        .min_by_key(|(_, _, t)| matches!(*t, "Blue" | "Red" | "White"))?
        .2;
    let name = destination(target, cfg.get_int("Settings", "HiveBees", 50))?;
    let mut field = cfg.field_slot(1);
    if !name.eq_ignore_ascii_case(&field.name) {
        let mut tmp = cfg.clone();
        crate::field_defaults::apply(&mut tmp, 1, name);
        field = tmp.field_slot(1);
        field.until_mins = cfg.get_int(Q, "QuestGatherMins", 5).clamp(1, 999) as f64;
    }
    field.return_type = cfg.get_or(Q, "QuestGatherReturnBy", "Walk");
    Some(field)
}

fn header(page: &Image, assets: &Assets, index: usize) -> Option<usize> {
    let (_, prefix, count) = GIVERS[index];
    (1..=count).find_map(|i| {
        let key = if i == 1 && prefix != "brown_bear" {
            prefix.to_string()
        } else {
            format!("{prefix}{i}")
        };
        find(page, assets.group("quest", &key)?, 0, 0, 0, 0, 50).map(|p| p.1)
    })
}

impl Engine {
    fn journal(&self, open: bool) -> Result<()> {
        for i in 0..4 {
            let frame = self.frame()?;
            let strip = walk::crop_frame(&frame, 0, self.offset + 72, 350, 80);
            if find(
                &strip,
                self.assets.get("questlog").context("questlog")?,
                0,
                0,
                0,
                0,
                2,
            )
            .is_some()
                == open
            {
                return Ok(());
            }
            ensure!(i < 3, "Не удалось переключить журнал квестов");
            self.input.click_at(85., (self.offset + 120) as f64, "left");
            self.input.move_to(350., (self.offset + 100) as f64);
            self.wait(500.)?;
        }
        Ok(())
    }

    pub(super) fn quest_changed(&mut self, i: usize, f: &FieldConfig) -> Result<bool> {
        // Defer gather limits until the menu is closed. Stop and pause stay live.
        let deadline = self.deadline.take();
        let monitor = self.monitor.get_mut().take();
        let result = (|| -> Result<bool> {
            self.set_shift_lock(false)?;
            self.journal(true)?;
            let frame = self.frame()?;
            let top = self.offset + 150;
            let height = (frame.height as i32 - top).max(0) as usize;
            let page = walk::crop_frame(&frame, 0, top, 306, height);
            let entry =
                header(&page, &self.assets, i).and_then(|y| read_entry(&page, &self.assets, i, y));
            self.journal(false)?;
            self.set_shift_lock(f.pattern_shift)?;
            Ok(entry.is_some_and(|e| {
                gather(&self.cfg, &e).is_none_or(|next| !next.name.eq_ignore_ascii_case(&f.name))
            }))
        })();
        self.deadline = deadline;
        *self.monitor.get_mut() = monitor;
        self.check()?;
        result
    }

    fn read_journal(&self, enabled: [bool; 6]) -> Result<[(bool, Option<Entry>); 6]> {
        self.set_shift_lock(false)?;
        self.journal(true)?;
        let mut entries = std::array::from_fn(|_| (false, None));
        self.input.move_to(30., (self.offset + 200) as f64);
        for _ in 0..50 {
            self.input.wheel("up", 1);
            self.wait(40.)?;
        }
        let mut last = None;
        let mut unchanged = 0;
        for _ in 0..70 {
            self.wait(500.)?;
            let frame = self.frame()?;
            let top = self.offset + 150;
            ensure!(
                frame.height as i32 > top + 100,
                "Слишком маленькая область журнала"
            );
            let page = walk::crop_frame(&frame, 0, top, 306, (frame.height as i32 - top) as usize);
            for (i, (seen, entry)) in entries.iter_mut().enumerate() {
                if !enabled[i] || entry.is_some() {
                    continue;
                }
                if let Some(y) = header(&page, &self.assets, i) {
                    *seen = true;
                    *entry = read_entry(&page, &self.assets, i, y);
                }
            }
            if entries
                .iter()
                .enumerate()
                .all(|(i, e)| !enabled[i] || e.1.is_some())
            {
                break;
            }
            if last.as_ref() == Some(&page.data) {
                unchanged += 1;
                if unchanged >= 2 {
                    break;
                }
            } else {
                unchanged = 0;
            }
            last = Some(page.data);
            self.input.wheel("down", 1);
        }
        self.journal(false)?;
        Ok(entries)
    }

    fn talk(&mut self, giver: &str, f: &FieldConfig) -> Result<bool> {
        let path = scripts::source(
            &self.cfg,
            &format!("paths/gtq-{}", giver.to_ascii_lowercase()),
        )?;
        for _ in 0..2 {
            self.reset()?;
            self.ctl.report(format!("Quests · {giver}: диалог"));
            self.run_script(&path, f)?;
            let mut talked = false;
            for _ in 0..2 {
                self.wait(500.)?;
                if !self.e_prompt()? {
                    continue;
                }
                self.moving(100., &["e"], true)?;
                self.wait(2000.)?;
                for _ in 0..500 {
                    let frame = self.frame()?;
                    let top = frame.height * 2 / 3;
                    let strip = walk::crop_frame(
                        &frame,
                        frame.width as i32 / 2 - 50,
                        top as i32,
                        100,
                        (frame.height - top) as usize,
                    );
                    let Some((_, y)) = find(
                        &strip,
                        self.assets.get("dialog").context("dialog")?,
                        0,
                        0,
                        0,
                        0,
                        10,
                    ) else {
                        break;
                    };
                    talked = true;
                    self.input.click_at(
                        frame.width as f64 / 2.,
                        top as f64 + y as f64 - 15.,
                        "left",
                    );
                    self.wait(150.)?;
                }
                self.input.move_to(350., (self.offset + 100) as f64);
            }
            if talked {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn feed_bee(&mut self, giver: &str, item: &str) -> Result<()> {
        let last = format!("Last{giver}Feed");
        if unix().saturating_sub(self.cfg.get_int(Q, &last, 0)) < 300 {
            self.ctl
                .report(format!("Quests · {item}: жду обновления журнала"));
            return Ok(());
        }
        self.reset()?;
        self.ctl.report(format!("Quests · Feed 100 {item}"));
        if let Some(y) = self.locate_item(item)? {
            for i in 0..10 {
                let frame = self.frame()?;
                let x0 = (frame.width * 54 / 100) as i32 - 300;
                let y0 = self.offset + (frame.height * 46 / 100) as i32 - 59;
                self.input.move_to(30., y);
                self.input.mouse_down("left");
                self.input.move_to_smooth(
                    frame.width as f64 / 2.,
                    frame.height as f64 * 0.41 - 10. * i as f64,
                    75.,
                );
                self.input.mouse_up("left");
                self.wait(500.)?;
                let after = self.frame()?;
                if after.seq == frame.seq {
                    break;
                }
                let strip = walk::crop_frame(&after, x0, y0, 250, 100);
                let button = self.assets.get("feed").context("feed")?;
                if let Some((x, y)) = find(&strip, button, 0, 0, 0, 0, 2) {
                    let (px, py) = (x0 as f64 + x as f64, y0 as f64 + y as f64);
                    self.input.click_at(px + 140., py + 5., "left");
                    self.wait(100.)?;
                    self.input.send_string("100");
                    self.wait(1000.)?;
                    let current = self.frame()?;
                    let strip = walk::crop_frame(&current, x0, y0, 250, 100);
                    if current.seq == after.seq
                        || find(&strip, button, 0, 0, 0, 0, 2) != Some((x, y))
                    {
                        bail!("Quests: диалог Feed изменился, проверьте количество");
                    }
                    self.cfg.set(Q, &last, unix().to_string());
                    self.cfg.save_if_dirty()?;
                    self.input.click_at(px + 5., py + 5., "left");
                    self.wait(500.)?;
                    break;
                }
            }
        }
        self.inventory(false)
    }

    fn quest_tasks(
        &mut self,
        giver: &str,
        entry: &Entry,
        base: &FieldConfig,
        plan: &mut Plan,
    ) -> Result<()> {
        let mut groups = Vec::new();
        let mut ant = false;
        for &(_, action, target) in &entry.pending {
            match action {
                "Kill" => {
                    for bug in crate::bugs::BUGS {
                        if target == "All" || bug.check == format!("Bugrun{target}Check") {
                            groups.push(bug.check);
                        }
                    }
                }
                "Feed" => self.feed_bee(giver, target)?,
                "Get" if target == "Ant" => ant = true,
                "Get" => {
                    if let Some(&(name, fields)) = BOOSTERS
                        .iter()
                        .find(|(name, _)| target == format!("{name}Boost"))
                    {
                        if unix() - self.cfg.get_int("Collect", &format!("Last{target}"), 1) > 2700
                        {
                            self.use_booster(base, name, fields)?;
                        }
                    }
                }
                _ => (),
            }
        }
        if ant && unix().saturating_sub(self.cfg.get_int(Q, "LastQuestAnt", 1)) > 120 {
            self.cfg.set(Q, "LastQuestAnt", unix().to_string());
            self.cfg.save_if_dirty()?;
            self.quest_ant(base)?;
        }
        if !groups.is_empty() {
            self.bug_groups(base, Some(&groups))?;
            if self
                .cfg
                .get_bool(Q, &format!("{giver}QuestGatherInterruptCheck"), true)
            {
                plan.interrupt = crate::bugs::BUGS
                    .iter()
                    .filter(|b| groups.contains(&b.check))
                    .filter_map(|b| combat::respawn(&self.cfg, b))
                    .chain(plan.interrupt)
                    .min();
            }
        }
        Ok(())
    }

    pub(super) fn quests(&mut self, base: &FieldConfig) -> Result<Plan> {
        let enabled =
            GIVERS.map(|(giver, ..)| self.cfg.get_bool(Q, &format!("{giver}QuestCheck"), false));
        let mut plan = Plan::default();
        if !enabled.contains(&true) {
            return Ok(plan);
        }
        self.ctl.report("Quests · читаю журнал");
        let entries = self.read_journal(enabled)?;
        let mut block_bees = false;
        for (i, (seen, mut entry)) in entries.into_iter().enumerate() {
            if !enabled[i] {
                continue;
            }
            let giver = GIVERS[i].0;
            let key = format!("{giver}QuestProgress");
            self.cfg.set(
                Q,
                &key,
                entry
                    .as_ref()
                    .map_or(if seen { "Unknown" } else { "Not found" }, |e| &e.progress),
            );
            self.ctl
                .stats
                .lock()
                .unwrap()
                .journal
                .insert(key.clone(), self.cfg.get_or(Q, &key, "Unknown"));
            if block_bees && matches!(giver, "Riley" | "Bucko") {
                continue;
            }
            if plan.field.is_some() && giver != "Honey" || seen && entry.is_none() {
                continue;
            }
            if entry.as_ref().is_none_or(|e| e.pending.is_empty()) {
                let last = format!("Last{giver}Quest");
                if matches!(giver, "Black" | "Brown")
                    && unix() - self.cfg.get_int(Q, &last, 1) < 3600
                {
                    continue;
                }
                if !self.talk(giver, base)? {
                    continue;
                }
                let mut selected = [false; 6];
                selected[i] = true;
                let (_, new) = &mut self.read_journal(selected)?[i];
                let Some(new) = new.take() else {
                    continue;
                };
                if new.pending.is_empty() {
                    continue;
                }
                if entry.is_some() {
                    let count = self
                        .cfg
                        .get_int("Status", "TotalQuestsComplete", 0)
                        .saturating_add(1);
                    self.cfg
                        .set("Status", "TotalQuestsComplete", count.to_string());
                    self.cfg.set(Q, &last, unix().to_string());
                }
                self.cfg.set(Q, &key, &new.progress);
                self.ctl
                    .stats
                    .lock()
                    .unwrap()
                    .journal
                    .insert(key, new.progress.clone());
                entry = Some(new);
            }
            if let Some(mut e) = entry {
                if e.pending.iter().any(|t| t.1 == "Feed" || t.2 == "Ant") {
                    let mut selected = [false; 6];
                    selected[i] = true;
                    let Some(current) = self.read_journal(selected)?[i].1.take() else {
                        continue;
                    };
                    if current.title != e.title || current.pending.is_empty() {
                        continue;
                    }
                    e = current;
                }
                self.ctl
                    .report(format!("{giver} · {}", e.progress.replace('|', " · ")));
                if giver != "Honey" {
                    if giver == "Black"
                        || giver == "Bucko" && e.pending.iter().any(|t| t.1 == "Collect")
                    {
                        block_bees = true;
                    }
                    self.quest_tasks(giver, &e, base, &mut plan)?;
                    plan.field = gather(&self.cfg, &e);
                    plan.index = plan.field.as_ref().map(|_| i);
                }
            }
        }
        self.cfg.save_if_dirty()?;
        Ok(plan)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn paste(page: &mut Image, b: &Image, x: usize, y: usize) {
        for r in 0..b.height {
            let i = ((y + r) * page.width + x) * 4;
            page.data[i..i + b.width * 4]
                .copy_from_slice(&b.data[r * b.width * 4..(r + 1) * b.width * 4]);
        }
    }
    #[test]
    fn journal_catalog() {
        let a = Assets::load(std::path::Path::new(".")).unwrap();
        let mut unique = std::collections::BTreeSet::new();
        for &(owner, name, rows) in catalog::CATALOG {
            assert!(unique.insert((owner, name)));
            let index = GIVERS.iter().position(|g| g.0 == owner).unwrap();
            let mut page = Image::solid(306, 400, [229, 240, 247, 255]);
            paste(&mut page, a.group("quest", name).unwrap(), 30, 34);
            for &(row, ..) in rows {
                let y = 60 + (row - 1) * 50;
                paste(&mut page, a.get("quest/questbargap").unwrap(), 16, y);
                paste(
                    &mut page,
                    &Image::solid(1, 1, [244, 108, 85, 255]),
                    26,
                    y + 15,
                );
            }
            let e = read_entry(&page, &a, index, 34).unwrap_or_else(|| panic!("{owner} {name}"));
            assert_eq!(e.title, name, "{owner}");
            assert_eq!(&e.pending, rows);
            let truncated = page.crop(0, 0, 306, 60 + 50 * rows.len() - 1);
            assert!(read_entry(&truncated, &a, index, 34).is_none());
        }
        assert_eq!(unique.len(), 72);
        for (i, (g, prefix, _)) in GIVERS.iter().enumerate() {
            let key = if *g == "Brown" { "brown_bear1" } else { prefix };
            assert_eq!(header(a.group("quest", key).unwrap(), &a, i), Some(0));
            scripts::source(
                &Config::default(),
                &format!("paths/gtq-{}", g.to_lowercase()),
            )
            .unwrap();
        }
    }
    #[test]
    fn honey_hunt_states() {
        let a = Assets::load(std::path::Path::new(".")).unwrap();
        let mut page = Image::solid(306, 140, [229, 240, 247, 255]);
        paste(&mut page, a.get("quest/honeyhunt").unwrap(), 10, 20);
        paste(&mut page, a.get("quest/questbargap").unwrap(), 16, 40);
        let y = header(&page, &a, 5).unwrap();
        assert!(read_entry(&page, &a, 5, y).is_none());
        for (color, remaining) in [
            ([244, 108, 85, 255], 1),
            ([110, 255, 96, 255], 1),
            ([90, 160, 50, 255], 0),
        ] {
            paste(&mut page, &Image::solid(1, 1, color), 26, 55);
            let entry = read_entry(&page, &a, 5, y).unwrap();
            assert_eq!(entry.pending.len(), remaining);
            assert!(gather(&Config::default(), &entry).is_none());
        }
    }
    #[test]
    fn variable_brown_rows_and_unknown_color() {
        let a = Assets::load(std::path::Path::new(".")).unwrap();
        assert!(objective(&Image::solid(304, 40, [18, 33, 42, 255]), &a).is_none());
        let mut page = Image::solid(306, 220, [229, 240, 247, 255]);
        for (y, key) in [(50, "s16bluepollen"), (100, "s16rose")] {
            for (x, dy, icon) in [
                (16, 0, "quest/questbargap"),
                (0, 12, "questbarinset"),
                (45, 18, "s16collect"),
                (155, 18, key),
            ] {
                paste(&mut page, a.get(icon).unwrap(), x, y + dy);
            }
            paste(
                &mut page,
                &Image::solid(1, 1, [110, 255, 96, 255]),
                26,
                y + 15,
            );
        }
        let entry = read_entry(&page, &a, 4, 30).unwrap();
        assert_eq!(
            entry.pending,
            [(1, "Collect", "Blue"), (2, "Collect", "Rose")]
        );
        assert_eq!(gather(&Config::default(), &entry).unwrap().name, "Rose");
        paste(&mut page, &Image::solid(1, 1, [150, 195, 222, 255]), 26, 65);
        assert!(read_entry(&page, &a, 4, 30).is_none());
    }
    #[test]
    fn quest_field_settings() {
        let mut cfg = Config::default();
        cfg.ensure_defaults();
        cfg.set(Q, "QuestGatherReturnBy", "Reset");
        cfg.set(Q, "QuestGatherMins", "7");
        let mut e = Entry {
            title: String::new(),
            pending: vec![(1, "Collect", "Red")],
            progress: String::new(),
        };
        for (bees, expected) in [
            ("4", "Mushroom"),
            ("5", "Strawberry"),
            ("15", "Rose"),
            ("35", "Pepper"),
        ] {
            cfg.set("Settings", "HiveBees", bees);
            let f = gather(&cfg, &e).unwrap();
            assert_eq!(f.name, expected);
            assert_eq!(f.until_mins, 7.);
            assert_eq!(f.return_type, "Reset");
        }
        e.pending[0].2 = "Any";
        assert!(gather(&cfg, &e).is_none());
        assert_eq!(cfg.field_slot(1).name, "Sunflower");
    }
}
