//! Playback is indexed by job/track, never by a path supplied by the webview.
use super::{
    App, Control, Result, catalog::tracks, database, engine, lock, missing, process, profile,
    unavailable,
};
use axum::{
    body::Body,
    http::{HeaderValue, StatusCode, header as h},
    response::{IntoResponse, Response},
};
use regex::Regex;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File, OpenOptions},
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, LazyLock, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::io::AsyncReadExt;
use tokio_util::io::ReaderStream;

pub fn audio_path(root: &str, raw: &str) -> Option<PathBuf> {
    let dir = Path::new(root);
    if !dir.is_absolute() || raw.is_empty() || raw.len() > 4096 {
        return None;
    }
    let path = dir.join(raw);
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    if !matches!(
        ext.as_str(),
        "m4a" | "mp3" | "flac" | "wav" | "opus" | "ogg" | "aac"
    ) {
        return None;
    }
    let root = profile::canonical(dir).ok()?;
    let actual = profile::canonical(&path).ok()?;
    if !actual.starts_with(&root) || actual == root || actual != profile::normal(&path) {
        return None;
    }
    let info = fs::symlink_metadata(&actual).ok()?;
    (info.is_file() && info.len() > 0).then_some(actual)
}

pub fn identity(file: &File) -> Option<(u64, u64)> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let stat = file.metadata().ok()?;
        Some((stat.dev(), stat.ino()))
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
        };
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: file owns a valid handle; info stays writable for this call.
        if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
            return None;
        }
        Some((
            info.dwVolumeSerialNumber as u64,
            ((info.nFileIndexHigh as u64) << 32) | u64::from(info.nFileIndexLow),
        ))
    }
}
pub fn open_file(path: &Path) -> Option<File> {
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
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let f = opts.open(path).ok()?;
    let metadata = f.metadata().ok()?;
    if !metadata.is_file() || metadata.len() == 0 || profile::canonical(path).ok()? != path {
        return None;
    }
    if identity(&f)? != identity(&opts.open(path).ok()?)? {
        return None;
    }
    Some(f)
}

fn stamp(path: &Path) -> Option<String> {
    let info = fs::metadata(path).ok()?;
    let time = info
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_nanos();
    Some(format!("{}:{}:{time}", path.display(), info.len()))
}

static DURATION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"Duration:\s*(\d+):(\d+):(\d+(?:\.\d+)?)").unwrap());
static CODEC: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^\s*Stream[^\n]*? Audio: ([a-zA-Z0-9_]+)([^\n]*)").unwrap());
static RATE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b(\d+) Hz\b").unwrap());
static DEPTH: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\((\d+) bit\)|pcm_[suf](\d+)|\b[su](8|16)p?\b").unwrap());
static TAGS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?mi)^ {4}(title|album|album_artist|track|disc|isrc)\s*:\s*([^\r\n]*)\r?$")
        .unwrap()
});

