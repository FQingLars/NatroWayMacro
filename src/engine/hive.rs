use super::*;

pub(super) fn shift_lock(frame: &Frame, assets: &Assets) -> Result<bool> {
    let area = walk::crop_frame(frame, 0, frame.height as i32 - 86, 90, 86);
    let icon = assets.get("shiftlock").context("missing shiftlock")?;
    Ok(find(&area, icon, 0, 0, 0, 0, 8).is_some())
}

#[derive(Debug, Default, Clone, Copy)]
pub(super) struct Indicators {
    pack: u8,
    make: bool,
    e: bool,
    balloon_done: bool,
    honey: bool,
}

pub(super) fn indicators(frame: &Frame, assets: &Assets, offset: i32) -> Result<Indicators> {
    let cx = frame.width as i32 / 2;
    let top = walk::crop_frame(frame, cx - 200, offset, 400, 160);
    let notices = walk::crop_frame(
        frame,
        frame.width as i32 - 200,
        frame.height as i32 - 400,
        200,
        400,
    );
    let honey = walk::crop_frame(frame, cx - 90, offset, 71, 35);
    let mut result = Indicators {
        pack: backpack(&top.pixel(262, 6)),
        make: find(
            &top,
            assets.get("makehoney").context("makehoney")?,
            0,
            0,
            0,
            0,
            2,
        )
        .is_some(),
        e: find(
            &top,
            assets.get("e_button").context("e_button")?,
            0,
            0,
            0,
            0,
            30,
        )
        .is_some(),
        balloon_done: find(
            &notices,
            assets.get("hiveballoon").context("hiveballoon")?,
            0,
            0,
            0,
            0,
            40,
        )
        .is_some(),
        ..Default::default()
    };
    result.honey = honey
        .data
        .chunks_exact(4)
        .any(|p| p[0] >= 235 && p[1].abs_diff(226) <= 20 && p[2].abs_diff(128) <= 20);
    Ok(result)
}

fn balloon_due(cfg: &Config, now: i64) -> bool {
    // This conversion is called immediately after gathering.
    match cfg
        .get_or("Settings", "ConvertBalloon", "Gather")
        .to_ascii_lowercase()
        .as_str()
    {
        "always" | "gather" => true,
        "every" => {
            now.saturating_sub(cfg.get_int("Settings", "LastConvertBalloon", 1))
                >= cfg.get_int("Settings", "ConvertMins", 30).clamp(1, 1440) * 60
        }
        _ => false,
    }
}

#[derive(Default)]
struct Progress {
    empty: usize,
    absent: usize,
    idle: usize,
    presses: usize,
    last_press: u64,
    balloon_start: Option<u64>,
    refreshed: bool,
}

#[derive(Debug, PartialEq)]
enum Action {
    Press,
    Wait,
    Done,
    Refreshed,
    Retry,
    Timeout,
}

impl Progress {
    fn update(&mut self, s: Indicators, seconds: u64, balloon: bool) -> Action {
        self.empty = if s.pack == 0 { self.empty + 1 } else { 0 };
        self.absent = if !s.e && !s.make { self.absent + 1 } else { 0 };
        self.idle = if s.honey { 0 } else { self.idle + 1 };
        self.refreshed |= s.balloon_done;
        if self.refreshed && self.empty >= 2 {
            return Action::Refreshed;
        }
        if self.empty >= 3 {
            if !balloon || self.absent >= 3 || s.make {
                return Action::Done;
            }
            let start = *self.balloon_start.get_or_insert(seconds);
            if self.idle >= 6 {
                return Action::Done;
            }
            if seconds - start >= 600 {
                return Action::Timeout;
            }
        } else if seconds >= 300 && self.empty == 0 {
            return Action::Timeout;
        }
        if self.absent >= 5 || (seconds >= 60 && self.idle >= 30 && s.pack > 0) {
            return Action::Retry;
        }
        if s.make && (self.presses == 0 || (s.pack > 0 && seconds >= self.last_press + 5)) {
            if self.presses >= 3 {
                return Action::Retry;
            }
            self.presses += 1;
            self.last_press = seconds;
            return Action::Press;
        }
        Action::Wait
    }
}

impl Engine {
    pub(super) fn set_shift_lock(&self, enabled: bool) -> Result<()> {
        self.check()?;
        let frame = self.frame()?;
        if shift_lock(&frame, &self.assets)? == enabled {
            return Ok(());
        }
        self.ctl.report(if enabled {
            "Включение Shift Lock"
        } else {
            "Отключение Shift Lock"
        });
        self.moving(100., &["sc02a"], true)?;
        let mut seq = self.frame()?.seq;
        let mut matches = 0;
        for _ in 0..15 {
            self.wait(100.)?;
            let next = self.frame()?;
            if next.seq == seq {
                continue;
            }
            seq = next.seq;
            matches = if shift_lock(&next, &self.assets)? == enabled {
                matches + 1
            } else {
                0
            };
            if matches >= 2 {
                return Ok(());
            }
        }
        // Never toggle blindly a second time: Sober may have a different HUD.
        bail!("Не удалось подтвердить Shift Lock = {enabled}. Проверьте значок в Sober и --check-capture")
    }

