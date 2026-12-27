use crate::{
    ahk::{self, Host, Value},
    assets::Assets,
    capture::{Capture, Frame},
    config::{Config, FieldConfig},
    image::find,
    input::Input,
    scripts,
    walk::{self, CancelFlag},
};
use anyhow::{bail, ensure, Context, Result};
pub mod boost;
pub mod bosses;
pub mod collect;
mod combat;
mod gather;
use gather::End;
mod growth;
mod hive;
mod navigation;
pub mod planters;
mod quests;
pub mod recovery;
mod vicious;
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

#[derive(Default, Clone)]
pub struct Control {
    pub paused_profile: Arc<Mutex<Option<Config>>>,
    pub stop: CancelFlag,
    pub pause: CancelFlag,
    pending: Arc<Mutex<std::collections::VecDeque<String>>>,
    pub stats: Arc<Mutex<Stats>>,
}
#[derive(Default)]
pub struct Stats {
    pub arrival: Option<(String, String)>,
    pub journal: crate::config::Section,
    pub vicious_kills: Option<i64>,
    pub reconnects: u32,
    pub recoveries: u32,
    pub fields: u32,
    pub collected: u32,
    pub bosses: u32,
    pub missed: u32,
    pub gather: Duration,
    pub convert: Duration,
}
impl Control {
    pub fn report(&self, msg: impl Into<String>) {
        let mut pending = self.pending.lock().unwrap();
        if pending.len() >= 200 {
            pending.pop_front();
        }
        pending.push_back(msg.into());
    }
    pub fn take_reports(&self) -> std::collections::VecDeque<String> {
        std::mem::take(&mut *self.pending.lock().unwrap())
    }
}
#[test]
fn reports_between_gui_frames() {
    let ctl = Control::default();
    ctl.report("cause");
    ctl.clone().report("retry");
    assert_eq!(ctl.take_reports(), ["cause", "retry"]);
    assert!(ctl.take_reports().is_empty());
}
struct Engine {
    recovery: recovery::Recovery,
    night: std::cell::Cell<collect::Night>,
    last_booster: Option<&'static str>,
    cfg: Config,
    capture: Capture,
    input: Input,
    assets: Assets,
    ctl: Control,
    offset: i32,
    speed: f64,
    started: Instant,
    deadline: Option<Instant>,
    monitor: std::cell::RefCell<Option<PackMonitor>>,
}

pub const COLLECT: &[(&str, i64)] = &[
    ("Clock", 3600),
    ("AntPass", 7200),
    ("RoboPass", 79200),
    ("HoneyDis", 3600),
    ("TreatDis", 3600),
    ("BlueberryDis", 14400),
    ("StrawberryDis", 14400),
    ("CoconutDis", 14400),
    ("GlueDis", 79200),
    ("RoyalJellyDis", 79200),
    ("Stockings", 3600),
    ("Feast", 5400),
    ("Gingerbread", 7200),
    ("SnowMachine", 7200),
    ("Candles", 14400),
    ("Samovar", 21600),
    ("LidArt", 28800),
    ("GummyBeacon", 28800),
    ("RBPDelevel", 10800),
    ("WinterMemoryMatch", 14400),
    ("NormalMemoryMatch", 7200),
    ("MegaMemoryMatch", 14400),
    ("ExtremeMemoryMatch", 28800),
    ("Honeystorm", 14400),
    ("NightMemoryMatch", 28800),
    ("Wreath", 1800),
];
pub(crate) fn unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}
fn due(cfg: &Config, name: &str, delay: i64, now: i64) -> bool {
    cfg.get_bool("Collect", &format!("{name}Check"), name == "Clock")
        && collect::allowed(cfg, name, now)
        && !(matches!(name, "RoyalJellyDis" | "GummyBeacon" | "RBPDelevel")
            && cfg
                .get_or("Settings", "MoveMethod", "Cannon")
                .eq_ignore_ascii_case("walk"))
        && now.saturating_sub(cfg.get_int("Collect", &format!("Last{name}"), 1)) > delay
}
struct PackMonitor {
    pack_after: Instant,
    camera: [i32; 2],
    manual: bool,
    target: f64,
    next: Instant,
    samples: std::collections::VecDeque<u8>,
    end: Option<End>,
    idle: u8,
    last_seq: Option<u64>,
    field: String,
}
impl PackMonitor {
    fn push(&mut self, sample: u8) -> f64 {
        if self.samples.len() == 6 {
            self.samples.pop_front();
        }
        self.samples.push_back(sample);
        let average = self.average();
        if Instant::now() >= self.pack_after
            && self.target > 0.
            && average >= (self.target - 2.).max(1.)
        {
            self.end = Some(End::Pack);
        }
        average
    }
    fn average(&self) -> f64 {
        (self.samples.iter().map(|&v| v as f64).sum::<f64>() / self.samples.len() as f64).round()
    }
}
fn backpack(rgb: &[u8]) -> u8 {
    let r = rgb[0];
    let gb = u16::from_be_bytes([rgb[1], rgb[2]]);
    if r == 0xf7 && gb == 0x17 || r >= 0xe0 && gb > 0x1000 && gb <= 0x2427 {
        return 100;
    }
    if r > 0xd3 && gb <= 0x342e {
        return 95;
    }
    let ranges = [
        (0x42, 0xfc85, 0xff80),
        (0x44, 0xf984, 0xfe85),
        (0x47, 0xf582, 0xfb84),
        (0x4b, 0xf080, 0xf782),
        (0x4f, 0xea7d, 0xf280),
        (0x55, 0xe37a, 0xec7d),
        (0x5b, 0xda76, 0xe57a),
        (0x62, 0xd072, 0xdc76),
        (0x69, 0xc66d, 0xd272),
        (0x72, 0xba68, 0xc86d),
        (0x7b, 0xad62, 0xbc68),
        (0x85, 0x9e5c, 0xaf62),
        (0x90, 0x8f55, 0xa05c),
        (0x9c, 0x7e4e, 0x9155),
        (0xa9, 0x6c46, 0x804e),
        (0xb6, 0x5a3f, 0x6e46),
        (0xc4, 0x4637, 0x5d3f),
        (0xd3, 0x322e, 0x4a37),
    ];
    if r > 0x41 {
        for (i, (max, lo, hi)) in ranges.into_iter().enumerate() {
            if r <= max {
                return if gb > lo && gb <= hi {
                    5 * (i as u8 + 1)
                } else {
                    0
                };
            }
        }
    }
    0
}

