//! Screen capture through xdg-desktop-portal ScreenCast + PipeWire.
//!
//! A portal session is opened on a background Tokio runtime; the PipeWire
//! remote fd is handed to `gst-launch-1.0` (pipewiresrc -> raw RGBA -> stdout),
//! and a reader thread keeps the latest frame in memory.

use anyhow::{anyhow, Context, Result};
use ashpd::desktop::screencast::{
    CursorMode, Screencast, SelectSourcesOptions, SourceType, StartCastOptions,
};
use std::io::Read;
use std::os::fd::AsRawFd;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

// ashpd caches the session bus connection across callers. Its executor must
// outlive both the shortcut listener and every individual capture session.
pub fn portal_runtime() -> Result<&'static tokio::runtime::Runtime> {
    static RT: std::sync::OnceLock<std::io::Result<tokio::runtime::Runtime>> =
        std::sync::OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
    })
    .as_ref()
    .map_err(|e| anyhow!("Portal runtime: {e}"))
}

pub fn check_portals() -> Result<()> {
    let rt = portal_runtime()?;
    rt.block_on(async {
        match tokio::time::timeout(
            Duration::from_secs(5),
            ashpd::desktop::global_shortcuts::GlobalShortcuts::new(),
        )
        .await
        {
            Ok(Ok(_)) => println!("GlobalShortcuts: OK"),
            _ => println!(
                "GlobalShortcuts: недоступен, используйте кнопки или --start/--pause/--stop"
            ),
        }
    });
    for i in 1..=2 {
        rt.block_on(async {
            tokio::time::timeout(Duration::from_secs(5), async {
                let proxy = Screencast::new().await?;
                let session = proxy.create_session(Default::default()).await?;
                session.close().await?;
                Ok::<_, anyhow::Error>(())
            })
            .await
            .context("ScreenCast: D-Bus не ответил за 5 с")?
        })?;
        println!("ScreenCast: CreateSession + Close #{i} OK");
    }
    Ok(())
}

#[derive(Clone)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
    pub seq: u64,
    pub captured_at: Instant,
}

#[derive(Default)]
pub struct CaptureState {
    pub frame: Option<Arc<Frame>>,
    pub status: String,
    pub error: Option<String>,
    pub starting: bool,
}

