//! Recovery runs on the engine thread, after unwinding the active task.
use super::*;
use std::{
    cell::Cell,
    process::{Command, Stdio},
};

const APP: &str = "org.vinegarhq.Sober";
const SETTINGS: &str = "Settings";
const PUBLIC: &str = "roblox://placeID=1537690962";
pub const LINKS: [&str; 4] = [
    "PrivServer",
    "FallbackServer1",
    "FallbackServer2",
    "FallbackServer3",
];

fn deeplink(link: &str) -> Option<String> {
    let link = link.trim();
    let url = link.to_ascii_lowercase();
    let path = url.strip_prefix("https://")?;
    let path = path
        .strip_prefix("www.")
        .unwrap_or(path)
        .strip_prefix("roblox.com/")?;
    let (page, query) = path.split_once('?')?;
    let raw = &link[link.len() - query.len()..];
    let param = |name: &str| {
        let mut values = raw
            .split('&')
            .filter_map(|s| s.split_once('='))
            .filter(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v);
        let value = values.next()?;
        values.next().is_none().then_some(value)
    };
    let (code, share) =
        if page.trim_matches('/') == "share" && param("type")?.eq_ignore_ascii_case("server") {
            (param("code")?, true)
        } else {
            let page = page
                .split_once('/')
                .filter(|(p, _)| p.len() == 2)
                .map_or(page, |(_, p)| p);
            let game = page.strip_prefix("games/")?.split('/').next()?;
            if game != "1537690962" {
                return None;
            }
            (param("privateServerLinkCode")?, false)
        };
    if code.len() != 32 || !code.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return None;
    }
    // Keep the original case of the invite token. Never pass arbitrary URL parameters.
    Some(if share {
        format!("roblox://navigation/share_links?code={code}&type=Server")
    } else {
        format!("{PUBLIC}&linkCode={code}")
    })
}

pub fn valid_link(value: &str) -> bool {
    value.trim().is_empty() || deeplink(value).is_some()
}

fn servers(cfg: &Config) -> Result<Vec<(usize, String)>> {
    let mut list = Vec::new();
    for (i, key) in LINKS.iter().enumerate() {
        let value = cfg.get(SETTINGS, key).unwrap_or("").trim();
        if !value.is_empty() {
            let uri =
                deeplink(value).with_context(|| format!("Reconnect: неверная ссылка {key}"))?;
            if !list.iter().any(|(_, v)| v == &uri) {
                list.push((i + 1, uri));
            }
        }
    }
    if list.is_empty() || cfg.get_bool(SETTINGS, "PublicFallback", true) {
        list.push((0, PUBLIC.into()));
    }
    Ok(list)
}

fn scheduled(cfg: &Config, now: i64) -> bool {
    let interval = cfg.get_int(SETTINGS, "ReconnectInterval", 0);
    let hour = cfg.get_int(SETTINGS, "ReconnectHour", -1);
    let min = cfg.get_int(SETTINGS, "ReconnectMin", -1);
    (1..=24).contains(&interval)
        && (0..24).contains(&hour)
        && now / 60 % 60 == min
        && (0..24 / interval).any(|i| (hour + i * interval) % 24 == now / 3600 % 24)
}

fn running() -> Result<bool> {
    let out = Command::new("flatpak")
        .args(["ps", "--columns=application"])
        .output()
        .context("flatpak ps")?;
    ensure!(out.status.success(), "Не удалось получить список Flatpak");
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .any(|s| s.trim() == APP))
}

