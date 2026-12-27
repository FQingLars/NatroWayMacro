use super::*;
use crate::image::{image_search, Image};

fn snow(bar: &Image, assets: &Assets) -> Option<i64> {
    find(bar, assets.get("science")?, 0, 0, 0, 0, 0)?;
    if find(bar, assets.get("e_button")?, 0, 0, 0, 0, 0).is_some() {
        return None;
    }
    let Some(&(x, _)) = image_search(
        bar,
        assets.get("snowflake_identifier")?,
        0,
        20,
        0,
        0,
        0,
        None,
        7,
        1,
    )
    .first() else {
        return Some(0);
    };
    if x < 32 {
        return None;
    }
    let mut digits = std::collections::BTreeMap::new();
    for n in [9, 8, 7, 6, 5, 4, 2, 0, 1, 3] {
        let icon = assets.get(&format!("buffdigit{n}"))?;
        for (i, _) in image_search(
            bar,
            icon,
            x as i32 - 32,
            15,
            x as i32 - 8,
            49,
            1,
            None,
            5,
            5,
        ) {
            if (n == 1 && digits.get(&i.saturating_sub(5)) == Some(&4))
                || (n == 3 && digits.get(&i.saturating_sub(1)) == Some(&8))
            {
                continue;
            }
            digits.insert(i, n);
        }
    }
    if !(1..=2).contains(&digits.len()) {
        return None;
    }
    Some(digits.values().fold(0, |v, n| v * 10 + n))
}
fn mode(cfg: &Config, i: i64) -> &str {
    cfg.get("Boost", &format!("HotbarWhile{i}"))
        .unwrap_or("Never")
}
fn special(cfg: &Config, item: &str, delay: i64) -> Option<i64> {
    if age(cfg, &format!("Last{item}"), unix()) <= delay {
        return None;
    }
    (2..=7).find(|&i| mode(cfg, i).eq_ignore_ascii_case(item))
}
impl Engine {
    fn use_slot(&mut self, n: i64, stamp: &str) -> Result<()> {
        self.check()?;
        self.cfg.set("Boost", stamp, unix().to_string());
        self.cfg.write()?;
        self.input.key_press(&n.to_string());
        self.input.check()
    }
    pub(in crate::engine) fn hotbar(&mut self, state: &str) -> Result<()> {
        let now = unix();
        for n in 2..=7 {
            let m = mode(&self.cfg, n);
            let snowflake = m.eq_ignore_ascii_case("Snowflake");
            if !m.eq_ignore_ascii_case("Always") && !m.eq_ignore_ascii_case(state) && !snowflake {
                continue;
            }
            let stamp = format!("LastHotkey{n}");
            if age(&self.cfg, &stamp, now)
                <= self
                    .cfg
                    .get_int("Boost", &format!("HotbarTime{n}"), 900)
                    .max(0)
            {
                continue;
            }
            if snowflake {
                if !collect::beesmas(&self.cfg, now) {
                    continue;
                }
                let f = self.frame()?;
                let bar = walk::crop_frame(&f, 0, self.offset + 30, f.width as usize, 50);
                let limit = self
                    .cfg
                    .get_int("Boost", &format!("HotbarMax{n}"), 0)
                    .clamp(0, 100);
                if snow(&bar, &self.assets).is_none_or(|v| v >= limit) {
                    continue;
                }
            }
            self.use_slot(n, &stamp)?;
        }
        Ok(())
    }
    pub(in crate::engine) fn enzymes(&mut self) -> Result<()> {
        if let Some(n) = special(&self.cfg, "Enzymes", 600) {
            self.use_slot(n, "LastEnzymes")?;
        }
        Ok(())
    }
    pub(in crate::engine) fn whirligig(&mut self) -> Result<bool> {
        let Some(n) = special(&self.cfg, "Whirligig", 180) else {
            return Ok(false);
        };
        let f = self.frame()?;
        let bar = walk::crop_frame(&f, f.width as i32 / 2 - 260, f.height as i32 - 101, 525, 66);
        if find(
            &bar,
            self.assets.get("whirligigslot").context("Whirligig")?,
            0,
            0,
            0,
            0,
            10,
        )
        .is_none()
        {
            return Ok(false);
        }
        self.use_slot(n, "LastWhirligig")?;
        Ok(true)
    }
    pub(in crate::engine) fn micro_converter(&mut self, f: &FieldConfig) -> Result<bool> {
        let Some(n) = special(&self.cfg, "MicroConverter", 30) else {
            return Ok(false);
        };
        if self.ctl.stop.is_cancelled()
            || self.ctl.pause.is_cancelled()
            || self.recovery.pending()
            || self.deadline.is_none_or(|t| Instant::now() >= t)
            || self.collect_interrupt().is_some()
        {
            return Ok(false);
        }
        let Some(m) = self.monitor.get_mut() else {
            return Ok(false);
        };
        let threshold = if f.until_pack < 90. {
            98.
        } else {
            f.until_pack - 2.
        };
        if m.end != Some(End::Pack) || m.average() < threshold {
            return Ok(false);
        }
        m.end = None;
        m.samples.clear();
        m.pack_after = Instant::now() + Duration::from_secs(10);
        self.use_slot(n, "LastMicroConverter")?;
        self.wait(500.)?;
        Ok(true)
    }
}

#[test]
fn special_slot() {
    let mut c = Config::default();
    c.set("Boost", "HotbarWhile3", "Microconverter");
    assert_eq!(special(&c, "MicroConverter", 30), Some(3));
    c.set("Boost", "LastMicroConverter", unix().to_string());
    assert_eq!(special(&c, "MicroConverter", 30), None);
}
