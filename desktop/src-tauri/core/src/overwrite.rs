//! An overwrite approval applies only to the same file, track and directory.
use super::{
    App, Result, audio,
    catalog::{Track, catalog_key, tracks},
    database,
    jobs::Batch,
    lock, string,
};
use regex::Regex;
use serde::Serialize;
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    path::{Component, Path, PathBuf},
    sync::LazyLock,
    time::UNIX_EPOCH,
};
use unicode_normalization::UnicodeNormalization;

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Fingerprint {
    size: u64,
    mtime_ns: u64,
    device: u64,
    inode: u64,
    track: String,
    pub number: u32,
}
pub type Manifest = BTreeMap<String, Fingerprint>;

pub fn snapshot(root: &str, path: &str, t: &Track) -> Option<(String, Fingerprint)> {
    let p = audio::audio_path(root, path)?;
    let f = audio::open_file(&p)?;
    let (device, inode) = audio::identity(&f)?;
    let meta = f.metadata().ok()?;
    let relative = p.strip_prefix(root).ok()?.to_str()?.to_owned();
    let mtime_ns = meta
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_nanos()
        .try_into()
        .ok()?;
    Some((
        relative,
        Fingerprint {
            size: meta.len(),
            mtime_ns,
            device,
            inode,
            track: t.id.clone(),
            number: t.number,
        },
    ))
}
fn same(a: &str, b: &str) -> bool {
    a.trim().nfc().eq(b.trim().nfc())
}

