//! GitHub Releases, using Tauri v2's signed NSIS artifact format. No credentials.
use super::{App, Control, Result, VERSION, bad, conflict, lock, profile::save_bytes, unavailable};
use base64::{Engine, engine::general_purpose::STANDARD};
use minisign_verify::{PublicKey, Signature};
use reqwest::{Client, Response};
use semver::Version;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tempfile::NamedTempFile;

const SOURCE: &str = "https://api.github.com/repos/CodeWeaver13/amdl/releases/latest";
const RELEASES: &str = "https://github.com/CodeWeaver13/amdl/releases/download";
const PUBLIC: &str = include_str!("../studio.key.pub");
const MAX_BYTES: u64 = 768 << 20;
const LIMIT: u64 = 128 << 10;

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}
#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    size: u64,
}
#[derive(Serialize, Deserialize)]
struct Pending {
    version: String,
    signature: String,
    sha256: String,
    size: u64,
}
#[derive(Serialize, Default)]
struct State {
    phase: &'static str,
    message: String,
    latest: String,
    automatic: bool,
    received: u64,
    total: u64,
    checked_at: i64,
    pending: String,
}

fn verification_error() -> super::Error {
    bad("更新包验签失败，当前版本未改变。")
}
fn decode(s: &str) -> Result<String> {
    let raw = STANDARD
        .decode(s.trim())
        .map_err(|_| verification_error())?;
    String::from_utf8(raw).map_err(|_| verification_error())
}
pub(crate) fn stable(tag: &str) -> Result<Version> {
    let raw = tag.strip_prefix('v').unwrap_or(tag);
    let version = Version::parse(raw).map_err(|_| bad("发行版本号无效。"))?;
    if !version.pre.is_empty() || !version.build.is_empty() || raw.len() > 48 {
        return Err(bad("仅支持正式版更新。"));
    }
    Ok(version)
}
fn filename(v: &str) -> String {
    format!("amdl-studio_{v}_windows_x64-setup.exe")
}
fn valid_host(url: &url::Url) -> bool {
    url.scheme() == "https"
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && matches!(
            url.host_str(),
            Some(
                "github.com"
                    | "api.github.com"
                    | "release-assets.githubusercontent.com"
                    | "objects.githubusercontent.com"
                    | "github-releases.githubusercontent.com"
            )
        )
}
fn client() -> Result<Client> {
    Client::builder()
        .https_only(true)
        .user_agent(concat!("AMDL-Studio/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(8))
        .read_timeout(Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() < 6 && valid_host(attempt.url()) {
                attempt.follow()
            } else {
                attempt.stop()
            }
        }))
        .build()
        .map_err(|_| unavailable("无法初始化更新检查。"))
}
async fn response(client: &Client, url: &str, seconds: u64) -> Result<Response> {
    client
        .get(url)
        .timeout(Duration::from_secs(seconds))
        .send()
        .await
        .ok()
        .filter(|r| r.status().is_success())
        .ok_or_else(|| unavailable("暂时无法访问 GitHub Releases，请稍后重试。"))
}
async fn small(client: &Client, url: &str, limit: u64) -> Result<Vec<u8>> {
    let mut bytes = vec![];
    let mut response = response(client, url, 20).await?;
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| unavailable("读取 GitHub 版本信息失败。"))?
    {
        if bytes.len() + chunk.len() > limit as usize {
            return Err(bad("更新元数据过大。"));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

impl Release {
    fn version(&self) -> Result<Version> {
        if self.draft || self.prerelease || !self.tag_name.starts_with('v') {
            return Err(bad("只接受 GitHub 正式发布。"));
        }
        stable(&self.tag_name)
    }
    fn asset(&self, name: &str) -> Result<&Asset> {
        let exact = format!("{RELEASES}/{}/{name}", self.tag_name);
        self.assets
            .iter()
            .find(|v| v.name == name && v.browser_download_url == exact && v.size > 0)
            .ok_or_else(|| bad("本次发布没有可验证的 Windows x64 更新包。"))
    }
    fn pending(&self, manifest: &[u8]) -> Result<Pending> {
        let version = self.version()?.to_string();
        let data: Value = serde_json::from_slice(manifest)?;
        let info = &data["platforms"]["windows-x86_64"];
        let asset = self.asset(&filename(&version))?;
        if asset.size > MAX_BYTES
            || data["version"] != version
            || info["url"] != asset.browser_download_url
        {
            return Err(verification_error());
        }
        let signature = super::string(info, "signature").to_owned();
        let sha256 = super::string(info, "sha256").to_owned();
        if signature.len() > 4096
            || sha256.len() != 64
            || !sha256.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err(verification_error());
        }
        Ok(Pending {
            version,
            signature,
            sha256,
            size: asset.size,
        })
    }
}

/// Authenticate the complete payload and the version bound into its trusted comment.
fn verify_stream(mut file: impl Read, info: &Pending, stop: impl Fn() -> bool) -> Result<()> {
    let key = PublicKey::decode(&decode(PUBLIC)?).map_err(|_| verification_error())?;
    let sig = Signature::decode(&decode(&info.signature)?).map_err(|_| verification_error())?;
    let mut verifier = key.verify_stream(&sig).map_err(|_| verification_error())?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 128 * 1024];
    let mut total = 0u64;
    loop {
        if stop() {
            return Err(conflict("已停止更新。"));
        }
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        total += n as u64;
        if total > MAX_BYTES || total > info.size {
            return Err(verification_error());
        }
        verifier.update(&buffer[..n]);
        hash.update(&buffer[..n]);
    }
    verifier.finalize().map_err(|_| verification_error())?;
    let version_tag = format!("version:{}", info.version);
    let file_tag = format!("file:{}", filename(&info.version));
    let fields: Vec<_> = sig.trusted_comment().split('\t').collect();
    if !fields.contains(&version_tag.as_str())
        || !fields.contains(&file_tag.as_str())
        || total != info.size
        || format!("{:x}", hash.finalize()) != info.sha256
    {
        return Err(verification_error());
    }
    Ok(())
}