    pub(super) fn convert(&mut self) -> Result<()> {
        self.set_shift_lock(false)?;
        let balloon = balloon_due(&self.cfg, unix());
        for attempt in 0..2 {
            self.wait(500.)?;
            if attempt == 1 || !(self.visible("makehoney")? || self.visible("colhey")?) {
                self.reset()?;
            }
            let mut progress = Progress::default();
            let start = Instant::now();
            let mut seq = None;
            loop {
                self.check()?;
                let frame = self.frame()?;
                if seq == Some(frame.seq) {
                    self.wait(100.)?;
                    continue;
                }
                seq = Some(frame.seq);
                let s = indicators(&frame, &self.assets, self.offset)?;
                let seconds = start.elapsed().as_secs();
                let action = progress.update(s, seconds, balloon);
                self.hotbar("At Hive")?;
                if s.honey && matches!(action, Action::Wait) {
                    self.enzymes()?;
                }
                match action {
                    Action::Press => {
                        self.ctl
                            .report(format!("Конвертация · E · попытка {}", progress.presses));
                        self.moving(100., &["e"], true)?;
                    }
                    Action::Wait => {
                        if progress.balloon_start.is_some() {
                            self.ctl.report(format!("Конвертация шара · {seconds} с"));
                        } else {
                            self.ctl
                                .report(format!("Конвертация · рюкзак {}% · {seconds} с", s.pack));
                        }
                    }
                    Action::Refreshed | Action::Done => {
                        if action == Action::Refreshed {
                            self.cfg
                                .set("Settings", "LastConvertBalloon", unix().to_string());
                            self.cfg.save_if_dirty()?;
                            self.ctl.report("Шар обновлён");
                        }
                        self.ctl.report("Рюкзак пуст · следующий цикл");
                        return Ok(());
                    }
                    Action::Retry => {
                        self.ctl.report("Конвертация прервалась · проверка улья");
                        break;
                    }
                    Action::Timeout => bail!("Превышен лимит конвертации · рюкзак {}%", s.pack),
                }
                self.wait(1000.)?;
            }
        }
        self.route_failure("Не удалось возобновить конвертацию у улья после сброса")
    }
}

#[test]
fn scheduled_balloon_and_idle_hive() {
    let mut cfg = Config::load("/dev/null").unwrap();
    cfg.set("Settings", "ConvertBalloon", "Every");
    cfg.set("Settings", "LastConvertBalloon", "100");
    cfg.set("Settings", "ConvertMins", "30");
    assert!(!balloon_due(&cfg, 1899));
    assert!(balloon_due(&cfg, 1900));
    cfg.set("Settings", "ConvertBalloon", "Never");
    assert!(!balloon_due(&cfg, 1900));
    let mut p = Progress::default();
    let s = Indicators {
        e: true,
        ..Default::default()
    };
    for t in 0..5 {
        assert_eq!(p.update(s, t, true), Action::Wait);
    }
    assert_eq!(p.update(s, 5, true), Action::Done);
}

#[test]
fn conversion_ends_without_make_honey() {
    let mut p = Progress::default();
    let full = Indicators {
        pack: 90,
        make: true,
        e: true,
        ..Default::default()
    };
    assert_eq!(p.update(full, 0, true), Action::Press);
    assert_eq!(p.update(full, 1, true), Action::Wait);
    for t in 2..4 {
        assert_eq!(p.update(Indicators::default(), t, true), Action::Wait);
    }
    assert_eq!(p.update(Indicators::default(), 4, true), Action::Done);
}

#[test]
fn balloon_and_retry() {
    let mut p = Progress::default();
    let mut s = Indicators {
        e: true,
        honey: true,
        ..Default::default()
    };
    for t in 0..8 {
        assert_eq!(p.update(s, t, true), Action::Wait);
    }
    s.balloon_done = true;
    assert_eq!(p.update(s, 8, true), Action::Refreshed);
    let mut p = Progress::default();
    let missing = Indicators {
        pack: 60,
        ..Default::default()
    };
    for t in 0..4 {
        assert_eq!(p.update(missing, t, false), Action::Wait);
    }
    assert_eq!(p.update(missing, 4, false), Action::Retry);
}

#[test]
fn shift_icon_in_corner() {
    let assets = Assets::load(&crate::config::resolve_base_dir()).unwrap();
    let icon = assets.get("shiftlock").unwrap();
    let mut frame = Frame {
        width: 800,
        height: 600,
        data: vec![0; 800 * 600 * 4],
        seq: 1,
        captured_at: Instant::now(),
    };
    assert!(!shift_lock(&frame, &assets).unwrap());
    for y in 0..icon.height {
        let i = ((550 + y) * 800 + 12) * 4;
        frame.data[i..i + icon.width * 4]
            .copy_from_slice(&icon.data[y * icon.width * 4..(y + 1) * icon.width * 4]);
    }
    assert!(shift_lock(&frame, &assets).unwrap());
}
