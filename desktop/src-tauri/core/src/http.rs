use super::{
    App, DesktopEvent, Error, Result, bad, catalog::Link, conflict, database, lock, missing,
    profile, string, valid_id,
};
use axum::{
    Json, Router,
    body::{Body, to_bytes},
    extract::{Request, State},
    http::{HeaderValue, Method, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde_json::{Value, json};
use std::{
    fs,
    net::TcpListener,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use subtle::ConstantTimeEq;
use tokio::sync::oneshot;

pub(crate) async fn serve(app: Arc<App>, listener: TcpListener, stop: oneshot::Receiver<()>) {
    let Ok(listener) = tokio::net::TcpListener::from_std(listener) else {
        return;
    };
    let router = Router::new().fallback(handle).with_state(app.clone());
    // Dropping the listener also stops idle keep-alive sockets on application exit.
    tokio::select! {
        result = std::future::IntoFuture::into_future(axum::serve(listener,router)) => {
            if result.is_err(){app.profile.log("本地服务意外停止");}
        }
        _ = stop => {}
    }
}

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        (self.0, Json(json!({"error":self.1}))).into_response()
    }
}
fn equal_key(key: &str, value: &str) -> bool {
    bool::from(key.as_bytes().ct_eq(value.as_bytes()))
}
fn forbid() -> Error {
    Error(StatusCode::FORBIDDEN, "请从 AMDL Studio 打开页面。".into())
}
async fn handle(State(app): State<Arc<App>>, req: Request) -> Response {
    let mut response = route(app, req)
        .await
        .unwrap_or_else(IntoResponse::into_response);
    let h = response.headers_mut();
    for (name, value) in [
        ("cache-control", "no-store"),
        ("x-content-type-options", "nosniff"),
        ("referrer-policy", "no-referrer"),
        ("cross-origin-resource-policy", "same-origin"),
        (
            "content-security-policy",
            "default-src 'self'; img-src 'self' https://*.mzstatic.com; object-src 'none'; frame-ancestors 'none'; base-uri 'none'",
        ),
    ] {
        h.insert(name, HeaderValue::from_static(value));
    }
    response
}
fn asset(path: &str) -> Option<(&'static str, &'static str)> {
    Some(match path {
        "/" => ("index.html", "text/html; charset=utf-8"),
        "/app.js" => ("app.js", "text/javascript; charset=utf-8"),
        "/app.css" => ("app.css", "text/css; charset=utf-8"),
        "/noto-sans-sc.woff2" => ("noto-sans-sc.woff2", "font/woff2"),
        "/noto-sans-sc-text.woff2" => ("noto-sans-sc-text.woff2", "font/woff2"),
        _ => return None,
    })
}
async fn route(app: Arc<App>, req: Request) -> Result<Response> {
    let (parts, body) = req.into_parts();
    let header = |k: header::HeaderName| {
        parts
            .headers
            .get(k)
            .and_then(|s| s.to_str().ok())
            .unwrap_or("")
    };
    if header(header::HOST) != app.host {
        return Err(forbid());
    }
    let path = parts.uri.path();
    if parts.method == Method::GET && path == "/desktop/start" {
        let k = parts
            .uri
            .query()
            .and_then(|q| q.strip_prefix("key="))
            .unwrap_or_default();
        if !equal_key(k, &app.key) {
            return Err(forbid());
        }
        let cookie = format!(
            "amdl_desktop_session={}; Path=/; HttpOnly; SameSite=Strict",
            app.key
        );
        return Ok((
            StatusCode::SEE_OTHER,
            [
                (header::SET_COOKIE, cookie),
                (header::LOCATION, "/".to_string()),
            ],
        )
            .into_response());
    }
    if !header(header::COOKIE).split(';').any(|pair| {
        pair.trim()
            .strip_prefix("amdl_desktop_session=")
            .is_some_and(|v| equal_key(v, &app.key))
    }) {
        return Err(forbid());
    }
    let head = parts.method == Method::HEAD;
    let mut input = None;
    if parts.method == Method::GET || head {
        if let Some((name, mime)) = asset(path) {
            let bytes = tokio::fs::read(app.resources.join("static").join(name)).await?;
            return Ok((
                [
                    (header::CONTENT_TYPE, mime.to_owned()),
                    (header::CONTENT_LENGTH, bytes.len().to_string()),
                ],
                if head {
                    Body::empty()
                } else {
                    Body::from(bytes)
                },
            )
                .into_response());
        }
        if let Some((id, idx)) = path
            .strip_prefix("/api/audio/")
            .and_then(|tail| tail.split_once('/'))
        {
            let id = number(id)?;
            let idx = idx
                .parse::<usize>()
                .ok()
                .filter(|n| *n < 100000)
                .ok_or_else(|| missing("曲目不存在。"))?;
            let range = header(header::RANGE).to_owned();
            return super::audio::stream(app, id, idx, range, head).await;
        }
        if head {
            return Err(missing("页面不存在。"));
        }
    } else if parts.method == Method::POST {
        if header(header::ORIGIN) != format!("http://{}", app.host) {
            return Err(forbid());
        }
        if !header(header::CONTENT_TYPE)
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .eq_ignore_ascii_case("application/json")
        {
            return Err(Error(
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                "请使用 JSON 提交。".into(),
            ));
        }
        let data = tokio::time::timeout(Duration::from_secs(12), to_bytes(body, 24_000))
            .await
            .map_err(|_| bad("提交超时。"))?
            .map_err(|_| bad("请求内容过大。"))?;
        let value: Value = serde_json::from_slice(&data)?;
        if !value.is_object() {
            return Err(bad("请求内容无效。"));
        }
        input = Some(value);
    } else {
        return Err(missing("页面不存在。"));
    }
    let path = path.to_owned();
    let (status, value) = tokio::task::spawn_blocking(move || {
        if app.control.stopped() {
            return Err(conflict("应用正在退出。"));
        }
        match input {
            Some(mut data) => app.post(&path, &mut data),
            None => app.get(&path).map(|v| (StatusCode::OK, v)),
        }
    })
    .await
    .map_err(|_| bad("无法处理请求。"))??;
    Ok((status, Json(value)).into_response())
}
fn number(input: &str) -> Result<i64> {
    input
        .parse::<i64>()
        .ok()
        .filter(|i| valid_id(*i) && i.to_string() == input)
        .ok_or_else(|| missing("记录不存在。"))
}
type Reply = Result<(StatusCode, Value)>;

impl App {
    fn get(self: &Arc<Self>, path: &str) -> Result<Value> {
        match path {
            "/api/status" => self.status(),
            "/api/login" => Ok(
                json!({"account":fs::read_to_string(self.profile.dir.join("apple-account")).unwrap_or_default().trim()}),
            ),
            "/api/settings/update" => Ok(self.engine_status()),
            "/api/studio/update" => Ok(self.updates.snapshot()),
            "/api/jobs" => database::jobs(&lock(&self.db)),
            "/api/history" => Ok(Value::Array(database::history(&lock(&self.db))?)),
            "/api/playback" => self.playback(),
            _ => {
                if let Some(id) = path.strip_prefix("/api/jobs/") {
                    self.job_info(number(id)?)
                } else {
                    Err(missing("页面不存在。"))
                }
            }
        }
    }
    fn post(self: &Arc<Self>, path: &str, input: &mut Value) -> Reply {
        use StatusCode as Code;
        let value = match path {
            "/api/jobs/manage" | "/api/history/manage" => {
                database::manage(self, path == "/api/jobs/manage", input)?
            }
            "/api/settings/directory" => {
                let dir = profile::folder(string(input, "directory"))?;
                database::set(
                    &lock(&self.db),
                    "download_directory",
                    &dir.to_string_lossy(),
                )?;
                self.control.wake();
                json!({"directory":dir})
            }
            "/api/settings/format" => {
                let format = string(input, "format");
                if !database::audio_format(format) {
                    return Err(bad("请选择 ALAC、AAC 或 Dolby Atmos。"));
                }
                database::set(&lock(&self.db), "download_format", format)?;
                json!({"format":format})
            }
            "/api/settings/update" => return Ok((Code::ACCEPTED, self.engine_update(input)?)),
            "/api/studio/update" => return Ok((Code::ACCEPTED, self.update_studio(input)?)),
            "/api/catalog" => self.catalog(input)?,
            "/api/login" => return self.login_action(input),
            "/api/logout" => {
                if input["confirm"] != true {
                    return Err(bad("请确认退出登录。"));
                }
                self.logout()?;
                json!({"signed_in":false})
            }
            "/api/jobs" => return self.enqueue(input),
            "/api/desktop/userdata" => self.profile.schedule(string(input, "directory"))?,
            _ => {
                if let Some(id) = path
                    .strip_prefix("/api/history/")
                    .and_then(|s| s.strip_suffix("/alias"))
                {
                    database::alias(&lock(&self.db), number(id)?, input)?
                } else if let Some(id) = path
                    .strip_prefix("/api/jobs/")
                    .and_then(|s| s.strip_suffix("/cancel"))
                {
                    database::cancel(&lock(&self.db), number(id)?)?
                } else if let Some(action) = path.strip_prefix("/api/desktop/") {
                    self.desktop(action, input)?;
                    return Ok((Code::ACCEPTED, json!({"requested":true})));
                } else {
                    return Err(missing("此操作不存在。"));
                }
            }
        };
        Ok((Code::OK, value))
    }
    fn desktop(&self, action: &str, input: &Value) -> Result<()> {
        use DesktopEvent::*;
        self.emit(match action {
            "pick-folder" => PickDownloads,
            "pick-userdata" => PickUserdata,
            "open-userdata" => OpenUserdata(self.profile.dir.clone()),
            "open-logs" => OpenUserdata(self.profile.dir.join("logs")),
            "open-source" => OpenSource(Link::parse(string(input, "url"))?.url),
            "open-downloads" => {
                let dir = if let Some(job) = input.get("job") {
                    let id = job
                        .as_i64()
                        .filter(|id| valid_id(*id))
                        .ok_or_else(|| bad("无效的下载任务。"))?;
                    database::by_id(&lock(&self.db), id)?.dir
                } else {
                    database::defaults(&lock(&self.db))?.0
                };
                if !Path::new(&dir).is_absolute() || !Path::new(&dir).is_dir() {
                    return Err(bad("下载目录不存在或无法访问。"));
                }
                OpenDownloads(PathBuf::from(dir))
            }
            "source-pane" if input["visible"] != true => SourcePane(Value::Null),
            "source-pane" => {
                let bounds: [u32; 4] = serde_json::from_value(input["bounds"].clone())?;
                if bounds[2] == 0 || bounds[3] == 0 || bounds.iter().any(|&v| v > 16384) {
                    return Err(bad("来源页显示区域无效。"));
                }
                SourcePane(json!({"bounds":bounds,"url":Link::parse(string(input,"url"))?.url}))
            }
            _ => return Err(missing("此操作不存在。")),
        })
    }
}
