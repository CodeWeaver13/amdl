use super::{
    App, Result, bad,
    catalog::{Link, Plan, Track, catalog_key, tracks},
    conflict,
    database::{self, Job, audio_format},
    lock, now,
    overwrite::{self, Manifest},
    process, profile, string, token, valid_id,
};
use axum::http::StatusCode;
use regex::Regex;
use rusqlite::{Connection, TransactionBehavior, params};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    io::{Read, Write},
    path::Path,
    process::Stdio,
    sync::{Arc, LazyLock, mpsc},
    thread,
    time::{Duration, Instant},
};
use tempfile::NamedTempFile;

pub struct Item {
    pub link: Link,
    pub format: String,
    pub plan: Plan,
}
pub struct Batch {
    pub dir: String,
    pub submitted: usize,
    pub items: Vec<Item>,
}
struct Offer {
    created: Instant,
    batch: Batch,
    files: Vec<Manifest>,
}
#[derive(Default)]
pub struct Offers(HashMap<String, Offer>);
impl Offers {
    fn take(&mut self, key: &str) -> Result<Offer> {
        self.0
            .remove(key)
            .filter(|o| o.created.elapsed() < Duration::from_secs(180))
            .ok_or_else(|| bad("覆盖确认已过期，请重新加入下载。"))
    }
    fn issue(&mut self, batch: Batch, files: Vec<Manifest>, changed: bool) -> Result<Value> {
        self.0
            .retain(|_, o| o.created.elapsed() < Duration::from_secs(180));
        if self.0.len() >= 24
            && let Some(k) = self
                .0
                .iter()
                .min_by_key(|(_, v)| v.created)
                .map(|(k, _)| k.clone())
        {
            self.0.remove(&k);
        }
        let key = token()?;
        let albums:Vec<_>=batch.items.iter().zip(&files).filter(|(_,m)|!m.is_empty()).map(|(i,m)|
            json!({"title":i.plan.title,"format":i.format,"files":m.len(),"tracks":i.plan.tracks.len()})).collect();
        let reply = json!({"confirmation":{"token":key,"directory":batch.dir,"albums":albums,"changed":changed}});
        self.0.insert(
            key,
            Offer {
                created: Instant::now(),
                batch,
                files,
            },
        );
        Ok(reply)
    }
}
fn active(db: &Connection, dir: &str) -> Result<HashSet<(String, String)>> {
    let mut s = db.prepare(
        "SELECT url,format FROM jobs WHERE directory=? AND state IN ('queued','running')",
    )?;
    Ok(s.query_map([dir], |r| {
        Ok((catalog_key(&r.get::<_, String>(0)?), r.get(1)?))
    })?
    .collect::<rusqlite::Result<_>>()?)
}
fn input_links(data: &Value, default: &str) -> Result<Vec<(Link, String)>> {
    let format = string(data, "format");
    if !data["format"].is_null() && !audio_format(format) && format != "mv" {
        return Err(bad("请选择有效的下载格式。"));
    }
    let mut seen = HashSet::new();
    let raw: Vec<_> = string(data, "links")
        .split_whitespace()
        .filter(|s| seen.insert(*s))
        .collect();
    if raw.is_empty() || raw.len() > 12 {
        return Err(bad("请填写 1 到 12 个 Apple Music 链接。"));
    }
    let mut result = vec![];
    let mut unique = HashSet::new();
    for value in raw {
        let link = Link::parse(value)?;
        if link.kind == "artist" {
            return Err(bad("请在「歌手专辑」打开歌手链接，再选一张专辑。"));
        }
        if !format.is_empty() && ((link.kind == "music-video") != (format == "mv")) {
            return Err(bad("音乐视频请选择音乐视频格式，音频链接请选择音频格式。"));
        }
        let fmt = if link.kind == "music-video" {
            "mv"
        } else if format.is_empty() {
            default
        } else {
            format
        };
        if unique.insert(link.key()) {
            result.push((link, fmt.to_owned()));
        }
    }
    Ok(result)
}