pub fn properties(report: &str) -> Value {
    let mut out = json!({});
    if let Some(m) = DURATION.captures(report) {
        let seconds = m[1].parse::<f64>().unwrap_or_default() * 3600.0
            + m[2].parse::<f64>().unwrap_or_default() * 60.0
            + m[3].parse::<f64>().unwrap_or_default();
        out["duration_seconds"] = json!(seconds.round() as u64);
    }
    if let Some(m) = CODEC.captures(report) {
        let codec = &m[1];
        let desc = &m[2];
        let name = match codec {
            "alac" => "ALAC",
            "aac" => "AAC",
            "flac" => "FLAC",
            "mp3" => "MP3",
            "eac3" if desc.contains("Atmos") => "E-AC-3 (Dolby Atmos)",
            "eac3" => "E-AC-3",
            "ac3" => "AC-3",
            "opus" => "Opus",
            "vorbis" => "Vorbis",
            c if c.starts_with("pcm_") => "PCM",
            s => s,
        };
        out["codec"] = json!(name);
        if let Some(hz) = RATE.captures(desc) {
            out["sample_rate"] = json!(hz[1].parse::<u32>().ok());
        }
        if matches!(codec, "alac" | "flac" | "wavpack" | "ape") || name == "PCM" {
            let caps = DEPTH.captures(&m[0]);
            if let Some(n) = caps
                .as_ref()
                .and_then(|c| c.iter().skip(1).flatten().next())
            {
                out["bit_depth"] = json!(n.as_str().parse::<u32>().ok());
            }
        }
    }
    out
}
#[derive(Default)]
struct Probes {
    done: HashMap<String, Value>,
    pending: HashSet<String>,
}
pub struct Audio {
    ffmpeg: PathBuf,
    cache: PathBuf,
    probes: Mutex<Probes>,
    preview: Mutex<()>,
    slots: [Mutex<()>; 2],
}
impl Audio {
    pub fn new(app: &Path, dir: &Path) -> Self {
        Self {
            ffmpeg: engine::executable(&app.join("bin"), "ffmpeg"),
            cache: dir.join("cache/playback-cache"),
            probes: Mutex::default(),
            preview: Mutex::default(),
            slots: Default::default(),
        }
    }
    pub fn inspect(
        &self,
        path: &Path,
        control: &Control,
    ) -> Option<(Value, HashMap<String, String>)> {
        let _file = open_file(path)?;
        let mut cmd = process::command(&self.ffmpeg);
        cmd.args([
            "-hide_banner",
            "-nostdin",
            "-protocol_whitelist",
            "file,pipe",
            "-i",
        ])
        .arg(path)
        .args(["-map", "0:a:0", "-c", "copy", "-t", "0", "-f", "null", "-"])
        .stderr(Stdio::piped());
        let mut child = cmd.spawn().ok()?;
        let out = child.stderr.take()?;
        let reader = std::thread::spawn(move || {
            let mut raw = vec![];
            let _ = out.take(1024 * 1024).read_to_end(&mut raw);
            raw
        });
        if !process::wait(&mut child, Duration::from_secs(8), || control.stopped())
            .ok()?
            .success()
        {
            return None;
        }
        let bytes = reader.join().ok()?;
        let report = String::from_utf8_lossy(&bytes);
        let desc = report.split("Output #0").next()?;
        let tags = TAGS
            .captures_iter(desc)
            .map(|m| (m[1].to_lowercase(), m[2].trim().into()))
            .collect();
        Some((properties(desc), tags))
    }
    fn trim(&self, keep: &Path) {
        let Ok(files) = fs::read_dir(&self.cache) else {
            return;
        };
        let mut total = 0;
        let mut list = vec![];
        for entry in files.flatten() {
            let path = entry.path();
            if path.extension().is_none_or(|s| s != "mp3")
                || !path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .is_some_and(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            {
                continue;
            }
            if let Ok(m) = entry.metadata()
                && m.is_file()
            {
                total += m.len();
                if path != keep {
                    list.push((m.modified().unwrap_or(UNIX_EPOCH), m.len(), path));
                }
            }
        }
        list.sort_unstable();
        for (_, len, path) in list {
            if total <= 256 << 20 {
                break;
            }
            if fs::remove_file(path).is_ok() {
                total -= len;
            }
        }
    }
    fn browser(
        &self,
        path: &Path,
        format: &str,
        control: &Control,
    ) -> Result<(File, &'static str)> {
        let err = || unavailable("音频暂不可用。");
        let file = open_file(path).ok_or_else(err)?;
        let ext = path
            .extension()
            .unwrap_or_default()
            .to_string_lossy()
            .to_ascii_lowercase();
        if ext == "mp3" {
            return Ok((file, "audio/mpeg"));
        }
        if ext == "m4a" && format == "aac" {
            return Ok((file, "audio/mp4"));
        }
        let _guard = lock(&self.preview);
        fs::create_dir_all(&self.cache)?;
        let hash = Sha256::digest(stamp(path).ok_or_else(err)?.as_bytes());
        let out = self.cache.join(format!("{hash:x}.mp3"));
        if !out.try_exists()? {
            let temp = tempfile::NamedTempFile::new_in(&self.cache)?;
            let mut cmd = process::command(&self.ffmpeg);
            cmd.args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-nostdin",
                "-y",
                "-protocol_whitelist",
                "file,pipe",
                "-i",
            ])
            .arg(path)
            .args([
                "-map",
                "0:a:0",
                "-map_metadata",
                "-1",
                "-vn",
                "-c:a",
                "libmp3lame",
                "-ac",
                "2",
                "-b:a",
                "192k",
                "-f",
                "mp3",
            ])
            .arg(temp.path());
            let mut child = cmd.spawn().map_err(|_| err())?;
            if !process::wait(&mut child, Duration::from_secs(50), || control.stopped())
                .is_ok_and(|s| s.success())
                || temp.as_file().metadata()?.len() == 0
            {
                return Err(err());
            }
            temp.persist(&out).map_err(|e| e.error)?;
        }
        let _ = File::options()
            .write(true)
            .open(&out)
            .and_then(|f| f.set_modified(SystemTime::now()));
        let stream = open_file(&out).ok_or_else(err)?;
        self.trim(&out);
        Ok((stream, "audio/mpeg"))
    }
}
impl App {
    fn metadata(self: &Arc<Self>, path: &Path) -> (Value, bool) {
        let mut out = json!({"extension":format!(".{}",path.extension().unwrap_or_default().to_string_lossy().to_lowercase())});
        let Some(key) = stamp(path) else {
            return (out, false);
        };
        let mut probes = lock(&self.audio.probes);
        if let Some(value) = probes.done.get(&key) {
            if let Some(props) = value.as_object() {
                out.as_object_mut().unwrap().extend(props.clone());
            }
            return (out, false);
        }
        if probes.pending.len() < 20 && probes.pending.insert(key.clone()) {
            let slot = probes.pending.len() % 2;
            let path = path.to_owned();
            self.spawn(move |app| {
                let _guard = lock(&app.audio.slots[slot]);
                if app.control.stopped() {
                    return;
                }
                let meta = app
                    .audio
                    .inspect(&path, &app.control)
                    .map(|x| x.0)
                    .unwrap_or_default();
                let mut probes = lock(&app.audio.probes);
                probes.pending.remove(&key);
                if probes.done.len() >= 2048 {
                    probes.done.clear();
                }
                probes.done.insert(key, meta);
            });
        }
        (out, true)
    }
    pub fn playback(&self) -> Result<Value> {
        let list = database::records(
            &lock(&self.db),
            "WHERE state!='queued' AND format!='mv' ORDER BY id",
        )?;
        let mut items = vec![];
        let mut aliases = json!({});
        let mut seen = HashMap::<PathBuf, String>::new();
        let mut skipped = 0;
        for job in list {
            for (i, t) in tracks(&job.tracks).into_iter().enumerate() {
                if t.state != "completed" {
                    continue;
                }
                let Some(path) = audio_path(&job.dir, &t.path) else {
                    skipped += 1;
                    continue;
                };
                let key = format!("{}:{i}", job.id);
                if let Some(prev) = seen.get(&path) {
                    aliases[key] = json!(prev);
                    continue;
                }
                seen.insert(path, key.clone());
                items.push(
                    json!({"key":key,"name":t.name,"artist":t.artist,"artwork":t.artwork,
                    "src":format!("/api/audio/{}/{i}",job.id)}),
                );
            }
        }
        Ok(json!({"items":items,"aliases":aliases,"unavailable":skipped}))
    }
    pub fn job_info(self: &Arc<Self>, id: i64) -> Result<Value> {
        let job = database::by_id(&lock(&self.db), id)?;
        let mut all = tracks(&job.tracks);
        if all.is_empty() {
            all = super::jobs::legacy(&job.log, &job.state);
        }
        let mut pending = false;
        let mut rows = Vec::with_capacity(all.len());
        for (i, mut track) in all.into_iter().enumerate() {
            if job.state != "running" {
                if track.state == "running" {
                    track.state = "interrupted".into();
                }
                if track.state == "queued" && job.state != "queued" {
                    track.state = if job.state == "cancelled" {
                        "cancelled"
                    } else {
                        "not_started"
                    }
                    .into();
                }
            }
            let raw = std::mem::take(&mut track.path);
            let mut value = json!(track);
            if job.format != "mv" && track.state == "completed" {
                if let Some(p) = audio_path(&job.dir, &raw) {
                    let (media, loading) = self.metadata(&p);
                    value["media"] = media;
                    value["playback"] = json!(format!("{id}:{i}"));
                    pending |= loading;
                } else {
                    value["playback_error"] = json!(if raw.is_empty() {
                        "找不到原下载的音频文件记录"
                    } else if !Path::new(&job.dir).is_dir() {
                        "原下载目录不可访问"
                    } else {
                        "原目录中的音频文件不存在或不可读"
                    });
                }
            }
            rows.push(value);
        }
        Ok(json!({"log":job.log,"tracks":rows,"media_pending":pending}))
    }
}

