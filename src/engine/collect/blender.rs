use super::super::*;

pub const ITEMS: &[&str] = &[
    "RedExtract",
    "BlueExtract",
    "Enzymes",
    "Oil",
    "Glue",
    "TropicalDrink",
    "Gumdrops",
    "MoonCharms",
    "Glitter",
    "StarJelly",
    "PurplePotion",
    "SoftWax",
    "HardWax",
    "SwirledWax",
    "CausticWax",
    "FieldDice",
    "SmoothDice",
    "LoadedDice",
    "SuperSmoothie",
    "Turpentine",
];

const SECTION: &str = "Blender";
const SLOT_COUNT: usize = 3;
const CRAFT_SECONDS: i64 = 300;

#[derive(Clone, Debug, PartialEq, Eq)]
struct QueueItem {
    item: String,
    amount: u32,
    remaining: Option<u32>,
}

fn read_slot(cfg: &Config, slot: usize) -> QueueItem {
    let item = cfg.get_or(SECTION, &format!("BlenderItem{slot}"), "None");
    let amount = cfg
        .get_int(SECTION, &format!("BlenderAmount{slot}"), 0)
        .clamp(0, 999) as u32;
    let index = cfg.get_or(SECTION, &format!("BlenderIndex{slot}"), "1");
    let remaining = if index.eq_ignore_ascii_case("infinite") || index == "∞" {
        None
    } else {
        Some(index.parse::<u32>().unwrap_or(0))
    };
    QueueItem {
        item,
        amount,
        remaining,
    }
}

fn active(slot: &QueueItem) -> bool {
    slot.item != "None"
        && !slot.item.is_empty()
        && slot.amount > 0
        && slot.remaining.is_none_or(|n| n > 0)
}

fn next_active(slots: &[QueueItem; SLOT_COUNT], start: usize) -> Option<usize> {
    (0..SLOT_COUNT)
        .map(|step| (start.saturating_sub(1) + step) % SLOT_COUNT + 1)
        .find(|slot| active(&slots[slot - 1]))
}

fn bitmap_name(item: &str) -> String {
    if item.eq_ignore_ascii_case("FieldDice") {
        return "FieldWaxB".into();
    }
    format!("{item}B")
}

