//! The 0.1.x profile locator and databases stay usable across upgrades.
use super::{Result, bad, conflict};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
};
use tempfile::{Builder, NamedTempFile};

#[derive(Default, Deserialize, Serialize)]
struct Preference {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    directory: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pending: String,
}

pub(crate) fn save_bytes(path: &Path, data: &[u8]) -> io::Result<()> {
    let mut temp = NamedTempFile::new_in(path.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
    temp.write_all(data)?;
    temp.as_file().sync_all()?;
    temp.persist(path).map_err(|e| e.error)?;
    Ok(())
}

fn preference(file: &Path) -> Result<Preference> {
    match fs::read(file) {
        Ok(data) => {
            serde_json::from_slice(&data).map_err(|_| bad("用户数据位置记录损坏，未更改已有数据。"))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Preference::default()),
        Err(e) => Err(e.into()),
    }
}

pub(crate) fn normal(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        let mut parts = path.components();
        if let Some(Component::Prefix(prefix)) = parts.next() {
            let mut plain = match prefix.kind() {
                Prefix::VerbatimDisk(letter) => PathBuf::from(format!("{}:\\", letter as char)),
                Prefix::VerbatimUNC(host, share) => PathBuf::from(r"\\").join(host).join(share),
                _ => return path.to_path_buf(),
            };
            for component in parts {
                if let Component::Normal(name) = component {
                    plain.push(name);
                }
            }
            return plain;
        }
    }
    path.to_owned()
}

pub(crate) fn canonical(p: &Path) -> io::Result<PathBuf> {
    fs::canonicalize(p).map(|v| normal(&v))
}

pub(crate) fn writable(dir: &Path) -> bool {
    if !dir.is_absolute() || !dir.is_dir() {
        return false;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_ADD_FILE, FILE_ADD_SUBDIRECTORY, FILE_FLAG_BACKUP_SEMANTICS,
        };
        OpenOptions::new()
            .access_mode(FILE_ADD_FILE | FILE_ADD_SUBDIRECTORY)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .open(dir)
            .is_ok()
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        std::ffi::CString::new(dir.as_os_str().as_bytes()).is_ok_and(|p| {
            // SAFETY: the NUL-terminated path remains alive for the duration of access().
            unsafe { libc::access(p.as_ptr(), libc::W_OK | libc::X_OK) == 0 }
        })
    }
}

pub(crate) fn folder(input: &str) -> Result<PathBuf> {
    if input.is_empty() || input.len() > 4096 || input.chars().any(char::is_control) {
        return Err(bad("请输入一行有效的目录。"));
    }
    let input = input.trim();
    let p = if let Some(tail) = input.strip_prefix("~/") {
        std::env::home_dir()
            .ok_or_else(|| bad("无法定位用户主目录。"))?
            .join(tail)
    } else {
        PathBuf::from(input)
    };
    if !p.is_absolute() {
        return Err(bad("请选择绝对路径。"));
    }
    let p = canonical(&p).map_err(|_| bad("找不到所选文件夹。"))?;
    if !writable(&p) {
        return Err(bad("这个文件夹不存在或不可写，请选择其他目录。"));
    }
    Ok(p)
}

fn lock(path: &Path) -> Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    file.try_lock()
        .map_err(|_| conflict("AMDL Studio 已在使用这个数据目录。"))?;
    Ok(file)
}

fn empty_destination(raw: &str, dir: &Path, profile: &Path) -> Result<PathBuf> {
    let out = folder(raw)?;
    if out.starts_with(dir)
        || dir.starts_with(&out)
        || profile.starts_with(&out)
        || out.starts_with(profile)
    {
        return Err(bad("请选择与现有数据目录分开的文件夹。"));
    }
    if fs::read_dir(&out)?.next().is_some() {
        return Err(bad("请选择空文件夹，避免覆盖已有文件。"));
    }
    Ok(out)
}

fn copy_entry(from: &Path, to: &Path) -> Result<()> {
    let meta = fs::symlink_metadata(from)?;
    if meta.is_symlink() {
        #[cfg(unix)]
        {
            let target = fs::read_link(from)?;
            if from.file_name().is_some_and(|s| s == "current")
                && matches!(
                    target.components().next(),
                    Some(std::path::Component::Normal(_))
                )
                && target.components().count() == 1
            {
                std::os::unix::fs::symlink(target, to)?;
                return Ok(());
            }
        }
        return Err(bad("数据目录中的链接无法迁移。"));
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return Err(bad("不支持迁移重解析点。"));
        }
    }
    if meta.is_dir() {
        fs::create_dir(to)?;
        for child in fs::read_dir(from)? {
            let entry = child?;
            let name = entry.file_name();
            if matches!(name.to_str(), Some("go-build" | "go-mod"))
                || name.to_string_lossy().starts_with("build-")
            {
                continue;
            }
            copy_entry(&entry.path(), &to.join(name))?;
        }
    } else if meta.is_file() {
        let mut dst = File::create_new(to)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            dst.set_permissions(fs::Permissions::from_mode(
                meta.permissions().mode() & 0o700,
            ))?;
        }
        if io::copy(&mut File::open(from)?, &mut dst)? != meta.len() {
            return Err(bad("用户数据复制不完整。"));
        }
        dst.sync_all()?;
    } else {
        return Err(bad("数据目录中有不支持的文件。"));
    }
    Ok(())
}