pub const BOOSTERS: [(&str, &[&str]); 3] = [
    ("Blue", &["Pine Tree", "Bamboo", "Blue Flower", "Stump"]),
    ("Red", &["Rose", "Strawberry", "Mushroom", "Pepper"]),
    (
        "Mountain",
        &[
            "Cactus",
            "Pumpkin",
            "Pineapple",
            "Spider",
            "Clover",
            "Dandelion",
            "Sunflower",
        ],
    ),
];
fn next_booster(
    cfg: &Config,
    last: Option<&str>,
    now: i64,
) -> Option<(&'static str, &'static [&'static str])> {
    let elapsed =
        |name: &str| now.saturating_sub(cfg.get_int("Collect", &format!("Last{name}Boost"), 1));
    let gap = cfg.get_int("Boost", "FieldBoosterMins", 15).clamp(0, 60) * 60;
    if BOOSTERS.iter().any(|(name, _)| elapsed(name) <= gap) {
        return None;
    }
    if cfg.get_bool("Boost", "BoostChaserCheck", false)
        && cfg.get_bool("Boost", "CoconutBoosterCheck", false)
        && cfg.get_bool("Collect", "CoconutDisCheck", false)
    {
        let age = now.saturating_sub(cfg.get_int("Collect", "LastCoconutDis", 1));
        if age <= gap {
            return None;
        }
        if age > 14400 {
            return Some(("Coconut", &["Coconut"]));
        }
    }
    let mut order = Vec::new();
    for i in 1..=3 {
        let value = cfg
            .get("Boost", &format!("FieldBooster{i}"))
            .unwrap_or("None");
        if value.eq_ignore_ascii_case("None") {
            break;
        }
        if let Some(&item) = BOOSTERS
            .iter()
            .find(|(name, _)| value.eq_ignore_ascii_case(name))
        {
            if !order.contains(&item) {
                order.push(item);
            }
        }
    }
    let start = order
        .iter()
        .position(|(name, _)| Some(*name) == last)
        .map_or(0, |i| i + 1);
    order
        .iter()
        .cycle()
        .skip(start)
        .take(order.len())
        .copied()
        .find(|(name, _)| elapsed(name) > 2700)
}

// Original CheckHoneycomb: average the bottom 30 rows, then test HSV.
fn honeycomb(frame: &Frame) -> bool {
    let rows = frame.height.min(30) as usize;
    let n = rows * frame.width as usize;
    if n == 0 {
        return false;
    }
    let mut sum = [0u64; 3];
    for pixel in frame.data.rchunks_exact(4).take(n) {
        for i in 0..3 {
            sum[i] += pixel[i] as u64;
        }
    }
    let [r, g, b] = sum.map(|v| v as f64 / n as f64);
    // At hue 20..55, red is maximal and blue minimal.
    r >= g
        && g >= b
        && (51.0..=216.75).contains(&r)
        && (r - b) >= r * 0.5
        && (20.0..=55.0).contains(&(60. * (g - b) / (r - b)))
}

fn boost_icon(bar: &crate::image::Image, icon: &crate::image::Image) -> bool {
    (0..bar.width / 38).any(|i| {
        let x = i * 38;
        let [r, g, b, _] = bar.pixel(x, 37);
        (0xb8..=0xe1).contains(&r)
            && (0xa4..=0xcd).contains(&g)
            && (0x3a..=0x63).contains(&b)
            && find(bar, icon, x as i32, 0, x as i32 + 37, 37, 35).is_some()
    })
}
impl Engine {
    fn boosted_field(&self, base: &FieldConfig) -> Result<Option<FieldConfig>> {
        if self.cfg.get_bool("Boost", "BoostChaserCheck", false) {
            let frame = self.frame()?;
            let bar = walk::crop_frame(&frame, 0, self.offset + 36, frame.width as usize, 38);
            for fields in [
                &["Coconut"][..],
                BOOSTERS[1].1,
                BOOSTERS[2].1,
                BOOSTERS[0].1,
                &["Mountain Top"][..],
            ] {
                for field in fields {
                    let id = field.replace(' ', "");
                    if self
                        .cfg
                        .get_bool("Boost", &format!("{id}BoosterCheck"), id != "Coconut")
                        && self
                            .assets
                            .group("boost", &format!("{id}1"))
                            .is_some_and(|icon| boost_icon(&bar, icon))
                    {
                        let mut temporary = self.cfg.clone();
                        crate::field_defaults::apply(&mut temporary, base.slot, field);
                        return Ok(Some(temporary.field_slot(base.slot)));
                    }
                }
            }
        }
        Ok(None)
    }
    fn boost(&mut self, f: &FieldConfig) -> Result<()> {
        let Some((name, fields)) = next_booster(&self.cfg, self.last_booster, unix()) else {
            return Ok(());
        };
        self.use_booster(f, name, fields)
    }
    fn use_booster(
        &mut self,
        f: &FieldConfig,
        name: &'static str,
        fields: &'static [&'static str],
    ) -> Result<()> {
        let (route, key) = if name == "Coconut" {
            ("paths/gtc-coconutdis".into(), "LastCoconutDis".into())
        } else {
            (format!("paths/gtb-{name}"), format!("Last{name}Boost"))
        };
        let code = scripts::source(&self.cfg, &route)?;
        for attempt in 1..=2 {
            self.reset()?;
            self.ctl.report(format!("Boost: {name} · {attempt}/2"));
            self.run_script(&code, f)?;
            self.wait(250.)?;
            if !self.e_prompt()? {
                continue;
            }
            self.moving(100., &["e"], true)?;
            if name != "Coconut" {
                self.last_booster = Some(name);
            }
            self.cfg.set("Collect", &key, unix().to_string());
            self.cfg.write()?;
            self.wait(1000.)?;
            let direction = match name {
                "Mountain" => "a",
                "Red" => "s",
                _ => "d",
            };
            self.moving(8., &[direction], false)?;
            if name == "Red" {
                self.moving(
                    2000. * (18000. / self.speed).round() / 1000.,
                    &["w", "d"],
                    true,
                )?;
            }
            for _ in 0..10 {
                let frame = self.frame()?;
                let bar = walk::crop_frame(&frame, 0, self.offset + 36, frame.width as usize, 38);
                for field in fields {
                    let id = format!("{}1", field.replace(' ', ""));
                    if self
                        .assets
                        .group("boost", &id)
                        .is_some_and(|icon| boost_icon(&bar, icon))
                    {
                        self.ctl.report(format!("Boosted: {field}"));
                        return Ok(());
                    }
                }
                self.wait(200.)?;
            }
            self.ctl
                .report(format!("Boost: {name} · поле не распознано"));
            return Ok(());
        }
        if name != "Coconut" {
            self.last_booster = Some(name);
        }
        self.cfg.set(
            "Collect",
            &key,
            (unix() - if name == "Coconut" { 7200 } else { 1500 }).to_string(),
        );
        self.ctl
            .report(format!("Boost: {name} · кнопка E не найдена"));
        self.cfg.write()
    }
    fn e_prompt(&self) -> Result<bool> {
        let frame = self.frame()?;
        let strip = walk::crop_frame(&frame, frame.width as i32 / 2 - 200, self.offset, 400, 160);
        let button = self.assets.get("e_button").context("missing E template")?;
        Ok(find(&strip, button, 0, 0, 0, 0, 30).is_some())
    }
    fn full(&self) -> bool {
        let mut state = self.monitor.borrow_mut();
        let Some(m) = state.as_mut() else {
            return false;
        };
        if m.end.is_none() && Instant::now() >= m.next {
            m.next = Instant::now() + Duration::from_secs(1);
            if let Some(reason) = self.collect_interrupt() {
                m.end = Some(reason);
                return true;
            }
            if m.manual && planters::gather_interrupt(&self.cfg, unix()) {
                m.end = Some(End::Harvest);
                return true;
            }
            if let Ok(frame) = self.frame() {
                if m.last_seq != Some(frame.seq) {
                    m.last_seq = Some(frame.seq);
                    if let Ok(p) = self.frame_pack(&frame) {
                        let avg = m.push(p);
                        m.activity(bosses::active_honey(
                            &frame,
                            self.offset,
                            self.cfg.get_int("Settings", "HiveBees", 50),
                        ));
                        self.ctl.report(format!("Сбор: {} · {avg}%", m.field));
                    }
                }
            }
        }
        m.end.is_some()
    }
    fn frame(&self) -> Result<Arc<Frame>> {
        let frame = self
            .capture
            .frame()
            .filter(|f| f.captured_at.elapsed() < Duration::from_secs(3));
        self.observe(frame.as_deref())?;
        frame.context("Нет свежего кадра от портала")
    }
    fn pack(&self) -> Result<u8> {
        let f = self.frame()?;
        self.frame_pack(&f)
    }
    fn frame_pack(&self, f: &Frame) -> Result<u8> {
        let x = f.width / 2 + 62;
        let y = self.offset + 6;
        ensure!(
            x < f.width && (0..f.height as i32).contains(&y),
            "Invalid HUD position"
        );
        let i = (y as usize * f.width as usize + x as usize) * 4;
        Ok(backpack(&f.data[i..i + 3]))
    }
    fn visible(&self, key: &str) -> Result<bool> {
        let f = self.frame()?;
        let height = if key == "redcannon" { 125 } else { 160 };
        let area = walk::crop_frame(&f, f.width as i32 / 2 - 200, self.offset, 400, height);
        Ok(find(
            &area,
            self.assets.get(key).context("missing template")?.as_ref(),
            0,
            0,
            0,
            0,
            2,
        )
        .is_some())
    }
    fn check(&self) -> Result<()> {
        self.input.check()?;
        if self.cancelled() {
            bail!(ahk::CANCEL_ERR)
        }
        self.frame()?;
        Ok(())
    }
    fn wait(&self, ms: f64) -> Result<()> {
        ensure!(ms.is_finite() && ms <= 3600000., "invalid delay");
        walk::sleep_cancellable(Duration::from_secs_f64(ms.max(0.) / 1000.), &|| {
            self.cancelled() || self.frame().is_err()
        });
        self.check()
    }
    fn walk(&self, n: f64, cap: f64) -> Result<()> {
        ensure!(
            n.is_finite() && (0.0..=10000.).contains(&n),
            "invalid distance"
        );
        let result = walk::walk_tiles(
            n,
            cap,
            self.cfg.get_bool("Settings", "NewWalk", true),
            self.speed,
            self.offset,
            &|| self.capture.frame(),
            &self.assets,
            &|| self.cancelled() || self.frame().is_err(),
        );
        self.check()?;
        result
    }
    fn moving(&self, n: f64, keys: &[&str], timed: bool) -> Result<()> {
        self.check()?;
        if keys.len() > 1 {
            return self.input.with_chord(keys, || {
                if timed {
                    self.wait(n)
                } else {
                    self.walk(n, 0.)
                }
            });
        }
        for k in keys {
            self.input.key_down(k);
        }
        let result = if timed {
            self.wait(n)
        } else {
            self.walk(n, 0.)
        };
        for k in keys {
            self.input.key_up(k);
        }
        result
    }
    fn ramp(&self) -> Result<()> {
        self.ctl.report(format!(
            "К рампе · улей {} · скорость {}",
            self.cfg.get_int("Settings", "HiveSlot", 6),
            self.speed
        ));
        self.moving(5., &["w"], false)?;
        self.moving(
            9.2 * self.cfg.get_f64("Settings", "HiveSlot", 6.) - 4.,
            &["d"],
            false,
        )
    }
    fn zoom_out(&self) -> Result<()> {
        let wheel = self.cfg.get_bool("Settings", "WheelZoom", false);
        let frame = self.frame()?;
        self.input
            .move_to(frame.width as f64 * 0.5, frame.height as f64 * 0.55);
        self.ctl.report(if wheel {
            "Отдаление камеры · колесо"
        } else {
            "Отдаление камеры · O"
        });
        self.wait(100.)?;
        for _ in 0..8 {
            if wheel {
                self.input.wheel("down", 1);
            } else {
                self.input.key_press("sc018");
            }
            self.wait(65.)?;
        }
        self.wait(200.)
    }
    fn reset(&self) -> Result<()> {
        self.input.release_all();
        self.set_shift_lock(false)?;
        self.ctl.report("Сброс персонажа");
        for key in ["sc001", "sc013", "sc01c"] {
            self.check()?;
            if key == "sc01c" {
                self.recovery.expect_reset();
            }
            self.input.key_press(key);
            self.wait(250.)?;
        }
        self.wait(3800.)?;
        self.set_shift_lock(false)?;
        if self.recovery.retrying() {
            self.ctl
                .report("Повтор маршрута · восстановление наклона камеры");
            for (key, n) in [("sc151", 10), ("sc149", 7)] {
                for _ in 0..n {
                    self.check()?;
                    self.input.key_press(key);
                    self.wait(50.)?;
                }
            }
        }
        self.ctl.report("Проверка улья после сброса");
        for _ in 0..30 {
            if self.visible("makehoney")? || self.visible("colhey")? {
                return self.zoom_out();
            }
            self.wait(100.)?;
        }
        self.ctl.report("Поиск сот · поворот камеры");
        self.align_hive(false)
    }
    fn align_hive(&self, whirligig: bool) -> Result<()> {
        for step in (if whirligig { 2 } else { 0 })..18 {
            if step > 0 {
                self.input
                    .send_string(if step == 1 { "{sc034 4}" } else { "{sc034}" });
                self.wait(150.)?;
            }
            let frame = self.frame()?;
            if honeycomb(&frame) {
                self.wait(125.)?;
                let next = self.frame()?;
                if next.seq != frame.seq && honeycomb(&next) {
                    self.input.send_string("{sc034 4}");
                    return self.zoom_out();
                }
            }
        }
        if whirligig {
            return self.reset();
        }
        self.route_failure("После сброса не вижу улей: проверьте, что улей занят, а Sober в фокусе")
    }
    fn cannon(&self) -> Result<()> {
        self.input.move_to(350., (self.offset + 100) as f64);
        for attempt in 0..2 {
            if attempt > 0 {
                self.reset()?;
                self.ramp()?;
            }
            self.ctl
                .report(format!("Прыжок к красной пушке · {}/2", attempt + 1));
            self.input.send_string("{space down}{d down}");
            self.wait(100.)?;
            self.input.key_up("space");
            self.moving(2., &["d"], false)?;
            self.moving(1.5, &["w", "d"], false)?;
            self.ctl.report("Поиск красной пушки · вправо");
            let limit = Duration::from_secs_f64((48. / self.speed).clamp(1., 3.));
            self.input.key_down("d");
            let found = (|| -> Result<bool> {
                let start = Instant::now();
                while start.elapsed() < limit {
                    if self.visible("redcannon")? {
                        return Ok(true);
                    }
                    self.wait(15.)?;
                }
                Ok(false)
            })();
            self.input.key_up("d");
            if !found? && !self.visible("redcannon")? {
                continue;
            }
            for _ in 0..4 {
                self.wait(500.)?;
                if self.visible("redcannon")? {
                    self.ctl.report("Красная пушка найдена · запуск");
                    return Ok(());
                }
                self.moving(1.5, &["a"], false)?;
            }
        }
        self.route_failure(
            "Не найдена красная пушка за 2 попытки. Проверьте Hive slot, Move speed и Shift Lock",
        )
    }
    fn run_script(&mut self, code: &crate::ahk::Program, f: &FieldConfig) -> Result<()> {
        self.recovery.motion.borrow_mut().script(true);
        let result = scripts::interpreter(&self.cfg, f).execute(code, self);
        self.recovery.motion.borrow_mut().script(false);
        result?;
        Ok(())
    }
    fn locate(&self, frame: &Frame) -> Result<Option<(usize, usize)>> {
        let y0 = (self.offset + 75).max(0) as usize;
        let w = frame.width as usize;
        let h = (frame.height as usize).saturating_sub(y0);
        if h < 11 || w < 11 {
            return Ok(None);
        }
        let area = walk::crop_frame(frame, 0, y0 as i32, w, h);
        // Search an 11x11 grid from the centre. Overlap tiles by the template size.
        for ring in 0i32..=5 {
            self.check()?;
            let mut nearest = None;
            for dy in -ring..=ring {
                for dx in -ring..=ring {
                    if dx.abs().max(dy.abs()) != ring {
                        continue;
                    }
                    let col = (5 + dx) as usize;
                    let row = (5 + dy) as usize;
                    for name in ["saturator", "saturatorWS"] {
                        let Some(bm) = self.assets.get(name) else {
                            continue;
                        };
                        if let Some((x, y)) = find(
                            &area,
                            bm,
                            (col * w / 11) as i32,
                            (row * h / 11) as i32,
                            ((col + 1) * w / 11 + bm.width - 2) as i32,
                            ((row + 1) * h / 11 + bm.height - 2) as i32,
                            50,
                        ) {
                            let point = (x + bm.width / 2, y + y0 + bm.height / 2);
                            let distance = point.0.abs_diff(w / 2).pow(2)
                                + point.1.abs_diff(frame.height as usize / 2).pow(2);
                            if nearest.is_none_or(|(best, _)| distance < best) {
                                nearest = Some((distance, point));
                            }
                        }
                    }
                }
            }
            if let Some((_, pos)) = nearest {
                return Ok(Some(pos));
            }
        }
        Ok(None)
    }
    fn drift(&self) -> Result<()> {
        self.drift_correction()
    }
    fn sprinkler(&self, f: &FieldConfig) -> Result<()> {
        let typ = self.cfg.get_or("Settings", "SprinklerType", "Supreme");
        if typ == "None" {
            return Ok(());
        }
        let (len, width) = match f.path_name().as_str() {
            "sunflower" => (1250., 2000.),
            "dandelion" => (2500., 1000.),
            "mushroom" => (1250., 1750.),
            "blueflower" => (2750., 750.),
            "clover" => (2000., 1500.),
            "spider" => (2000., 2000.),
            "strawberry" => (1500., 2000.),
            "bamboo" => (3000., 1250.),
            "pineapple" => (1750., 3000.),
            "stump" => (1500., 1500.),
            "cactus" | "pumpkin" => (1500., 2500.),
            "pinetree" => (2500., 1750.),
            "rose" => (2500., 1500.),
            "mountaintop" => (2250., 1500.),
            "pepper" | "coconut" => (1500., 2250.),
            _ => bail!("Unknown field {}", f.name),
        };
        let factor = (1800. / self.speed).round() / 100.;
        let loc = f.sprinkler_loc.to_lowercase();
        for (word, distance, k) in [
            ("upper", len, "w"),
            ("lower", len, "s"),
            ("left", width, "a"),
            ("right", width, "d"),
        ] {
            if loc.contains(word) {
                self.moving(distance * factor * f.sprinkler_dist / 10., &[k], true)?;
            }
        }
        if loc == "center" {
            self.wait(1000.)?;
        }
        if matches!(typ.as_str(), "Supreme" | "Basic") {
            self.input.key_press("1");
            return Ok(());
        }
        let (up, down) = if loc.contains("upper") {
            ("w", "s")
        } else {
            ("s", "w")
        };
        let (left, right) = if loc.contains("left") {
            ("a", "d")
        } else {
            ("d", "a")
        };
        let mut delay = 200.;
        let mut jump = || -> Result<()> {
            for _ in 0..3 {
                self.input.key_down("space");
                self.wait(delay)?;
                self.input.send_string("{1}{space up}");
                self.wait(500.)?;
                let frame = self.frame()?;
                let area = walk::crop_frame(
                    &frame,
                    frame.width as i32 - 356,
                    frame.height as i32 - 326,
                    340,
                    300,
                );
                let has = |k| {
                    self.assets
                        .get(k)
                        .is_some_and(|bm| find(&area, &bm, 0, 0, 0, 0, 20).is_some())
                };
                let retry = if has("standing") {
                    delay = (delay - 50.).max(100.);
                    true
                } else if has("thisclose") {
                    delay = (delay + 50.).min(500.);
                    true
                } else {
                    false
                };
                self.wait(600. - delay)?;
                if !retry {
                    return Ok(());
                }
            }
            return self.route_failure("Не удалось поставить спринклер");
        };
        jump()?;
        for key in [down, right, up].into_iter().take(match typ.as_str() {
            "Silver" => 1,
            "Golden" => 2,
            "Diamond" => 3,
            _ => bail!("Unknown sprinkler"),
        }) {
            self.moving(1000. * factor, &[key], true)?;
            self.wait(500.)?;
            jump()?;
        }
        match typ.as_str() {
            "Silver" => self.moving(1000. * factor, &[up], true),
            "Golden" => self.moving(1400. * factor, &[up, left], true),
            _ => self.moving(1000. * factor, &[left], true),
        }
    }
    fn cycle(
        &mut self,
        f: &FieldConfig,
        quest_limit: Option<i64>,
        allow_boost: bool,
        boosted: bool,
        quest_index: Option<usize>,
        manual: bool,
    ) -> Result<()> {
        let path = f.path_name();
        let travel = scripts::source(&self.cfg, &format!("paths/gtf-{path}"))?;
        let pattern = scripts::source(&self.cfg, &format!("patterns/{}", f.pattern))?;
        let back = if f.return_type.eq_ignore_ascii_case("walk") {
            Some(scripts::source(&self.cfg, &format!("paths/wf-{path}"))?)
        } else {
            ensure!(
                f.return_type.eq_ignore_ascii_case("reset"),
                "Unsupported return: {}",
                f.return_type
            );
            None
        };
        ensure!(
            f.until_mins.is_finite()
                && f.until_mins > 0.
                && f.until_mins <= 9999.
                && (1..=99).contains(&f.pattern_reps)
                && f.rotate_times <= 16,
            "Invalid gather settings"
        );
        if allow_boost {
            self.auto_booster(f)?;
        }
        self.reset()?;
        self.ctl.report(format!("Маршрут: {}", f.name));
        self.run_script(&travel, f)?;
        self.recovery.in_field(true);
        self.verify_arrival(f)?;
        self.update_growth(&f.name, false)?;
        self.sprinkler(f)?;
        self.check_placement()?;
        if allow_boost {
            self.auto_items(f)?;
            self.hotbar("GatherStart")?;
        }
        let rot = match f.rotate_direction.to_ascii_lowercase().as_str() {
            "left" => Some(("sc033", "sc034")),
            "right" => Some(("sc034", "sc033")),
            _ => None,
        };
        if let Some((key, _)) = rot {
            self.input
                .send_string(&format!("{{{key} {}}}", f.rotate_times));
        }
        self.input.move_to(350., (self.offset + 100) as f64);
        self.set_shift_lock(f.pattern_shift)?;
        let mut monitor = PackMonitor::new(f.until_pack, f.name.clone());
        monitor.manual = manual;
        *self.monitor.get_mut() = Some(monitor);
        let mut growth_check = Instant::now() + Duration::from_secs(120);
        let gathering = Instant::now();
        let duration = Duration::from_secs_f64(f.until_mins * 60.);
        let duration = quest_limit.map_or(duration, |t| {
            duration.min(Duration::from_secs((t - unix()).max(0) as u64))
        });
        self.deadline = Some(gathering + combat::gather_limit(&self.cfg, unix(), duration));
        let mut next_tick = Instant::now();
        let mut quest_check = gathering + Duration::from_secs(5);
        let mut reason = End::Time;
        let result = loop {
            let result = (|| -> Result<()> {
                loop {
                    self.check()?;
                    if boosted
                        && gathering.elapsed() >= Duration::from_secs(900)
                        && !self.has_boost(&f.name)?
                    {
                        reason = End::Boost;
                        break;
                    }
                    if manual && Instant::now() >= growth_check {
                        self.update_growth(&f.name, false)?;
                        growth_check = Instant::now() + Duration::from_secs(120);
                    }
                    if let Some(i) = quest_index.filter(|_| Instant::now() >= quest_check) {
                        if self.quest_changed(i, f)? {
                            reason = End::Quest;
                            break;
                        }
                        quest_check = Instant::now() + Duration::from_secs(5);
                    }
                    if Instant::now() >= next_tick {
                        self.hotbar(if allow_boost { "Gathering" } else { "Always" })?;
                        if allow_boost {
                            self.auto_items(f)?;
                        }
                        next_tick = Instant::now() + Duration::from_secs(1);
                    }
                    if !f.pattern_shift {
                        self.input.move_to(350., (self.offset + 100) as f64);
                    }
                    let tool = !self.cfg.get_bool("Settings", "DisableToolUse", false);
                    if tool {
                        self.input.mouse_down("left");
                    }
                    self.run_script(&pattern, f)?;
                    if tool {
                        self.input.mouse_up("left");
                    }
                    if f.drift_check
                        && !f.pattern.eq_ignore_ascii_case("Stationary")
                        && self.cfg.get("Settings", "SprinklerType") == Some("Supreme")
                    {
                        if tool {
                            self.input.mouse_down("left");
                        }
                        self.drift()?;
                        if tool {
                            self.input.mouse_up("left");
                        }
                    }
                    self.wait(10.)?;
                }
                Ok(())
            })();
            self.input.release_all();
            if result.as_ref().is_err_and(ahk::is_cancelled) {
                match self.micro_converter(f) {
                    Ok(true) => continue,
                    Ok(false) => (),
                    Err(e) => break Err(e),
                }
            }
            break result;
        };
        self.ctl.stats.lock().unwrap().gather += gathering.elapsed();
        let deadline = self.deadline.take().unwrap();
        let monitor = self.monitor.get_mut().take().unwrap();
        let elapsed = deadline <= Instant::now() || monitor.end.is_some();
        if let Some(end) = monitor.end {
            reason = end;
        }
        if let Err(e) = result {
            if !elapsed || !ahk::is_cancelled(&e) {
                return Err(e);
            }
        }
        self.check()?;
        self.ctl.report(format!(
            "Сбор завершён · {} · {} с · {}",
            f.name,
            gathering.elapsed().as_secs(),
            reason.label()
        ));
        self.set_shift_lock(false)?;
        if reason == End::Night {
            return Ok(());
        }
        if reason == End::Idle {
            return self.route_failure(reason.label());
        }
        let [yaw, pitch] = monitor.camera;
        for (delta, negative, positive) in [(yaw % 8, "sc034", "sc033"), (pitch, "sc151", "sc149")]
        {
            for _ in 0..delta.unsigned_abs() {
                self.check()?;
                self.input
                    .key_press(if delta < 0 { negative } else { positive });
            }
        }
        if let Some((_, key)) = rot {
            self.input
                .send_string(&format!("{{{key} {}}}", f.rotate_times));
        }
        self.update_growth(&f.name, false)?;
        self.recovery.in_field(false);
        self.ctl.report("Возврат к улью");
        if self.whirligig()? {
            self.after_whirligig()?;
        } else if let Some(code) = back {
            self.run_script(&code, f)?;
            if matches!(reason, End::Time | End::Pack) {
                self.wreath(f)?;
            }
            self.find_walk_hive()?;
        } else {
            self.reset()?;
        }
        let converting = Instant::now();
        let result = self.convert();
        let mut stats = self.ctl.stats.lock().unwrap();
        stats.convert += converting.elapsed();
        if result.is_ok() {
            stats.fields += 1;
        }
        result
    }
}
impl Host for Engine {
    fn cancelled(&self) -> bool {
        (!self.recovery.is_active() && self.recovery.pending())
            || self.ctl.stop.is_cancelled()
            || self.ctl.pause.is_cancelled()
            || self.full()
            || self.deadline.is_some_and(|t| Instant::now() >= t)
    }
    fn call(&mut self, name: &str, a: Vec<Value>) -> Result<Value> {
        self.check()?;
        let first = || a.first().context("missing argument");
        match name {
            "send" => self.input.send_string(&first()?.to_str()),
            "sleep" | "hypersleep" => self.wait(first()?.num())?,
            "walk" => self.walk(first()?.num(), a.get(1).map_or(0., Value::num))?,
            "nm_walk" => {
                let keys: Vec<_> = a
                    .iter()
                    .skip(1)
                    .map(Value::to_str)
                    .filter(|k| k != "0")
                    .collect();
                ensure!(!keys.is_empty(), "missing movement key");
                self.moving(
                    first()?.num(),
                    &keys.iter().map(String::as_str).collect::<Vec<_>>(),
                    false,
                )?;
            }
            "nm_camerarotation" => {
                let key = match first()?.to_str().to_lowercase().as_str() {
                    "left" => "sc033",
                    "right" => "sc034",
                    "up" => "sc149",
                    "down" => "sc151",
                    _ => bail!("unknown camera direction"),
                };
                let count = a.get(1).map_or(1., Value::num);
                ensure!((0.0..=32.).contains(&count), "invalid rotation");
                for _ in 0..count as usize {
                    self.check()?;
                    self.input.key_press(key);
                    if let Some(m) = self.monitor.get_mut() {
                        match key {
                            "sc033" => m.camera[0] -= 1,
                            "sc034" => m.camera[0] += 1,
                            "sc149" => m.camera[1] = (m.camera[1] - 1).max(-10),
                            _ => m.camera[1] = (m.camera[1] + 1).min(10),
                        }
                    }
                }
            }
            "nm_gotoramp" => self.ramp()?,
            "nm_gotocannon" => self.cannon()?,
            "dllcall"
                if first()?
                    .to_str()
                    .eq_ignore_ascii_case("GetSystemTimeAsFileTime") =>
            {
                return Ok(Value::Num(self.started.elapsed().as_secs_f64() * 1e7))
            }
            _ => bail!("Unsupported operation {name}"),
        }
        Ok(Value::Void)
    }
}
pub fn check_capture(base: &std::path::Path) -> Result<()> {
    let mut capture = Capture::new();
    let assets = Assets::load(base)?;
    println!("Выберите монитор и переключитесь в Sober. Ввод не отправляется.");
    capture.start();
    let frame = capture
        .wait_first_frame(Duration::from_secs(90))
        .with_context(|| capture.status())?;
    println!(
        "PipeWire: {}×{} · проверка HUD через 5 с",
        frame.width, frame.height
    );
    std::thread::sleep(Duration::from_secs(5));
    let offset = hud(&capture, &assets)?;
    println!("Панель пыльцы: OK · offset Y = {offset}");
    let f = capture.frame().context("Нет кадра")?;
    let cfg = Config::load(crate::config::default_config_path(base))?;
    let speed = cfg.get_f64("Settings", "MoveSpeedNum", 28.);
    let m = walk::movement(&f, &assets, speed, offset, 0.).context("Нет шаблонов скорости")?;
    println!(
        "Move speed: {speed:.2} · по баффам: {:.2} studs/s · NewWalk: {}",
        m.speed,
        cfg.get_bool("Settings", "NewWalk", true)
    );
    println!(
        "Haste ×{} · Coconut: {} · Haste+: {} · Bear: {} · Oil: {} · Smoothie: {}",
        m.haste, m.coconut, m.plus, m.bear, m.oil, m.smoothie
    );
    println!("Shift Lock: {}", hive::shift_lock(&f, &assets)?);
    println!("Улей: {:?}", hive::indicators(&f, &assets, offset)?);
    let area = walk::crop_frame(&f, f.width as i32 / 2 - 200, offset, 400, 160);
    for key in ["makehoney", "colhey", "redcannon"] {
        let icon = assets
            .get(key)
            .with_context(|| format!("Нет шаблона {key}"))?;
        println!("{key}: {}", find(&area, icon, 0, 0, 0, 0, 2).is_some());
    }
    println!("Цвет сот внизу экрана: {}", honeycomb(&f));
    Ok(())
}

