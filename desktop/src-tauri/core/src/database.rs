use super::{App, Result, bad, conflict, lock, missing, now, string, valid_id};
use super::{
    audio::audio_path,
    catalog::{catalog_key, tracks},
};
use rusqlite::{Connection, OptionalExtension, Row, TransactionBehavior, params};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    time::Duration,
};

pub fn open(dir: &Path) -> Result<Connection> {
    let mut db = Connection::open(dir.join("jobs.sqlite3"))?;
    db.busy_timeout(Duration::from_secs(5))?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let history_exists: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='link_history')",
        [],
        |r| r.get(0),
    )?;
    tx.execute_batch("
        CREATE TABLE IF NOT EXISTS jobs (
            id INTEGER PRIMARY KEY, url TEXT NOT NULL, format TEXT NOT NULL, created INTEGER NOT NULL,
            state TEXT NOT NULL DEFAULT 'queued',log TEXT NOT NULL DEFAULT '', message TEXT NOT NULL DEFAULT '',
            tracks TEXT NOT NULL DEFAULT '[]',directory TEXT NOT NULL DEFAULT '',
            overwrite_files TEXT NOT NULL DEFAULT '{}',title TEXT NOT NULL DEFAULT ''
        );
        CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY,value TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS link_history (id INTEGER PRIMARY KEY,url TEXT NOT NULL UNIQUE,
            title TEXT NOT NULL DEFAULT '',alias TEXT NOT NULL DEFAULT '',last_used INTEGER NOT NULL);")?;
    let columns = tx
        .prepare("PRAGMA table_info(jobs)")?
        .query_map([], |row| row.get::<_, String>(1))?
        .collect::<rusqlite::Result<HashSet<_>>>()?;
    for (field, default) in [
        ("tracks", "[]"),
        ("directory", ""),
        ("overwrite_files", "{}"),
        ("title", ""),
    ] {
        if !columns.contains(field) {
            tx.execute(
                &format!("ALTER TABLE jobs ADD COLUMN {field} TEXT NOT NULL DEFAULT '{default}'"),
                [],
            )?;
        }
    }
    if !history_exists {
        tx.execute("INSERT INTO link_history(url,last_used) SELECT url,MAX(created) FROM jobs GROUP BY url",[])?;
    }
    if !columns.contains("title") {
        tx.execute("UPDATE jobs SET title=COALESCE((SELECT title FROM link_history WHERE url=jobs.url),'')",[])?;
    }
    for table in ["jobs", "link_history"] {
        tx.execute(&format!("INSERT INTO settings(key,value) VALUES (?, (SELECT COALESCE(MAX(id),0) FROM {table}))
            ON CONFLICT(key) DO UPDATE SET value=MAX(CAST(value AS INTEGER), CAST(excluded.value AS INTEGER))"),
            [format!("{table}_sequence")])?;
    }
    tx.execute(
        "UPDATE jobs SET state='failed',message='服务重启，任务中断' WHERE state='running'",
        [],
    )?;
    tx.commit()?;
    Ok(db)
}
pub fn get(db: &Connection, key: &str) -> Result<String> {
    Ok(db
        .query_row("SELECT value FROM settings WHERE key=?", [key], |r| {
            r.get(0)
        })
        .optional()?
        .unwrap_or_default())
}
pub fn set(db: &Connection, key: &str, value: &str) -> Result<()> {
    db.execute("INSERT INTO settings(key,value) VALUES (?,?) ON CONFLICT(key) DO UPDATE SET value=excluded.value",[key,value])?;
    Ok(())
}
pub fn audio_format(s: &str) -> bool {
    matches!(s, "alac" | "aac" | "atmos")
}
pub fn defaults(db: &Connection) -> Result<(String, String)> {
    let f = get(db, "download_format")?;
    Ok((
        get(db, "download_directory")?,
        if audio_format(&f) { f } else { "alac".into() },
    ))
}
pub fn next(db: &Connection, table: &str) -> Result<i64> {
    Ok(db.query_row("UPDATE settings SET value=CAST(value AS INTEGER)+1 WHERE key=? RETURNING CAST(value AS INTEGER)",
        [format!("{table}_sequence")],|row|row.get(0))?)
}
pub fn remember(db: &Connection, url: &str, title: &str) -> Result<()> {
    let i = next(db, "link_history")?;
    db.execute("INSERT INTO link_history(id,url,title,last_used) VALUES(?,?,?,?)
        ON CONFLICT(url) DO UPDATE SET title=COALESCE(NULLIF(excluded.title,''), link_history.title),
        last_used=MAX(excluded.last_used,link_history.last_used)",params![i,url,title,now()])?;
    Ok(())
}

#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pub id: i64,
    pub url: String,
    pub format: String,
    pub state: String,
    pub dir: String,
    pub tracks: String,
    pub log: String,
    pub manifest: String,
}
const FIELDS: &str = "SELECT id,url,format,state,directory,tracks,log,overwrite_files FROM jobs";
fn job(row: &Row<'_>) -> rusqlite::Result<Job> {
    Ok(Job {
        id: row.get(0)?,
        url: row.get(1)?,
        format: row.get(2)?,
        state: row.get(3)?,
        dir: row.get(4)?,
        tracks: row.get(5)?,
        log: row.get(6)?,
        manifest: row.get(7)?,
    })
}
pub fn by_id(db: &Connection, id: i64) -> Result<Job> {
    db.query_row(&format!("{FIELDS} WHERE id=?"), [id], job)
        .optional()?
        .ok_or_else(|| missing("任务不存在。"))
}
pub fn records(db: &Connection, filter: &'static str) -> Result<Vec<Job>> {
    let mut stmt = db.prepare(&format!("{FIELDS} {filter}"))?;
    Ok(stmt.query_map([], job)?.collect::<rusqlite::Result<_>>()?)
}
pub fn jobs(db: &Connection) -> Result<Value> {
    let mut stmt = db.prepare(
        "SELECT j.id,j.url,format,created,state,message,directory,
        COALESCE(NULLIF(j.title,''),h.title,''), COALESCE(alias,'') FROM jobs j
        LEFT JOIN link_history h ON j.url=h.url ORDER BY j.id DESC LIMIT 100",
    )?;
    let fields = [
        "id",
        "url",
        "format",
        "created",
        "state",
        "message",
        "directory",
        "title",
        "alias",
    ];
    let values = stmt
        .query_map([], |r| {
            let mut v = json!({});
            for (i, name) in fields.iter().enumerate() {
                v[*name] = if i == 0 || i == 3 {
                    Value::from(r.get::<_, i64>(i)?)
                } else {
                    Value::from(r.get::<_, String>(i)?)
                };
            }
            Ok(v)
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(Value::Array(values))
}
pub fn history(db: &Connection) -> Result<Vec<Value>> {
    let mut stmt = db.prepare(
        "SELECT id,url,title,alias,last_used FROM link_history ORDER BY last_used DESC,id DESC",
    )?;
    Ok(stmt.query_map([],|r|Ok(json!({"id":r.get::<_,i64>(0)?,"url":r.get::<_,String>(1)?,
        "title":r.get::<_,String>(2)?,"alias":r.get::<_,String>(3)?,"last_used":r.get::<_,i64>(4)?})))?
        .collect::<rusqlite::Result<_>>()?)
}
pub fn alias(db: &Connection, id: i64, v: &Value) -> Result<Value> {
    let alias = v["alias"]
        .as_str()
        .filter(|s| s.chars().count() <= 80 && !s.chars().any(char::is_control))
        .ok_or_else(|| bad("别名应为一行文字，最多 80 个字。"))?
        .trim();
    if db.execute(
        "UPDATE link_history SET alias=? WHERE id=?",
        params![alias, id],
    )? == 0
    {
        return Err(missing("历史链接不存在。"));
    }
    Ok(json!({"alias":alias}))
}
pub fn cancel(db: &Connection, id: i64) -> Result<Value> {
    if db.execute(
        "UPDATE jobs SET state='cancelled' WHERE id=? AND state='queued'",
        [id],
    )? == 0
    {
        return Err(conflict("任务已经开始或不在队列中。"));
    }
    Ok(json!({"cancelled":true}))
}

fn dedupe_history(db: &Connection) -> Result<usize> {
    let mut keep: HashMap<String, Value> = HashMap::new();
    let mut removed = 0;
    for h in history(db)? {
        let key = catalog_key(string(&h, "url"));
        let Some(v) = keep.get_mut(&key) else {
            keep.insert(key, h);
            continue;
        };
        for name in ["alias", "title"] {
            if string(v, name).is_empty() {
                v[name] = h[name].clone();
            }
        }
        db.execute(
            "UPDATE link_history SET title=?,alias=? WHERE id=?",
            params![string(v, "title"), string(v, "alias"), v["id"].as_i64()],
        )?;
        removed += db.execute("DELETE FROM link_history WHERE id=?", [h["id"].as_i64()])?;
    }
    Ok(removed)
}

type Key = (String, String, String);
fn groups(db: &Connection) -> Result<HashMap<Key, Vec<Job>>> {
    let mut out = HashMap::<Key, Vec<Job>>::new();
    for j in records(db, "ORDER BY id")? {
        out.entry((catalog_key(&j.url), j.format.clone(), j.dir.clone()))
            .or_default()
            .push(j);
    }
    Ok(out)
}
fn score(j: &Job) -> (usize, bool, bool, usize, std::cmp::Reverse<i64>) {
    let items = tracks(&j.tracks);
    let local = items
        .iter()
        .filter(|t| {
            j.format != "mv" && t.state == "completed" && audio_path(&j.dir, &t.path).is_some()
        })
        .count();
    (
        local,
        j.state == "queued",
        j.state == "completed",
        items.len(),
        std::cmp::Reverse(j.id),
    )
}
fn dedupe_jobs(app: &App) -> Result<Value> {
    // File checks may block on removable volumes. Recheck the rows in the transaction.
    let snapshot = groups(&lock(&app.db))?;
    let mut winners = HashMap::new();
    for (k, list) in &snapshot {
        if list.len() < 2 || list.iter().any(|j| j.state == "running") {
            continue;
        }
        if let Some(job) = list.iter().max_by_key(|j| score(j)) {
            winners.insert(k, job.id);
        }
    }
    let mut db = lock(&app.db);
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let (mut removed, mut skipped) = (0, 0);
    for (key, list) in groups(&tx)? {
        if list.len() < 2 {
            continue;
        }
        if let Some(&id) = winners.get(&key)
            && Some(&list) == snapshot.get(&key)
        {
            for j in list {
                if j.id != id {
                    removed +=
                        tx.execute("DELETE FROM jobs WHERE id=? AND state!='running'", [j.id])?;
                }
            }
        } else {
            skipped += list.len() - 1;
        }
    }
    tx.commit()?;
    Ok(json!({"removed":removed,"skipped":skipped}))
}
pub fn manage(app: &App, jobs: bool, input: &Value) -> Result<Value> {
    let action = string(input, "action");
    let id = input["id"].as_i64().unwrap_or_default();
    if input["confirm"] != true || !matches!(action, "delete" | "clear" | "dedupe") {
        return Err(bad("请确认要执行的清理操作。"));
    }
    if action == "delete" && !valid_id(id) {
        return Err(bad("记录编号无效。"));
    }
    if jobs && action == "dedupe" {
        return dedupe_jobs(app);
    }
    let mut db = lock(&app.db);
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let mut skipped = 0;
    let removed = match (jobs, action) {
        (true, "delete") => {
            skipped = tx.query_row(
                "SELECT COUNT(*) FROM jobs WHERE id=? AND state='running'",
                [id],
                |r| r.get::<_, i64>(0),
            )?;
            tx.execute("DELETE FROM jobs WHERE id=? AND state!='running'", [id])?
        }
        (true, _) => tx.execute(
            "DELETE FROM jobs WHERE state IN ('completed','failed','cancelled')",
            [],
        )?,
        (false, "delete") => tx.execute("DELETE FROM link_history WHERE id=?", [id])?,
        (false, "clear") => tx.execute("DELETE FROM link_history", [])?,
        _ => dedupe_history(&tx)?,
    };
    tx.commit()?;
    Ok(json!({"removed":removed,"skipped":skipped}))
}