impl Engine {
    pub(super) fn blender(&mut self, f: &FieldConfig) -> Result<()> {
        if !self.cfg.get_bool(SECTION, "BlenderCheck", false) {
            return Ok(());
        }
        let mut slots = std::array::from_fn(|i| read_slot(&self.cfg, i + 1));
        let requested = self.cfg.get_int(SECTION, "BlenderRot", 1).clamp(1, 3) as usize;
        let Some(slot) = next_active(&slots, requested) else {
            self.cfg.set(SECTION, "BlenderCheck", "0");
            self.cfg.save_if_dirty()?;
            return Ok(());
        };
        self.cfg.set(SECTION, "BlenderCheck", "1");

        let last = self
            .cfg
            .get_int(SECTION, "LastBlenderRot", slot as i64)
            .clamp(1, 3) as usize;
        let due_at = self.cfg.get_int(SECTION, &format!("BlenderTime{last}"), 0);
        if super::super::unix() <= due_at {
            self.cfg.save_if_dirty()?;
            return Ok(());
        }

        let code = scripts::source(&self.cfg, "paths/gtc-blender")?;
        let mut arrived = false;
        for attempt in 1..=2 {
            self.reset()?;
            self.ctl.report(format!("Blender · маршрут · {attempt}/2"));
            self.run_script(&code, f)?;
            self.wait(250.)?;
            if self.e_prompt()? {
                arrived = true;
                break;
            }
        }
        if !arrived {
            self.ctl.report("Blender · кнопка E не найдена");
            self.cfg.save_if_dirty()?;
            return Ok(());
        }
        self.moving(100., &["e"], true)?;
        self.wait(500.)?;

        let frame = self.frame()?;
        let (sx, sy) = (
            frame.width as i32 / 2 - 275,
            (frame.height as f64 * 0.48) as i32 - 220,
        );
        let panel = walk::crop_frame(&frame, sx, sy, 550, 400);
        if self
            .assets
            .get("CancelCraft")
            .is_some_and(|bm| find(&panel, bm, 0, 0, 0, 0, 2).is_some())
        {
            self.input.click_at(
                frame.width as f64 / 2. + 230.,
                frame.height as f64 * 0.48 + 130.,
                "left",
            );
            self.wait(150.)?;
        }
        if self
            .assets
            .get("EndCraftR")
            .is_some_and(|bm| find(&panel, bm, 0, 0, 0, 0, 3).is_some())
        {
            if !self.cfg.get_bool(SECTION, "BlenderEnd", false) {
                self.ctl.report("Blender · уже используется");
                self.input.click_at(
                    frame.width as f64 / 2. - 250.,
                    frame.height as f64 * 0.48 - 200.,
                    "left",
                );
                self.cfg.save_if_dirty()?;
                return Ok(());
            }
            self.cfg.set(SECTION, "BlenderEnd", "0");
            self.input.click_at(
                frame.width as f64 / 2. - 120.,
                frame.height as f64 * 0.48 + 120.,
                "left",
            );
            self.wait(150.)?;
        }
        if self
            .assets
            .get("EndCraftG")
            .is_some_and(|bm| find(&panel, bm, 0, 0, 0, 0, 4).is_some())
        {
            self.input.click_at(
                frame.width as f64 / 2. - 120.,
                frame.height as f64 * 0.48 + 120.,
                "left",
            );
            self.wait(150.)?;
        }

        self.wait(800.)?;
        let item = slots[slot - 1].clone();
        let wanted = self
            .assets
            .get(&bitmap_name(&item.item))
            .context("missing Blender item bitmap")?;
        let mut recognized = false;
        for _ in 0..60 {
            let frame = self.frame()?;
            let area = walk::crop_frame(
                &frame,
                frame.width as i32 / 2 - 275,
                (frame.height as f64 * 0.48) as i32 - 220,
                170,
                245,
            );
            if find(&area, wanted, 0, 0, 0, 0, 2).is_some() {
                recognized = true;
                break;
            }
            self.input.click_at(
                frame.width as f64 / 2. + 230.,
                frame.height as f64 * 0.48 + 110.,
                "left",
            );
            self.wait(150.)?;
        }
        if !recognized {
            self.ctl.report("Blender · рецепт не распознан");
            self.cfg.save_if_dirty()?;
            return Ok(());
        }

        let frame = self.frame()?;
        let wide = walk::crop_frame(
            &frame,
            frame.width as i32 / 2 - 275,
            (frame.height as f64 * 0.48) as i32 - 220,
            553,
            400,
        );
        if self
            .assets
            .get("NoItems")
            .is_some_and(|bm| find(&wide, bm, 0, 0, 0, 0, 2).is_some())
        {
            for (key, value) in [
                (format!("BlenderItem{slot}"), "None".to_string()),
                (format!("BlenderAmount{slot}"), "0".to_string()),
                (format!("BlenderIndex{slot}"), "1".to_string()),
                (format!("BlenderTime{slot}"), "0".to_string()),
            ] {
                self.cfg.set(SECTION, &key, value);
            }
            self.ctl
                .report(format!("Blender · слот {slot}: материалов нет"));
            self.cfg.save_if_dirty()?;
            return Ok(());
        }

        let amount = item.amount.max(1);
        self.input.click_at(
            frame.width as f64 / 2.,
            frame.height as f64 * 0.48 + 130.,
            "left",
        );
        self.wait(150.)?;
        for _ in 1..amount {
            self.wait(30.)?;
            self.input.click_at(
                frame.width as f64 / 2. - 60.,
                frame.height as f64 * 0.48 + 140.,
                "left",
            );
        }

        self.wait(300.)?;
        self.input.click_at(
            frame.width as f64 / 2. + 70.,
            frame.height as f64 * 0.48 + 130.,
            "left",
        );
        let now = super::super::unix();
        let interval = i64::from(amount).saturating_mul(CRAFT_SECONDS);
        let mut cursor = now;
        let mut index = slot;
        for _ in 0..SLOT_COUNT {
            let queued = &slots[index - 1];
            if active(queued) {
                cursor =
                    cursor.saturating_add(i64::from(queued.amount).saturating_mul(CRAFT_SECONDS));
                self.cfg
                    .set(SECTION, &format!("BlenderTime{index}"), cursor.to_string());
            }
            index = index % SLOT_COUNT + 1;
            if index == slot {
                break;
            }
        }
        self.cfg.set(SECTION, "TimerInterval", interval.to_string());
        self.cfg.set(SECTION, "LastBlenderRot", slot.to_string());
        self.cfg.set(SECTION, &format!("BlenderCount{slot}"), "0");
        slots[slot - 1].remaining = slots[slot - 1].remaining.map(|n| n.saturating_sub(1));
        if let Some(remaining) = slots[slot - 1].remaining {
            self.cfg.set(
                SECTION,
                &format!("BlenderIndex{slot}"),
                remaining.to_string(),
            );
        }
        let next = next_active(&slots, slot % SLOT_COUNT + 1).unwrap_or(slot % SLOT_COUNT + 1);
        self.cfg.set(SECTION, "BlenderRot", next.to_string());
        self.cfg.set(
            SECTION,
            "BlenderCheck",
            if next_active(&slots, next).is_some() {
                "1"
            } else {
                "0"
            },
        );

        self.cfg.write()?;
        self.wait(100.)?;
        self.input.click_at(
            frame.width as f64 / 2. - 250.,
            frame.height as f64 * 0.48 - 200.,
            "left",
        );
        self.ctl
            .report(format!("Blender · крафт {} × {amount}", item.item));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recipes_have_images() {
        let assets = Assets::load(std::path::Path::new(".")).unwrap();
        for item in ITEMS {
            assert!(assets.contains(&bitmap_name(item)), "{item}")
        }
        for key in ["CancelCraft", "NoItems", "EndCraftR", "EndCraftG"] {
            assert!(assets.contains(key), "{key}")
        }
    }
    fn slot(item: &str, amount: u32, remaining: Option<u32>) -> QueueItem {
        QueueItem {
            item: item.into(),
            amount,
            remaining,
        }
    }
    #[test]
    fn queue_skips_empty_and_exhausted_slots_in_order() {
        let slots = [
            slot("None", 0, Some(0)),
            slot("Oil", 2, Some(1)),
            slot("Glue", 1, None),
        ];
        assert_eq!(next_active(&slots, 1), Some(2));
        assert_eq!(next_active(&slots, 3), Some(3));
        assert_eq!(next_active(&slots, 2), Some(2));
    }
    #[test]
    fn item_bitmap_names_follow_embedded_convention() {
        assert_eq!(bitmap_name("RedExtract"), "RedExtractB");
        assert!(ITEMS.contains(&"SuperSmoothie"));
    }
    #[test]
    fn infinite_and_numeric_queue_entries_are_distinct() {
        assert!(active(&slot("Oil", 1, None)));
        assert!(active(&slot("Oil", 1, Some(1))));
        assert!(!active(&slot("Oil", 1, Some(0))));
        assert!(!active(&slot("None", 3, None)));
    }
}
