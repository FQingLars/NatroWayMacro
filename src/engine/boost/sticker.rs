use super::super::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum StackItem {
    Tickets,
    Sticker,
    StickerAndTickets,
}

fn stack_item(value: &str) -> Option<StackItem> {
    match value.to_ascii_lowercase().as_str() {
        "tickets" => Some(StackItem::Tickets),
        "sticker" => Some(StackItem::Sticker),
        "sticker+tickets" => Some(StackItem::StickerAndTickets),
        _ => None,
    }
}

fn stack_due(cfg: &Config, now: i64) -> bool {
    cfg.get_bool("Boost", "StickerStackCheck", false)
        && now.saturating_sub(cfg.get_int("Boost", "LastStickerStack", 1))
            > cfg
                .get_int("Boost", "StickerStackTimer", 900)
                .clamp(900, 86_400)
}

fn detected_stack_time(screen: &crate::image::Image, assets: &Assets) -> Option<u32> {
    let (start, _) = find(
        screen,
        assets.group("stickerstackdigits", ")")?,
        275,
        0,
        0,
        45,
        20,
    )?;
    let mut found = std::collections::BTreeMap::new();
    for digit in (0..=9).rev() {
        let template = assets.group("stickerstackdigits", &digit.to_string())?;
        for (x, _) in
            crate::image::image_search(screen, template, start as i32, 0, 0, 45, 20, None, 1, 4)
        {
            found.insert(x, digit);
        }
    }
    if found.len() != 4 || found.values().last() != Some(&0) {
        return None;
    }
    let digits: String = found
        .values()
        .map(|digit| char::from(b'0' + *digit))
        .collect();
    let minutes = digits[..2].parse::<u32>().ok()?;
    let seconds = digits[2..].parse::<u32>().ok()?;
    (minutes >= 15 && seconds < 60 && seconds % 10 == 0).then_some(minutes * 60 + seconds)
}

