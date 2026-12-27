use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum End {
    Pack,
    Task,
    Idle,
    Time,
    Quest,
    Boost,
    Night,
    Harvest,
}
impl End {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Pack => "лимит рюкзака",
            Self::Task => "другая задача",
            Self::Idle => "нет поступления мёда",
            Self::Time => "лимит времени",
            Self::Quest => "смена цели квеста",
            Self::Boost => "усиление закончилось",
            Self::Night => "ночное событие",
            Self::Harvest => "пора собрать растение",
        }
    }
}
impl PackMonitor {
    pub(super) fn new(target: f64, field: String) -> Self {
        let started = Instant::now();
        Self {
            target,
            field,
            pack_after: started,
            camera: [0, 0],
            next: started,
            samples: Default::default(),
            end: None,
            idle: 0,
            last_seq: None,
            manual: false,
        }
    }
    pub(super) fn activity(&mut self, active: bool) {
        self.idle = if active {
            0
        } else {
            self.idle.saturating_add(1)
        };
        if self.idle > 30 && self.end.is_none() {
            self.end = Some(End::Idle);
        }
    }
}

// One correction may drop an axis but never reverse it on overshoot.
pub(super) fn directions(frame: &Frame, (x, y): (usize, usize)) -> Vec<&'static str> {
    let mut keys = Vec::new();
    for (pos, dim, low, high) in [(x, frame.width, "a", "d"), (y, frame.height, "w", "s")] {
        if pos < (dim as f64 / 2.14) as usize {
            keys.push(low);
        } else if pos > (dim as f64 / 1.88) as usize {
            keys.push(high);
        }
    }
    keys
}

impl Engine {
    pub(super) fn drift_correction(&self) -> Result<()> {
        let search = Instant::now();
        let mut last = None;
        let (frame, pos) = loop {
            let frame = self.frame()?;
            if last != Some(frame.seq) {
                last = Some(frame.seq);
                if let Some(pos) = self.locate(&frame)? {
                    break (frame, pos);
                }
            }
            if search.elapsed() >= Duration::from_millis(500) {
                self.ctl
                    .report("Drift · Supreme Saturator не виден, коррекция пропущена");
                return Ok(());
            }
            self.wait(40.)?;
        };
        let mut keys = directions(&frame, pos);
        if keys.is_empty() {
            self.ctl.report("Drift · спринклер в центре");
            return Ok(());
        }
        self.ctl
            .report(format!("Drift · к спринклеру: {}", keys.join("+")));
        let mut seq = frame.seq;
        let start = Instant::now();
        let timeout = Duration::from_secs(6);
        while !keys.is_empty() && start.elapsed() < timeout {
            self.check()?;
            let held = keys.clone();
            let mut lost = false;
            self.input.with_chord(&held, || {
                while start.elapsed() < timeout {
                    self.wait(20.)?;
                    let frame = self.frame()?;
                    if frame.seq == seq {
                        if frame.captured_at.elapsed() > Duration::from_millis(150) {
                            lost = true;
                            break;
                        }
                        continue;
                    }
                    seq = frame.seq;
                    let Some(pos) = self.locate(&frame)? else {
                        lost = true;
                        break;
                    };
                    let current = directions(&frame, pos);
                    keys.retain(|k| current.contains(k));
                    if keys != held {
                        break;
                    }
                }
                Ok(())
            })?;
            if lost {
                let retry = Instant::now();
                loop {
                    if retry.elapsed() >= Duration::from_millis(500) || start.elapsed() >= timeout {
                        self.ctl
                            .report("Drift · спринклер потерян, движение остановлено");
                        return Ok(());
                    }
                    self.wait(20.)?;
                    let frame = self.frame()?;
                    if frame.seq == seq {
                        continue;
                    }
                    seq = frame.seq;
                    if let Some(pos) = self.locate(&frame)? {
                        let current = directions(&frame, pos);
                        keys.retain(|k| current.contains(k));
                        break;
                    }
                }
            }
        }
        self.ctl.report(if keys.is_empty() {
            "Drift · коррекция завершена"
        } else {
            "Drift · истекло время коррекции"
        });
        Ok(())
    }
    pub(super) fn after_whirligig(&self) -> Result<()> {
        self.wait(2000.)?;
        self.ctl.report("Whirligig · восстановление камеры");
        for (key, n) in [("sc151", 10), ("sc149", 7), ("sc017", 10)] {
            for _ in 0..n {
                if key == "sc017" && self.cfg.get_bool("Settings", "WheelZoom", false) {
                    self.input.wheel("up", 1);
                } else {
                    self.input.key_press(key);
                }
                self.wait(50.)?;
            }
        }
        self.align_hive(true)
    }
    pub(super) fn find_walk_hive(&self) -> Result<()> {
        self.input.move_to(350., (self.offset + 100) as f64);
        let confirmed =
            || -> Result<bool> { Ok(self.visible("makehoney")? || self.visible("colhey")?) };
        let mut found = confirmed()?;
        if !found {
            self.ctl.report("Возврат · ищу свой улей слева");
            let start = Instant::now();
            let limit = Duration::from_secs_f64((4. * 56. / self.speed).min(15.));
            self.input.with_chord(&["a"], || {
                while start.elapsed() < limit {
                    self.wait(25.)?;
                    if confirmed()? {
                        found = true;
                        break;
                    }
                }
                Ok(())
            })?;
        }
        if found {
            for i in 0..=8 {
                self.wait(500.)?;
                if confirmed()? {
                    return Ok(());
                }
                if i < 8 {
                    self.moving(1.5, &["d"], false)?;
                }
            }
        }
        self.ctl.report("Улей не найден после пешего возврата");
        self.reset()
    }
}

#[test]
fn idle_and_threshold() {
    let mut m = PackMonitor::new(97., String::new());
    m.push(95);
    assert_eq!(m.end, Some(End::Pack));
    m.end = None;
    m.pack_after = Instant::now() + Duration::from_secs(10);
    m.push(100);
    assert_eq!(m.end, None);
    let mut m = PackMonitor::new(0., String::new());
    m.push(100);
    for _ in 0..30 {
        m.activity(false);
    }
    assert_eq!(m.end, None);
    m.activity(true);
    assert_eq!(m.idle, 0);
    for _ in 0..31 {
        m.activity(false);
    }
    assert_eq!(m.end, Some(End::Idle));
}
#[test]
fn drift_stops_axes() {
    let f = Frame {
        width: 1920,
        height: 1080,
        seq: 1,
        captured_at: Instant::now(),
        data: vec![],
    };
    let mut keys = directions(&f, (1200, 300));
    assert_eq!(keys, ["d", "w"]);
    keys.retain(|k| directions(&f, (700, 300)).contains(k));
    assert_eq!(keys, ["w"]);
    assert!(directions(&f, (960, 540)).is_empty());
}
