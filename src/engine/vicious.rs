use super::*;
use crate::image::Image;
use std::cell::Cell;

// Field, gate, number of sweeps, width, row spacing, initial right/forward.
const FIELDS: [(&str, i64, usize, f64, f64, f64, f64); 6] = [
    ("Pepper", 35, 1, 20., 7., 10., 7.),
    ("Mountain Top", 25, 2, 17., 5.5, 8.5, 10.5),
    ("Rose", 15, 2, 13., 6., 6.5, 12.),
    ("Cactus", 15, 1, 26., 5.5, 13., 3.7),
    ("Spider", 5, 2, 21., 5.7, 10.5, 9.5),
    ("Clover", 0, 2, 22., 5.7, 11., 10.),
];

fn enabled(cfg: &Config, name: &str, bees: i64) -> bool {
    cfg.get_int("Settings", "HiveBees", 50) >= bees
        && cfg.get_bool(
            "Collect",
            &format!("Stinger{}Check", name.replace(' ', "")),
            true,
        )
}
pub(super) fn due(cfg: &Config, now: i64) -> bool {
    cfg.get_bool("Collect", "StingerCheck", false)
        && (!cfg.get_bool("Collect", "StingerDailyBonusCheck", false)
            || now.saturating_sub(cfg.get_int("Collect", "VBLastKilled", 1)) >= 79200)
        && FIELDS.iter().any(|&(n, b, ..)| enabled(cfg, n, b))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Signal {
    Found,
    Dead,
    Retry,
}

fn chat_signal(area: &Image, assets: &Assets, attacking: bool) -> Option<Signal> {
    for (signal, key) in [(Signal::Dead, "dead"), (Signal::Found, "found")] {
        if attacking && signal == Signal::Found {
            break;
        }
        for id in [2, 3] {
            if assets
                .get(&format!("viciousbee/{key}/{id}"))
                .is_some_and(|bm| find(area, bm, 0, 0, 0, 0, 5).is_some())
            {
                return Some(signal);
            }
        }
    }
    None
}

impl Engine {
    pub(super) fn confirm_night(&self) -> Result<bool> {
        self.reset()?;
        self.ctl.report("Проверка ночи");
        self.input.send_string("{sc149 10}");
        for _ in 0..7 {
            self.input.key_press("sc018");
            self.wait(25.)?;
        }
        self.wait(250.)?;
        let frame = self.frame()?;
        let y = frame.height as usize / 2 + 50;
        let area = walk::crop_frame(
            &frame,
            300,
            y as i32,
            frame.width.saturating_sub(600) as usize,
            (frame.height as usize).saturating_sub(y),
        );
        self.input.send_string("{sc151 4}");
        Ok(["confirm_night/grass", "confirm_night/snow"]
            .iter()
            .any(|k| {
                self.assets
                    .get(k)
                    .is_some_and(|b| find(&area, b, 0, 0, 0, 0, 0).is_some())
            }))
    }

    fn open_chat(&self) -> Result<()> {
        let frame = self.frame()?;
        let strip = walk::crop_frame(&frame, 120, self.offset - 20, 250, 50);
        let icon = |w| Image::solid(w, 3, [247, 247, 248, 255]);
        if find(&strip, &icon(14), 0, 0, 0, 0, 20).is_none() {
            if let Some((x, y)) = find(&strip, &icon(1), 0, 0, 0, 0, 0) {
                self.input.click_at(
                    120. + x as f64,
                    (self.offset - 20) as f64 + y as f64,
                    "left",
                );
                self.wait(250.)?;
            }
        }
        self.input
            .move_to(frame.width as f64 - 22., (self.offset + 60) as f64);
        self.input.move_to(350., (self.offset + 100) as f64);
        self.wait(80.)
    }

    fn sweep(&self, moves: &[(&str, f64)], attacking: bool) -> Result<Option<Signal>> {
        let next = Cell::new(Instant::now());
        let inactive = Cell::new(0);
        let signal = Cell::new(None);
        let check = || {
            if self.cancelled() {
                return true;
            }
            if Instant::now() < next.get() {
                return false;
            }
            next.set(Instant::now() + Duration::from_millis(125));
            let Ok(frame) = self.frame() else { return true };
            let w = if frame.width >= 1195 {
                475
            } else {
                frame.width * 2 / 5
            };
            let h = (frame.height as f64 / 3.464).min(334.) as usize;
            let area = walk::crop_frame(
                &frame,
                (frame.width - w) as i32 - 8,
                self.offset + 40,
                w as usize,
                h,
            );
            signal.set(chat_signal(&area, &self.assets, attacking));
            if bosses::active_honey(
                &frame,
                self.offset,
                self.cfg.get_int("Settings", "HiveBees", 50),
            ) {
                inactive.set(0);
            } else {
                inactive.set(inactive.get() + 1);
                if inactive.get() >= 10 && signal.get().is_none() {
                    signal.set(Some(Signal::Retry));
                }
            }
            signal.get().is_some()
        };
        for &(key, n) in moves {
            self.check()?;
            let result = if key.is_empty() {
                walk::sleep_cancellable(Duration::from_secs_f64(n), &check);
                Ok(())
            } else {
                self.input.key_down(key);
                let r = walk::walk_tiles(
                    n,
                    0.,
                    self.cfg.get_bool("Settings", "NewWalk", true),
                    self.speed,
                    self.offset,
                    &|| self.capture.frame(),
                    &self.assets,
                    &check,
                );
                self.input.key_up(key);
                r
            };
            self.check()?;
            if signal.get().is_some() {
                break;
            }
            result?;
        }
        Ok(signal.get())
    }

    pub(super) fn vicious(&mut self, base: &FieldConfig) -> Result<()> {
        let start = Instant::now();
        let limit = Duration::from_secs(300);
        for (name, bees, reps, width, step, x, y) in FIELDS {
            if !enabled(&self.cfg, name, bees) {
                continue;
            }
            let mut field = base.clone();
            field.name = name.into();
            let route = scripts::source(&self.cfg, &format!("paths/gtf-{}", field.path_name()))?;
            let mut search = vec![("d", x), ("w", y)];
            for _ in 0..reps {
                search.extend([("a", width), ("s", step), ("d", width), ("s", step)]);
            }
            search.push(("a", width));
            let attack = [
                ("w", 4.),
                ("", 1.),
                ("d", 4.),
                ("", 1.),
                ("s", 4.),
                ("", 1.),
                ("a", 4.),
            ];
            let mut attacking = false;
            let entered = Instant::now();
            let mut tries = 0;
            loop {
                if (if attacking { entered } else { start }).elapsed() >= limit {
                    self.ctl.report("Vicious Bee: истекли 5 минут");
                    return Ok(());
                }
                if !attacking && tries >= 3 {
                    break;
                }
                tries += 1;
                self.ctl
                    .report(format!("Vicious Bee · {name} · выезд {tries}"));
                self.reset()?;
                self.wait(2000.)?;
                self.run_script(&route, &field)?;
                self.open_chat()?;
                if !self.cfg.get_bool("Settings", "DisableToolUse", false) {
                    self.input.mouse_down("left");
                }
                let mut refresh = Instant::now();
                let outcome = loop {
                    if attacking {
                        self.hotbar("Attacking")?;
                    }
                    if attacking && entered.elapsed() >= limit {
                        break Ok(None);
                    }
                    if refresh.elapsed().as_secs() >= 35 {
                        self.input.mouse_up("left");
                        self.open_chat()?;
                        if !self.cfg.get_bool("Settings", "DisableToolUse", false) {
                            self.input.mouse_down("left");
                        }
                        refresh = Instant::now();
                    }
                    match self.sweep(if attacking { &attack } else { &search }, attacking) {
                        Ok(Some(Signal::Found)) => {
                            attacking = true;
                            self.ctl.report(format!("Атака: Vicious Bee · {name}"));
                        }
                        Ok(None) if attacking => continue,
                        other => break other,
                    }
                };
                self.input.mouse_up("left");
                match outcome? {
                    Some(Signal::Retry) => continue,
                    Some(Signal::Dead) => {
                        if attacking {
                            let kills = self
                                .cfg
                                .get_int("Status", "TotalViciousKills", 0)
                                .saturating_add(1);
                            self.cfg
                                .set("Status", "TotalViciousKills", kills.to_string());
                            self.cfg.set("Collect", "VBLastKilled", unix().to_string());
                            self.cfg.write()?;
                            self.ctl.stats.lock().unwrap().vicious_kills = Some(kills);
                            self.ctl
                                .report("Vicious Bee: поражение пчелы подтверждено в чате");
                        } else {
                            self.ctl.report("Vicious Bee уже побеждена");
                        }
                        return Ok(());
                    }
                    _ if attacking => {
                        self.ctl.report("Vicious Bee: бой не подтверждён");
                        return Ok(());
                    }
                    _ => break,
                }
            }
        }
        self.ctl.report("Vicious Bee: проверены доступные поля");
        Ok(())
    }
}

#[test]
fn daily_and_gate() {
    let mut cfg = Config::default();
    cfg.parse_ini("[Collect]\nStingerCheck=1\nStingerDailyBonusCheck=1\nVBLastKilled=100\nStingerCloverCheck=0\n[Settings]\nHiveBees=4");
    assert!(!due(&cfg, 79300));
    cfg.set("Settings", "HiveBees", "5");
    assert!(!due(&cfg, 79299));
    assert!(due(&cfg, 79300));
}
#[test]
fn chat_variants() {
    let a = Assets::load(std::path::Path::new(".")).unwrap();
    for id in [2, 3] {
        let found = a.get(&format!("viciousbee/found/{id}")).unwrap();
        let dead = a.get(&format!("viciousbee/dead/{id}")).unwrap();
        assert_eq!(chat_signal(found, &a, false), Some(Signal::Found));
        assert_eq!(chat_signal(found, &a, true), None);
        assert_eq!(chat_signal(dead, &a, true), Some(Signal::Dead));
    }
}