/// Used by the release check as well as by the installed app.
pub fn verify_release(manifest: &[u8], installer: &Path) -> Result<()> {
    let version = stable(super::string(
        &serde_json::from_slice::<Value>(manifest)?,
        "version",
    ))?
    .to_string();
    let name = filename(&version);
    let metadata = fs::metadata(installer)?;
    let release = Release {
        tag_name: format!("v{version}"),
        draft: false,
        prerelease: false,
        assets: vec![Asset {
            name: name.clone(),
            browser_download_url: format!("{RELEASES}/v{version}/{name}"),
            size: metadata.len(),
        }],
    };
    verify_stream(File::open(installer)?, &release.pending(manifest)?, || {
        false
    })
}

fn read_pending(root: &Path) -> Option<Pending> {
    let path = root.join("pending.json");
    let meta = fs::symlink_metadata(&path).ok()?;
    if !meta.is_file() || meta.len() > LIMIT {
        return None;
    }
    let p: Pending = serde_json::from_slice(&fs::read(&path).ok()?).ok()?;
    if p.size == 0 || p.size > MAX_BYTES || stable(&p.version).ok()?.to_string() != p.version {
        return None;
    }
    Some(p)
}

pub(crate) struct Updater {
    root: PathBuf,
    control: Arc<Control>,
    supported: bool,
    state: Mutex<State>,
}
impl Updater {
    pub fn new(home: &Path, control: Arc<Control>, background: bool) -> Self {
        let supported = cfg!(all(windows, target_arch = "x86_64")) && background;
        let root = home.join(".profile/studio-updates");
        let automatic = supported && !root.join("manual").exists();
        let pending = read_pending(&root)
            .filter(|v| matches!((stable(&v.version),stable(VERSION)),(Ok(a),Ok(b)) if a>b))
            .map(|p| p.version)
            .unwrap_or_default();
        let message = if supported && !automatic {
            "可手动检查并下载更新。"
        } else if supported {
            "自动检查 GitHub 正式版，可在退出时完成安装。"
        } else {
            "此平台暂未提供自动安装。"
        };
        Self {
            root,
            control,
            supported,
            state: Mutex::new(State {
                phase: "idle",
                message: message.into(),
                pending,
                automatic,
                ..State::default()
            }),
        }
    }
    pub fn snapshot(&self) -> Value {
        let state = lock(&self.state);
        let mut out = json!(&*state);
        out["current"] = json!(VERSION);
        out["supported"] = json!(self.supported);
        out
    }
    fn begin(&self, automatic: bool) -> bool {
        let mut s = lock(&self.state);
        if !self.supported
            || (automatic && !s.automatic)
            || matches!(s.phase, "checking" | "downloading" | "verifying")
        {
            return false;
        }
        s.phase = "checking";
        s.message = "正在检查 GitHub 正式版…".into();
        s.received = 0;
        s.total = 0;
        true
    }
    pub fn automatic(&self) {
        if !self.supported {
            return;
        }
        let mut next = Instant::now();
        while !self.control.stopped() {
            if Instant::now() >= next {
                if self.begin(true) {
                    self.perform(true);
                }
                let retry = lock(&self.state).phase == "error";
                next = Instant::now() + Duration::from_secs(if retry { 3600 } else { 12 * 3600 });
            }
            self.control
                .wait_for_exit(next.saturating_duration_since(Instant::now()));
        }
    }
    fn perform(&self, automatic: bool) {
        if let Err(e) = self.check(automatic) {
            let mut s = lock(&self.state);
            if !s.pending.is_empty() {
                s.phase = "ready";
                s.message = format!("Studio {} 将在退出时重新验签并安装。", s.pending);
            } else if !s.automatic && automatic {
                s.phase = "idle";
                s.message = "自动更新已关闭，仍可手动检查并下载。".into();
            } else {
                s.phase = "error";
                s.message = e.to_string();
            }
        }
    }
    fn check(&self, automatic: bool) -> Result<()> {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        rt.block_on(async {
            let cancel = async {
                while !self.control.stopped() && (!automatic || lock(&self.state).automatic) {
                    tokio::time::sleep(Duration::from_millis(200)).await;
                }
            };
            tokio::select! {
                result=self.fetch(automatic)=>result,
                _=cancel=>Err(conflict("已停止更新。")),
            }
        })
    }
    async fn fetch(&self, automatic: bool) -> Result<()> {
        let current = stable(VERSION)?;
        if let Some(old) = read_pending(&self.root)
            && stable(&old.version)? <= current
        {
            let _ = fs::remove_file(self.root.join(filename(&old.version)));
            let _ = fs::remove_file(self.root.join("pending.json"));
        }
        let client = client()?;
        let release: Release = serde_json::from_slice(&small(&client, SOURCE, 1 << 20).await?)?;
        let latest = release.version()?;
        {
            let mut s = lock(&self.state);
            s.checked_at = super::now();
            s.latest = latest.to_string();
            if latest <= current {
                s.message = "当前已是最新正式版。".into();
                s.phase = "current";
                return Ok(());
            }
        }
        let manifest = release.asset("latest.json")?;
        let info =
            release.pending(&small(&client, &manifest.browser_download_url, LIMIT).await?)?;
        let installer = release.asset(&filename(&info.version))?;
        fs::create_dir_all(&self.root)?;
        let dest = self.root.join(&installer.name);
        let cancelled = || self.control.stopped() || (automatic && !lock(&self.state).automatic);
        if !dest.is_file() || verify_stream(File::open(&dest)?, &info, cancelled).is_err() {
            {
                let mut s = lock(&self.state);
                s.phase = "downloading";
                s.total = info.size;
                s.message = format!("正在下载 Studio {}…", info.version);
            }
            if cancelled() {
                return Err(conflict("已停止更新。"));
            }
            let mut r = response(&client, &installer.browser_download_url, 900).await?;
            if r.content_length().is_some_and(|x| x != info.size) {
                return Err(verification_error());
            }
            let mut temp = NamedTempFile::new_in(&self.root)?;
            let mut received = 0;
            while let Some(chunk) = r
                .chunk()
                .await
                .map_err(|_| unavailable("更新下载中断，下次会重新检查。"))?
            {
                if cancelled() {
                    return Err(conflict("已停止更新。"));
                }
                received += chunk.len() as u64;
                if received > info.size {
                    return Err(verification_error());
                }
                temp.write_all(&chunk)?;
                lock(&self.state).received = received;
            }
            {
                let mut s = lock(&self.state);
                s.phase = "verifying";
                s.message = "正在验证更新签名…".into();
            }
            temp.as_file().sync_all()?;
            verify_stream(temp.reopen()?, &info, cancelled)?;
            temp.persist(&dest).map_err(|e| e.error)?;
        }
        if cancelled() {
            return Err(conflict("已停止更新。"));
        }
        let mut s = lock(&self.state);
        if !s.automatic && automatic {
            return Err(conflict("已关闭自动更新。"));
        }
        let old = read_pending(&self.root);
        save_bytes(&self.root.join("pending.json"), &serde_json::to_vec(&info)?)?;
        if let Some(old) = old
            && old.version != info.version
        {
            let _ = fs::remove_file(self.root.join(filename(&old.version)));
        }
        s.phase = "ready";
        s.pending = info.version;
        s.message = format!("Studio {} 已验签，退出应用时安装。", s.pending);
        Ok(())
    }