#[test]
fn honeycomb_uses_only_bottom_rows() {
    let mut f = Frame {
        width: 10,
        height: 100,
        data: vec![0; 4000],
        seq: 1,
        captured_at: Instant::now(),
    };
    for pixel in f.data[2800..].chunks_exact_mut(4) {
        pixel.copy_from_slice(&[180, 110, 40, 255]);
    }
    assert!(honeycomb(&f));
    for color in [
        [40, 110, 180, 255],
        [240, 140, 40, 255],
        [160, 155, 150, 255],
        [0; 4],
    ] {
        for pixel in f.data[2800..].chunks_exact_mut(4) {
            pixel.copy_from_slice(&color);
        }
        assert!(!honeycomb(&f));
    }
}
pub fn run(cfg: Config, ctl: Control) -> Result<()> {
    if cfg.get_bool("Boost", "AutoFieldBoostActive", false) {
        ensure!(
            !cfg.get_bool("Boost", "BoostChaserCheck", false),
            "Boost: выберите Auto Field Boost или Gather in boosted field"
        );
        ensure!(
            !boost::conflict(&cfg),
            "Boost: для Dice и Glitter нужны отдельные слоты 2–7 в режиме Never"
        );
    }
    let speed = cfg.get_f64("Settings", "MoveSpeedNum", 28.);
    ensure!(
        (1.0..=200.).contains(&speed) && (1..=6).contains(&cfg.get_int("Settings", "HiveSlot", 6)),
        "Проверьте скорость и номер улья"
    );
    let mut capture = Capture::new();
    ctl.report("Выберите монитор Sober в портале");
    capture.start();
    let assets = Assets::load(&crate::config::resolve_base_dir())?;
    let started = Instant::now();
    let mut previous = String::new();
    let frame = loop {
        if ctl.stop.is_cancelled() {
            return Ok(());
        }
        if let Some(f) = capture.wait_first_frame(Duration::from_millis(100)) {
            break f;
        }
        if capture.state().lock().unwrap().error.is_some() {
            bail!("{}", capture.status());
        }
        let stage = capture.status();
        ensure!(
            started.elapsed() < Duration::from_secs(90),
            "Нет кадра за 90 с: {stage}"
        );
        if stage != previous {
            ctl.report(&stage);
            previous = stage;
        }
    };
    let input = Input::new();
    input.set_screen_size(frame.width, frame.height);
    input
        .prepare()
        .context("Не удалось подготовить wtype или /dev/uinput")?;
    ctl.report("Переключитесь в полноэкранный Sober · 5 с");
    if !walk::sleep_cancellable(Duration::from_secs(5), &|| ctl.stop.is_cancelled()) {
        return Ok(());
    }
    let recovery = recovery::Recovery::new(&cfg, &capture, &assets)?;
    let offset = if recovery.pending() {
        0
    } else {
        hud(&capture, &assets)?
    };
    let mut slot = cfg.get_int("Gather", "CurrentFieldNum", 1).clamp(1, 3) as usize;
    let mut engine = Engine {
        recovery,
        cfg,
        capture,
        input,
        assets,
        ctl: ctl.clone(),
        offset,
        speed,
        started,
        deadline: None,
        monitor: Default::default(),
        night: Default::default(),
        last_booster: None,
    };
    let mut skipped = 0;
    while !ctl.stop.is_cancelled() {
        if ctl.pause.is_cancelled() {
            ctl.report("Пауза · при продолжении маршрут начнётся заново");
            *ctl.paused_profile.lock().unwrap() = Some(engine.cfg.clone());
            while ctl.pause.is_cancelled() && !ctl.stop.is_cancelled() {
                std::thread::sleep(Duration::from_millis(100));
            }
            if let Some(mut profile) = ctl.paused_profile.lock().unwrap().take() {
                profile.save_if_dirty()?;
                engine.cfg = profile;
            }
            engine.recovery.resume();
            continue;
        }
        if engine.recovery.pending() {
            let result = engine.recover();
            engine.input.release_all();
            if ctl.stop.is_cancelled() || ctl.pause.is_cancelled() {
                continue;
            }
            result?;
            continue;
        }
        let f = engine.cfg.field_slot(slot);
        if !f.name.eq_ignore_ascii_case("None") {
            skipped = 0;
            let result = (|| -> Result<()> {
                engine.check()?;
                let mut ran = false;
                let mut quest = quests::Plan::default();
                for task in engine.cfg.priority_list() {
                    match task.as_str() {
                        "Night" => engine.night_match(&f)?,
                        "Mondo" => engine.mondo(&f)?,
                        "Planter" => engine.planters(&f)?,
                        "Bugrun" => {
                            engine.bugrun(&f)?;
                            engine.bosses(&f)?;
                        }
                        "Collect" => engine.collect(&f)?,
                        "QuestRotate" => quest = engine.quests(&f)?,
                        "Boost" => {
                            engine.sticker_stack(&f)?;
                            if quest.field.is_none()
                                || engine.cfg.get_bool("Quests", "QuestBoostCheck", false)
                            {
                                engine.wind_shrine(&f)?;
                                engine.boost(&f)?;
                            }
                        }
                        "GoGather" => {
                            let allow = quest.field.is_none()
                                || engine.cfg.get_bool("Quests", "QuestBoostCheck", false);
                            let boosted = if allow {
                                engine.boosted_field(&f)?
                            } else {
                                None
                            };
                            let chasing = boosted.is_some();
                            let preferred = boosted.or_else(|| quest.field.take());
                            let plant = if preferred.is_none() {
                                planters::gather_field(&mut engine.cfg, &f)
                            } else {
                                None
                            };
                            let manual = plant.is_some()
                                && engine.cfg.get_int("Planters", "PlanterMode", 0) == 1;
                            let selected = preferred.or(plant).unwrap_or(f.clone());
                            engine.cycle(
                                &selected,
                                quest.interrupt,
                                allow,
                                chasing,
                                quest.index.filter(|_| !chasing),
                                manual,
                            )?;
                            ran = true;
                        }
                        _ => (),
                    }
                }
                if !ran {
                    engine.wait(1000.)?;
                }
                Ok(())
            })();
            engine.recovery.in_field(false);
            engine.input.release_all();
            if engine.recovery.pending() {
                if let Err(e) = result {
                    if !ahk::is_cancelled(&e) {
                        ctl.report(format!("{e:#}"));
                    }
                }
                continue;
            }
            if let Err(e) = result {
                if ahk::is_cancelled(&e) {
                    continue;
                }
                return Err(e);
            }
            engine.recovery.completed();
        } else {
            skipped += 1;
            ensure!(skipped < 3, "Нет активных полей");
        }
        slot = slot % 3 + 1;
    }
    Ok(())
}