impl App {
    fn prepare(&self, input: &Value) -> Result<Batch> {
        let (mut dir, format) = database::defaults(&lock(&self.db))?;
        let mut pairs = if let Some(value) = input.get("repeat_job") {
            let id = value
                .as_i64()
                .filter(|i| valid_id(*i))
                .ok_or_else(|| bad("任务编号无效。"))?;
            let old = database::by_id(&lock(&self.db), id)?;
            let link = Link::parse(&old.url)?;
            if link.kind != "album"
                || !link.track.is_empty()
                || !matches!(old.state.as_str(), "completed" | "failed" | "cancelled")
                || !audio_format(&old.format)
            {
                return Err(bad("找不到可再次下载的专辑任务。"));
            }
            dir = old.dir;
            vec![(link, old.format)]
        } else {
            input_links(input, &format)?
        };
        if !profile::writable(Path::new(&dir)) {
            return Err(bad("请先在设置中选择一个可写的下载目录。"));
        }
        let existing = active(&lock(&self.db), &dir)?;
        let submitted = pairs.len();
        pairs.retain(|(link, fmt)| !existing.contains(&(link.key(), fmt.clone())));
        let links: Vec<_> = pairs.iter().map(|(link, _)| link.clone()).collect();
        let plans = self.plans(&links)?;
        let items = pairs
            .into_iter()
            .zip(plans)
            .map(|((link, format), plan)| Item { link, format, plan })
            .collect();
        Ok(Batch {
            dir,
            submitted,
            items,
        })
    }
    pub fn enqueue(&self, input: &Value) -> Result<(StatusCode, Value)> {
        let (batch, approved, choice) = if let Some(key) = input.get("token") {
            let choice = string(input, "overwrite");
            if !matches!(choice, "keep" | "replace") {
                return Err(bad("请选择保留或覆盖已有文件。"));
            }
            let old = lock(&self.offers).take(key.as_str().unwrap_or_default())?;
            (old.batch, Some(old.files), choice)
        } else {
            (self.prepare(input)?, None, "")
        };
        if !profile::writable(Path::new(&batch.dir)) {
            return Err(bad("下载目录不可写。"));
        }
        let matches = overwrite::matches(self, &batch)?;
        let any = matches.iter().any(|m| !m.is_empty());
        if (any && approved.is_none())
            || (choice == "replace" && approved.as_ref() != Some(&matches) && any)
        {
            return Ok((
                StatusCode::OK,
                lock(&self.offers).issue(batch, matches, approved.is_some())?,
            ));
        }
        if self.control.stopped() {
            return Err(conflict("应用正在退出。"));
        }
        let mut db = lock(&self.db);
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut busy = active(&tx, &batch.dir)?;
        let waiting: usize =
            tx.query_row("SELECT COUNT(*) FROM jobs WHERE state='queued'", [], |r| {
                r.get(0)
            })?;
        let mut ids = vec![];
        let mut kept = 0;
        for (item, files) in batch.items.iter().zip(matches) {
            if !busy.insert((item.link.key(), item.format.clone())) {
                continue;
            }
            if choice == "keep"
                && files
                    .values()
                    .map(|f| f.number)
                    .collect::<HashSet<_>>()
                    .len()
                    == item.plan.tracks.len()
            {
                kept += 1;
                continue;
            }
            if waiting + ids.len() >= 30 {
                return Err(bad("队列已有 30 个等待任务，请稍后再添加。"));
            }
            let manifest = if choice == "replace" {
                serde_json::to_string(&files)?
            } else {
                "{}".into()
            };
            let id = database::next(&tx, "jobs")?;
            tx.execute("INSERT INTO jobs(id,url,format,created,tracks,directory,title,overwrite_files,state,log,message) VALUES (?,?,?,?,?,?,?,?,'queued','','')",
                params![id,item.link.url,item.format,now(),serde_json::to_string(&item.plan.tracks)?,batch.dir,item.plan.title,manifest])?;
            database::remember(&tx, &item.link.url, &item.plan.title)?;
            ids.push(id);
        }
        tx.commit()?;
        self.control.wake();
        Ok((
            if ids.is_empty() {
                StatusCode::OK
            } else {
                StatusCode::CREATED
            },
            json!({"added":ids.len(),"ids":ids,"kept":kept,"duplicates":batch.submitted-ids.len()-kept}),
        ))
    }
}

