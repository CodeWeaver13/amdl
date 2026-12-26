use super::*;
use crate::catalog::{Link, Track, catalog_key};
use reqwest::blocking::{Client, Response};
use rusqlite::params;
use std::sync::mpsc::{self, Receiver};
use tempfile::tempdir;

const SAMPLE: &str = "https://music.apple.com/cn/album/test/123";
fn temp_dir(path: &Path) -> PathBuf {
    fs::create_dir_all(path).unwrap_or_else(|e| panic!("test folder {path:?}: {e}"));
    profile::canonical(path).unwrap()
}
fn open(resources: PathBuf, home: PathBuf) -> (Studio, Receiver<DesktopEvent>) {
    let (tx, rx) = mpsc::channel();
    let static_dir = temp_dir(&resources.join("static"));
    fs::write(
        static_dir.join("index.html"),
        include_bytes!("../../../../static/index.html"),
    )
    .unwrap();
    fs::write(
        static_dir.join("app.js"),
        include_bytes!("../../../../static/app.js"),
    )
    .unwrap();
    fs::write(
        static_dir.join("app.css"),
        include_bytes!("../../../../static/app.css"),
    )
    .unwrap();
    fs::write(resources.join("config.default.yaml"), "paths: {}\n").unwrap();
    (Studio::start(resources, home, tx, false).unwrap(), rx)
}
struct Session {
    studio: Studio,
    events: Receiver<DesktopEvent>,
    client: Client,
    origin: String,
    cookie: String,
    dir: PathBuf,
    _temp: tempfile::TempDir,
}
impl Session {
    fn new() -> Self {
        let tmp = tempdir().unwrap();
        let dir = temp_dir(&tmp.path().join("测试 音频"));
        let (studio, events) = open(tmp.path().join("resources"), tmp.path().join("profile"));
        let client = Client::builder()
            .timeout(Duration::from_secs(10))
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();
        let origin = format!("http://{}", studio.app.host);
        let entry = client.get(studio.start_url()).send().unwrap();
        assert_eq!(entry.status(), 303);
        let raw = entry.headers()["set-cookie"].to_str().unwrap();
        assert!(raw.contains("HttpOnly") && raw.contains("SameSite=Strict"));
        let cookie = raw.split(';').next().unwrap().to_owned();
        Self {
            studio,
            events,
            client,
            origin,
            cookie,
            dir,
            _temp: tmp,
        }
    }
    fn get(&self, route: &str) -> reqwest::blocking::RequestBuilder {
        self.client
            .get(format!("{}{route}", self.origin))
            .header("Cookie", &self.cookie)
    }
    fn read(&self, route: &str) -> Value {
        self.get(route)
            .send()
            .unwrap()
            .error_for_status()
            .unwrap()
            .json()
            .unwrap()
    }
    fn post(&self, route: &str, data: Value) -> Response {
        self.client
            .post(format!("{}{route}", self.origin))
            .header("Origin", &self.origin)
            .header("Cookie", &self.cookie)
            .json(&data)
            .send()
            .unwrap()
    }
    fn add(&self, id: i64, state: &str) {
        let db = lock(&self.studio.app.db);
        db.execute("INSERT INTO jobs(id,url,created,format,state,directory,tracks) VALUES(?,?,100,'alac',?,?,?)",
            params![id,SAMPLE,state,self.dir.to_string_lossy(),r#"[{"number":1,"id":"77","name":"track","state":"completed","path":"file.mp3"}]"#]).unwrap();
    }
}

#[test]
fn migration_keeps_sequences_aliases_and_marks_interrupted() {
    let tmp = tempdir().unwrap();
    let legacy = Connection::open(tmp.path().join("jobs.sqlite3")).unwrap();
    legacy.execute_batch("CREATE TABLE jobs(id INTEGER PRIMARY KEY,url TEXT NOT NULL,format TEXT NOT NULL,created INTEGER NOT NULL,state TEXT NOT NULL,log TEXT NOT NULL,message TEXT NOT NULL);
        INSERT INTO jobs VALUES (7,'https://music.apple.com/cn/album/123','alac',100,'completed','','');
        INSERT INTO jobs VALUES (8,'https://music.apple.com/cn/album/123','alac',110,'running','','');").unwrap();
    drop(legacy);
    let db = database::open(tmp.path()).unwrap();
    assert_eq!(database::jobs(&db).unwrap()[0]["state"], "failed");
    assert_eq!(database::jobs(&db).unwrap()[1]["id"], 7);
    assert_eq!(database::history(&db).unwrap()[0]["last_used"], 110);
    assert_eq!(database::next(&db, "jobs").unwrap(), 9);
    database::alias(&db, 1, &json!({"alias":"别名"})).unwrap();
    drop(db);
    let db = database::open(tmp.path()).unwrap();
    assert_eq!(database::history(&db).unwrap()[0]["alias"], "别名");
    assert_eq!(database::next(&db, "jobs").unwrap(), 10);
}
#[test]
fn userdata_is_copied_on_restart_and_original_is_retained() {
    let tmp = tempdir().unwrap();
    let home = temp_dir(&tmp.path().join("profile"));
    let new = temp_dir(&tmp.path().join("迁移 目录"));
    let first = Profile::open(&home).unwrap();
    assert!(Profile::open(&home).is_err());
    let names = [
        "jobs.sqlite3",
        "apple-account",
        "config.yaml",
        "wrapper-data.img",
        "cache/playback-cache/test",
        "logs/amdl-studio.log",
    ];
    for f in names {
        let path = home.join(f);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "synthetic").unwrap();
    }
    temp_dir(&home.join("cache/go-mod"));
    assert!(
        first
            .schedule(home.join("cache").to_str().unwrap())
            .is_err()
    );
    first.schedule(new.to_str().unwrap()).unwrap();
    assert_eq!(first.dir, home);
    drop(first);
    let next = Profile::open(&home).unwrap();
    assert_eq!(next.dir, new);
    for f in names {
        assert_eq!(
            fs::read(new.join(f)).unwrap(),
            fs::read(home.join(f)).unwrap()
        );
    }
    assert!(!new.join("cache/go-mod").exists());
    assert_eq!(next.status().unwrap()["pending"], "");
}
#[test]
fn occupied_destination_does_not_overwrite_or_move() {
    let tmp = tempdir().unwrap();
    let home = temp_dir(&tmp.path().join("data"));
    let dst = temp_dir(&tmp.path().join("dest"));
    let p = Profile::open(&home).unwrap();
    p.schedule(dst.to_str().unwrap()).unwrap();
    drop(p);
    fs::write(dst.join("keep"), "untouched").unwrap();
    let p = Profile::open(&home).unwrap();
    assert_eq!(p.dir, home);
    assert_eq!(fs::read_to_string(dst.join("keep")).unwrap(), "untouched");
    assert!(
        p.status().unwrap()["notice"]
            .as_str()
            .unwrap()
            .contains("未迁移")
    );
}
#[test]
fn link_identity_and_validation() {
    assert_eq!(
        catalog_key("https://music.apple.com/cn/album/测试/123?i=456&utm=1"),
        catalog_key("https://music.apple.com/cn/song/456")
    );
    assert_eq!(
        catalog_key("https://music.apple.com/cn/song/456"),
        "cn:song:456"
    );
    for input in [
        "http://music.apple.com/cn/album/1",
        "https://music.apple.com.invalid/cn/song/2",
        "https://music.apple.com/cn/artist/1?i=3",
        "https://music.apple.com/cn/album/abc",
        "https://music.apple.com/cn/album/1?i=bad",
    ] {
        assert!(Link::parse(input).is_err());
    }
    let al = Link::parse("https://music.apple.com/CN/album/示例/123?i=456&skip=1").unwrap();
    assert_eq!(al.region, "cn");
    assert!(!al.url.contains("skip="));
}
#[test]
fn event_stream_handles_chunking_cr_and_retries() {
    let mut progress = jobs::Progress::new(vec![Track {
        id: "123".into(),
        state: "queued".into(),
        number: 1,
        ..Default::default()
    }]);
    let line = "AMDL_TRACK {\"kind\":\"start\",\"id\":\"123\",\"number\":1,\"name\":\"测试\"}\rDownloading... 53%\rDownloading... 20%\r";
    for b in line.as_bytes().chunks(3) {
        progress.feed(b);
    }
    assert_eq!(progress.tracks[0].percent, Some(53));
    progress.feed(b"AMDL_TRACK {\"kind\":\"finish\",\"state\":\"completed\",\"path\":\"sample.m4a\"}\nCompleted: 1/1, Warnings: 0, Errors: 0\n");
    assert_eq!(progress.tracks[0].path, "sample.m4a");
    assert_eq!(progress.tracks[0].percent, Some(100));
    assert_eq!(progress.summary, [1, 1, 0, 0]);
    assert!(!progress.log.contains("AMDL_TRACK"));
    let old = jobs::legacy(
        "Track 1 of 1: song\n1. abc\nCompleted: 1/1, Warnings: 0, Errors: 0",
        "completed",
    );
    assert_eq!(old[0].percent, Some(100));
}
#[test]
fn desktop_bootstrap_and_origin_rules() {
    let session = Session::new();
    let addr = format!("{}/api/status", session.origin);
    assert_eq!(session.client.get(&addr).send().unwrap().status(), 403);
    assert_eq!(
        session
            .get("/api/status")
            .header("host", "other.invalid")
            .send()
            .unwrap()
            .status(),
        403
    );
    let status = session.read("/api/status");
    assert_eq!(status["desktop"], true);
    assert_eq!(status["studio_version"], VERSION);
    assert_eq!(
        session.get("/").send().unwrap().headers()["cache-control"],
        "no-store"
    );
    let url = format!("{}/api/settings/format", session.origin);
    let post = || session.client.post(&url).header("cookie", &session.cookie);
    assert_eq!(
        post()
            .json(&json!({"format":"aac"}))
            .send()
            .unwrap()
            .status(),
        403
    );
    assert_eq!(
        post()
            .header("Origin", "https://example.invalid")
            .json(&json!({}))
            .send()
            .unwrap()
            .status(),
        403
    );
    assert_eq!(
        post()
            .header("Origin", &session.origin)
            .body("{}")
            .send()
            .unwrap()
            .status(),
        415
    );
    assert_eq!(
        session
            .post("/api/jobs", json!({"links":"x".repeat(26000)}))
            .status(),
        400
    );
    assert_eq!(
        session.get("/config.default.yaml").send().unwrap().status(),
        404
    );
}
#[test]
fn directory_preferences_and_window_actions() {
    let s = Session::new();
    assert_eq!(
        s.post("/api/settings/format", json!({"format":"aac"}))
            .status(),
        200
    );
    assert_eq!(
        s.post("/api/settings/format", json!({"format":"oops"}))
            .status(),
        400
    );
    assert_eq!(
        s.post("/api/settings/directory", json!({"directory":s.dir}))
            .status(),
        200
    );
    let data = s.read("/api/status");
    assert_eq!(data["download_format"], "aac");
    assert_eq!(data["directory"], json!(s.dir));
    assert_eq!(s.post("/api/desktop/pick-folder", json!({})).status(), 202);
    assert_eq!(s.events.recv().unwrap(), DesktopEvent::PickDownloads);
    assert_eq!(
        s.post("/api/desktop/open-downloads", json!({})).status(),
        202
    );
    assert_eq!(
        s.events.recv().unwrap(),
        DesktopEvent::OpenDownloads(s.dir.clone())
    );
    assert_eq!(
        s.post(
            "/api/desktop/source-pane",
            json!({"visible":true,"bounds":[2,2,500,0],"url":SAMPLE})
        )
        .status(),
        400
    );
    let bounds = [2, 2, 500, 400];
    assert_eq!(
        s.post(
            "/api/desktop/source-pane",
            json!({"visible":true,"bounds":bounds,"url":SAMPLE})
        )
        .status(),
        202
    );
    assert_eq!(
        s.events.recv().unwrap(),
        DesktopEvent::SourcePane(json!({"url":SAMPLE,"bounds":bounds}))
    );
}
#[test]
fn queue_preserves_running_records_and_download_folders() {
    let s = Session::new();
    s.add(1, "running");
    s.add(2, "queued");
    s.add(3, "completed");
    let new = temp_dir(&s.dir.join("new"));
    s.post("/api/settings/directory", json!({"directory":new}));
    assert_eq!(
        s.post("/api/desktop/open-downloads", json!({"job":3}))
            .status(),
        202
    );
    assert_eq!(
        s.events.recv().unwrap(),
        DesktopEvent::OpenDownloads(s.dir.clone())
    );
    assert_eq!(s.post("/api/jobs/2/cancel", json!({})).status(), 200);
    assert_eq!(s.post("/api/jobs/2/cancel", json!({})).status(), 409);
    assert_eq!(
        s.post("/api/jobs/manage", json!({"action":"clear"}))
            .status(),
        400
    );
    assert_eq!(
        s.post("/api/jobs/manage", json!({"action":"clear","confirm":true}))
            .json::<Value>()
            .unwrap()["removed"],
        2
    );
    assert_eq!(s.read("/api/jobs")[0]["state"], "running");
}
#[test]
fn local_playback_supports_byte_ranges_without_exposing_paths() {
    let s = Session::new();
    s.add(1, "completed");
    s.add(2, "completed");
    fs::write(s.dir.join("file.mp3"), b"abcdefghij").unwrap();
    let response = s
        .get("/api/audio/1/0")
        .header("Range", "bytes=2-4")
        .send()
        .unwrap();
    assert_eq!(response.status(), 206);
    assert_eq!(response.headers()["content-range"], "bytes 2-4/10");
    assert_eq!(response.text().unwrap(), "cde");
    assert_eq!(
        s.get("/api/audio/1/0")
            .header("Range", "bytes=-2")
            .send()
            .unwrap()
            .text()
            .unwrap(),
        "ij"
    );
    assert_eq!(
        s.get("/api/audio/1/0")
            .header("Range", "bytes=9-3")
            .send()
            .unwrap()
            .status(),
        416
    );
    assert!(s.read("/api/jobs/1")["tracks"][0].get("path").is_none());
    assert_eq!(s.read("/api/playback")["aliases"]["2:0"], "1:0");
    assert!(audio::audio_path(s.dir.to_str().unwrap(), "../file.mp3").is_none());
    let old = overwrite::snapshot(s.dir.to_str().unwrap(), "file.mp3", &Track::default()).unwrap();
    fs::write(s.dir.join("file.mp3"), b"changed").unwrap();
    let current =
        overwrite::snapshot(s.dir.to_str().unwrap(), "file.mp3", &Track::default()).unwrap();
    assert_ne!(old, current);
}
#[test]
fn captures_audio_properties() {
    let p = audio::properties(
        "  Duration: 00:02:23.98\n    Stream #0:0: Audio: alac, 48000 Hz, stereo, s32p (24 bit)\n",
    );
    assert_eq!(p["codec"], "ALAC");
    assert_eq!(p["sample_rate"], 48000);
    assert_eq!(p["bit_depth"], 24);
    assert_eq!(p["duration_seconds"], 144);
}
#[test]
fn login_validation_and_update_controls_use_no_real_account() {
    let s = Session::new();
    assert_eq!(
        s.post(
            "/api/login",
            json!({"action":"start","account":" ","password":"invalid"})
        )
        .status(),
        400
    );
    assert_eq!(
        s.post(
            "/api/login",
            json!({"action":"code","code":"123456","token":"not-an-attempt"})
        )
        .status(),
        409
    );
    assert_eq!(
        s.post(
            "/api/login",
            json!({"action":"cancel","token":"not-an-attempt"})
        )
        .status(),
        409
    );
    assert_eq!(s.post("/api/logout", json!({})).status(), 400);
    assert_eq!(
        s.post(
            "/api/settings/update",
            json!({"action":"install","version":"v0.0.1"})
        )
        .status(),
        400
    );
    let data = s.read("/api/studio/update");
    assert_eq!(data["current"], VERSION);
    assert_eq!(data["supported"], false);
    assert_eq!(
        s.post("/api/studio/update", json!({"action":"invalid"}))
            .status(),
        400
    );
    assert_eq!(s.read("/api/login")["account"], "");
}
#[test]
fn guest_uses_relative_profile_disk_and_private_local_port() {
    let tmp = tempdir().unwrap();
    let root = temp_dir(&tmp.path().join("Program Files/AMDL Studio/amdl-runtime"));
    let qemu = temp_dir(&root.join("wrapper/qemu"));
    temp_dir(&qemu.join("share"));
    fs::write(engine::executable(&qemu, "qemu-system-x86_64"), "test").unwrap();
    let dir = temp_dir(&tmp.path().join("用户资料"));
    let cmd = device::runtime_command(&root, &dir, Some(43210)).unwrap();
    assert_eq!(cmd.get_current_dir(), Some(dir.as_path()));
    let args: Vec<_> = cmd
        .get_args()
        .map(|s| s.to_string_lossy().into_owned())
        .collect();
    assert!(args.iter().any(|s| s.contains("127.0.0.1:43210-:8080")));
    assert!(
        args.iter()
            .any(|s| s.contains("\"filename\":\"wrapper-data.img\""))
    );
    assert!(args.iter().all(|s| !s.contains(r"\\?\")));
}
#[cfg(windows)]
#[test]
fn windows_verbatim_paths() {
    for (raw, want) in [
        (r"\\?\C:\App Folder\Studio", r"C:\App Folder\Studio"),
        (r"\\?\UNC\server\share\Folder", r"\\server\share\Folder"),
        (r"\\?\Volume{test}", r"\\?\Volume{test}"),
    ] {
        assert_eq!(profile::normal(Path::new(raw)), Path::new(want));
    }
}
#[cfg(unix)]
#[test]
fn audio_rejects_symlinks_that_leave_the_selected_folder() {
    let t = tempdir().unwrap();
    let dir = temp_dir(&t.path().join("music"));
    let other = t.path().join("outside.mp3");
    fs::write(&other, "fake").unwrap();
    std::os::unix::fs::symlink(other, dir.join("shortcut.mp3")).unwrap();
    assert!(audio::audio_path(dir.to_str().unwrap(), "shortcut.mp3").is_none());
}

#[cfg(unix)]
fn tool(resources: &Path, name: &str, script: &str) {
    use std::os::unix::fs::PermissionsExt;
    let path = resources.join("bin").join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}
#[cfg(unix)]
fn catalog_fixture(s: &Session) {
    tool(
        &s.studio.app.resources,
        "amdl-catalog",
        r#"
case "$1" in
  search) echo '[{"name":"Studio Test","url":"https://music.apple.com/cn/artist/321"}]' ;;
  artist) echo '{"artist":{"name":"Studio Test","url":"https://music.apple.com/cn/artist/321"},"albums":[{"name":"Early","date":"2020"},{"name":"Recent","date":"2024"}]}' ;;
  plan) cat >/dev/null; echo '[{"title":"sample","album":{"name":"sample","artist":"test"},"tracks":[{"number":1,"id":"77","name":"track"}]}]' ;;
esac"#,
    );
}
#[cfg(unix)]
#[test]
fn catalog_queue_overwrite_and_duplicate_rules() {
    let s = Session::new();
    catalog_fixture(&s);
    assert_eq!(s.post("/api/jobs", json!({"links":SAMPLE})).status(), 400);
    assert_eq!(
        s.post("/api/settings/directory", json!({"directory":s.dir}))
            .status(),
        200
    );
    let result = s
        .post("/api/catalog", json!({"query":"test"}))
        .json::<Value>()
        .unwrap();
    assert_eq!(result["artists"][0]["name"], "Studio Test");
    let result = s
        .post(
            "/api/catalog",
            json!({"query":"https://music.apple.com/cn/artist/321"}),
        )
        .json::<Value>()
        .unwrap();
    assert_eq!(result["albums"][0]["name"], "Recent");
    let first = s.post("/api/jobs", json!({"links":SAMPLE}));
    assert_eq!(first.status(), 201);
    let id = first.json::<Value>().unwrap()["ids"][0].as_i64().unwrap();
    let again = s
        .post("/api/jobs", json!({"links":SAMPLE}))
        .json::<Value>()
        .unwrap();
    assert_eq!(again["duplicates"], 1);
    let raw = r#"[{"number":1,"id":"77","name":"track","state":"completed","path":"file.mp3"}]"#;
    lock(&s.studio.app.db)
        .execute(
            "UPDATE jobs SET state='completed',tracks=? WHERE id=?",
            params![raw, id],
        )
        .unwrap();
    fs::write(s.dir.join("file.mp3"), b"old").unwrap();
    let offer = s
        .post("/api/jobs", json!({"repeat_job":id}))
        .json::<Value>()
        .unwrap();
    let key = &offer["confirmation"]["token"];
    assert!(key.is_string());
    fs::write(s.dir.join("file.mp3"), b"changed afterwards").unwrap();
    let second = s
        .post("/api/jobs", json!({"token":key,"overwrite":"replace"}))
        .json::<Value>()
        .unwrap();
    assert_eq!(second["confirmation"]["changed"], true);
    assert_eq!(
        s.post("/api/jobs", json!({"token":key,"overwrite":"replace"}))
            .status(),
        400
    );
    let keep = s
        .post(
            "/api/jobs",
            json!({"token":second["confirmation"]["token"],"overwrite":"keep"}),
        )
        .json::<Value>()
        .unwrap();
    assert_eq!(keep["kept"], 1);
    assert_eq!(
        fs::read(s.dir.join("file.mp3")).unwrap(),
        b"changed afterwards"
    );
}
#[cfg(unix)]
#[test]
fn worker_records_synthetic_events_from_cli_without_network() {
    let s = Session::new();
    let app = &s.studio.app;
    s.add(1, "running");
    tool(
        &app.resources,
        "amdl",
        r#"
echo 'AMDL_TRACK {"kind":"start","number":1,"id":"77","name":"track"}'
echo 'Downloading... 99%'
echo 'AMDL_TRACK {"kind":"finish","state":"completed","path":"file.mp3"}'
echo 'Completed: 1/1, Warnings: 0, Errors: 0'
"#,
    );
    let job = database::by_id(&lock(&app.db), 1).unwrap();
    app.execute_job(&job, "http://127.0.0.1:1").unwrap();
    assert_eq!(s.read("/api/jobs")[0]["state"], "completed");
    assert_eq!(s.read("/api/jobs/1")["tracks"][0]["percent"], 100);
}
#[cfg(unix)]
#[test]
#[ignore = "Manual local browser fixture. Uses temporary state and mock tools only."]
fn browser_fixture() {
    let work = PathBuf::from(std::env::var_os("STUDIO_BROWSER_FIXTURE").unwrap());
    let s = Session::new();
    catalog_fixture(&s);
    tool(
        &s.studio.app.resources,
        "amdl",
        "echo 'amdl v0.1.4 fixture'",
    );
    let resources = s.studio.app.resources.join("static");
    for font in ["noto-sans-sc.woff2", "noto-sans-sc-text.woff2"] {
        fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../../static")
                .join(font),
            resources.join(font),
        )
        .unwrap();
    }
    fs::write(
        work.join("session.json"),
        json!({"url":s.studio.start_url(),"dir":s.dir}).to_string(),
    )
    .unwrap();
    let start = std::time::Instant::now();
    while start.elapsed() < Duration::from_secs(160) && !work.join("done").exists() {
        thread::sleep(Duration::from_millis(150));
    }
}

#[test]
fn shutdown_interrupts_long_update_wait_without_consuming_jobs() {
    let control = Arc::new(Control::default());
    let other = control.clone();
    let (tx, rx) = mpsc::channel();
    let handle = thread::spawn(move || {
        other.wait_for_exit(Duration::from_secs(3600));
        tx.send(other.stopped()).unwrap();
    });
    control.wake();
    assert!(rx.recv_timeout(Duration::from_millis(50)).is_err());
    assert!(*lock(&control.pending));
    control.stop();
    assert!(rx.recv_timeout(Duration::from_secs(2)).unwrap());
    handle.join().unwrap();
}
#[test]
fn history_cleanup_merges_equivalent_links_and_preserves_alias() {
    let s = Session::new();
    let app = &s.studio.app;
    let one = "https://music.apple.com/cn/album/test/1?i=2";
    let two = "https://music.apple.com/cn/song/test/2";
    {
        let db = lock(&app.db);
        database::remember(&db, one, "track").unwrap();
        database::alias(&db, 1, &json!({"alias":"标题"})).unwrap();
        database::remember(&db, two, "").unwrap();
    }
    let result = s
        .post(
            "/api/history/manage",
            json!({"confirm":true,"action":"dedupe"}),
        )
        .json::<Value>()
        .unwrap();
    assert_eq!(result["removed"], 1);
    let history = s.read("/api/history");
    assert_eq!(history[0]["alias"], "标题");
    assert_eq!(history[0]["title"], "track");
    assert_eq!(history[0]["url"], two);
}
#[cfg(unix)]
#[test]
fn interactive_prompts_are_private_and_can_span_reads() {
    use zeroize::Zeroizing;
    let s = Session::new();
    let app = &s.studio.app;
    let qemu = temp_dir(&app.resources.join("wrapper/qemu"));
    tool(
        &qemu,
        "qemu-system-x86_64",
        r#"
printf 'Apple Music 账'
sleep 0.06
printf '号: '
IFS= read -r name || exit 1
printf 'Apple Music 密码: '
IFS= read -r input || exit 1
printf '2FA code:'
IFS= read -r confirm || exit 1
[ "$name" = 'test@example.invalid' ] && [ "$input" = 'synthetic-password' ] && [ "$confirm" = '123456' ] || exit 2
printf 'Apple Music 登录程序已退出（0）'
"#,
    );
    let (tx, rx) = mpsc::sync_channel(1);
    let helper = app.clone();
    let path = s.dir.clone();
    let task = thread::spawn(move || {
        helper.prompt(
            &path,
            "test@example.invalid",
            Zeroizing::new("synthetic-password".into()),
            rx,
        )
    });
    let start = std::time::Instant::now();
    while lock(&app.login).phase_for_test() != "code" {
        assert!(start.elapsed() < Duration::from_secs(4));
        thread::sleep(Duration::from_millis(20));
    }
    tx.send(Zeroizing::new("123456".into())).unwrap();
    task.join().unwrap().unwrap();
    let log = fs::read_to_string(app.profile.dir.join("logs/amdl-studio.log")).unwrap();
    assert!(
        !log.contains("synthetic-password")
            && !log.contains("test@example.invalid")
            && !log.contains("123456")
    );
}