fn disconnected(f: &Frame, a: &Assets) -> bool {
    let area = walk::crop_frame(f, f.width as i32 / 2, f.height as i32 / 2, 200, 80);
    a.get("disconnected")
        .is_some_and(|bm| find(&area, bm, 0, 0, 0, 0, 2).is_some())
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Cause {
    Frozen,
    Death,
    Route,
    Capture,
    Hud,
    Resume,
    Disconnect,
    Crash,
    Schedule,
}

pub(super) struct Recovery {
    pub(super) motion: std::cell::RefCell<navigation::Motion>,
    reset_until: Cell<Instant>,
    notice_visible: Cell<bool>,
    death_check: Cell<Instant>,
    death_seq: Cell<Option<u64>>,
    field: Cell<bool>,
    cause: Cell<Option<Cause>>,
    active: bool,
    auto: bool,
    next: Cell<Instant>,
    missing: Cell<Option<Instant>>,
    last_schedule: Cell<i64>,
    retries: i64,
    offline: Option<Instant>,
}

impl Recovery {
    pub(super) fn new(cfg: &Config, capture: &Capture, assets: &Assets) -> Result<Self> {
        let auto = cfg.get_bool(SETTINGS, "AutoReconnect", false);
        let mut cause = None;
        if auto {
            servers(cfg)?;
            let alive = running()?;
            let f = capture.frame().context("Нет кадра для Reconnect")?;
            if disconnected(&f, assets) {
                cause = Some(Cause::Disconnect);
            } else if !alive && hud_offset(&f, assets).is_none() {
                cause = Some(Cause::Crash);
            } else {
                ensure!(alive, "Reconnect требует Sober из Flatpak");
            }
        }
        Ok(Self {
            motion: Default::default(),
            reset_until: Cell::new(Instant::now()),
            notice_visible: Cell::new(false),
            death_check: Cell::new(Instant::now()),
            death_seq: Cell::new(None),
            field: Cell::new(false),
            cause: Cell::new(cause),
            auto,
            active: false,
            next: Cell::new(Instant::now()),
            missing: Cell::new(None),
            last_schedule: Cell::new(-1),
            retries: 0,
            offline: None,
        })
    }
    pub(super) fn pending(&self) -> bool {
        self.cause.get().is_some()
    }
    pub(super) fn is_active(&self) -> bool {
        self.active
    }
    pub(super) fn in_field(&self, enabled: bool) {
        self.field.set(enabled);
        self.death_check.set(Instant::now());
        self.death_seq.set(None);
    }
    pub(super) fn expect_reset(&self) {
        self.reset_until
            .set(Instant::now() + Duration::from_secs(4));
    }
    pub(super) fn completed(&mut self) {
        self.retries = 0;
    }
    pub(super) fn retrying(&self) -> bool {
        self.retries > 0 && !self.active
    }
    pub(super) fn resume(&self) {
        if !self.pending() {
            self.cause.set(Some(Cause::Resume));
        }
    }
}

impl Engine {
    fn death_notice(&self, frame: &Frame) -> bool {
        let w = frame.width as usize / 2;
        let h = frame.height as usize / 2;
        let lower = walk::crop_frame(
            frame,
            w as i32,
            h as i32,
            frame.width as usize - w,
            frame.height as usize - h,
        );
        self.assets
            .get("died")
            .is_some_and(|icon| find(&lower, icon, 0, 0, 0, 0, 50).is_some())
    }

    fn at_hive(&self, f: &Frame, offset: i32) -> bool {
        let top = walk::crop_frame(f, f.width as i32 / 2 - 200, offset, 400, 160);
        ["makehoney", "colhey"].iter().any(|key| {
            self.assets
                .get(key)
                .is_some_and(|icon| find(&top, icon, 0, 0, 0, 0, 2).is_some())
        })
    }

    pub(super) fn observe(&self, frame: Option<&Frame>) -> Result<()> {
        let r = &self.recovery;
        if r.active {
            return Ok(());
        }
        if r.pending() {
            bail!(ahk::CANCEL_ERR);
        }
        let Some(f) = frame else {
            r.cause.set(Some(Cause::Capture));
            bail!("Захват экрана прерван");
        };
        let t = Instant::now();
        if t >= r.death_check.get() && r.death_seq.get() != Some(f.seq) {
            r.death_check.set(t + Duration::from_millis(200));
            r.death_seq.set(Some(f.seq));
            let notice = self.death_notice(f);
            let new_notice = notice && !r.notice_visible.get();
            r.notice_visible.set(notice);
            if (new_notice && t >= r.reset_until.get())
                || (r.field.get() && self.at_hive(f, self.offset))
            {
                r.cause.set(Some(Cause::Death));
                self.input.release_all();
                self.ctl.report(if new_notice {
                    "Гибель персонажа · движение остановлено"
                } else {
                    "Вместо поля обнаружен улей · движение остановлено"
                });
                bail!(ahk::CANCEL_ERR);
            }
        }
        if t < r.next.get() {
            return Ok(());
        }
        r.next.set(t + Duration::from_millis(450));
        if disconnected(f, &self.assets) {
            r.cause.set(Some(Cause::Disconnect));
            bail!("Обнаружен Disconnected");
        }
        let issue = r.motion.borrow_mut().sample(f, t, self.input.walking());
        match issue {
            Some(navigation::Issue::Stuck) if self.cfg.get_bool(SETTINGS, "MotionGuard", true) => {
                self.input.release_all();
                self.ctl
                    .report("Препятствие · при ходьбе окружение не меняется, маршрут прерван");
                r.cause.set(Some(Cause::Route));
                bail!(ahk::CANCEL_ERR);
            }
            Some(navigation::Issue::Frozen) if self.cfg.get_bool(SETTINGS, "FreezeGuard", true) => {
                self.input.release_all();
                r.cause.set(Some(Cause::Frozen));
                self.ctl.report("Кадр игры застыл · ввод остановлен");
                bail!(ahk::CANCEL_ERR);
            }
            _ => (),
        }
        if hud_offset(f, &self.assets).is_some() || collect::memory::board_visible(f, &self.assets)
        {
            r.missing.set(None);
            let now = unix();
            if r.auto && scheduled(&self.cfg, now) && now / 60 != r.last_schedule.get() {
                r.last_schedule.set(now / 60);
                r.cause.set(Some(Cause::Schedule));
                bail!("Плановое переподключение");
            }
        } else {
            if r.auto && r.missing.get().is_none() && !running()? {
                r.cause.set(Some(Cause::Crash));
                bail!("Sober завершился");
            }
            let since = r.missing.get().unwrap_or(t);
            r.missing.set(Some(since));
            if t.duration_since(since) >= Duration::from_secs(5) {
                r.cause.set(Some(Cause::Hud));
                bail!("Панель пыльцы пропала · ввод приостановлен");
            }
        }
        Ok(())
    }

    pub(super) fn route_failure(&self, msg: &str) -> Result<()> {
        if !self.recovery.active && !self.recovery.pending() {
            self.recovery.cause.set(Some(Cause::Route));
        }
        bail!("{msg}")
    }

    fn recovery_sleep(&self, ms: u64) -> Result<()> {
        if !walk::sleep_cancellable(Duration::from_millis(ms), &|| {
            self.ctl.stop.is_cancelled() || self.ctl.pause.is_cancelled()
        }) {
            bail!(ahk::CANCEL_ERR);
        }
        Ok(())
    }

    fn restart_capture(&mut self) -> Result<()> {
        self.ctl
            .report("Восстановление захвата · подтвердите монитор Sober");
        self.capture = Capture::new();
        self.capture.start();
        let start = Instant::now();
        loop {
            self.recovery_sleep(100)?;
            if let Some(frame) = self.capture.frame() {
                self.input.set_screen_size(frame.width, frame.height);
                self.ctl.report("Переключитесь в Sober · 5 с");
                return self.recovery_sleep(5000);
            }
            ensure!(
                start.elapsed().as_secs() < 90
                    && self.capture.state().lock().unwrap().error.is_none(),
                "{}",
                self.capture.status()
            );
        }
    }

    pub(super) fn recover(&mut self) -> Result<()> {
        self.input.release_all();
        self.recovery.in_field(false);
        self.deadline = None;
        self.monitor.get_mut().take();
        self.recovery.active = true;
        let result = self.recover_inner();
        self.recovery.motion.get_mut().clear();
        self.recovery.active = false;
        if result.is_ok() {
            if self.recovery.cause.get() != Some(Cause::Resume) {
                self.ctl.stats.lock().unwrap().recoveries += 1;
            }
            self.recovery.cause.set(None);
            self.recovery.missing.set(None);
            self.recovery.next.set(Instant::now());
            self.ctl.report("Восстановлено · повтор текущего цикла");
        }
        result
    }

    fn recover_inner(&mut self) -> Result<()> {
        let cause = self
            .recovery
            .cause
            .get()
            .context("Нет причины восстановления")?;
        if matches!(
            cause,
            Cause::Death | Cause::Route | Cause::Capture | Cause::Hud | Cause::Frozen
        ) {
            let limit = self.cfg.get_int(SETTINGS, "RecoveryRetries", 2).clamp(0, 5);
            ensure!(
                self.recovery.retries < limit,
                "Лимит восстановления исчерпан ({limit}) · см. журнал"
            );
            self.recovery.retries += 1;
            self.ctl.report(format!(
                "Восстановление · {}/{limit}",
                self.recovery.retries
            ));
        }
        if cause == Cause::Capture || self.frame().is_err() {
            if let Err(e) = self.restart_capture() {
                if ahk::is_cancelled(&e) {
                    return Err(e);
                }
                let limit = self.cfg.get_int(SETTINGS, "RecoveryRetries", 2).clamp(0, 5);
                if cause == Cause::Capture && self.recovery.retries < limit {
                    self.ctl.report(format!("Сбой портала: {e:#}"));
                    self.recovery_sleep(1500)?;
                    return self.recover_inner();
                }
                return Err(e);
            }
        }
        if matches!(cause, Cause::Disconnect | Cause::Schedule | Cause::Crash) {
            return self.reconnect();
        }
        if cause == Cause::Frozen {
            self.ctl
                .report("Проверяю, возобновилось ли обновление игры");
            let first = self.frame()?;
            let baseline = navigation::sample(&first);
            let mut resumed = false;
            for _ in 0..24 {
                self.recovery_sleep(250)?;
                let f = self.frame()?;
                if f.seq != first.seq && navigation::sample(&f) != baseline {
                    resumed = true;
                    break;
                }
            }
            if !resumed {
                ensure!(
                    self.recovery.auto,
                    "Игра не обновляет изображение · Auto reconnect выключен, макрос остановлен"
                );
                return self.reconnect();
            }
        }
        let death = cause == Cause::Death;
        self.ctl.report(if death {
            "Жду возрождения у своего улья · ввод отключён"
        } else {
            "Жду панель пыльцы Sober"
        });
        let mut good = 0;
        let mut seq = None;
        for i in 0..120 {
            self.recovery_sleep(250)?;
            let frame = self.frame()?;
            if disconnected(&frame, &self.assets) {
                self.recovery.cause.set(Some(Cause::Disconnect));
                return self.reconnect();
            }
            if let Some(y) = hud_offset(&frame, &self.assets) {
                if seq == Some(frame.seq) {
                    continue;
                }
                seq = Some(frame.seq);
                if death && (self.death_notice(&frame) || !self.at_hive(&frame, y)) {
                    good = 0;
                    continue;
                }
                good += 1;
                if good < 3 {
                    continue;
                }
                self.offset = y;
                if death {
                    self.recovery.notice_visible.set(false);
                }
                return Ok(());
            }
            good = 0;
            if self.recovery.auto && i % 8 == 0 && !running()? {
                self.recovery.cause.set(Some(Cause::Crash));
                return self.reconnect();
            }
        }
        if death {
            bail!("За 30 с не подтверждено возрождение у своего улья · макрос остановлен");
        }
        bail!("За 30 с не найден HUD · проверьте фокус и монитор Sober")
    }

    fn reconnect(&mut self) -> Result<()> {
        ensure!(
            self.recovery.auto,
            "Соединение потеряно · включите Reconnect для автоматического входа"
        );
        let start = *self.recovery.offline.get_or_insert_with(Instant::now);
        let attempts = self.cfg.get_int(SETTINGS, "ServerAttempts", 5).clamp(1, 5);
        for (index, uri) in servers(&self.cfg)? {
            for attempt in 1..=attempts {
                self.recovery_sleep(1000)?;
                let label = if index == 0 {
                    "Public".to_owned()
                } else {
                    LINKS[index - 1].to_owned()
                };
                self.ctl
                    .report(format!("Reconnect · {label} · {attempt}/{attempts}"));
                let before = self.launch(&uri)?;
                if !self.wait_loaded(before)? {
                    continue;
                }
                let result = self.claim_hive();
                self.input.release_all();
                let Some(slot) = result? else {
                    self.ctl.report("Свободный улей не подтверждён");
                    continue;
                };
                restore_timers(
                    &mut self.cfg,
                    unix(),
                    start.elapsed().as_secs() as i64,
                    slot,
                    index,
                );
                self.cfg.write()?;
                self.recovery.offline = None;
                self.recovery.last_schedule.set(unix() / 60);
                self.night.set(Default::default());
                self.last_booster = None;
                self.ctl.stats.lock().unwrap().reconnects += 1;
                self.ctl.report(format!(
                    "Reconnect · улей {slot} · {} с",
                    start.elapsed().as_secs()
                ));
                return Ok(());
            }
        }
        bail!("Не удалось подключиться и занять улей · попытки исчерпаны")
    }

    fn launch(&self, uri: &str) -> Result<Instant> {
        if running()? {
            self.recovery_sleep(50)?;
            let status = Command::new("flatpak").args(["kill", APP]).status()?;
            ensure!(status.success() || !running()?, "Не удалось закрыть Sober");
            for _ in 0..30 {
                self.recovery_sleep(200)?;
                if !running()? {
                    break;
                }
            }
            ensure!(!running()?, "Sober не завершился");
        }
        self.recovery_sleep(1000)?;
        self.frame()?;
        let launched = Instant::now();
        let mut child = Command::new("flatpak")
            .args(["run", APP, "--", uri])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .context("Запуск Sober")?;
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        Ok(launched)
    }

    fn wait_loaded(&mut self, launched: Instant) -> Result<bool> {
        let timeout = self
            .cfg
            .get_int(SETTINGS, "ReconnectTimeout", 180)
            .clamp(30, 300);
        let start = Instant::now();
        let mut stable = 0;
        let mut last = None;
        while start.elapsed().as_secs() < timeout as u64 {
            self.recovery_sleep(500)?;
            let frame = self.frame()?;
            if frame.captured_at < launched || last == Some(frame.seq) {
                continue;
            }
            last = Some(frame.seq);
            if disconnected(&frame, &self.assets) && start.elapsed().as_secs() > 4 {
                return Ok(false);
            }
            if let Some(y) = hud_offset(&frame, &self.assets) {
                stable += 1;
                if stable >= 4 && running()? {
                    self.offset = y;
                    return Ok(true);
                }
            } else {
                stable = 0;
            }
            if start.elapsed().as_secs() > 10 && !running()? {
                return Ok(false);
            }
        }
        self.ctl.report("Истекло время загрузки Sober");
        Ok(false)
    }

    fn detect_slot(&self, preferred: usize) -> Result<Option<usize>> {
        for _ in 0..5 {
            self.input.send_string("{sc149}{sc017}");
            self.wait(80.)?;
        }
        let mut slot = None;
        for _ in 0..4 {
            self.wait(200.)?;
            let f = self.frame()?;
            slot = empty_slot(&f, preferred);
            if slot.is_some() {
                break;
            }
            self.input.send_string("{sc034 4}");
        }
        self.input.send_string("{sc151 4}{sc018 5}");
        self.wait(250.)?;
        Ok(slot)
    }

    fn confirm_claim(&self, slot: usize) -> Result<bool> {
        self.wait(500.)?;
        if !self.visible("claimhive")? {
            return Ok(false);
        }
        self.ctl.report(format!("Занимаю улей {slot}"));
        self.input.key_down("e");
        let held = self.wait(100.);
        self.input.key_up("e");
        held?;
        for _ in 0..30 {
            self.wait(200.)?;
            if self.visible("makehoney")? || self.visible("colhey")? {
                return Ok(true);
            }
            if self.connection_lost()? {
                break;
            }
        }
        Ok(false)
    }

    fn connection_lost(&self) -> Result<bool> {
        let f = self.frame()?;
        Ok(disconnected(&f, &self.assets) || hud_offset(&f, &self.assets).is_none())
    }

    fn claim_hive(&self) -> Result<Option<usize>> {
        let preferred = self.cfg.get_int(SETTINGS, "HiveSlot", 6).clamp(1, 6) as usize;
        self.wait(1200.)?;
        if self.connection_lost()? {
            return Ok(None);
        }
        self.input.move_to(350., (self.offset + 100) as f64);
        self.set_shift_lock(false)?;
        let first = if self.cfg.get(SETTINGS, "ClaimMethod") == Some("Detect") {
            self.detect_slot(preferred)?.unwrap_or(preferred)
        } else {
            preferred
        };
        self.ctl
            .report(format!("От точки появления к улью {first}"));
        for &(tiles, keys) in SPAWN[first - 1] {
            if self.connection_lost()? {
                return Ok(None);
            }
            self.moving(tiles, keys, false)?;
        }
        if self.confirm_claim(first)? {
            return Ok(Some(first));
        }
        if self.connection_lost()? {
            return Ok(None);
        }
        self.ctl.report("Проверка свободных ульев · от 1 до 6");
        for k in ["sc001", "sc013", "sc01c"] {
            self.input.key_press(k);
            self.wait(300.)?;
        }
        self.wait(6000.)?;
        if self.connection_lost()? {
            return Ok(None);
        }
        if self.visible("makehoney")? || self.visible("colhey")? {
            return Ok(Some(first));
        }
        self.zoom_out()?;
        for &(tiles, keys) in SPAWN[0] {
            self.moving(tiles, keys, false)?;
        }
        let mut available = None;
        for slot in 1..=6 {
            if self.connection_lost()? {
                return Ok(None);
            }
            if slot > 1 {
                self.moving(9.2, &["a"], false)?;
            }
            self.wait(500.)?;
            if self.visible("claimhive")? {
                available.get_or_insert(slot);
                if slot >= preferred {
                    return Ok(self.confirm_claim(slot)?.then_some(slot));
                }
            }
            if slot == preferred {
                if let Some(other) = available {
                    self.moving((slot - other) as f64 * 9.2, &["d"], false)?;
                    return Ok(self.confirm_claim(other)?.then_some(other));
                }
            }
        }
        Ok(None)
    }
}

type Leg = (f64, &'static [&'static str]);
const SPAWN: [&[Leg]; 6] = [
    &[(4., &["d"]), (20., &["d", "w"])],
    &[(13., &["w", "d"]), (6., &["w"])],
    &[(20., &["w"]), (4., &["s"])],
    &[(13., &["a", "w"]), (6., &["w"])],
    &[(4., &["a"]), (20., &["a", "w"])],
    &[(12., &["a", "w"]), (13., &["a"]), (10., &["a", "w"])],
];