static ANSI: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\x1b\[[0-?]*[ -/]*[@-~]").unwrap());
static SUMMARY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"Completed: (\d+)/(\d+).*?Warnings: (\d+).*?Errors: (\d+)").unwrap()
});
static PERCENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\w+\.\.\.\s+(\d{1,3})%").unwrap());

#[derive(Default)]
pub(crate) struct Progress {
    pub tracks: Vec<Track>,
    live: Option<usize>,
    partial: Vec<u8>,
    pub log: String,
    pub summary: [u64; 4],
}
impl Progress {
    pub fn new(tracks: Vec<Track>) -> Self {
        Self {
            tracks,
            ..Self::default()
        }
    }
    fn finish(&mut self, state: &str) {
        if let Some(i) = self.live.take() {
            let t = &mut self.tracks[i];
            t.state = state.into();
            if state == "completed" {
                t.percent = Some(100);
            }
        }
    }
    fn event(&mut self, e: Value) {
        if e["kind"] == "start" {
            self.finish("interrupted");
            let id = string(&e, "id");
            let n = e["number"]
                .as_u64()
                .and_then(|x| u32::try_from(x).ok())
                .filter(|&x| x > 0)
                .unwrap_or(self.tracks.len() as u32 + 1);
            let exact = self.tracks.iter().position(|t| t.id == id && t.number == n);
            let other = self
                .tracks
                .iter()
                .enumerate()
                .filter(|(_, t)| !id.is_empty() && t.id == id && t.state == "queued")
                .map(|(i, _)| i)
                .take(2)
                .collect::<Vec<_>>();
            let i = exact
                .or_else(|| {
                    if other.len() == 1 {
                        Some(other[0])
                    } else {
                        None
                    }
                })
                .unwrap_or_else(|| {
                    self.tracks.push(Track {
                        id: id.into(),
                        number: n,
                        name: string(&e, "name").into(),
                        ..Track::default()
                    });
                    self.tracks.len() - 1
                });
            self.live = Some(i);
            self.tracks[i].state = "running".into();
            self.tracks[i].percent = None;
        } else if e["kind"] == "finish" {
            let state = string(&e, "state");
            if !matches!(state, "completed" | "failed" | "unavailable") {
                return;
            }
            if let Some(i) = self.live
                && state == "completed"
                && string(&e, "path").len() <= 4096
            {
                self.tracks[i].path = string(&e, "path").into();
            }
            self.finish(state);
        }
    }
    fn line(&mut self) {
        if self.partial.is_empty() {
            return;
        }
        let bytes = std::mem::take(&mut self.partial);
        let text = String::from_utf8_lossy(&bytes);
        let plain = ANSI.replace_all(&text, "");
        let line = plain.trim();
        if line.is_empty() {
            return;
        }
        if let Some(raw) = line.strip_prefix("AMDL_TRACK ") {
            if let Ok(event) = serde_json::from_str(raw) {
                self.event(event);
            }
            return;
        }
        self.log.push_str(line);
        self.log.push('\n');
        if self.log.len() > 16000 {
            let boundary = self.log.ceil_char_boundary(self.log.len() - 16000);
            self.log.drain(..boundary);
        }
        if let Some(m) = SUMMARY.captures(line) {
            self.summary = std::array::from_fn(|i| m[i + 1].parse().unwrap_or(0));
        }
        if let Some(i) = self.live
            && let Some(m) = PERCENT.captures(line)
            && let Ok(n) = m[1].parse::<u8>()
            && n <= 100
        {
            let t = &mut self.tracks[i];
            t.percent = Some(t.percent.unwrap_or(0).max(n));
        }
    }
    pub fn feed(&mut self, chunk: &[u8]) {
        for b in chunk {
            if matches!(b, b'\n' | b'\r') {
                self.line();
            } else if self.partial.len() < 16000 {
                self.partial.push(*b);
            }
        }
    }
    fn complete(&mut self) {
        self.line();
        self.finish("interrupted");
        for t in &mut self.tracks {
            if t.state == "queued" {
                t.state = "not_started".into();
            }
        }
    }
}