    pub fn install_on_exit(&self) -> Result<()> {
        if !self.supported {
            return Ok(());
        }
        let Some(info) = read_pending(&self.root) else {
            return Ok(());
        };
        if stable(&info.version)? <= stable(VERSION)? {
            return Ok(());
        }
        let exe = self.root.join(filename(&info.version));
        let mut opts = OpenOptions::new();
        opts.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            use windows_sys::Win32::Storage::FileSystem::{
                FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
            };
            opts.share_mode(FILE_SHARE_READ)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
        }
        let file = opts.open(&exe)?;
        if !file.metadata()?.is_file() || fs::symlink_metadata(&exe)?.is_symlink() {
            return Err(verification_error());
        }
        if let Err(e) = verify_stream(&file, &info, || false) {
            let _ = fs::remove_file(self.root.join("pending.json"));
            return Err(e);
        }
        // Passive update with no /R. The user elected to quit.
        super::process::command(&exe)
            .args(["/P", "/UPDATE"])
            .current_dir(&self.root)
            .spawn()?;
        Ok(())
    }
    fn configure(&self, value: bool) -> Result<()> {
        if !self.supported {
            return Err(bad("此平台暂未提供自动安装。"));
        }
        fs::create_dir_all(&self.root)?;
        let marker = self.root.join("manual");
        if value {
            remove_if_exists(&marker)?;
        } else {
            save_bytes(&marker, b"manual")?;
        }
        let mut s = lock(&self.state);
        s.automatic = value;
        if !value {
            let old = read_pending(&self.root);
            remove_if_exists(&self.root.join("pending.json"))?;
            if let Some(old) = old {
                let _ = fs::remove_file(self.root.join(filename(&old.version)));
            }
            s.pending.clear();
            if !matches!(s.phase, "checking" | "downloading" | "verifying") {
                s.phase = "idle";
                s.message = "自动更新已关闭，仍可手动检查并下载。".into();
            }
        }
        Ok(())
    }
}

