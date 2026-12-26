//! Local lifecycle of the existing bundled guest. Keep its profile volume locked
//! while switching sessions. The public web deployment has an independent lifecycle.
use super::{App, Control, Result, bad, conflict, engine::executable, lock, process, profile};
use flate2::read::GzDecoder;
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

const IMAGE: &str = "wrapper-data.img";
const OLD: &str = "wrapper-data.previous.img";
#[derive(Default, Clone)]
pub struct Status {
    pub online: bool,
    pub connecting: bool,
    pub regions: Vec<String>,
    pub message: &'static str,
}
struct Running {
    child: Child,
    console: TcpListener,
    monitor: TcpListener,
    started: Instant,
    healthy: Instant,
}
pub struct Device {
    app: PathBuf,
    dir: PathBuf,
    port: u16,
    pub endpoint: String,
    running: Option<Running>,
    state: Status,
}
fn local() -> io::Result<TcpListener> {
    TcpListener::bind(("127.0.0.1", 0))
}
fn qemu(resources: &Path) -> Option<PathBuf> {
    let bundled = resources.join("wrapper/qemu");
    let mut choices: Vec<_> = std::env::var_os("AMDL_QEMU")
        .map(PathBuf::from)
        .into_iter()
        .collect();
    for dir in ["bin", "", "usr/bin"] {
        choices.push(executable(&bundled.join(dir), "qemu-system-x86_64"));
    }
    if let Some(paths) = std::env::var_os("PATH") {
        choices.extend(std::env::split_paths(&paths).map(|p| executable(&p, "qemu-system-x86_64")));
    }
    if let Some(p) = std::env::var_os("ProgramFiles") {
        choices.push(PathBuf::from(p).join("qemu/qemu-system-x86_64.exe"));
    }
    choices.extend([
        "/opt/homebrew/bin/qemu-system-x86_64".into(),
        "/usr/local/bin/qemu-system-x86_64".into(),
    ]);
    choices
        .into_iter()
        .find(|p| p.is_absolute() && p.is_file())
        .map(|p| profile::normal(&p))
}
pub fn create_disk(resources: &Path, dir: &Path) -> Result<PathBuf> {
    let target = dir.join(IMAGE);
    let mut seed = GzDecoder::new(File::open(resources.join("wrapper/blank-data.img.gz"))?);
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    let mut buffer = vec![0u8; 65536];
    const SIZE: u64 = 128 << 20;
    for i in 0..(SIZE / (buffer.len() as u64)) {
        seed.read_exact(&mut buffer)?;
        if buffer.iter().any(|x| *x != 0) {
            temp.seek(SeekFrom::Start(i * (buffer.len() as u64)))?;
            temp.write_all(&buffer)?;
        }
    }
    if seed.read(&mut buffer)? != 0 {
        return Err(bad("会话模板长度无效。"));
    }
    temp.as_file().set_len(SIZE)?;
    temp.as_file().sync_all()?;
    temp.persist_noclobber(&target).map_err(|e| e.error)?;
    Ok(target)
}