impl Engine {
    pub(in crate::engine) fn sticker_stack(&mut self, f: &FieldConfig) -> Result<()> {
        let now = unix();
        if !stack_due(&self.cfg, now) {
            return Ok(());
        }
        let item = stack_item(&self.cfg.get_or("Boost", "StickerStackItem", "Tickets"))
            .context("Неизвестный StickerStackItem")?;
        let route = scripts::source(&self.cfg, "paths/gtc-stickerstack")?;

        for attempt in 1..=2 {
            self.reset()?;
            self.ctl
                .report(format!("Traveling: Sticker Stack · {attempt}/2"));
            self.run_script(&route, f)?;
            self.wait(250.)?;
            if !self.e_prompt()? {
                continue;
            }
            self.moving(100., &["e"], true)?;
            self.wait(500.)?;

            let frame = self.frame()?;
            let cx = frame.width as f64 / 2.;
            let cy = frame.height as f64 * 0.4;
            let panel = walk::crop_frame(&frame, cx as i32 - 275, cy as i32, 550, 220);
            // Do not click anything unless the opened stack UI is positively identified.
            let Some(mut time) = detected_stack_time(&panel, &self.assets) else {
                self.ctl
                    .report("Error: Sticker Stack window not recognized; no items used");
                return Ok(());
            };
            self.ctl.report(format!(
                "Detected: Stack Boost Time: {}:{:02}",
                time / 60,
                time % 60
            ));
            if self.button("yes")?.is_some() {
                return Ok(());
            }

            let sticker_requested =
                matches!(item, StackItem::Sticker | StackItem::StickerAndTickets);
            let mut selected: Option<(&str, usize, usize)> = None;
            if sticker_requested {
                let choices = [
                    ("stickernormal", true),
                    ("stickernormalalt", true),
                    (
                        "stickerhive",
                        self.cfg.get_bool("Boost", "StickerStackHive", false),
                    ),
                    (
                        "stickercub",
                        self.cfg.get_bool("Boost", "StickerStackCub", false),
                    ),
                    (
                        "stickervoucher",
                        self.cfg.get_bool("Boost", "StickerStackVoucher", false),
                    ),
                ];
                for (key, permitted) in choices {
                    if !permitted {
                        continue;
                    }
                    let Some(template) = self.assets.get(key) else {
                        continue;
                    };
                    if let Some((x, y)) = find(&panel, template, 0, 0, 275, 220, 25) {
                        selected = Some((key, x, y));
                        break;
                    }
                }
            }

            if let Some((kind, x, y)) = selected {
                self.ctl.report(format!("Stacking: {kind}"));
                self.input
                    .click_at(cx - 275. + x as f64 + 26., cy + y as f64 - 10., "left");
                if self.cfg.get_int("Boost", "StickerStackMode", 0) == 0 {
                    time = time.saturating_add(10);
                }
            } else if matches!(item, StackItem::Tickets | StackItem::StickerAndTickets) {
                self.ctl.report("Stacking: Tickets");
                self.input.click_at(cx + 105., cy - 78., "left");
            } else {
                self.ctl
                    .report("Error: no permitted stickers found; no items used");
                self.input.key_press("e");
                self.cfg.set("Boost", "StickerStackCheck", "0");
                return self.cfg.write();
            }

            let mut confirmations = 0;
            let mut confirmed = false;
            for _ in 0..16 {
                self.wait(250.)?;
                if let Some((x, y)) = self.button("yes")? {
                    if confirmations >= 5
                        || (confirmations >= 3
                            && !matches!(
                                selected.map(|(kind, _, _)| kind),
                                Some("stickerhive" | "stickercub" | "stickervoucher")
                            ))
                    {
                        self.ctl
                            .report("Error: repeated confirmation prompts; stopping safely");
                        bail!("Sticker Stack: проверьте окно подтверждения");
                    }
                    if confirmations == 0 {
                        self.cfg
                            .set("Boost", "LastStickerStack", unix().to_string());
                        self.cfg.write()?;
                    }
                    self.input.click_at(x, y, "left");
                    confirmations += 1;
                    self.wait(150.)?;
                } else if confirmations > 0 {
                    confirmed = true;
                    break;
                }
            }
            if !confirmed {
                self.ctl
                    .report("Error: Sticker Stack confirmation not recognized");
                self.cfg.set("Boost", "StickerStackCheck", "0");
                return self.cfg.write();
            }
            self.wait(2000.)?;
            self.ctl.report("Collected: Sticker Stack");
            self.cfg
                .set("Boost", "LastStickerStack", unix().to_string());
            if self.cfg.get_int("Boost", "StickerStackMode", 0) == 0 {
                self.cfg.set("Boost", "StickerStackTimer", time.to_string());
            }
            self.cfg.write()?;
            return Ok(());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn panel_timer() {
        let assets = Assets::load(std::path::Path::new(".")).unwrap();
        let mut panel = crate::image::Image::solid(550, 220, [123, 45, 78, 255]);
        for (i, key) in [")", "1", "5", "3", "0"].iter().enumerate() {
            let icon = assets.group("stickerstackdigits", key).unwrap();
            for y in 0..icon.height {
                let at = ((y + 14) * 550 + 321 + i * 10) * 4;
                let len = icon.width * 4;
                panel.data[at..at + len].copy_from_slice(&icon.data[y * len..(y + 1) * len]);
            }
        }
        assert_eq!(detected_stack_time(&panel, &assets), Some(930));
    }

    #[test]
    fn original_sticker_stack_item_values_are_recognized() {
        assert_eq!(stack_item("Tickets"), Some(StackItem::Tickets));
        assert_eq!(stack_item("Sticker"), Some(StackItem::Sticker));
        assert_eq!(
            stack_item("Sticker+Tickets"),
            Some(StackItem::StickerAndTickets)
        );
        assert_eq!(stack_item("Voucher"), None);
    }

    #[test]
    fn stack_due_obeys_enable_and_configured_timer() {
        let mut cfg = Config::default();
        cfg.set("Boost", "StickerStackCheck", "1");
        cfg.set("Boost", "LastStickerStack", "100");
        cfg.set("Boost", "StickerStackTimer", "900");
        assert!(!stack_due(&cfg, 1000));
        assert!(stack_due(&cfg, 1001));
        cfg.set("Boost", "StickerStackCheck", "0");
        assert!(!stack_due(&cfg, 10_000));
    }
}