pub fn legacy(log: &str, state: &str) -> Vec<Track> {
    static HEAD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^Track (\d+) of \d+:").unwrap());
    static NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\d+)\.\s+(.+)$").unwrap());
    let ok = state == "completed"
        && SUMMARY
            .captures_iter(log)
            .last()
            .is_some_and(|m| m[1] == m[2] && &m[3] == "0" && &m[4] == "0");
    let mut number = 0;
    let mut out = vec![];
    for line in log.lines().map(str::trim) {
        if let Some(m) = HEAD.captures(line) {
            number = m[1].parse().unwrap_or_default();
        } else if number > 0
            && let Some(m) = NAME.captures(line)
            && m[1].parse::<u32>() == Ok(number)
        {
            out.push(Track {
                number,
                name: m[2].into(),
                state: if ok { "completed" } else { "unknown" }.into(),
                percent: ok.then_some(100),
                ..Track::default()
            });
            number = 0;
        }
    }
    out
}

impl App {
    pub fn worker(self: Arc<Self>) {
        while !self.control.stopped() {
            let ok = self.next_job();
            if ok.is_err() {
                self.profile.log("暂时无法处理队列");
            }
            if !matches!(ok, Ok(true)) {
                self.control.wait(Duration::from_secs(4));
            }
        }
    }
    fn next_job(&self) -> Result<bool> {
        let Ok(_lease) = self.work.try_lock() else {
            return Ok(false);
        };
        if lock(&self.login).switching() {
            return Ok(false);
        }
        let endpoint = {
            let mut guest = lock(&self.guest);
            guest.poll(&self.control);
            let status = guest.status();
            if !status.online || status.regions.is_empty() {
                return Ok(false);
            }
            guest.endpoint.clone()
        };
        if !self.engine_bin("amdl").is_file() {
            return Ok(false);
        }
        let queued = database::records(&lock(&self.db), "WHERE state='queued' ORDER BY id")?;
        for job in queued {
            if self.control.stopped() || lock(&self.login).switching() {
                break;
            }
            if !profile::writable(Path::new(&job.dir)) {
                lock(&self.db).execute("UPDATE jobs SET message='等待下载目录可用' WHERE id=? AND state='queued' AND message!='等待下载目录可用'",[job.id])?;
                continue;
            }
            if lock(&self.db).execute(
                "UPDATE jobs SET state='running',message='' WHERE id=? AND state='queued'",
                [job.id],
            )? == 0
            {
                continue;
            }
            if self.execute_job(&job, &endpoint).is_err() {
                lock(&self.db).execute("UPDATE jobs SET state='failed',message='任务未能执行，请检查外部工具和目标目录。' WHERE id=? AND state='running'",[job.id])?;
            }
            return Ok(true);
        }
        Ok(false)
    }