pub struct Capture {
    lifetime: Arc<()>,
    state: Arc<Mutex<CaptureState>>,
    worker: Option<std::thread::JoinHandle<()>>,
}
impl Drop for Capture {
    fn drop(&mut self) {
        self.lifetime = Arc::new(());
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl Capture {
    pub fn new() -> Self {
        Self {
            worker: None,
            lifetime: Arc::new(()),
            state: Arc::new(Mutex::new(CaptureState {
                status: "not started".into(),
                ..Default::default()
            })),
        }
    }

    pub fn state(&self) -> Arc<Mutex<CaptureState>> {
        self.state.clone()
    }

    pub fn status(&self) -> String {
        self.state.lock().unwrap().status.clone()
    }

    pub fn frame(&self) -> Option<Arc<Frame>> {
        self.state.lock().unwrap().frame.clone()
    }

    /// Start a portal capture session. The portal may show a chooser dialog
    /// the first time; the user selects the monitor with the game.
    pub fn start(&mut self) {
        {
            let mut st = self.state.lock().unwrap();
            if st.starting || st.frame.is_some() {
                return;
            }
            st.starting = true;
            st.status = "requesting screen capture (confirm the portal dialog)…".into();
            st.error = None;
        }
        let state = self.state.clone();
        let lifetime = Arc::downgrade(&self.lifetime);
        self.worker = Some(std::thread::spawn(move || {
            match run_capture(state.clone(), lifetime) {
                Ok(()) => {}
                Err(e) => {
                    let mut st = state.lock().unwrap();
                    st.starting = false;
                    st.frame = None;
                    st.error = Some(format!("{e:#}"));
                    st.status = format!("capture failed: {e:#}");
                }
            }
        }));
    }

    pub fn wait_first_frame(&self, timeout: Duration) -> Option<Arc<Frame>> {
        let start = Instant::now();
        while start.elapsed() < timeout {
            if let Some(f) = self.frame() {
                return Some(f);
            }
            if self.state.lock().unwrap().error.is_some() {
                return None;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        None
    }
}

impl Default for Capture {
    fn default() -> Self {
        Self::new()
    }
}

async fn open_portal() -> Result<(
    u32,
    u32,
    u32,
    std::os::fd::OwnedFd,
    ashpd::desktop::Session<Screencast>,
)> {
    let proxy = Screencast::new()
        .await
        .context("connect to xdg-desktop-portal ScreenCast")?;
    let session = proxy
        .create_session(Default::default())
        .await
        .context("CreateSession")?;
    proxy
        .select_sources(
            &session,
            SelectSourcesOptions::default()
                .set_sources(SourceType::MONITOR)
                .set_cursor_mode(CursorMode::HIDDEN),
        )
        .await
        .context("SelectSources")?
        .response()
        .context("SelectSources response")?;
    let streams = proxy
        .start(&session, None, StartCastOptions::default())
        .await
        .context("Start")?
        .response()
        .context("Start response (capture cancelled?)")?;
    let stream = streams
        .streams()
        .first()
        .ok_or_else(|| anyhow!("portal returned no screen cast streams"))?;
    let (w, h) = stream
        .size()
        .ok_or_else(|| anyhow!("portal stream has no size"))?;
    if w <= 0 || h <= 0 {
        return Err(anyhow!("portal stream has invalid size {w}x{h}"));
    }
    let node = stream.pipe_wire_node_id();
    let fd = proxy
        .open_pipe_wire_remote(&session, Default::default())
        .await
        .context("OpenPipeWireRemote")?;
    Ok((node, w as u32, h as u32, fd, session))
}

fn run_capture(state: Arc<Mutex<CaptureState>>, lifetime: std::sync::Weak<()>) -> Result<()> {
    let rt = portal_runtime()?;
    let (node, width, height, fd, session) = rt.block_on(async {
        tokio::select!{
            r=open_portal()=>r,
            _=async {while lifetime.strong_count()>0 {tokio::time::sleep(Duration::from_millis(100)).await}}=>Err(anyhow!("ScreenCast отменён")),
        }
    })?;
    {
        let mut st = state.lock().unwrap();
        st.status = format!("starting pipewire stream {width}x{height}…");
    }
    let frame_size = width as usize * height as usize * 4;
    let mut cmd = Command::new("gst-launch-1.0");
    cmd.args([
        "-q",
        "pipewiresrc",
        "fd=3",
        &format!("path={node}"),
        "do-timestamp=true",
        "!",
        "videoconvert",
        "!",
        "videoscale",
        "!",
        &format!("video/x-raw,format=RGBA,width={width},height={height}"),
        "!",
        "fdsink",
        "fd=1",
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
    let raw_fd = fd.as_raw_fd();
    unsafe {
        cmd.pre_exec(move || {
            // dup2 clears CLOEXEC on the new descriptor.
            if libc::dup2(raw_fd, 3) < 0 || libc::fcntl(3, libc::F_SETFD, 0) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let mut child = cmd
        .spawn()
        .context("spawn gst-launch-1.0 (install gstreamer + gst-plugin-pipewire)")?;
    drop(fd);
    let stderr = child.stderr.take().unwrap();
    let errors = std::thread::spawn(move || {
        let mut output = Vec::new();
        let _ = stderr.take(8192).read_to_end(&mut output);
        String::from_utf8_lossy(&output).trim().to_owned()
    });
    let mut stdout = child.stdout.take().unwrap();
    let result = (|| -> Result<()> {
        let mut seq = 0;
        let mut poll = libc::pollfd {
            fd: stdout.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        loop {
            let mut data = vec![0; frame_size];
            let mut rest = &mut data[..];
            while !rest.is_empty() {
                if lifetime.upgrade().is_none() {
                    return Ok(());
                }
                let ready = unsafe { libc::poll(&mut poll, 1, 100) };
                if ready < 0 {
                    return Err(std::io::Error::last_os_error().into());
                }
                if ready == 0 {
                    continue;
                }
                let n = stdout.read(rest)?;
                if n == 0 {
                    anyhow::bail!("capture stream ended");
                }
                rest = &mut rest[n..];
            }
            seq += 1;
            let mut st = state.lock().unwrap();
            st.frame = Some(Arc::new(Frame {
                width,
                height,
                data,
                seq,
                captured_at: Instant::now(),
            }));
            st.status = format!("capturing {width}x{height}");
            st.starting = false;
        }
    })();
    let _ = child.kill();
    let _ = child.wait();
    let _ =
        rt.block_on(async { tokio::time::timeout(Duration::from_secs(2), session.close()).await });
    let detail = errors.join().unwrap_or_default();
    if detail.is_empty() {
        result
    } else {
        result.context(detail)
    }
}
