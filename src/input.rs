//! Wayland input injection.
//! Keyboard: `wtype` (virtual-keyboard-unstable-v1 protocol, works on any
//! compositor). Mouse: a small virtual absolute pointer via `/dev/uinput`,
//! because wtype has no pointer support. /dev/uinput is usually accessible via
//! a udev/seat ACL for the logged-in user (present on the target system).

use anyhow::{anyhow, Result};
use std::io::Write;
use std::os::fd::AsRawFd;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::Duration;

/// Translate AHK key/scan-code names to xkbcommon keysym names for wtype.
pub fn key_name(raw: &str) -> String {
    let s = raw.trim();
    let lower = s.to_ascii_lowercase();
    let mapped = match lower.as_str() {
        "sc001" => "Escape",
        "sc002" => "1",
        "sc003" => "2",
        "sc004" => "3",
        "sc005" => "4",
        "sc006" => "5",
        "sc007" => "6",
        "sc008" => "7",
        "sc009" => "8",
        "sc00a" => "9",
        "sc00b" => "0",
        "sc00c" => "minus",
        "sc00d" => "equal",
        "sc00e" => "BackSpace",
        "sc00f" => "Tab",
        "sc010" => "q",
        "sc011" => "w",
        "sc012" => "e",
        "sc013" => "r",
        "sc014" => "t",
        "sc015" => "y",
        "sc016" => "u",
        "sc017" => "i",
        "sc018" => "o",
        "sc019" => "p",
        "sc01a" => "bracketleft",
        "sc01b" => "bracketright",
        "sc01c" => "Return",
        "sc01d" => "Control_L",
        "sc01e" => "a",
        "sc01f" => "s",
        "sc020" => "d",
        "sc021" => "f",
        "sc022" => "g",
        "sc023" => "h",
        "sc024" => "j",
        "sc025" => "k",
        "sc026" => "l",
        "sc027" => "semicolon",
        "sc028" => "apostrophe",
        "sc029" => "grave",
        "sc02a" => "Shift_L",
        "sc02b" => "backslash",
        "sc02c" => "z",
        "sc02d" => "x",
        "sc02e" => "c",
        "sc02f" => "v",
        "sc030" => "b",
        "sc031" => "n",
        "sc032" => "m",
        "sc033" => "comma",
        "sc034" => "period",
        "sc035" => "slash",
        "sc036" => "Shift_R",
        "sc037" => "KP_Multiply",
        "sc038" => "Alt_L",
        "sc039" => "space",
        "sc03a" => "Caps_Lock",
        "sc03b" => "F1",
        "sc03c" => "F2",
        "sc03d" => "F3",
        "sc03e" => "F4",
        "sc03f" => "F5",
        "sc040" => "F6",
        "sc041" => "F7",
        "sc042" => "F8",
        "sc043" => "F9",
        "sc044" => "F10",
        "sc057" => "F11",
        "sc058" => "F12",
        "sc149" => "Prior",
        "sc151" => "Next",
        "sc14b" => "Left",
        "sc14d" => "Right",
        "sc148" => "Up",
        "sc150" => "Down",
        "sc152" => "Insert",
        "sc153" => "Delete",
        "sc047" => "Home",
        "sc04f" => "End",
        // AHK key names
        "enter" | "return" => "Return",
        "esc" | "escape" => "Escape",
        "space" | "spacebar" => "space",
        "tab" => "Tab",
        "backspace" | "bs" => "BackSpace",
        "delete" | "del" => "Delete",
        "insert" | "ins" => "Insert",
        "up" => "Up",
        "down" => "Down",
        "left" => "Left",
        "right" => "Right",
        "pgup" | "prior" => "Prior",
        "pgdn" | "next" => "Next",
        "home" => "Home",
        "end" => "End",
        "lshift" | "shift" => "Shift_L",
        "rshift" => "Shift_R",
        "lctrl" | "ctrl" | "control" => "Control_L",
        "rctrl" => "Control_R",
        "lalt" | "alt" => "Alt_L",
        "ralt" => "Alt_R",
        "capslock" => "Caps_Lock",
        "minus" | "-" => "minus",
        "equal" | "=" => "equal",
        "comma" | "," => "comma",
        "period" | "." => "period",
        "slash" | "/" => "slash",
        "semicolon" | ";" => "semicolon",
        "apostrophe" | "'" => "apostrophe",
        "grave" | "`" => "grave",
        "backslash" | "\\" => "backslash",
        "bracketleft" | "[" => "bracketleft",
        "bracketright" | "]" => "bracketright",
        "f1" => "F1",
        "f2" => "F2",
        "f3" => "F3",
        "f4" => "F4",
        "f5" => "F5",
        "f6" => "F6",
        "f7" => "F7",
        "f8" => "F8",
        "f9" => "F9",
        "f10" => "F10",
        "f11" => "F11",
        "f12" => "F12",
        other => {
            if other.len() == 1 {
                // Lower-case letters/digits are valid keysym names as is.
                return other.to_string();
            }
            // Unknown: pass through, stripping sc prefix is not possible.
            return s.to_string();
        }
    };
    mapped.to_string()
}

