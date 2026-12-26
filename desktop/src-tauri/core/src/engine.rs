//! Existing AMDL CLI/metadata helper pair. Separate from signed Studio updates.
use super::{App, Result, bad, lock, process, profile, string, unavailable, updates};
use serde_json::{Value, json};
use std::{
    fs,
    io::Read,
    path::{Component, Path, PathBuf},
    sync::Arc,
    time::Duration,
};

const UPSTREAM: &str = "https://github.com/zhaarey/apple-music-downloader";

#[derive(Default)]
pub struct Engine {
    loaded: PathBuf,
    current: String,
    latest: String,
    phase: &'static str,
    message: String,
}
impl Engine {
    fn available(&self) -> bool {
        matches!((updates::stable(&self.current),updates::stable(&self.latest)),(Ok(a),Ok(b)) if b>a)
    }
    fn json(&self) -> Value {
        json!({"current":self.current,"latest":self.latest,"phase":if self.phase.is_empty(){"idle"}else{self.phase},
               "message":self.message,"available":self.available()})
    }
}

pub fn executable(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}{}", std::env::consts::EXE_SUFFIX))
}
fn valid_pair(dir: &Path) -> bool {
    executable(dir, "amdl").is_file() && executable(dir, "amdl-catalog").is_file()
}
fn official_tag() -> Result<String> {
    let endpoint = "https://api.github.com/repos/zhaarey/apple-music-downloader/releases/latest";
    let mut data = Vec::new();
    reqwest::blocking::Client::builder()
        .https_only(true)
        .user_agent("AMDL-Studio")
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| unavailable("无法初始化引擎更新检查。"))?
        .get(endpoint)
        .timeout(Duration::from_secs(15))
        .send()
        .and_then(|r| r.error_for_status())
        .map_err(|_| unavailable("无法查询引擎的 GitHub 正式版。"))?
        .take(1024 * 1024)
        .read_to_end(&mut data)?;
    let entry: Value = serde_json::from_slice(&data)?;
    let tag = string(&entry, "tag_name");
    if entry["draft"] != false || entry["prerelease"] != false || !tag.starts_with('v') {
        return Err(bad("引擎标签不是正式版。"));
    }
    updates::stable(tag)?;
    Ok(tag.into())
}
impl App {
    fn bundle(&self) -> PathBuf {
        let root = self.profile.dir.join("engine");
        if let Ok(name) = fs::read_to_string(root.join("current.txt")) {
            let name = Path::new(name.trim());
            if matches!(name.components().next(), Some(Component::Normal(_)))
                && name.components().count() == 1
            {
                let selected = root.join(name);
                if valid_pair(&selected)
                    && profile::canonical(&selected).is_ok_and(|p| p.parent() == Some(&root))
                {
                    return selected;
                }
            }
        }
        #[cfg(unix)]
        if let Ok(p) = profile::canonical(&root.join("current"))
            && p.parent() == Some(&root)
            && valid_pair(&p)
        {
            return p;
        }
        self.resources.join("bin")
    }
    pub fn engine_bin(&self, name: &str) -> PathBuf {
        executable(&self.bundle(), name)
    }
    fn probe(&self, dir: &Path, program: &str, arg: &str) -> Result<String> {
        let mut cmd = process::command(executable(dir, program));
        cmd.arg(arg).current_dir(dir);
        Ok(
            String::from_utf8_lossy(&process::capture(&mut cmd, vec![], 5, 4096, &self.control)?)
                .trim()
                .to_owned(),
        )
    }
    pub fn engine_status(&self) -> Value {
        let dir = self.bundle();
        let mut s = lock(&self.engine);
        if s.loaded != dir {
            let response = self.probe(&dir, "amdl", "--version").unwrap_or_default();
            s.current = response
                .strip_prefix("amdl ")
                .and_then(|v| v.split_whitespace().next())
                .filter(|t| updates::stable(t).is_ok())
                .unwrap_or_default()
                .into();
            s.loaded = dir;
        }
        s.json()
    }
    pub fn engine_update(self: &Arc<Self>, input: &Value) -> Result<Value> {
        let install = match string(input, "action") {
            "check" => false,
            "install" => true,
            _ => return Err(bad("未知的更新操作。")),
        };
        self.engine_status();
        let mut state = lock(&self.engine);
        if matches!(state.phase, "checking" | "installing") {
            return Ok(state.json());
        }
        let requested = string(input, "version").to_owned();
        if install {
            if state.latest != requested || !state.available() {
                return Err(bad("请先检查更新并选择可用版本。"));
            }
            state.phase = "installing";
            state.message = format!("正在构建引擎 {requested}，当前版本仍可用…");
        } else {
            state.latest.clear();
            state.phase = "checking";
            state.message = "正在检查引擎正式版…".into();
        }
        let snapshot = state.json();
        drop(state);
        self.spawn(move |app| {
            let outcome = official_tag().and_then(|tag| {
                let available = {
                    let mut s = lock(&app.engine);
                    s.latest.clone_from(&tag);
                    if s.current.is_empty() {
                        return Err(bad("未能识别当前 AMDL 引擎版本。"));
                    }
                    s.available()
                };
                if install {
                    if !available || requested != tag {
                        return Err(bad("可用版本已变化，请重新检查。"));
                    }
                    app.upgrade_engine(&tag)?;
                    app.engine_status();
                    Ok(format!("已安装 {tag}，后续任务将使用新版本。"))
                } else if available {
                    Ok(format!("发现引擎新版本 {tag}。"))
                } else {
                    Ok("引擎已是最新正式版。".to_owned())
                }
            });
            let mut s = lock(&app.engine);
            (s.phase, s.message) = match outcome {
                Ok(msg) => ("done", msg),
                Err(e) => ("error", e.to_string()),
            };
        });
        Ok(snapshot)
    }

