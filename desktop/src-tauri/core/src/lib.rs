//! AMDL Studio's local service. The Tauri process owns its lifetime.
//! No listening LAN interface, sidecar launcher or desktop control via stdout.
mod audio;
mod catalog;
mod database;
mod device;
mod engine;
mod http;
mod jobs;
mod login;
mod overwrite;
mod process;
mod profile;
pub mod updates;

use axum::http::StatusCode;
use profile::{Profile, normal};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::{
    fmt, fs,
    net::TcpListener,
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
        mpsc::Sender,
    },
    thread::{self, JoinHandle},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::sync::oneshot;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug)]
pub struct Error(StatusCode, String);
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.1)
    }
}
impl std::error::Error for Error {}
impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Self(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("文件或设备操作失败（{}）。", error.kind()),
        )
    }
}
impl From<rusqlite::Error> for Error {
    fn from(error: rusqlite::Error) -> Self {
        let code = error.sqlite_error_code();
        Self(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("无法读写本地数据库（{code:?}）。"),
        )
    }
}
impl From<serde_json::Error> for Error {
    fn from(_: serde_json::Error) -> Self {
        bad("无法读取 JSON 数据。")
    }
}
type Result<T> = std::result::Result<T, Error>;
fn bad(msg: &str) -> Error {
    Error(StatusCode::BAD_REQUEST, msg.into())
}
fn missing(msg: &str) -> Error {
    Error(StatusCode::NOT_FOUND, msg.into())
}
fn conflict(msg: &str) -> Error {
    Error(StatusCode::CONFLICT, msg.into())
}
fn unavailable(msg: &str) -> Error {
    Error(StatusCode::BAD_GATEWAY, msg.into())
}
fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}
fn token() -> Result<String> {
    let mut bytes = [0_u8; 32];
    getrandom::fill(&mut bytes).map_err(|_| bad("无法生成本地会话密钥。"))?;
    Ok(bytes.iter().map(|v| format!("{v:02x}")).collect())
}
fn string<'a>(input: &'a Value, name: &str) -> &'a str {
    input[name].as_str().unwrap_or_default()
}
fn valid_id(id: i64) -> bool {
    (1..100_000_000_000).contains(&id)
}
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

#[derive(Debug, PartialEq)]
pub enum DesktopEvent {
    PickDownloads,
    PickUserdata,
    OpenUserdata(PathBuf),
    OpenDownloads(PathBuf),
    OpenSource(String),
    SourcePane(Value),
}

/// All tasks share cancellation. Waiting workers are woken on exit and on new jobs.
#[derive(Default)]
struct Control {
    stopped: AtomicBool,
    pending: Mutex<bool>,
    changed: Condvar,
}
impl Control {
    fn stopped(&self) -> bool {
        self.stopped.load(Ordering::Acquire)
    }
    fn wake(&self) {
        *lock(&self.pending) = true;
        self.changed.notify_all();
    }
    fn stop(&self) {
        self.stopped.store(true, Ordering::Release);
        self.wake();
    }
    fn wait_for_exit(&self, delay: Duration) {
        let _wait = self
            .changed
            .wait_timeout_while(lock(&self.pending), delay, |_| !self.stopped());
    }
    fn wait(&self, delay: Duration) {
        let (mut pending, _) = self
            .changed
            .wait_timeout_while(lock(&self.pending), delay, |pending| {
                !*pending && !self.stopped()
            })
            .unwrap_or_else(|poison| poison.into_inner());
        *pending = false;
    }
}

struct App {
    resources: PathBuf,
    profile: Profile,
    db: Mutex<Connection>,
    events: Sender<DesktopEvent>,
    key: String,
    host: String,
    engine: Mutex<engine::Engine>,
    guest: Mutex<device::Device>,
    login: Mutex<login::Login>,
    work: Mutex<()>,
    offers: Mutex<jobs::Offers>,
    audio: audio::Audio,
    updates: updates::Updater,
    control: Arc<Control>,
    tasks: Mutex<Vec<JoinHandle<()>>>,
}