fn hud(capture: &Capture, assets: &Assets) -> Result<i32> {
    for _ in 0..20 {
        let frame = capture.frame().with_context(|| capture.status())?;
        ensure!(
            frame.captured_at.elapsed() < Duration::from_secs(3),
            "PipeWire: кадр старше 3 с. Ввод не начат"
        );
        if let Some(offset) = hud_offset(&frame, assets) {
            return Ok(offset);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    bail!("Не вижу панель пыльцы Sober. Проверьте монитор, полноэкранный режим и масштаб. Ввод не начат")
}
fn hud_offset(frame: &Frame, assets: &Assets) -> Option<i32> {
    let bm = assets.get("toppollen")?;
    let fill = assets.get("toppollenfill")?;
    let top = walk::crop_frame(frame, frame.width as i32 / 2 - 12, 0, 96, 140);
    // The Pollen template contains transparent pixels. A flat dark overlay can
    // match its letters before the actual HUD. Reject each such hit individually.
    for (x, y) in crate::image::image_search(&top, bm, 0, 8, 0, 0, 20, None, 1, 0) {
        if find(
            &top,
            fill,
            x as i32,
            y as i32,
            (x + bm.width - 1) as i32,
            (y + bm.height - 1) as i32,
            20,
        )
        .is_none()
        {
            return Some(y as i32 - 14);
        }
    }
    None
}
#[test]
fn boost_templates_and_wind() {
    use crate::image::Image;
    let assets = Assets::load(&crate::config::resolve_base_dir()).unwrap();
    for (_, fields) in BOOSTERS
        .into_iter()
        .chain([("Extra", &["Mountain Top", "Coconut"][..])])
    {
        for field in fields {
            let key = format!("{}1", field.replace(' ', ""));
            let icon = assets
                .group("boost", &key)
                .unwrap_or_else(|| panic!("{key}"));
            assert!(icon.height < 38 && icon.width <= 38);
            let mut bar = Image::solid(76, 38, [0xa6, 0xb2, 0xb8, 255]);
            for y in 0..icon.height {
                let i = (y * 76 + 38) * 4;
                let row = icon.width * 4;
                bar.data[i..i + row].copy_from_slice(&icon.data[y * row..(y + 1) * row]);
            }
            assert!(!boost_icon(&bar, icon));
            let p = (37 * 76 + 38) * 4;
            bar.data[p..p + 3].copy_from_slice(&[0xb8, 0xa4, 0x3a]);
            assert!(boost_icon(&bar, icon), "{key}");
        }
    }
}
#[test]
fn booster_rotation() {
    let mut cfg = Config::default();
    cfg.ensure_defaults();
    assert!(next_booster(&cfg, None, 5000).is_none());
    for (i, name) in ["Red", "Blue", "Mountain"].iter().enumerate() {
        cfg.set("Boost", &format!("FieldBooster{}", i + 1), *name);
    }
    assert_eq!(next_booster(&cfg, Some("Red"), 5000).unwrap().0, "Blue");
    cfg.set("Collect", "LastBlueBoost", "4100");
    assert!(next_booster(&cfg, None, 5000).is_none());
    assert_eq!(next_booster(&cfg, Some("Red"), 5001).unwrap().0, "Mountain");
    assert_eq!(next_booster(&cfg, Some("Mountain"), 5001).unwrap().0, "Red");
    cfg.set("Boost", "FieldBooster2", "None");
    cfg.set("Collect", "LastRedBoost", "3000");
    assert!(next_booster(&cfg, None, 5700).is_none());
    assert_eq!(next_booster(&cfg, None, 5701).unwrap().0, "Red");
}
#[test]
fn collect_timers() {
    let mut cfg = Config::default();
    assert!(due(&cfg, "Clock", 3600, 4000));
    cfg.set("Collect", "LastClock", "4000");
    assert!(!due(&cfg, "Clock", 3600, 7600));
    assert!(due(&cfg, "Clock", 3600, 7601));
    cfg.set("Collect", "RoyalJellyDisCheck", "1");
    cfg.set("Settings", "MoveMethod", "Walk");
    assert!(!due(&cfg, "RoyalJellyDis", 79200, 99999));
}
#[test]
fn rolling_pack() {
    let mut m = PackMonitor::new(95., String::new());
    m.push(0);
    for _ in 0..5 {
        m.push(100);
    }
    assert_eq!(m.end, None);
    assert_eq!(m.push(100), 100.);
    assert_eq!(m.end, Some(End::Pack));
}
#[test]
fn pack_thresholds() {
    for (rgb, p) in [
        ([247, 0, 23], 100),
        ([220, 40, 40], 95),
        ([200, 60, 50], 90),
        ([0, 0, 0], 0),
    ] {
        assert_eq!(backpack(&rgb), p);
    }
}