fn migrate(from: &Path, to: &Path, locator: &Path) -> Result<File> {
    let new_lock = lock(&to.join("web-instance.lock"))?;
    let staging = Builder::new().prefix(".amdl-move-").tempdir_in(to)?;
    let mut names = vec![];
    for name in [
        "config.yaml",
        "jobs.sqlite3",
        "jobs.sqlite3-wal",
        "jobs.sqlite3-journal",
        "apple-account",
        "wrapper-data.img",
        "engine",
        "cache",
        "logs",
    ] {
        let item = from.join(name);
        match fs::symlink_metadata(&item) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e.into()),
            Ok(_) => {}
        }
        copy_entry(&item, &staging.path().join(name))?;
        names.push(name);
    }
    let mut moved = vec![];
    let finish = (|| -> Result<()> {
        for name in names {
            if to.join(name).try_exists()? {
                return Err(conflict("目标目录在迁移期间发生变化。"));
            }
            fs::rename(staging.path().join(name), to.join(name))?;
            moved.push(name);
        }
        save_bytes(locator, &serde_json::to_vec(&json!({"directory":to}))?)?;
        Ok(())
    })();
    if let Err(e) = finish {
        for name in moved {
            let _ = fs::rename(to.join(name), staging.path().join(name));
        }
        return Err(e);
    }
    Ok(new_lock)
}

pub(crate) struct Profile {
    pub dir: PathBuf,
    pub home: PathBuf,
    locator: PathBuf,
    notice: &'static str,
    _locks: [File; 2],
}

impl Profile {
    pub fn open(home: &Path) -> Result<Self> {
        if !home.is_absolute() {
            return Err(bad("用户数据目录无效。"));
        }
        fs::create_dir_all(home.join(".profile"))?;
        let home = canonical(home)?;
        let locator = home.join(".profile/userdata.json");
        let profile_lock = lock(&home.join(".profile/desktop-instance.lock"))?;
        let mut preference = preference(&locator)?;
        let mut dir = if preference.directory.is_empty() {
            home.clone()
        } else {
            let d = Path::new(&preference.directory);
            if !d.is_absolute() || !d.is_dir() {
                return Err(bad("用户数据目录不可用，请重新连接原磁盘。"));
            }
            canonical(d)?
        };
        let mut data_lock = lock(&dir.join("web-instance.lock"))?;
        super::device::recover(&dir)?;
        let mut notice = "";
        if !preference.pending.is_empty() {
            let result = empty_destination(&preference.pending, &dir, &home.join(".profile"))
                .and_then(|target| migrate(&dir, &target, &locator).map(|lock| (target, lock)));
            if let Ok((target, new_lock)) = result {
                dir = target;
                data_lock = new_lock;
                notice = "用户数据已迁移。旧文件夹仍保留，可以核对后再清理。";
            } else {
                notice = "用户数据未迁移，仍在原文件夹。请重新选择一个可写的空文件夹。";
                preference.pending.clear();
                save_bytes(&locator, &serde_json::to_vec(&preference)?)?;
            }
        }
        fs::create_dir_all(dir.join("logs"))?;
        fs::create_dir_all(dir.join("cache"))?;
        Ok(Self {
            dir,
            home,
            locator,
            notice,
            _locks: [profile_lock, data_lock],
        })
    }

    pub fn schedule(&self, raw: &str) -> Result<Value> {
        let dest = empty_destination(raw, &self.dir, &self.home.join(".profile"))?;
        let mut prefs = preference(&self.locator)?;
        prefs.pending = dest.to_string_lossy().into_owned();
        save_bytes(&self.locator, &serde_json::to_vec(&prefs)?)?;
        Ok(json!({"pending": dest}))
    }
    pub fn status(&self) -> Result<Value> {
        Ok(
            json!({"directory":self.dir,"pending":preference(&self.locator)?.pending,"notice":self.notice}),
        )
    }
    pub fn log(&self, message: &str) {
        if let Ok(mut f) = OpenOptions::new()
            .append(true)
            .create(true)
            .open(self.dir.join("logs/amdl-studio.log"))
        {
            let _ = writeln!(f, "{} {message}", super::now());
        }
    }
}