fn remove_if_exists(f: &Path) -> io::Result<()> {
    match fs::remove_file(f) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        r => r,
    }
}

impl App {
    pub fn update_studio(self: &Arc<Self>, input: &Value) -> Result<Value> {
        match super::string(input, "action") {
            "automatic" => {
                let value = input["enabled"]
                    .as_bool()
                    .ok_or_else(|| bad("更新偏好无效。"))?;
                self.updates.configure(value)?;
                if value && self.updates.begin(true) {
                    self.spawn(|app| app.updates.perform(true));
                }
            }
            "check" => {
                if !self.updates.supported {
                    return Err(bad("此平台暂未提供自动安装。"));
                }
                if self.updates.begin(false) {
                    self.spawn(|app| app.updates.perform(false));
                }
            }
            _ => return Err(bad("未知的更新操作。")),
        }
        Ok(self.updates.snapshot())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn versions_and_destinations_are_strict() {
        assert!(stable("v0.10.0").unwrap() > stable("v0.9.9").unwrap());
        for invalid in ["v1", "1.0.0-alpha", "1.0.0+test", "v1.0.0/other", "vv1.2.3"] {
            assert!(stable(invalid).is_err());
        }
        for invalid in [
            "http://github.com/a",
            "https://github.com.example.invalid/a",
            "https://example.invalid/",
        ] {
            assert!(!valid_host(&url::Url::parse(invalid).unwrap()));
        }
        assert!(valid_host(
            &url::Url::parse("https://release-assets.githubusercontent.com/file").unwrap()
        ));
    }
    #[test]
    fn only_exact_release_asset_is_accepted() {
        let ver = "1.0.1";
        let name = filename(ver);
        let url = format!("{RELEASES}/v{ver}/{name}");
        let mut release = Release {
            tag_name: format!("v{ver}"),
            draft: false,
            prerelease: false,
            assets: vec![Asset {
                name,
                browser_download_url: url.clone(),
                size: 200,
            }],
        };
        let mut manifest = json!({"version":ver,"platforms":{"windows-x86_64":{"url":url,"signature":"invalid","sha256":"0".repeat(64)}}});
        let info = release
            .pending(&serde_json::to_vec(&manifest).unwrap())
            .unwrap();
        assert!(verify_stream(&b"mock"[..], &info, || false).is_err());
        manifest["version"] = json!("2.0.0");
        assert!(
            release
                .pending(&serde_json::to_vec(&manifest).unwrap())
                .is_err()
        );
        manifest["version"] = json!(ver);
        manifest["platforms"]["windows-x86_64"]["url"] =
            json!("https://example.invalid/unexpected.exe");
        assert!(
            release
                .pending(&serde_json::to_vec(&manifest).unwrap())
                .is_err()
        );
        release.draft = true;
        assert!(release.version().is_err());
        release.draft = false;
        release.prerelease = true;
        assert!(release.version().is_err());
    }
    #[test]
    fn preferences_and_cancel_remove_pending_install() {
        let dir = tempfile::tempdir().unwrap();
        let mut updater = Updater::new(dir.path(), Arc::default(), false);
        updater.supported = true;
        updater.configure(true).unwrap();
        assert!(updater.begin(true));
        assert!(!updater.begin(false));
        fs::write(updater.root.join("pending.json"), "{}").unwrap();
        updater.configure(false).unwrap();
        assert!(!updater.root.join("pending.json").exists());
        assert!(updater.root.join("manual").exists());
        assert!(!updater.begin(true));
    }
    #[test]
    fn invalid_pending_file_never_runs_on_exit() {
        let dir = tempfile::tempdir().unwrap();
        let mut updater = Updater::new(dir.path(), Arc::default(), false);
        updater.supported = true;
        fs::create_dir_all(&updater.root).unwrap();
        fs::write(updater.root.join(filename("3.0.1")), b"invalid").unwrap();
        let pending =
            json!({"version":"3.0.1","signature":"invalid","sha256":"1".repeat(64),"size":7});
        fs::write(updater.root.join("pending.json"), pending.to_string()).unwrap();
        assert!(updater.install_on_exit().is_err());
        assert!(!updater.root.join("pending.json").exists());
    }
}