fn selected(range: &str, len: u64) -> Option<(u64, u64)> {
    let (first, last) = range.strip_prefix("bytes=")?.split_once('-')?;
    if len == 0
        || first.len() > 18
        || last.len() > 18
        || !first
            .bytes()
            .chain(last.bytes())
            .all(|v| v.is_ascii_digit())
    {
        return None;
    }
    if first.is_empty() {
        let suffix = last.parse::<u64>().ok()?;
        return (suffix > 0).then_some((len.saturating_sub(suffix), len - 1));
    }
    let start = first.parse().ok()?;
    let end = if last.is_empty() {
        len - 1
    } else {
        last.parse::<u64>().ok()?.min(len - 1)
    };
    (start <= end).then_some((start, end))
}
pub async fn stream(
    app: Arc<App>,
    id: i64,
    index: usize,
    range: String,
    head: bool,
) -> Result<Response> {
    let (mut f, mime) = tokio::task::spawn_blocking(move || {
        let err = || missing("找不到音频。");
        let job = database::by_id(&lock(&app.db), id)?;
        if job.format == "mv" {
            return Err(err());
        }
        let list = tracks(&job.tracks);
        let t = list
            .get(index)
            .filter(|t| t.state == "completed")
            .ok_or_else(err)?;
        let p = audio_path(&job.dir, &t.path).ok_or_else(err)?;
        app.audio.browser(&p, &job.format, &app.control)
    })
    .await
    .map_err(|_| unavailable("音频暂不可用。"))??;
    let len = f.metadata()?.len();
    if len == 0 {
        return Err(missing("音频文件为空。"));
    }
    let (start, end) = if range.is_empty() {
        (0, len - 1)
    } else if let Some(pair) = selected(&range, len) {
        pair
    } else {
        return Ok((
            StatusCode::RANGE_NOT_SATISFIABLE,
            [(h::CONTENT_RANGE, format!("bytes */{len}"))],
        )
            .into_response());
    };
    f.seek(SeekFrom::Start(start))?;
    let count = end - start + 1;
    let body = if head {
        Body::empty()
    } else {
        Body::from_stream(ReaderStream::new(tokio::fs::File::from_std(f).take(count)))
    };
    let mut reply = Response::new(body);
    if !range.is_empty() {
        *reply.status_mut() = StatusCode::PARTIAL_CONTENT;
        reply.headers_mut().insert(
            h::CONTENT_RANGE,
            format!("bytes {start}-{end}/{len}").parse().unwrap(),
        );
    }
    let h = reply.headers_mut();
    h.insert(h::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    h.insert(h::CONTENT_LENGTH, count.into());
    h.insert(h::CONTENT_TYPE, HeaderValue::from_static(mime));
    Ok(reply)
}