pub fn runtime_command(resources: &Path, state: &Path, port: Option<u16>) -> Result<Command> {
    let app = profile::normal(resources);
    let program = qemu(&app).ok_or_else(|| bad("找不到 QEMU，请重新安装应用。"))?;
    let root = app.join("wrapper");
    let bundled = root.join("qemu");
    let mut cmd = process::command(&program);
    let mode = if port.is_some() { "serve" } else { "login" };
    cmd.current_dir(profile::normal(state))
        .args([
            "-machine",
            "pc,accel=tcg",
            "-cpu",
            "max",
            "-smp",
            "2",
            "-m",
            "512",
            "-kernel",
        ])
        .arg(root.join("vmlinuz"))
        .arg("-initrd")
        .arg(root.join("wrapper-initramfs.cpio.gz"))
        .arg("-append")
        .arg(format!("console=ttyS0 quiet rdinit=/init amdl_mode={mode}"))
        .args([
            "-nodefaults",
            "-display",
            "none",
            "-monitor",
            "none",
            "-no-reboot",
        ]);
    if program.starts_with(&bundled) {
        if cfg!(target_os = "linux") {
            let lib = bundled.join("usr/lib/x86_64-linux-gnu");
            cmd.arg("-L")
                .arg(bundled.join("usr/share/qemu"))
                .arg("-bios")
                .arg(bundled.join("usr/share/seabios/bios-256k.bin"))
                .env("LD_LIBRARY_PATH", &lib)
                .env("QEMU_MODULE_DIR", lib.join("qemu"));
        } else if bundled.join("share").is_dir() {
            cmd.arg("-L").arg(bundled.join("share"));
        }
    }
    let mut net = "user,id=amdl-net".to_owned();
    if let Some(port) = port {
        net.push_str(&format!(",hostfwd=tcp:127.0.0.1:{port}-:8080"));
    } else {
        cmd.args(["-serial", "stdio"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
    }
    // Keep the path relative so Windows also opens non-ASCII profile locations.
    let disk =
        json!({"driver":"raw","node-name":"amdl-disk","file":{"driver":"file","filename":IMAGE}});
    cmd.arg("-netdev")
        .arg(net)
        .args(["-device", "e1000,netdev=amdl-net,romfile=", "-blockdev"])
        .arg(disk.to_string())
        .args(["-device", "virtio-blk-pci,drive=amdl-disk"]);
    Ok(cmd)
}

fn channel(listener: &TcpListener) -> io::Result<TcpStream> {
    listener.set_nonblocking(true)?;
    let (connection, _) = listener.accept()?;
    connection.set_read_timeout(Some(Duration::from_millis(950)))?;
    connection.set_write_timeout(Some(Duration::from_millis(950)))?;
    Ok(connection)
}
fn quit_qemu(monitor: &TcpListener) -> io::Result<()> {
    let mut io = BufReader::new(channel(monitor)?);
    let mut line = String::new();
    io.read_line(&mut line)?;
    if !line.contains("\"QMP\"") {
        return Err(io::ErrorKind::InvalidData.into());
    }
    io.get_mut()
        .write_all(b"{\"execute\":\"qmp_capabilities\"}\n")?;
    for _ in 0..6 {
        line.clear();
        io.read_line(&mut line)?;
        if line.contains("\"return\"") {
            return io.get_mut().write_all(b"{\"execute\":\"quit\"}\n");
        }
    }
    Err(io::ErrorKind::InvalidData.into())
}
fn exited(child: &mut Child, within: u64) -> bool {
    let before = Instant::now();
    loop {
        if matches!(child.try_wait(), Ok(Some(_))) {
            return true;
        }
        if before.elapsed() >= Duration::from_secs(within) {
            return false;
        }
        thread::sleep(Duration::from_millis(80));
    }
}
impl Drop for Running {
    fn drop(&mut self) {
        if exited(&mut self.child, 0) {
            return;
        }
        if channel(&self.console)
            .and_then(|mut s| s.write_all(b"shutdown\n"))
            .is_ok()
            && exited(&mut self.child, 6)
        {
            return;
        }
        if quit_qemu(&self.monitor).is_ok() && exited(&mut self.child, 2) {
            return;
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Device {
    pub fn new(resources: &Path, dir: &Path) -> Result<Self> {
        let port = local()?.local_addr()?.port();
        let state = if qemu(resources).is_some() {
            Status {
                connecting: true,
                ..Status::default()
            }
        } else {
            Status {
                message: "找不到 QEMU，请重新安装 AMDL Studio。",
                ..Status::default()
            }
        };
        Ok(Self {
            app: resources.to_owned(),
            dir: dir.to_owned(),
            port,
            endpoint: format!("http://127.0.0.1:{port}"),
            running: None,
            state,
        })
    }
    pub fn status(&self) -> Status {
        self.state.clone()
    }
    pub fn stop(&mut self) {
        self.state = Status::default();
        drop(self.running.take());
    }
    fn start(&mut self) -> Result<()> {
        let image = self.dir.join(IMAGE);
        if !image.try_exists()? {
            create_disk(&self.app, &self.dir)?;
        }
        let mut cmd = runtime_command(&self.app, &self.dir, Some(self.port))?;
        let console = local()?;
        let monitor = local()?;
        for (arg, socket) in [("-serial", &console), ("-qmp", &monitor)] {
            cmd.arg(arg)
                .arg(format!("tcp:{},server=off", socket.local_addr()?));
        }
        let child = cmd.spawn()?;
        self.running = Some(Running {
            child,
            console,
            monitor,
            started: Instant::now(),
            healthy: Instant::now(),
        });
        self.state = Status {
            connecting: true,
            ..Status::default()
        };
        Ok(())
    }
    fn probe(&mut self) -> bool {
        let Some(run) = self.running.as_mut() else {
            return false;
        };
        let health = (|| -> Option<Vec<String>> {
            let client = reqwest::blocking::Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_millis(1350))
                .build()
                .ok()?;
            let res = client
                .get(format!("{}/status", self.endpoint))
                .send()
                .ok()?;
            if !res.status().is_success() {
                return None;
            }
            let data: Value = serde_json::from_reader(res.take(8192)).ok()?;
            if data["code"] != 0 {
                return None;
            }
            Some(
                data["data"]["regions"]
                    .as_array()?
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_ascii_lowercase)
                    .filter(|v| super::catalog::region(v))
                    .collect(),
            )
        })();
        let online = health.is_some();
        if online {
            run.healthy = Instant::now();
        }
        self.state = Status {
            online,
            connecting: !online && run.started.elapsed() < Duration::from_secs(45),
            regions: health.unwrap_or_default(),
            message: "",
        };
        online
    }
    pub fn poll(&mut self, control: &Control) {
        if control.stopped() {
            return;
        }
        if let Some(run) = &mut self.running
            && run.child.try_wait().ok().flatten().is_some()
        {
            self.stop();
        }
        if self.running.is_none() {
            if self.start().is_err() {
                self.state = Status {
                    message: "下载器启动失败，请检查组件和数据目录。",
                    ..Status::default()
                };
            }
            return;
        }
        if !self.probe()
            && self
                .running
                .as_ref()
                .is_some_and(|r| r.healthy.elapsed() > Duration::from_secs(75))
        {
            self.stop();
        }
    }
    fn apply(&mut self, image: &Path, signed_in: bool, control: &Control) -> Result<()> {
        self.stop();
        let target = self.dir.join(IMAGE);
        let old = self.dir.join(OLD);
        if !target.try_exists()? {
            create_disk(&self.app, &self.dir)?;
        }
        fs::rename(&target, &old)?;
        if fs::rename(image, &target).is_ok() && self.start().is_ok() {
            let before = Instant::now();
            while !control.stopped() && before.elapsed() < Duration::from_secs(45) {
                if self.probe() && self.state.regions.is_empty() != signed_in {
                    fs::remove_file(&old)?;
                    return Ok(());
                }
                thread::sleep(Duration::from_millis(600));
            }
        }
        self.stop();
        fs::rename(&old, &target).map_err(|_| conflict("原会话已保留，重启后再试。"))?;
        if !control.stopped() {
            let _ = self.start();
        }
        Err(conflict("登录状态未能切换，已保留原会话。"))
    }
}
pub fn recover(dir: &Path) -> Result<()> {
    let old = dir.join(OLD);
    if old.try_exists()? {
        fs::rename(old, dir.join(IMAGE))?;
    }
    Ok(())
}
impl App {
    pub fn switch_guest(&self, image: &Path, signed_in: bool) -> Result<()> {
        let started = Instant::now();
        let _lease = loop {
            if self.control.stopped() {
                return Err(conflict("应用正在退出。"));
            }
            if let Ok(guard) = self.work.try_lock() {
                break guard;
            }
            if !signed_in || started.elapsed() >= Duration::from_secs(180) {
                return Err(conflict("当前有任务正在运行，请等它结束后再切换登录状态。"));
            }
            thread::sleep(Duration::from_millis(150));
        };
        let result = lock(&self.guest).apply(image, signed_in, &self.control);
        self.control.wake();
        result
    }
}
