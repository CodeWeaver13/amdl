use super::{App, Result, bad, database, lock, process, string, unavailable};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use url::Url;

#[derive(Clone, Debug)]
pub struct Link {
    pub url: String,
    pub region: String,
    pub kind: String,
    pub id: String,
    pub track: String,
}
pub fn region(v: &str) -> bool {
    v.len() == 2 && v.bytes().all(|c| c.is_ascii_lowercase())
}
fn digits(s: &str) -> bool {
    (1..=20).contains(&s.len()) && s.bytes().all(|x| x.is_ascii_digit())
}

impl Link {
    pub fn parse(raw: &str) -> Result<Self> {
        let mut url = Url::parse(raw).map_err(|_| bad("请输入有效的 Apple Music 链接。"))?;
        if raw.len() > 2000
            || url.scheme() != "https"
            || url.host_str() != Some("music.apple.com")
            || !url.username().is_empty()
            || url.password().is_some()
            || url.port().is_some()
            || raw.contains('\\')
            || raw.chars().any(char::is_control)
        {
            return Err(bad("请输入 https://music.apple.com 的链接。"));
        }
        let path = url.path().trim_matches('/').to_owned();
        let parts: Vec<_> = path.split('/').collect();
        if !matches!(parts.len(), 3 | 4) || parts.contains(&"") {
            return Err(bad("链接路径无效。"));
        }
        let storefront = parts[0].to_ascii_lowercase();
        let kind = parts[1].to_ascii_lowercase();
        let id = parts.last().unwrap().to_string();
        let valid_item = match kind.as_str() {
            "artist" | "album" | "song" | "music-video" => digits(&id),
            "playlist" => {
                id.starts_with("pl.")
                    && id.len() > 3
                    && id
                        .bytes()
                        .all(|x| x.is_ascii_alphanumeric() || matches!(x, b'.' | b'-'))
            }
            _ => false,
        };
        if !region(&storefront) || !valid_item {
            return Err(bad("不支持这个 Apple Music 链接类型。"));
        }
        let track = url
            .query_pairs()
            .find(|(k, _)| k == "i")
            .map(|(_, v)| v.into_owned())
            .unwrap_or_default();
        if !track.is_empty() && (kind != "album" || !digits(&track)) {
            return Err(bad("链接中的曲目编号无效。"));
        }
        url.set_path(&format!("/{storefront}/{kind}/{}", parts[2..].join("/")));
        url.set_fragment(None);
        url.set_query(None);
        if !track.is_empty() {
            url.query_pairs_mut().append_pair("i", &track);
        }
        Ok(Self {
            url: url.into(),
            region: storefront,
            kind,
            id,
            track,
        })
    }
    pub fn key(&self) -> String {
        if self.track.is_empty() {
            format!("{}:{}:{}", self.region, self.kind, self.id)
        } else {
            format!("{}:song:{}", self.region, self.track)
        }
    }
}
pub fn catalog_key(url: &str) -> String {
    Link::parse(url)
        .map(|l| l.key())
        .unwrap_or_else(|_| format!("url:{url}"))
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Track {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub id: String,
    pub number: u32,
    pub name: String,
    pub artist: String,
    pub isrc: String,
    pub disc: u32,
    pub track_number: u32,
    pub duration: u64,
    pub artwork: String,
    pub state: String,
    pub percent: Option<u8>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub path: String,
}
pub fn tracks(raw: &str) -> Vec<Track> {
    serde_json::from_str(raw).unwrap_or_default()
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Plan {
    #[serde(default)]
    pub title: String,
    pub tracks: Vec<Track>,
    #[serde(default)]
    pub album: Value,
}

impl App {
    fn catalog_command<T: DeserializeOwned>(
        &self,
        args: &[&str],
        data: Vec<u8>,
        secs: u64,
    ) -> Result<T> {
        let mut cmd = process::command(self.engine_bin("amdl-catalog"));
        cmd.args(args).current_dir(&self.resources);
        let raw = process::capture(&mut cmd, data, secs, 16 << 20, &self.control)
            .map_err(|_| unavailable("暂时无法读取 Apple Music 目录，请检查链接或稍后重试。"))?;
        serde_json::from_slice(&raw).map_err(|_| unavailable("目录工具返回的数据无效。"))
    }

    pub fn plans(&self, links: &[Link]) -> Result<Vec<Plan>> {
        if links.is_empty() {
            return Ok(vec![]);
        }
        let data: Vec<_> = links
            .iter()
            .map(|v| json!({"storefront":v.region,"kind":v.kind,"id":v.id,"track_id":v.track}))
            .collect();
        let mut plans: Vec<Plan> =
            self.catalog_command(&["plan"], serde_json::to_vec(&data)?, 55)?;
        if plans.len() != links.len() || plans.iter().any(|p| p.tracks.is_empty()) {
            return Err(bad("未找到完整的曲目列表，请检查链接。"));
        }
        for plan in &mut plans {
            for track in &mut plan.tracks {
                track.state = "queued".into();
                track.percent = Some(0);
                track.path.clear();
                if let Some(art) = plan.album["artwork"].as_str() {
                    track.artwork = art.into();
                }
            }
        }
        Ok(plans)
    }
    pub fn catalog(&self, input: &Value) -> Result<Value> {
        let query = string(input, "query").trim();
        if query.is_empty() || query.len() > 2000 || query.chars().any(char::is_control) {
            return Err(bad("请输入歌手名称或 Apple Music 歌手链接。"));
        }
        if input["mode"] == "album" {
            let item = Link::parse(query)?;
            if item.kind != "album" || !item.track.is_empty() {
                return Err(bad("请输入专辑链接。"));
            }
            let plan = self.plans(&[item])?.remove(0);
            if plan.album.is_null() {
                return Err(bad("未找到这张专辑。"));
            }
            return Ok(serde_json::to_value(plan)?);
        }
        let offset = match input.get("offset") {
            None => 0,
            Some(n) => n
                .as_u64()
                .filter(|n| *n <= 10000)
                .ok_or_else(|| bad("专辑分页无效。"))? as usize,
        };
        if !query.contains("://") {
            let country = input["storefront"]
                .as_str()
                .filter(|s| !s.is_empty())
                .unwrap_or("cn");
            if !region(country) || query.chars().count() > 100 {
                return Err(bad("请检查歌手名称和搜索地区。"));
            }
            let artists: Option<Vec<Value>> =
                self.catalog_command(&["search", country, query], vec![], 28)?;
            return Ok(json!({"artists":artists.unwrap_or_default()}));
        }
        let link = Link::parse(query)?;
        if link.kind != "artist" {
            return Err(bad("请输入 Apple Music 的歌手链接。"));
        }
        let mut data: Value =
            self.catalog_command(&["artist", &link.region, &link.id], vec![], 45)?;
        if !data["artist"].is_object() {
            return Err(unavailable("未找到歌手信息。"));
        }
        let mut albums = data["albums"]
            .take()
            .as_array()
            .cloned()
            .unwrap_or_default();
        albums.sort_by_cached_key(|a| {
            (
                std::cmp::Reverse(string(a, "date").to_owned()),
                string(a, "name").to_lowercase(),
                string(a, "url").to_owned(),
            )
        });
        data["next"] = Value::Null;
        if input["allAlbums"] != true {
            let end = offset + 24;
            if end < albums.len() {
                data["next"] = json!(end);
            }
            albums = albums.into_iter().skip(offset).take(24).collect();
        }
        if offset == 0 {
            let canonical = Link::parse(string(&data["artist"], "url"))
                .ok()
                .filter(|v| v.kind == "artist")
                .map(|l| l.url)
                .unwrap_or(link.url);
            database::remember(&lock(&self.db), &canonical, string(&data["artist"], "name"))?;
            data["artist"]["url"] = json!(canonical);
        }
        data["albums"] = Value::Array(albums);
        Ok(data)
    }
}