// ------------------------- uinput mouse -----------------------------------

const UINPUT_PATH: &str = "/dev/uinput";
const UI_DEV_CREATE: libc::c_ulong = 0x5501;
const UI_DEV_DESTROY: libc::c_ulong = 0x5502;
const UI_SET_EVBIT: libc::c_ulong = 0x4004_5564;
const UI_SET_KEYBIT: libc::c_ulong = 0x4004_5565;
const UI_SET_ABSBIT: libc::c_ulong = 0x4004_5567;
const UI_DEV_SETUP: libc::c_ulong = 0x405c_5503;
const UI_ABS_SETUP: libc::c_ulong = 0x401c_5504;

const EV_SYN: u16 = 0;
const EV_KEY: u16 = 1;
const EV_ABS: u16 = 3;
const SYN_REPORT: u16 = 0;
const ABS_X: u16 = 0;
const ABS_Y: u16 = 1;
const BTN_LEFT: u16 = 0x110;
const BTN_RIGHT: u16 = 0x111;
const BTN_MIDDLE: u16 = 0x112;
const ABS_RANGE: i32 = 65535;

#[repr(C)]
#[derive(Clone, Copy)]
struct Timeval {
    tv_sec: libc::c_long,
    tv_usec: libc::c_long,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct InputEvent {
    time: Timeval,
    kind: u16,
    code: u16,
    value: i32,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct InputId {
    bustype: u16,
    vendor: u16,
    product: u16,
    version: u16,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct UinputSetup {
    id: InputId,
    name: [u8; 80],
    ff_effects_max: u32,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct InputAbsinfo {
    value: i32,
    minimum: i32,
    maximum: i32,
    fuzz: i32,
    flat: i32,
    resolution: i32,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct UinputAbsSetup {
    code: u16,
    _pad: u16,
    absinfo: InputAbsinfo,
}

struct UinputMouse {
    fd: i32,
    pos_x: f64,
    pos_y: f64,
    screen_w: f64,
    screen_h: f64,
}

fn udev_event(kind: u16, code: u16, value: i32) -> InputEvent {
    InputEvent {
        time: Timeval {
            tv_sec: 0,
            tv_usec: 0,
        },
        kind,
        code,
        value,
    }
}

impl UinputMouse {
    fn open() -> Result<Self> {
        let fd = unsafe {
            libc::open(
                std::ffi::CString::new(UINPUT_PATH)?.as_ptr(),
                libc::O_WRONLY | libc::O_NONBLOCK,
            )
        };
        if fd < 0 {
            return Err(anyhow!(
                "cannot open {UINPUT_PATH}: {} (grant the user rw access via a udev rule, e.g. KERNEL==\"uinput\", SUBSYSTEM==\"misc\", MODE=\"0660\", GROUP=\"input\", TAG+=\"uaccess\")",
                std::io::Error::last_os_error()
            ));
        }
        let setup = |req: libc::c_ulong, arg: i32| -> Result<()> {
            let r = unsafe { libc::ioctl(fd, req as _, arg) };
            if r < 0 {
                Err(anyhow!(
                    "uinput ioctl {req:#x} failed: {}",
                    std::io::Error::last_os_error()
                ))
            } else {
                Ok(())
            }
        };
        let res = (|| -> Result<()> {
            setup(UI_SET_EVBIT, EV_KEY as i32)?;
            setup(UI_SET_EVBIT, EV_ABS as i32)?;
            setup(UI_SET_EVBIT, 2)?; // EV_REL
            for axis in [6, 8] {
                setup(0x4004_5566, axis)?;
            } // UI_SET_RELBIT
            for code in [BTN_LEFT, BTN_RIGHT, BTN_MIDDLE] {
                setup(UI_SET_KEYBIT, code as i32)?;
            }
            for code in [ABS_X, ABS_Y] {
                setup(UI_SET_ABSBIT, code as i32)?;
                let abs = UinputAbsSetup {
                    code,
                    _pad: 0,
                    absinfo: InputAbsinfo {
                        value: 0,
                        minimum: 0,
                        maximum: ABS_RANGE,
                        fuzz: 0,
                        flat: 0,
                        resolution: 0,
                    },
                };
                let r = unsafe { libc::ioctl(fd, UI_ABS_SETUP as _, &abs) };
                if r < 0 {
                    return Err(anyhow!(
                        "UI_ABS_SETUP failed: {}",
                        std::io::Error::last_os_error()
                    ));
                }
            }
            let mut name = [0u8; 80];
            let label = b"NatroWaymacro Virtual Mouse";
            name[..label.len()].copy_from_slice(label);
            let us = UinputSetup {
                name,
                id: InputId {
                    bustype: 0x03,
                    vendor: 0x1234,
                    product: 0x5678,
                    version: 1,
                },
                ff_effects_max: 0,
            };
            let r = unsafe { libc::ioctl(fd, UI_DEV_SETUP as _, &us) };
            if r < 0 {
                return Err(anyhow!(
                    "UI_DEV_SETUP failed: {}",
                    std::io::Error::last_os_error()
                ));
            }
            let r = unsafe { libc::ioctl(fd, UI_DEV_CREATE as _) };
            if r < 0 {
                return Err(anyhow!(
                    "UI_DEV_CREATE failed: {}",
                    std::io::Error::last_os_error()
                ));
            }
            Ok(())
        })();
        if let Err(e) = res {
            unsafe {
                libc::close(fd);
            }
            return Err(e);
        }
        // Give udev/compositor a moment to pick up the new device.
        std::thread::sleep(Duration::from_millis(250));
        Ok(Self {
            fd,
            pos_x: 0.0,
            pos_y: 0.0,
            screen_w: 1920.0,
            screen_h: 1080.0,
        })
    }

    fn emit(&self, events: &[InputEvent]) {
        if events.is_empty() {
            return;
        }
        let ptr = events.as_ptr() as *const libc::c_void;
        let bytes = events.len() * std::mem::size_of::<InputEvent>();
        let n = unsafe { libc::write(self.fd, ptr, bytes) };
        if n < 0 {
            let err = std::io::Error::last_os_error();
            if err.kind() != std::io::ErrorKind::WouldBlock {
                eprintln!("uinput write failed: {err}");
            }
        }
    }

    fn sync_send(&self, mut evs: Vec<InputEvent>) {
        evs.push(udev_event(EV_SYN, SYN_REPORT, 0));
        self.emit(&evs);
    }

    fn move_abs(&mut self, x: f64, y: f64) {
        let w = self.screen_w.max(2.0);
        let h = self.screen_h.max(2.0);
        let sx = ((x.clamp(0.0, w - 1.0)) * ABS_RANGE as f64 / (w - 1.0)).round() as i32;
        let sy = ((y.clamp(0.0, h - 1.0)) * ABS_RANGE as f64 / (h - 1.0)).round() as i32;
        self.pos_x = x.clamp(0.0, w - 1.0);
        self.pos_y = y.clamp(0.0, h - 1.0);
        self.sync_send(vec![
            udev_event(EV_ABS, ABS_X, sx),
            udev_event(EV_ABS, ABS_Y, sy),
        ]);
    }

    fn button_event(&self, button: &str, down: bool) {
        let code = match button {
            "right" => BTN_RIGHT,
            "middle" => BTN_MIDDLE,
            _ => BTN_LEFT,
        };
        self.sync_send(vec![udev_event(EV_KEY, code, if down { 1 } else { 0 })]);
    }
}

impl Drop for UinputMouse {
    fn drop(&mut self) {
        unsafe {
            libc::ioctl(self.fd, UI_DEV_DESTROY as _);
            libc::close(self.fd);
        }
    }
}

fn changed_keys(mut keys: Vec<String>, changes: &[(String, bool)]) -> Vec<String> {
    for (name, pressed) in changes {
        if !pressed {
            keys.retain(|k| k != name);
        } else if !keys.contains(name) {
            keys.push(name.clone());
        }
    }
    keys
}

fn movement_prefix(mut text: &str) -> Option<(Vec<(String, bool)>, &str)> {
    let mut changes = Vec::new();
    while let Some((token, rest)) = text.strip_prefix('{').and_then(|s| s.split_once('}')) {
        let mut words = token.split_whitespace();
        let (Some(key), Some(state), None) = (words.next(), words.next(), words.next()) else {
            break;
        };
        let key = key_name(key);
        if !matches!(key.as_str(), "w" | "a" | "s" | "d" | "space") {
            break;
        }
        let down = match state.to_ascii_lowercase().as_str() {
            "down" => true,
            "up" => false,
            _ => break,
        };
        changes.push((key, down));
        text = rest;
    }
    (!changes.is_empty()).then_some((changes, text))
}

struct Inner {
    held: Option<Child>,
    keys: Vec<String>,
    error: Option<String>,
    mouse: Option<UinputMouse>,
    mouse_error_reported: bool,
    screen_w: u32,
    screen_h: u32,
}

pub struct Input {
    inner: Mutex<Inner>,
}
// The mutex makes it safe to share across threads.
impl Drop for Input {
    fn drop(&mut self) {
        self.release_all();
    }
}

impl Input {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(Inner {
                held: None,
                keys: Vec::new(),
                error: None,
                mouse: None,
                mouse_error_reported: false,
                screen_w: 1920,
                screen_h: 1080,
            }),
        }
    }

    pub fn prepare(&self) -> Result<()> {
        if !Self::run_wtype(&["-s".into(), "1".into()]) {
            anyhow::bail!("wtype unavailable: check virtual-keyboard support");
        }
        let mut g = self.inner.lock().unwrap();
        let mut m = UinputMouse::open()?;
        m.screen_w = g.screen_w as f64;
        m.screen_h = g.screen_h as f64;
        g.mouse = Some(m);
        Ok(())
    }

    pub fn set_screen_size(&self, w: u32, h: u32) {
        let mut g = self.inner.lock().unwrap();
        g.screen_w = w.max(1);
        g.screen_h = h.max(1);
        if let Some(m) = g.mouse.as_mut() {
            m.screen_w = w as f64;
            m.screen_h = h as f64;
        }
    }

    fn ensure_mouse(g: &mut Inner) -> Option<&mut UinputMouse> {
        if g.mouse.is_none() {
            match UinputMouse::open() {
                Ok(mut m) => {
                    m.screen_w = g.screen_w as f64;
                    m.screen_h = g.screen_h as f64;
                    g.mouse = Some(m);
                }
                Err(e) => {
                    if !g.mouse_error_reported {
                        g.mouse_error_reported = true;
                        eprintln!("mouse unavailable: {e:#}");
                    }
                    return None;
                }
            }
        }
        g.mouse.as_mut()
    }

    fn run_wtype(args: &[String]) -> bool {
        match Command::new("wtype")
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
        {
            Ok(s) => s.success(),
            Err(e) => {
                eprintln!("failed to run wtype: {e}");
                false
            }
        }
    }

    pub fn check(&self) -> Result<()> {
        let mut g = self.inner.lock().unwrap();
        if let Some(error) = g.error.take() {
            return Err(anyhow!(error));
        }
        if let Some(child) = &mut g.held {
            if let Some(status) = child.try_wait()? {
                return Err(anyhow!("wtype: прервано удержание {:?}: {status}", g.keys));
            }
        }
        Ok(())
    }

    fn release(mut child: Child) -> Result<()> {
        // EOF resumes wtype after `-`, so the same keyboard sends key-up.
        drop(child.stdin.take());
        let started = std::time::Instant::now();
        loop {
            if let Some(status) = child.try_wait()? {
                anyhow::ensure!(status.success(), "wtype: {status}");
                return Ok(());
            }
            if started.elapsed() > Duration::from_millis(300) {
                let _ = child.kill();
                let _ = child.wait();
                anyhow::bail!("wtype: нет ответа при отпускании клавиши");
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn hold_command(keys: &[&str]) -> Command {
        let mut cmd = Command::new("wtype");
        for key in keys {
            cmd.arg("-P").arg(key_name(key));
        }
        cmd.arg("-");
        for key in keys.iter().rev() {
            cmd.arg("-p").arg(key_name(key));
        }
        cmd.stdin(Stdio::piped()).stdout(Stdio::null());
        cmd
    }

    fn start_hold(mut cmd: Command) -> Result<Child> {
        let mut child = cmd.spawn()?;
        // wtype 0.4 runs '-' after the Wayland roundtrip for every -P.
        // Its stdin decoder ignores NUL. Once consumed, the chord is down.
        let ready = (|| -> Result<()> {
            let pipe = child
                .stdin
                .as_mut()
                .ok_or_else(|| anyhow!("wtype: нет stdin"))?;
            pipe.write_all(&[0])?;
            let start = std::time::Instant::now();
            loop {
                let mut pending: libc::c_int = 0;
                // Linux permits FIONREAD on the writer of a pipe. The pipe and
                // output integer are both live until ioctl returns.
                if unsafe { libc::ioctl(pipe.as_raw_fd(), libc::FIONREAD, &mut pending) } < 0 {
                    return Err(std::io::Error::last_os_error().into());
                }
                if pending == 0 {
                    break;
                }
                anyhow::ensure!(
                    start.elapsed() < Duration::from_millis(100),
                    "wtype: нет подтверждения нажатия за 100 мс"
                );
                std::thread::sleep(Duration::from_micros(100));
            }
            anyhow::ensure!(
                child.try_wait()?.is_none(),
                "wtype: процесс завершился до начала движения"
            );
            Ok(())
        })();
        if let Err(e) = ready {
            let _ = Self::release(child);
            return Err(e);
        }
        Ok(child)
    }

    // All held keys share a keymap, including diagonals in AHK Send strings.
    fn replace_keys(g: &mut Inner, keys: Vec<String>) -> Result<()> {
        if g.keys == keys {
            return Ok(());
        }
        g.keys.clear();
        if let Some(old) = g.held.take() {
            Self::release(old)?;
        }
        if !keys.is_empty() {
            let names = keys.iter().map(String::as_str).collect::<Vec<_>>();
            g.held = Some(Self::start_hold(Self::hold_command(&names))?);
            g.keys = keys;
        }
        Ok(())
    }

    fn change_keys(&self, changes: &[(String, bool)]) {
        let mut g = self.inner.lock().unwrap();
        let keys = changed_keys(g.keys.clone(), changes);
        if let Err(e) = Self::replace_keys(&mut g, keys) {
            g.error = Some(format!("wtype: {e}"));
        }
    }

    pub fn with_chord(&self, keys: &[&str], action: impl FnOnce() -> Result<()>) -> Result<()> {
        let previous = self.inner.lock().unwrap().keys.clone();
        let changes = keys.iter().map(|k| (key_name(k), true)).collect::<Vec<_>>();
        self.change_keys(&changes);
        self.check()?;
        let result = action();
        let status = self.check();
        Self::replace_keys(
            &mut self.inner.lock().unwrap(),
            if result.is_ok() && status.is_ok() {
                previous
            } else {
                vec![]
            },
        )?;
        status?;
        result
    }

    pub fn walking(&self) -> bool {
        self.inner
            .lock()
            .unwrap()
            .keys
            .iter()
            .any(|k| matches!(k.as_str(), "w" | "a" | "s" | "d"))
    }

    pub fn key_down(&self, raw_key: &str) {
        self.change_keys(&[(key_name(raw_key), true)]);
    }

    pub fn key_up(&self, raw_key: &str) {
        self.change_keys(&[(key_name(raw_key), false)]);
    }

    pub fn key_press(&self, raw_key: &str) {
        let key = key_name(raw_key);
        // Don't block the mutex while wtype runs, but keep ordering by doing it
        // under the lock: scripts rely on key order.
        let mut g = self.inner.lock().unwrap();
        if !Self::run_wtype(&[
            "-P".into(),
            key.clone(),
            "-s".into(),
            "35".into(),
            "-p".into(),
            key.clone(),
        ]) {
            g.error = Some(format!("wtype: не удалось нажать {key}"));
        }
    }

    pub fn release_all(&self) {
        let mut g = self.inner.lock().unwrap();
        if let Err(e) = Self::replace_keys(&mut g, vec![]) {
            g.error = Some(format!("wtype: {e}"));
        }
        if let Some(m) = g.mouse.as_mut() {
            for b in ["left", "right", "middle"] {
                m.button_event(b, false);
            }
        }
    }

    /// Parse and execute an AHK Send string, e.g. `"{w down}{e 2}"` or
    /// `"{Click 120 340 0}"`.
    pub fn send_string(&self, s: &str) {
        let mut rest = s;
        while !rest.is_empty() {
            if let Some((changes, tail)) = movement_prefix(rest) {
                self.change_keys(&changes);
                rest = tail;
            } else if let Some(tail) = rest.strip_prefix('{') {
                if let Some((token, next)) = tail.split_once('}') {
                    self.send_token(token);
                    rest = next;
                } else {
                    rest = tail;
                }
            } else if let Some(tail) = rest.strip_prefix('}') {
                rest = tail;
            } else {
                let end = rest.find(['{', '}']).unwrap_or(rest.len());
                self.send_plain(&rest[..end]);
                rest = &rest[end..];
            }
        }
    }

    fn send_plain(&self, text: &str) {
        let _g = self.inner.lock().unwrap();
        // Use wtype's text typing for non-brace literal text.
        Self::run_wtype(&["--".into(), text.to_string()]);
    }

    fn send_token(&self, token: &str) {
        let parts: Vec<&str> = token.split_whitespace().collect();
        if parts.is_empty() {
            return;
        }
        let name = parts[0];
        let lname = name.to_ascii_lowercase();
        match lname.as_str() {
            "blind" | "raw" => return,
            "click" => {
                // {Click [x y [button-or-count]]}
                let nums: Vec<f64> = parts[1..].iter().filter_map(|p| p.parse().ok()).collect();
                let btn = parts
                    .iter()
                    .find_map(|p| match p.to_ascii_lowercase().as_str() {
                        "right" | "r" => Some("right"),
                        "middle" | "m" => Some("middle"),
                        _ => None,
                    })
                    .unwrap_or("left");
                if nums.len() >= 2 {
                    self.move_to(nums[0], nums[1]);
                }
                let count = nums
                    .get(if nums.len() >= 2 { 2 } else { 0 })
                    .copied()
                    .unwrap_or(1.) as u32;
                for _ in 0..count {
                    self.mouse_down(btn);
                    std::thread::sleep(Duration::from_millis(20));
                    self.mouse_up(btn);
                }
                return;
            }
            "wheelup" | "wheeldown" | "wheell" | "wheelr" => {
                let n = parts
                    .get(1)
                    .and_then(|p| p.parse::<i32>().ok())
                    .unwrap_or(1);
                let dir = &lname[5..];
                self.wheel(dir, n);
                return;
            }
            _ => {}
        }
        // Mouse buttons
        let mbtn = match lname.as_str() {
            "lbutton" | "left" => Some("left"),
            "rbutton" | "right" => Some("right"),
            "mbutton" | "middle" => Some("middle"),
            _ => None,
        };
        if let Some(btn) = mbtn {
            match parts.get(1).map(|s| s.to_ascii_lowercase()) {
                Some(ref d) if d == "down" => self.mouse_down(btn),
                Some(ref u) if u == "up" => self.mouse_up(btn),
                _ => {
                    let n = parts
                        .get(1)
                        .and_then(|p| p.parse::<u32>().ok())
                        .unwrap_or(1)
                        .max(1);
                    for _ in 0..n {
                        self.mouse_down(btn);
                        self.mouse_up(btn);
                    }
                }
            }
            return;
        }
        // Keyboard: {key}, {key n}, {key down}, {key up}
        match parts.get(1).map(|s| s.to_ascii_lowercase()) {
            Some(ref d) if d == "down" => {
                self.key_down(name);
                return;
            }
            Some(ref u) if u == "up" => {
                self.key_up(name);
                return;
            }
            _ => {}
        }
        let repeats: u32 = parts
            .get(1)
            .and_then(|p| p.parse::<u32>().ok())
            .or_else(|| {
                // AHK allows {key 2} where the count may be attached as a separate token;
                // also tolerate `{WheelUp}` handled above.
                None
            })
            .unwrap_or(1)
            .max(1);
        for _ in 0..repeats {
            self.key_press(name);
        }
    }

    pub fn move_to(&self, x: f64, y: f64) {
        let mut g = self.inner.lock().unwrap();
        if let Some(m) = Self::ensure_mouse(&mut g) {
            m.move_abs(x, y);
        }
    }

    pub fn move_to_smooth(&self, x: f64, y: f64, speed: f64) {
        if speed <= 0.0 {
            self.move_to(x, y);
            return;
        }
        let start = {
            let g = self.inner.lock().unwrap();
            g.mouse.as_ref().map(|m| (m.pos_x, m.pos_y))
        };
        let Some((sx, sy)) = start else {
            self.move_to(x, y);
            return;
        };
        let steps = 8;
        let delay_ms = (speed.min(100.0) / 100.0 * 12.0).max(1.0);
        for i in 1..=steps {
            let t = i as f64 / steps as f64;
            self.move_to(sx + (x - sx) * t, sy + (y - sy) * t);
            std::thread::sleep(Duration::from_millis(delay_ms as u64));
        }
    }

    pub fn move_rel(&self, dx: f64, dy: f64) {
        let mut g = self.inner.lock().unwrap();
        if g.mouse.is_none() {
            let _ = Self::ensure_mouse(&mut g);
        }
        if let Some(m) = g.mouse.as_mut() {
            let nx = m.pos_x + dx;
            let ny = m.pos_y + dy;
            m.move_abs(nx, ny);
        }
    }

    pub fn mouse_pos(&self) -> (f64, f64) {
        let g = self.inner.lock().unwrap();
        g.mouse
            .as_ref()
            .map(|m| (m.pos_x, m.pos_y))
            .unwrap_or((0.0, 0.0))
    }

    pub fn mouse_down(&self, button: &str) {
        let mut g = self.inner.lock().unwrap();
        if let Some(m) = Self::ensure_mouse(&mut g) {
            m.button_event(button, true);
        }
    }

    pub fn mouse_up(&self, button: &str) {
        let mut g = self.inner.lock().unwrap();
        if let Some(m) = Self::ensure_mouse(&mut g) {
            m.button_event(button, false);
        }
    }

    pub fn click_at(&self, x: f64, y: f64, button: &str) {
        self.move_to(x, y);
        std::thread::sleep(Duration::from_millis(30));
        self.mouse_down(button);
        std::thread::sleep(Duration::from_millis(25));
        self.mouse_up(button);
    }

    pub fn click(&self, button: &str) {
        self.mouse_down(button);
        std::thread::sleep(Duration::from_millis(25));
        self.mouse_up(button);
    }

    pub fn wheel(&self, direction: &str, n: i32) {
        let mut g = self.inner.lock().unwrap();
        if let Some(m) = Self::ensure_mouse(&mut g) {
            let axis = if matches!(direction, "l" | "r") { 6 } else { 8 };
            let sign = if matches!(direction, "down" | "l") {
                -1
            } else {
                1
            };
            m.sync_send(vec![udev_event(2, axis, sign * n.max(0))]);
        }
    }
}

impl Default for Input {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hold_waits_for_stdin_and_releases() {
        let mut cmd = Command::new("sh");
        cmd.args([
            "-c",
            "sleep 0.02; dd bs=1 count=1 status=none >/dev/null; cat >/dev/null",
        ])
        .stdin(Stdio::piped());
        let start = std::time::Instant::now();
        let child = Input::start_hold(cmd).unwrap();
        assert!(start.elapsed() >= Duration::from_millis(20));
        Input::release(child).unwrap();
    }

    #[test]
    #[ignore = "requires a Wayland session with virtual-keyboard; sends no keys"]
    fn wtype_empty_chord() {
        let child = Input::start_hold(Input::hold_command(&[])).unwrap();
        Input::release(child).unwrap();
    }

    #[test]
    fn pattern_diagonal_and_jump() {
        let (changes, rest) =
            movement_prefix("{sc01e up}{sc011 down}{sc020 down}{space down}{sc034 2}").unwrap();
        let keys = changed_keys(vec!["a".into()], &changes);
        assert_eq!(keys, ["w", "d", "space"]);
        assert_eq!(rest, "{sc034 2}");
        let (changes, rest) = movement_prefix("{space up}{d up}{w down}{LButton down}").unwrap();
        assert_eq!(changed_keys(keys, &changes), ["w"]);
        assert_eq!(rest, "{LButton down}");
    }

    #[test]
    fn diagonal_uses_one_keyboard_and_releases_both_keys() {
        let cmd = Input::hold_command(&["sc011", "sc020"]);
        assert_eq!(
            cmd.get_args().collect::<Vec<_>>(),
            ["-P", "w", "-P", "d", "-", "-p", "d", "-p", "w"]
        );
    }

    #[test]
    fn hold_finishes_via_eof() {
        let child = Command::new("sh")
            .args(["-c", "if read line; then exit 1; fi"])
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        Input::release(child).unwrap();
    }
    #[test]
    fn key_mapping() {
        assert_eq!(key_name("sc011"), "w");
        assert_eq!(key_name("sc01e"), "a");
        assert_eq!(key_name("sc149"), "Prior");
        assert_eq!(key_name("F1"), "F1");
        assert_eq!(key_name("enter"), "Return");
    }
}
