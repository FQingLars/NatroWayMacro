use super::super::*;

// Memory Match templates are the same 10x10 reference patches used by NatroMacro.
// The two variants account for the two card faces used by the game.
pub const ITEMS: &[(&str, u8)] = &[
    ("Treat", 31),
    ("SunflowerSeed", 11),
    ("Blueberry", 11),
    ("Strawberry", 11),
    ("Pineapple", 11),
    ("RoyalJelly", 11),
    ("Gumdrop", 27),
    ("MoonCharm", 7),
    ("Ticket", 31),
    ("JellyBean", 27),
    ("MicroConverter", 31),
    ("FieldDice", 23),
    ("MagicBean", 31),
    ("Oil", 15),
    ("Enzyme", 15),
    ("Glitter", 31),
    ("NightBell", 21),
    ("Glue", 22),
    ("RedExtract", 10),
    ("BlueExtract", 10),
    ("Stinger", 14),
    ("Coconut", 10),
    ("StarJelly", 30),
    ("TropicalDrink", 26),
    ("CyanTrim", 2),
    ("CloudVial", 8),
    ("SoftWax", 16),
    ("HardWax", 16),
    ("SwirledWax", 16),
    ("Honeysuckle", 16),
    ("SuperSmoothie", 16),
    ("SmoothDice", 16),
    ("Neonberry", 16),
    ("Gingerbread", 16),
    ("SilverEgg", 16),
    ("GoldEgg", 24),
    ("DiamondEgg", 25),
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Tile {
    x: i32,
    y: i32,
}

fn game_spec(name: &str) -> Option<(&'static str, usize, i32)> {
    match name.to_ascii_lowercase().as_str() {
        "normalmm" => Some(("Normal", 16, 0)),
        "megamm" => Some(("Mega", 16, 0)),
        "nightmm" => Some(("Night", 16, 0)),
        "extrememm" => Some(("Extreme", 20, 40)),
        "wintermm" => Some(("Winter", 20, 40)),
        _ => None,
    }
}

fn board_tiles(width: usize, height: usize, count: usize, x_offset: i32) -> Vec<Tile> {
    let cx = width as i32 / 2;
    let cy = height as i32 / 2;
    (0..count)
        .map(|i| Tile {
            x: cx - 200 + 80 * (i / 4) as i32 + 80 - x_offset,
            y: cy - 200 + 80 * (i % 4) as i32 + 80,
        })
        .collect()
}

fn card_key(card: &crate::image::Image, assets: &Assets, game_bit: u8) -> Option<String> {
    for &(item, games) in ITEMS {
        if games & game_bit == 0 {
            continue;
        }
        for variant in 1..=2 {
            let Some(template) = assets.get(&format!("MM{item}{variant}")) else {
                continue;
            };
            if find(card, template.as_ref(), 0, 0, 0, 0, 10).is_some() {
                return Some(item.to_string());
            }
        }
    }
    None
}

struct Card {
    face: crate::image::Image,
    key: Option<String>,
    ignored: bool,
}
fn partner(cards: &[Option<Card>], i: usize, last: bool) -> Option<usize> {
    let a = cards[i].as_ref()?;
    if a.ignored && !last {
        return None;
    }
    cards.iter().enumerate().find_map(|(j, b)| {
        let b = b.as_ref()?;
        (i != j
            && (!b.ignored || last)
            && (a.key.is_some() && a.key == b.key
                || find(&a.face, &b.face, 0, 0, 0, 0, 10).is_some()))
        .then_some(j)
    })
}
impl Engine {
    fn flip(&self, t: Tile, game_bit: u8) -> Result<Option<Card>> {
        self.input.move_to(t.x as f64, t.y as f64);
        self.wait(400.)?;
        self.input.click_at(t.x as f64, t.y as f64, "left");
        self.wait(100.)?;
        let frame = self.frame()?;
        self.input
            .move_to(frame.width as f64 / 2., frame.height as f64 / 2. - 190.);
        self.wait(400.)?;
        let border = self.assets.get("MMBorder").context("MMBorder")?;
        let empty = self.assets.get("MMEmptyTile").context("MMEmptyTile")?;
        for _ in 0..60 {
            let frame = self.frame()?;
            let area = walk::crop_frame(&frame, t.x - 35, t.y - 20, 45, 30);
            if find(&area, border, 0, 0, 8, 20, 1).is_some()
                && find(&area, empty, 25, 10, 0, 0, 1).is_none()
            {
                self.wait(300.)?;
                let face = walk::crop_frame(self.frame()?.as_ref(), t.x - 25, t.y - 25, 50, 50);
                let key = card_key(&face, &self.assets, game_bit);
                let ignored = key.as_ref().is_some_and(|k| {
                    self.cfg.get_int("Collect", &format!("{k}MatchIgnore"), 0) as u8 & game_bit != 0
                });
                return Ok(Some(Card { face, key, ignored }));
            }
            self.wait(50.)?;
        }
        Ok(None)
    }
    /// Solve a Memory Match that is already open (caller has arrived and pressed E).
    pub(super) fn memory_match(&mut self, name: &str) -> Result<bool> {
        let Some((display, count, x_offset)) = game_spec(name) else {
            bail!("Unknown Memory Match: {name}");
        };
        let game_bit = match display {
            "Normal" => 1,
            "Mega" => 2,
            "Night" => 4,
            "Extreme" => 8,
            _ => 16,
        };
        let frame = self.frame()?;
        let title_key = if count == 20 {
            "MMTitleWide"
        } else {
            "MMTitle"
        };
        let title = self
            .assets
            .get(title_key)
            .context("missing Memory Match title template")?;
        let open = |frame: &Frame| {
            let header = walk::crop_frame(
                frame,
                frame.width as i32 / 2 - 250,
                frame.height as i32 / 2 - 210,
                500,
                50,
            );
            find(&header, title, 0, 0, 0, 0, 8).is_some()
        };
        if !open(&frame) {
            return Ok(false);
        }

        let tiles = board_tiles(frame.width as usize, frame.height as usize, count, x_offset);
        let mut known: Vec<Option<Card>> = (0..count).map(|_| None).collect();
        let mut matched = vec![false; count];
        for _ in 0..10 {
            self.check()?;
            let now = self.frame()?;
            if !open(&now) {
                break;
            }
            let area = walk::crop_frame(
                &now,
                now.width as i32 / 2 - 275 - x_offset,
                now.height as i32 / 2 - 146,
                100,
                100,
            );
            let last = find(
                &area,
                self.assets.get("Chances1").context("Chances1")?,
                0,
                0,
                0,
                0,
                10,
            )
            .is_some();
            let pair = |allow| (0..count).find(|&i| partner(&known, i, allow).is_some());
            let Some(a) = pair(false)
                .or_else(|| if last { pair(true) } else { None })
                .or_else(|| (0..count).find(|&i| !matched[i] && known[i].is_none()))
                .or_else(|| pair(true))
            else {
                break;
            };
            let Some(first) = self.flip(tiles[a], game_bit)? else {
                break;
            };
            known[a] = Some(first);
            let Some(b) = partner(&known, a, last)
                .or_else(|| (0..count).find(|&i| !matched[i] && known[i].is_none()))
                .or_else(|| partner(&known, a, true))
                .or_else(|| (0..count).find(|&i| i != a && !matched[i]))
            else {
                break;
            };
            if !open(self.frame()?.as_ref()) {
                break;
            }
            let Some(second) = self.flip(tiles[b], game_bit)? else {
                break;
            };
            known[b] = Some(second);
            if partner(&known, a, true) == Some(b) {
                matched[a] = true;
                matched[b] = true;
                known[a] = None;
                known[b] = None;
            } else {
                // Both cards are now recorded; the game hides them after a short mismatch delay.
                self.wait(900.)?;
            }
            if last {
                break;
            }
        }
        self.input.move_to(
            frame.width as f64 / 2. + 350.,
            frame.height as f64 / 2. + 100.,
        );
        self.wait(1200.)?;
        for _ in 0..50 {
            if !open(self.frame()?.as_ref()) {
                return Ok(true);
            }
            self.wait(250.)?;
        }
        bail!("Memory Match: доска осталась открыта")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ignored_pair_waits_for_last_chance() {
        let card = || {
            Some(Card {
                face: crate::image::Image::solid(50, 50, [11, 22, 33, 255]),
                key: None,
                ignored: true,
            })
        };
        let cards = [card(), None, card()];
        assert_eq!(partner(&cards, 0, false), None);
        assert_eq!(partner(&cards, 0, true), Some(2));
    }

    #[test]
    fn recognizes_supported_route_basenames_case_insensitively() {
        assert_eq!(game_spec("normalmm").unwrap().1, 16);
        assert_eq!(game_spec("WinterMM").unwrap().2, 40);
        assert!(game_spec("gtc-wintermm").is_none());
        assert!(game_spec("other").is_none());
    }

    #[test]
    fn board_has_four_rows_and_expected_columns() {
        let tiles = board_tiles(1000, 800, 20, 40);
        assert_eq!(tiles.len(), 20);
        assert_eq!((tiles[0].x, tiles[0].y), (340, 280));
        assert_eq!((tiles[19].x, tiles[19].y), (660, 520));
    }
}