fn matching_tags(
    format: &str,
    t: &Track,
    album: &Value,
    props: &Value,
    tags: &HashMap<String, String>,
) -> bool {
    let codec = match format {
        "alac" => "ALAC",
        "aac" => "AAC",
        "atmos" => "E-AC-3",
        _ => return false,
    };
    let get = |k: &str| tags.get(k).map(String::as_str).unwrap_or_default();
    if string(props, "codec").split_whitespace().next() != Some(codec)
        || !same(get("title"), &t.name)
        || !same(get("album"), string(album, "name"))
    {
        return false;
    }
    if !get("album_artist").is_empty() && !same(get("album_artist"), string(album, "artist")) {
        return false;
    }
    for (name, n) in [("disc", t.disc.max(1)), ("track", track_no(t))] {
        let value = get(name);
        if !value.is_empty()
            && value.split('/').next().and_then(|v| v.parse::<u32>().ok()) != Some(n)
        {
            return false;
        }
    }
    t.isrc.is_empty() || get("isrc").is_empty() || get("isrc").eq_ignore_ascii_case(&t.isrc)
}
fn track_no(t: &Track) -> u32 {
    if t.track_number > 0 {
        t.track_number
    } else {
        t.number
    }
}
static FIELD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{([^{}]+)\}").unwrap());
fn render(template: &str, fields: &HashMap<&str, String>) -> Option<String> {
    let mut valid = true;
    let raw = FIELD.replace_all(template, |caps: &regex::Captures<'_>| {
        if let Some(v) = fields.get(&caps[1]) {
            v.clone()
        } else {
            valid = false;
            String::new()
        }
    });
    if !valid {
        return None;
    }
    let out = raw
        .trim()
        .trim_end_matches('.')
        .trim()
        .replace(['/', '\\', '<', '>', ':', '"', '|', '?', '*'], "_");
    if out == ".." || out == "." || out.chars().any(char::is_control) {
        None
    } else {
        Some(out)
    }
}
fn targets(item: &super::jobs::Item, options: &Value) -> Vec<(PathBuf, usize)> {
    let album = &item.plan.album;
    let title = string(album, "name");
    let dir = match item.format.as_str() {
        "alac" => "AM-Lossless",
        "aac" => "AM-AAC",
        "atmos" => "AM-Atmos",
        _ => return vec![],
    };
    let raw = options[&item.format].as_str().unwrap_or(dir);
    if title.is_empty()
        || raw.is_empty()
        || Path::new(raw)
            .components()
            .any(|c| !matches!(c, Component::Normal(_) | Component::CurDir))
    {
        return vec![];
    }
    let limit = options["limit-max"]
        .as_u64()
        .filter(|&i| i > 0)
        .unwrap_or(200) as usize;
    let short = |s: &str| s.chars().take(limit).collect::<String>();
    let artist = short(string(album, "artist"));
    let date = string(album, "date");
    let mut fields = HashMap::from([
        ("ArtistName", artist.clone()),
        ("UrlArtistName", artist),
        ("AlbumName", short(title)),
        ("AlbumId", item.link.id.clone()),
        ("ReleaseDate", date.into()),
        ("ReleaseYear", date.chars().take(4).collect()),
        ("Codec", item.format.to_uppercase()),
    ]);
    let Some(artist_dir) = render(
        options["artist-folder"]
            .as_str()
            .unwrap_or("{UrlArtistName}"),
        &fields,
    ) else {
        return vec![];
    };
    let Some(album_dir) = render(
        options["album-folder"].as_str().unwrap_or("{AlbumName}"),
        &fields,
    ) else {
        return vec![];
    };
    if album_dir.is_empty() {
        return vec![];
    }
    let mut result = vec![];
    let prefix = Path::new(raw).join(artist_dir).join(album_dir);
    for (i, t) in item.plan.tracks.iter().enumerate() {
        fields.extend([
            ("ArtistName", short(&t.artist)),
            ("SongId", t.id.clone()),
            ("SongName", short(&t.name)),
            ("SongNumer", format!("{:02}", t.number)),
            ("TrackNumber", track_no(t).to_string()),
            ("DiscNumber", t.disc.max(1).to_string()),
        ]);
        if let Some(name) = render(
            options["song-file"]
                .as_str()
                .unwrap_or("{SongNumer}. {SongName}"),
            &fields,
        ) && !name.is_empty()
        {
            result.push((prefix.join(format!("{name}.m4a")), i));
        }
    }
    result
}
pub fn matches(app: &App, batch: &Batch) -> Result<Vec<Manifest>> {
    let mut result: Vec<Manifest> = (0..batch.items.len()).map(|_| Manifest::new()).collect();
    let map: HashMap<_, _> = batch
        .items
        .iter()
        .enumerate()
        .filter(|(_, item)| {
            item.link.kind == "album"
                && item.link.track.is_empty()
                && database::audio_format(&item.format)
        })
        .map(|(i, item)| ((item.link.key(), item.format.clone()), i))
        .collect();
    if map.is_empty() {
        return Ok(result);
    }
    let dir = &batch.dir;
    let old = database::records(
        &lock(&app.db),
        "WHERE state IN ('completed','failed') ORDER BY id DESC",
    )?;
    for job in old {
        if job.dir != *dir {
            continue;
        }
        let Some(&i) = map.get(&(catalog_key(&job.url), job.format)) else {
            continue;
        };
        for prior in tracks(&job.tracks) {
            if prior.state != "completed" || prior.path.is_empty() {
                continue;
            }
            if let Some(track) = batch.items[i].plan.tracks.iter().find(|t| {
                t.number == prior.number
                    && t.name == prior.name
                    && (prior.id.is_empty() || prior.id == t.id)
            }) && let Some((rel, identity)) = snapshot(dir, &prior.path, track)
            {
                result[i].insert(rel, identity);
            }
        }
    }
    let config: Value = fs::read(app.profile.dir.join("config.yaml"))
        .ok()
        .and_then(|raw| serde_yaml::from_slice(&raw).ok())
        .unwrap_or_default();
    for i in map.into_values() {
        let item = &batch.items[i];
        for (path, n) in targets(item, &config["paths"]) {
            if app.control.stopped() {
                return Err(super::conflict("应用正在退出。"));
            }
            let Some(raw) = path.to_str() else {
                continue;
            };
            let t = &item.plan.tracks[n];
            if result[i].contains_key(raw) {
                continue;
            }
            if let Some((rel, info)) = snapshot(dir, raw, t)
                && let Some((props, tags)) =
                    app.audio.inspect(&Path::new(dir).join(&rel), &app.control)
                && matching_tags(&item.format, t, &item.plan.album, &props, &tags)
                && snapshot(dir, raw, t).is_some_and(|(p, v)| p == rel && v == info)
            {
                result[i].insert(rel, info);
            }
        }
    }
    Ok(result)
}