impl App {
    fn spawn(self: &Arc<Self>, task: impl FnOnce(Arc<Self>) + Send + 'static) {
        let mut tasks = lock(&self.tasks);
        tasks.retain(|task| !task.is_finished());
        if !self.control.stopped() {
            let state = Arc::clone(self);
            tasks.push(thread::spawn(move || task(state)));
        }
    }
    fn emit(&self, event: DesktopEvent) -> Result<()> {
        self.events
            .send(event)
            .map_err(|_| conflict("窗口已关闭。"))
    }
    fn status(&self) -> Result<Value> {
        let (dir, format) = database::defaults(&lock(&self.db))?;
        let guest = lock(&self.guest).status();
        let engine = self.engine_bin("amdl").is_file();
        Ok(json!({
            "desktop":true,"studio_version":VERSION,"studio_pending":self.updates.snapshot()["pending"],"directory":dir,
            "default_directory":"","download_format":format,"nas":false,
            "storage":profile::writable(Path::new(&dir)),"engine":engine,
            "wrapper":guest.online,"regions":guest.regions,
            "wrapper_connecting":guest.connecting,"wrapper_setup":guest.message,
            "userdata":self.profile.status()?,"log_directory":self.profile.dir.join("logs"),
        }))
    }
}

pub struct Studio {
    app: Arc<App>,
    shutdown: Mutex<Option<(oneshot::Sender<()>, JoinHandle<()>)>>,
}
impl Studio {
    pub fn launch(resources: PathBuf, home: PathBuf, events: Sender<DesktopEvent>) -> Result<Self> {
        Self::start(resources, home, events, true)
    }
    fn start(
        resources: PathBuf,
        home: PathBuf,
        events: Sender<DesktopEvent>,
        background: bool,
    ) -> Result<Self> {
        let resources = normal(&resources);
        if !resources.join("static/index.html").is_file() {
            return Err(bad("找不到 AMDL Studio 的界面资源。"));
        }
        let profile = Profile::open(&home)?;
        let path = profile.dir.join("config.yaml");
        if !path.try_exists()? {
            profile::save_bytes(&path, &fs::read(resources.join("config.default.yaml"))?)?;
        }
        let database = database::open(&profile.dir)?;
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        listener.set_nonblocking(true)?;
        let host = listener.local_addr()?.to_string();
        let control = Arc::new(Control::default());
        let app = Arc::new(App {
            guest: Mutex::new(device::Device::new(&resources, &profile.dir)?),
            engine: Mutex::default(),
            login: Mutex::default(),
            offers: Mutex::default(),
            audio: audio::Audio::new(&resources, &profile.dir),
            updates: updates::Updater::new(&profile.home, control.clone(), background),
            work: Mutex::new(()),
            db: Mutex::new(database),
            profile,
            resources,
            events,
            host,
            key: token()?,
            control,
            tasks: Mutex::default(),
        });
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let (stop, rx) = oneshot::channel();
        let state = app.clone();
        let server = thread::Builder::new()
            .name("studio-local".into())
            .spawn(move || {
                runtime.block_on(http::serve(state, listener, rx));
                runtime.shutdown_timeout(Duration::from_secs(2));
            })?;
        let studio = Self {
            app: app.clone(),
            shutdown: Mutex::new(Some((stop, server))),
        };
        app.profile.log(concat!(
            "AMDL Studio Rust ",
            env!("CARGO_PKG_VERSION"),
            " started"
        ));
        if background {
            app.spawn(|app| app.worker());
            app.spawn(|app| app.updates.automatic());
        }
        Ok(studio)
    }

    pub fn start_url(&self) -> String {
        format!(
            "http://{}/desktop/start?key={}",
            self.app.host, self.app.key
        )
    }

    /// Interactive app exits may install a verified update. Startup failures must never install.
    pub fn close(&self, normal_exit: bool) {
        let Some((stop, server)) = lock(&self.shutdown).take() else {
            return;
        };
        self.app.control.stop();
        let _ = stop.send(());
        let _ = server.join();
        let tasks = std::mem::take(&mut *lock(&self.app.tasks));
        for task in tasks {
            let _ = task.join();
        }
        lock(&self.app.guest).stop();
        self.app.profile.log("AMDL Studio stopped");
        if normal_exit && let Err(e) = self.app.updates.install_on_exit() {
            self.app.profile.log(&format!("更新未安装，{e}"));
        }
    }
}
impl Drop for Studio {
    fn drop(&mut self) {
        self.close(false);
    }
}

#[cfg(test)]
mod tests;