    pub(crate) fn execute_job(&self, job: &Job, endpoint: &str) -> Result<()> {
        let link = Link::parse(&job.url)?;
        let mut progress = Progress::new(tracks(&job.tracks));
        let mut cmd = process::command(self.engine_bin("amdl"));
        cmd.arg("--config")
            .arg(self.profile.dir.join("config.yaml"))
            .arg("--lite-server")
            .arg(endpoint);
        match job.format.as_str() {
            "aac" | "atmos" => {
                cmd.arg(format!("--{}", job.format));
            }
            "alac" | "mv" => {}
            _ => return Err(bad("下载格式无效。")),
        }
        let paths = std::env::var_os("PATH").unwrap_or_default();
        let path = std::env::join_paths(
            std::iter::once(self.resources.join("bin")).chain(std::env::split_paths(&paths)),
        )
        .map_err(|_| bad("无法确定外部工具位置。"))?;
        cmd.arg("--")
            .arg(&link.url)
            .current_dir(&job.dir)
            .env_remove("AMDL_OVERWRITE_MANIFEST")
            .env("NO_COLOR", "1")
            .env("TERM", "dumb")
            .env("AMDL_TRACK_EVENTS", "1")
            .env("PATH", path);
        let mut manifest = None;
        if !job.manifest.is_empty() && job.manifest != "{}" {
            let mut temp = NamedTempFile::new_in(&self.profile.dir)?;
            temp.write_all(job.manifest.as_bytes())?;
            temp.flush()?;
            let file = temp.into_temp_path();
            cmd.env("AMDL_OVERWRITE_MANIFEST", file.as_os_str());
            manifest = Some(file);
        }
        let (mut read, write) = std::io::pipe()?;
        cmd.stdout(Stdio::from(write.try_clone()?))
            .stderr(Stdio::from(write));
        let mut child = cmd.spawn()?;
        drop(cmd);
        let (tx, rx) = mpsc::sync_channel(32);
        thread::spawn(move || {
            let mut buf = [0; 8192];
            while let Ok(n) = read.read(&mut buf) {
                if n == 0 || tx.send(buf[..n].to_vec()).is_err() {
                    break;
                }
            }
        });
        let start = Instant::now();
        let mut tick = start;
        let result = loop {
            if self.control.stopped() || start.elapsed() >= Duration::from_secs(3600) {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            match rx.recv_timeout(Duration::from_millis(80)) {
                Ok(chunk) => progress.feed(&chunk),
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    thread::sleep(Duration::from_millis(15))
                }
                _ => {}
            }
            if let Some(status) = child.try_wait()? {
                let deadline = Instant::now() + Duration::from_secs(2);
                while Instant::now() < deadline {
                    match rx.recv_timeout(Duration::from_millis(60)) {
                        Ok(chunk) => progress.feed(&chunk),
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        _ => {}
                    }
                }
                break Some(status);
            }
            if tick.elapsed() >= Duration::from_secs(1) {
                let _ = lock(&self.db).execute(
                    "UPDATE jobs SET log=?,tracks=? WHERE id=?",
                    params![progress.log, json!(progress.tracks).to_string(), job.id],
                );
                tick = Instant::now();
            }
        };
        drop(manifest);
        progress.complete();
        let [done, total, warnings, errors] = progress.summary;
        let success = result.is_some_and(|s| s.success()) && done > 0 && errors == 0;
        let message = if success {
            let mut report = format!("处理完成 {done}/{total}");
            if warnings > 0 {
                report.push_str(&format!("，{warnings} 项提示"));
            }
            report
        } else if self.control.stopped() {
            "服务停止，任务中断".into()
        } else if let Some(s) = result {
            format!("下载器退出码 {}，请查看日志", s.code().unwrap_or(-1))
        } else {
            "任务超过 1 小时".into()
        };
        lock(&self.db).execute(
            "UPDATE jobs SET state=?,message=?,log=?,tracks=? WHERE id=?",
            params![
                if success { "completed" } else { "failed" },
                message,
                progress.log,
                serde_json::to_string(&progress.tracks)?,
                job.id
            ],
        )?;
        Ok(())
    }
}