fn empty_slot(f: &Frame, preferred: usize) -> Option<usize> {
    let h = f.height as f64;
    let mut first = None;
    for (i, x) in [0.9013, 0.7007, 0.4954, 0.3046, 0.1021, 0.0561]
        .into_iter()
        .enumerate()
    {
        let px = (f.width as f64 / 2. + h * 0.8 * (x - 0.5)) as i32;
        let py = (h * if i == 5 { 0.31985 } else { 0.25 }) as usize;
        if px < 0 || px >= f.width as i32 {
            continue;
        }
        let p = (py * f.width as usize + px as usize) * 4;
        let rgb = f.data.get(p..p + 3)?;
        if rgb[0] > rgb[1].max(rgb[2]).saturating_add(7) {
            if i + 1 == preferred {
                return Some(preferred);
            }
            first.get_or_insert(i + 1);
        }
    }
    first
}

fn restore_timers(cfg: &mut Config, now: i64, elapsed: i64, slot: usize, server: usize) {
    cfg.set(SETTINGS, "HiveSlot", slot.to_string());
    cfg.set("Collect", "LastClock", now.to_string());
    if cfg.get_int(SETTINGS, "EnableBeesmasTime", 0) > now {
        let old = cfg.get_int("Collect", "LastGingerbread", 0);
        if old > 0 {
            cfg.set(
                "Collect",
                "LastGingerbread",
                old.saturating_add(elapsed).to_string(),
            );
        }
    }
    for s in 1..=3 {
        let key = format!("PlanterHarvestTime{s}");
        let old = cfg.get_int("Planters", &key, 0);
        if old > 0
            && !matches!(
                cfg.get("Planters", &format!("PlanterName{s}")),
                None | Some("" | "None")
            )
            && !cfg.get_bool("Planters", &format!("PlanterHarvestNow{s}"), false)
        {
            cfg.set("Planters", &key, old.saturating_add(elapsed).to_string());
        }
    }
    if server > 1 {
        let key = LINKS[server - 1];
        let old = cfg.get_or(SETTINGS, LINKS[0], "");
        cfg.set(SETTINGS, LINKS[0], cfg.get_or(SETTINGS, key, ""));
        cfg.set(SETTINGS, key, old);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const CODE: &str = "aBcDeF0123456789aBcDeF0123456789";

    #[test]
    fn server_order_and_secrets() {
        let mut cfg = Config::default();
        assert_eq!(servers(&cfg).unwrap(), [(0, PUBLIC.to_owned())]);
        let private = format!(
            "https://www.roblox.com/en/games/1537690962/Bee?privateServerLinkCode={CODE}&ignored=x"
        );
        let share = format!("https://roblox.com/share?code={CODE}&type=Server");
        cfg.set(SETTINGS, "PrivServer", &private);
        cfg.set(SETTINGS, "FallbackServer1", &private);
        cfg.set(SETTINGS, "FallbackServer3", &share);
        assert_eq!(
            servers(&cfg).unwrap(),
            [
                (1, format!("{PUBLIC}&linkCode={CODE}")),
                (
                    4,
                    format!("roblox://navigation/share_links?code={CODE}&type=Server")
                ),
                (0, PUBLIC.to_owned())
            ]
        );
        cfg.set(SETTINGS, "PublicFallback", "0");
        assert_eq!(servers(&cfg).unwrap().len(), 2);
        for bad in [
            share.replace(".com/", ".com.invalid/"),
            share.replace("Server", "Experience"),
            private.replace("1537690962", "1"),
            format!("{share}&code=extra"),
            private.replace(CODE, "invalid"),
        ] {
            cfg.set(SETTINGS, "PrivServer", bad);
            assert!(!servers(&cfg).unwrap_err().to_string().contains(CODE));
        }
    }

    #[test]
    fn utc_schedule_wraps_at_midnight() {
        let mut cfg = Config::default();
        assert!(!scheduled(&cfg, 0));
        cfg.set(SETTINGS, "ReconnectHour", "23");
        cfg.set(SETTINGS, "ReconnectMin", "05");
        cfg.set(SETTINGS, "ReconnectInterval", "6");
        assert!(scheduled(&cfg, 5 * 3600 + 5 * 60 + 59));
        assert!(!scheduled(&cfg, 5 * 3600 + 6 * 60));
        assert!(!scheduled(&cfg, 6 * 3600 + 5 * 60));
        cfg.set(SETTINGS, "ReconnectInterval", "0");
        assert!(!scheduled(&cfg, 23 * 3600 + 5 * 60));
    }

    #[test]
    fn server_swap_and_offline_time() {
        let mut cfg = Config::default();
        cfg.set(SETTINGS, "PrivServer", "old");
        cfg.set(SETTINGS, "FallbackServer2", "new");
        cfg.set(SETTINGS, "EnableBeesmasTime", "5000");
        cfg.set("Collect", "LastGingerbread", "567");
        for s in 1..=3 {
            cfg.set(
                "Planters",
                &format!("PlanterName{s}"),
                if s == 3 { "None" } else { "PaperPlanter" },
            );
            cfg.set("Planters", &format!("PlanterHarvestTime{s}"), "1000");
        }
        cfg.set("Planters", "PlanterHarvestNow2", "1");
        restore_timers(&mut cfg, 900, 60, 2, 3);
        assert_eq!(cfg.get(SETTINGS, "PrivServer"), Some("new"));
        assert_eq!(cfg.get(SETTINGS, "FallbackServer2"), Some("old"));
        assert_eq!(cfg.get(SETTINGS, "HiveSlot"), Some("2"));
        assert_eq!(cfg.get("Collect", "LastClock"), Some("900"));
        assert_eq!(cfg.get("Collect", "LastGingerbread"), Some("627"));
        assert_eq!(cfg.get("Planters", "PlanterHarvestTime1"), Some("1060"));
        for s in [2, 3] {
            assert_eq!(
                cfg.get("Planters", &format!("PlanterHarvestTime{s}")),
                Some("1000")
            );
        }
    }

    fn frame() -> Frame {
        Frame {
            width: 800,
            height: 400,
            seq: 1,
            captured_at: Instant::now(),
            data: vec![0; 800 * 400 * 4],
        }
    }
    #[test]
    fn preferred_slot_wins_only_if_empty() {
        let mut f = frame();
        assert_eq!(empty_slot(&f, 6), None);
        f.data[(100 * 800 + 528) * 4] = 180;
        assert_eq!(empty_slot(&f, 6), Some(1));
        f.data[(127 * 800 + 257) * 4] = 180;
        assert_eq!(empty_slot(&f, 6), Some(6));
        assert_eq!(empty_slot(&f, 3), Some(1));
    }

    fn fixture() -> Engine {
        let cfg = Config::default();
        let assets = Assets::load(std::path::Path::new(".")).unwrap();
        let capture = Capture::new();
        Engine {
            recovery: Recovery::new(&cfg, &capture, &assets).unwrap(),
            cfg,
            capture,
            assets,
            input: Input::new(),
            ctl: Control::default(),
            offset: 0,
            speed: 28.,
            started: Instant::now(),
            deadline: None,
            monitor: Default::default(),
            night: Default::default(),
            last_booster: None,
        }
    }

    fn stamp(e: &Engine, f: &mut Frame, name: &str, x: usize, y: usize) {
        let bm = e.assets.get(name).unwrap();
        for row in 0..bm.height {
            let start = ((y + row) * f.width as usize + x) * 4;
            f.data[start..start + bm.width * 4]
                .copy_from_slice(&bm.data[row * bm.width * 4..(row + 1) * bm.width * 4]);
        }
    }

    #[test]
    fn wrong_field_cancels_before_sprinkler() {
        let mut e = fixture();
        let mut f = frame();
        stamp(&e, &mut f, "toppollen", 400, 24);
        e.capture.state().lock().unwrap().frame = Some(Arc::new(f));
        e.cfg.ensure_defaults();
        let field = e.cfg.field_slot(1);
        e.cfg.set(
            "Arrival",
            &field.name,
            serde_json::to_string(&vec![[255, 0, 0]; 160]).unwrap(),
        );
        assert!(e
            .verify_arrival(&field)
            .unwrap_err()
            .to_string()
            .contains("совпадение 0%"));
        assert_eq!(e.recovery.cause.get(), Some(Cause::Route));
    }

    #[test]
    fn hud_skips_flat_areas_and_accepts_shifted_pollen() {
        let e = fixture();
        let mut f = frame();
        stamp(&e, &mut f, "toppollenfill", 400, 18);
        assert_eq!(hud_offset(&f, &e.assets), None);
        stamp(&e, &mut f, "toppollen", 427, 41);
        assert_eq!(hud_offset(&f, &e.assets), Some(27));
    }

    #[test]
    fn memory_match_grid_and_title_detected_independently() {
        let e = fixture();
        let mut f = frame();
        assert!(!collect::memory::board_visible(&f, &e.assets));
        for y in [62, 142, 222, 302] {
            stamp(&e, &mut f, "MMBorder", 246, y);
        }
        assert!(collect::memory::board_visible(&f, &e.assets));
        let mut f = frame();
        stamp(&e, &mut f, "MMTitleWide", 200, 10);
        assert!(collect::memory::board_visible(&f, &e.assets));
    }

    #[test]
    fn sprinkler_position_includes_hud_offset_and_template_center() {
        let mut e = fixture();
        let mut f = frame();
        e.offset = 20;
        stamp(&e, &mut f, "saturator", 380, 180);
        e.capture.state().lock().unwrap().frame = Some(Arc::new(f.clone()));
        assert_eq!(e.locate(&f).unwrap(), Some((385, 186)));
    }

    #[test]
    fn death_interrupts_travel_without_gather_or_reconnect() {
        let e = fixture();
        let mut f = frame();
        stamp(&e, &mut f, "died", 500, 280);
        e.capture.state().lock().unwrap().frame = Some(Arc::new(f));
        assert!(e.walk(10., 0.).is_err());
        assert_eq!(e.recovery.cause.get(), Some(Cause::Death));
        assert!(e.cancelled());
    }

    #[test]
    fn reset_notice_does_not_mask_next_death() {
        let e = fixture();
        let mut f = frame();
        stamp(&e, &mut f, "died", 500, 280);
        e.recovery.expect_reset();
        e.observe(Some(&f)).unwrap();
        e.recovery.reset_until.set(Instant::now());
        for (seq, mut sample) in [(2, f.clone()), (3, frame()), (4, f)] {
            e.recovery.death_check.set(Instant::now());
            sample.seq = seq;
            assert_eq!(e.observe(Some(&sample)).is_err(), seq == 4);
        }
    }

    #[test]
    fn unexpected_hive_aborts_field_and_requires_respawn_confirmation() {
        let mut e = fixture();
        let mut f = frame();
        stamp(&e, &mut f, "toppollen", 400, 24);
        let mut hive = f.clone();
        stamp(&e, &mut hive, "makehoney", 350, 90);
        e.observe(Some(&hive)).unwrap();
        e.recovery.in_field(true);
        assert!(e.observe(Some(&hive)).is_err());
        assert_eq!(e.recovery.cause.get(), Some(Cause::Death));
        let state = e.capture.state();
        state.lock().unwrap().frame = Some(Arc::new(f.clone()));
        let feed = std::thread::spawn(move || {
            for seq in 2..=23 {
                std::thread::sleep(Duration::from_millis(100));
                let mut sample = if seq < 12 { f.clone() } else { hive.clone() };
                sample.seq = seq;
                sample.captured_at = Instant::now();
                state.lock().unwrap().frame = Some(Arc::new(sample));
            }
        });
        e.recover().unwrap();
        assert!(e.capture.frame().unwrap().seq >= 12);
        assert!(!e.recovery.pending());
        feed.join().unwrap();
    }

    #[test]
    fn disconnect_preempts_motion_without_launch_by_default() {
        let mut e = fixture();
        let mut f = frame();
        assert!(!disconnected(&f, &e.assets));
        let bm = e.assets.get("disconnected").unwrap();
        for row in 0..bm.height {
            let start = ((200 + row) * 800 + 400) * 4;
            f.data[start..start + bm.width * 4]
                .copy_from_slice(&bm.data[row * bm.width * 4..(row + 1) * bm.width * 4]);
        }
        e.capture.state().lock().unwrap().frame = Some(Arc::new(f));
        assert!(e.wait(1000.).is_err());
        assert_eq!(e.recovery.cause.get(), Some(Cause::Disconnect));
        assert!(e.recover().unwrap_err().to_string().contains("Reconnect"));
        assert_eq!(e.ctl.stats.lock().unwrap().reconnects, 0);
    }

    #[test]
    fn route_retry_requires_fresh_hud_and_preserves_budget() {
        let mut e = fixture();
        let mut f = frame();
        let bm = e.assets.get("toppollen").unwrap();
        for row in 0..bm.height {
            let start = ((24 + row) * 800 + 400) * 4;
            f.data[start..start + bm.width * 4]
                .copy_from_slice(&bm.data[row * bm.width * 4..(row + 1) * bm.width * 4]);
        }
        assert_eq!(hud_offset(&f, &e.assets), Some(10));
        let state = e.capture.state();
        state.lock().unwrap().frame = Some(Arc::new(f.clone()));
        e.cfg.set(SETTINGS, "RecoveryRetries", "1");
        e.route_failure("route").unwrap_err();
        e.deadline = Some(Instant::now());
        let feed = std::thread::spawn(move || {
            for seq in 2..=11 {
                std::thread::sleep(Duration::from_millis(100));
                f.seq = seq;
                f.captured_at = Instant::now();
                state.lock().unwrap().frame = Some(Arc::new(f.clone()));
            }
        });
        e.recover().unwrap();
        feed.join().unwrap();
        assert_eq!(e.offset, 10);
        assert!(e.deadline.is_none() && !e.recovery.pending());
        assert_eq!(e.ctl.stats.lock().unwrap().recoveries, 1);
        e.route_failure("again").unwrap_err();
        assert!(e.recover().unwrap_err().to_string().contains("Лимит"));
        e.recovery.completed();
        assert_eq!(e.recovery.retries, 0);
    }

    #[test]
    fn stale_capture_is_not_a_crash_and_cancel_stops_retry() {
        let mut e = fixture();
        assert!(e.check().is_err());
        assert_eq!(e.recovery.cause.get(), Some(Cause::Capture));
        e.cfg.set(SETTINGS, "RecoveryRetries", "0");
        assert!(e.recover().unwrap_err().to_string().contains("Лимит"));
        e.ctl.pause.cancel();
        assert!(ahk::is_cancelled(&e.recovery_sleep(1000).unwrap_err()));
        e.ctl.pause.reset();
        e.ctl.stop.cancel();
        assert!(ahk::is_cancelled(&e.recovery_sleep(1000).unwrap_err()));
    }
}