    // Explicit, user-requested upgrades only. An update never replaces an active process.
    fn upgrade_engine(&self, tag: &str) -> Result<()> {
        let root = self.profile.dir.join("engine");
        fs::create_dir_all(&root)?;
        let temp = tempfile::Builder::new()
            .prefix("build-")
            .tempdir_in(&root)?;
        let src = temp.path().join("src");
        let output = temp.path().join("bundle");
        fs::create_dir(&src)?;
        fs::create_dir(&output)?;
        let git = |args: &[&str]| -> Result<String> {
            let mut cmd = process::command("git");
            cmd.current_dir(&src)
                .args(args)
                .env("GIT_TERMINAL_PROMPT", "0")
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env(
                    "GIT_CONFIG_GLOBAL",
                    if cfg!(windows) { "NUL" } else { "/dev/null" },
                );
            let out = process::capture(&mut cmd, vec![], 110, 8192, &self.control)
                .map_err(|_| bad("无法准备引擎源码。请检查 Git、网络和当前版本兼容性。"))?;
            Ok(String::from_utf8_lossy(&out).trim().into())
        };
        git(&["init", "-q"])?;
        git(&[
            "fetch",
            "-q",
            "--depth=1",
            &format!("{UPSTREAM}.git"),
            &format!("refs/tags/{tag}"),
        ])?;
        git(&["checkout", "-q", "--detach", "FETCH_HEAD"])?;
        let commit = git(&["rev-parse", "--verify", "HEAD"])?;
        if commit.len() != 40 || !commit.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(bad("无法确认引擎版本。"));
        }
        git(&[
            "apply",
            &self
                .resources
                .join("amdl-track-events.patch")
                .to_string_lossy(),
        ])?;
        let tools = src.join("cmd/amdl-web-catalog");
        fs::create_dir_all(&tools)?;
        for name in ["catalog.go", "catalog_plan.go"] {
            fs::copy(self.resources.join(name), tools.join(name))?;
        }
        for (name, pkg) in [("amdl", "."), ("amdl-catalog", "./cmd/amdl-web-catalog")] {
            let mut cmd =
                process::command(std::env::var_os("AMDL_GO").unwrap_or_else(|| "go".into()));
            let cache = self.profile.dir.join("cache");
            cmd.current_dir(&src)
                .env("CGO_ENABLED", "0")
                .env("GOWORK", "off")
                .env("GOTOOLCHAIN", "local")
                .env("GOFLAGS", "")
                .env("GOCACHE", cache.join("go-build"))
                .env("GOMODCACHE", cache.join("go-mod"))
                .args(["build", "-mod=readonly", "-trimpath", "-buildvcs=false"]);
            if name == "amdl" {
                cmd.arg("-ldflags").arg(format!("-X amdl/internal/version.Version={tag} -X amdl/internal/version.Commit={commit}"));
            }
            cmd.arg("-o").arg(executable(&output, name)).arg(pkg);
            process::capture(&mut cmd, vec![], 600, 4096, &self.control)
                .map_err(|_| bad("引擎构建失败，请检查 Go 工具链。当前版本未变更。"))?;
        }
        let version = self.probe(&output, "amdl", "--version")?;
        if version.split_whitespace().take(2).ne(["amdl", tag])
            || self.probe(&output, "amdl-catalog", "--self-test")? != "amdl-web-catalog ok"
        {
            return Err(bad("引擎自检失败。当前版本未变更。"));
        }
        let name = format!("{tag}-{}-{}", &commit[..12], &super::token()?[..10]);
        let dest = root.join(&name);
        fs::rename(&output, &dest)?;
        if let Err(e) = profile::save_bytes(&root.join("current.txt"), name.as_bytes()) {
            let _ = fs::remove_dir_all(dest);
            return Err(e.into());
        }
        Ok(())
    }
}
