#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::mpsc,
    thread,
    time::{SystemTime, UNIX_EPOCH},
};
use tauri::{
    webview::NewWindowResponse, Manager, PhysicalPosition, PhysicalSize, Rect, RunEvent, Url,
    WebviewBuilder, WebviewUrl, WebviewWindowBuilder,
};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

use amdl_studio_core::{DesktopEvent, Studio};
#[cfg(target_os = "linux")]
use std::process::Command;

#[derive(Clone, Copy)]
enum FolderPurpose {
    Downloads,
    Userdata,
}

impl FolderPurpose {
    fn title(self) -> &'static str {
        match self {
            Self::Downloads => "选择音乐下载目录",
            Self::Userdata => "选择新的用户数据文件夹（空目录）",
        }
    }

    fn event(self) -> &'static str {
        match self {
            Self::Downloads => "amdl-desktop-folder",
            Self::Userdata => "amdl-desktop-userdata-folder",
        }
    }
}

fn show_folder_result(window: &tauri::Webview, purpose: FolderPurpose, folder: Option<PathBuf>) {
    let result = match folder {
        None => serde_json::Value::Null,
        Some(path) => match path.into_os_string().into_string() {
            Ok(value) => serde_json::Value::String(value),
            Err(_) => serde_json::json!({"error":"文件夹路径无法显示，请选择其他位置。"}),
        },
    };
    let _ = window.eval(format!(
        "window.dispatchEvent(new CustomEvent('{}', {{detail:{result}}}));",
        purpose.event()
    ));
}

#[cfg(target_os = "linux")]
fn pick_folder(handle: tauri::AppHandle, purpose: FolderPurpose) {
    // Keep the GTK file browser out of the webview's event loop. Enumerating
    // a user's local files or mounts can block while GTK starts the dialog.
    thread::spawn(move || {
        let Some(window) = handle.get_webview("main") else {
            return;
        };
        let result = std::env::current_exe().and_then(|exe| {
            Command::new(exe)
                .args(["--pick-folder", purpose.title()])
                .output()
        });
        match result {
            Ok(output) if output.status.success() => {
                let chosen = serde_json::from_slice::<Option<PathBuf>>(&output.stdout)
                    .ok()
                    .flatten();
                show_folder_result(&window, purpose, chosen);
            }
            _ => {
                let message = serde_json::json!({"error":"无法打开系统文件夹选择器，可以直接粘贴文件夹路径。"});
                let _ = window.eval(format!(
                    "window.dispatchEvent(new CustomEvent('{}', {{detail:{message}}}));",
                    purpose.event()
                ));
            }
        }
    });
}

#[cfg(target_os = "linux")]
fn run_folder_dialog(title: &str) -> Result<(), Box<dyn std::error::Error>> {
    use gtk::prelude::*;
    gtk::init()?;
    let dialog = gtk::FileChooserDialog::with_buttons(
        Some(title),
        None::<&gtk::Window>,
        gtk::FileChooserAction::SelectFolder,
        &[
            ("取消", gtk::ResponseType::Cancel),
            ("选择文件夹", gtk::ResponseType::Accept),
        ],
    );
    dialog.set_default_response(gtk::ResponseType::Accept);
    dialog.set_modal(true);
    dialog.present();
    let selected = if dialog.run() == gtk::ResponseType::Accept {
        dialog.filename()
    } else {
        None
    };
    serde_json::to_writer(std::io::stdout().lock(), &selected)?;
    Ok(())
}

#[cfg(not(target_os = "linux"))]
fn pick_folder(handle: tauri::AppHandle, purpose: FolderPurpose) {
    let Some(window) = handle.get_webview("main") else {
        return;
    };
    let parent = window.window();
    window
        .dialog()
        .file()
        .set_parent(&parent)
        .set_title(purpose.title())
        .pick_folder(move |file| {
            show_folder_result(
                &window,
                purpose,
                file.and_then(|path| path.into_path().ok()),
            );
        });
}

fn browser_runtime(app: &tauri::App) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let resource = app
        .path()
        .resolve("amdl-runtime", tauri::path::BaseDirectory::Resource)?;
    if resource.join("static/index.html").is_file() {
        return Ok(resource);
    }
    #[cfg(debug_assertions)]
    {
        let generated = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("generated");
        if generated.join("runtime/static/index.html").is_file() {
            return Ok(generated.join("runtime"));
        }
    }
    Err("找不到 AMDL 桌面资源，请重新安装应用。".into())
}

fn default_userdata(app: &tauri::AppHandle) -> tauri::Result<PathBuf> {
    #[cfg(target_os = "linux")]
    let directory = app.path().home_dir()?.join(".amdl-studio");
    #[cfg(target_os = "macos")]
    let directory = app
        .path()
        .home_dir()?
        .join("Library")
        .join("com.shioon.amdl-studio");
    #[cfg(windows)]
    let directory = app.path().local_data_dir()?.join("AMDL-Studio");
    Ok(directory)
}

fn launcher_log(profile: &Path, message: &str) {
    // Read the locator after the backend has applied any pending migration.
    let known = fs::read(profile.join(".profile/userdata.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .and_then(|value| value["directory"].as_str().map(PathBuf::from))
        .filter(|path| path.is_absolute() && path.is_dir());
    let dir = known.as_deref().unwrap_or(profile).join("logs");
    if fs::create_dir_all(&dir).is_err() {
        eprintln!("{message}");
        return;
    }
    let mut options = OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    if let Ok(mut file) = options.open(dir.join("launcher.log")) {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let _ = writeln!(file, "{timestamp} {message}");
    } else {
        eprintln!("{message}");
    }
}

fn desktop_open_error(handle: &tauri::AppHandle, profile: &Path, action: &str, message: &str) {
    launcher_log(
        profile,
        &format!("desktop action failed: {action}: {message}"),
    );
    if let Some(window) = handle.get_webview("main") {
        let detail = serde_json::json!(message);
        let _ = window.eval(format!(
            "window.dispatchEvent(new CustomEvent('amdl-desktop-open-error', {{detail:{detail}}}));"
        ));
    }
}

fn is_music_source(url: &Url) -> bool {
    url.scheme() == "https"
        && url.host_str() == Some("music.apple.com")
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
}

fn show_music_pane(
    handle: &tauri::AppHandle,
    pane: serde_json::Value,
    last_link: &mut Option<Url>,
) -> tauri::Result<()> {
    const SOURCE_VIEW: &str = "apple-music-source";
    let view = handle.get_webview(SOURCE_VIEW);
    if pane.is_null() {
        if let Some(view) = view {
            view.hide()?;
        }
        return Ok(());
    }
    let Some(url) = pane["url"]
        .as_str()
        .and_then(|raw| Url::parse(raw).ok())
        .filter(is_music_source)
    else {
        return Ok(());
    };
    let Ok([x, y, width, height]) = serde_json::from_value::<[u32; 4]>(pane["bounds"].clone())
    else {
        return Ok(());
    };
    let Some(main) = handle.get_window("main") else {
        return Ok(());
    };
    let viewport = main.inner_size()?;
    let width = width.min(viewport.width.saturating_sub(x));
    let height = height.min(viewport.height.saturating_sub(y));
    if width == 0 || height == 0 {
        if let Some(view) = view {
            view.hide()?;
        }
        return Ok(());
    }
    let position = PhysicalPosition::new(x as i32, y as i32);
    let size = PhysicalSize::new(width, height);
    if let Some(view) = view {
        view.set_bounds(Rect {
            position: position.into(),
            size: size.into(),
        })?;
        if last_link.as_ref() != Some(&url) {
            view.navigate(url.clone())?;
        }
        view.show()?;
    } else {
        // This remote view never receives the Studio bootstrap script, local
        // credentials or Tauri capabilities. Apple pages cannot be iframed.
        let builder = WebviewBuilder::new(SOURCE_VIEW, WebviewUrl::External(url.clone()))
            .incognito(true)
            .focused(false)
            .on_navigation(is_music_source)
            .on_new_window(|_, _| NewWindowResponse::Deny);
        main.add_child(builder, position, size)?;
    }
    *last_link = Some(url);
    Ok(())
}

fn desktop_events(
    handle: tauri::AppHandle,
    profile: PathBuf,
    events: mpsc::Receiver<DesktopEvent>,
) {
    let mut source_link = None;
    for event in events {
        match event {
            DesktopEvent::SourcePane(pane) => {
                if let Err(error) = show_music_pane(&handle, pane, &mut source_link) {
                    launcher_log(&profile, &format!("could not show source: {error}"));
                    desktop_open_error(
                        &handle,
                        &profile,
                        "source",
                        "无法显示内嵌来源页，请用浏览器打开。",
                    );
                }
            }
            DesktopEvent::OpenSource(raw) => {
                if let Some(url) = Url::parse(&raw).ok().filter(is_music_source) {
                    if handle
                        .opener()
                        .open_url(url.as_str(), None::<&str>)
                        .is_err()
                    {
                        desktop_open_error(
                            &handle,
                            &profile,
                            "source",
                            "无法打开 Apple Music 来源页。",
                        );
                    }
                }
            }
            DesktopEvent::OpenDownloads(path) | DesktopEvent::OpenUserdata(path) => {
                if !path.is_absolute()
                    || !path.is_dir()
                    || handle
                        .opener()
                        .open_path(path.to_string_lossy(), None::<&str>)
                        .is_err()
                {
                    desktop_open_error(
                        &handle,
                        &profile,
                        "folder",
                        "无法在系统文件管理器中打开目录。",
                    );
                }
            }
            DesktopEvent::PickDownloads | DesktopEvent::PickUserdata => {
                let purpose = if matches!(event, DesktopEvent::PickDownloads) {
                    FolderPurpose::Downloads
                } else {
                    FolderPurpose::Userdata
                };
                let app = handle.clone();
                #[cfg(target_os = "linux")]
                pick_folder(app, purpose);
                #[cfg(not(target_os = "linux"))]
                if handle
                    .run_on_main_thread(move || pick_folder(app, purpose))
                    .is_err()
                {
                    desktop_open_error(&handle, &profile, "picker", "无法打开系统文件夹选择器。");
                }
            }
        }
    }
}

fn open_app(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let profile = default_userdata(app.handle())?;
    let resources = browser_runtime(app)?;
    let (events, receiver) = mpsc::channel();
    let session = Studio::launch(resources, profile.clone(), events)?;
    let start = Url::parse(&session.start_url())?;
    let origin = start.origin();
    let handle = app.handle().clone();
    thread::Builder::new()
        .name("studio-window".into())
        .spawn(move || desktop_events(handle, profile, receiver))?;

    let handle = app.handle().clone();
    WebviewWindowBuilder::new(app, "main", WebviewUrl::External(start))
        .title("AMDL Studio")
        .inner_size(1260.0, 830.0)
        .min_inner_size(620.0, 460.0)
        .initialization_script("Object.defineProperty(window, '__AMDL_DESKTOP__', {value:true});")
        .on_navigation(move |url| url.origin() == origin)
        .on_new_window(move |url, _features| {
            if is_music_source(&url) {
                let _ = handle.opener().open_url(url.as_str(), None::<&str>);
            }
            NewWindowResponse::Deny
        })
        .build()?;
    app.manage(session);
    Ok(())
}

fn main() {
    #[cfg(target_os = "linux")]
    {
        let mut args = std::env::args_os().skip(1);
        if args.next().as_deref() == Some(std::ffi::OsStr::new("--pick-folder")) {
            let title = args.next().unwrap_or_default();
            if let Err(error) = run_folder_dialog(&title.to_string_lossy()) {
                eprintln!("无法打开文件夹选择器: {error}");
                std::process::exit(1);
            }
            return;
        }
    }
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            if let Err(error) = open_app(app) {
                if let Ok(profile) = default_userdata(app.handle()) {
                    launcher_log(&profile, &format!("AMDL Studio 启动失败: {error}"));
                } else {
                    eprintln!("AMDL Studio 启动失败: {error}");
                }
                let handle = app.handle().clone();
                app.dialog()
                    .message(error.to_string())
                    .title("AMDL Studio 启动失败")
                    .show(move |_| handle.exit(1));
            }
            Ok(())
        })
        .build(tauri::generate_context!());
    if let Ok(app) = app {
        app.run(|handle, event| {
            if matches!(event, RunEvent::Exit) {
                if let Some(state) = handle.try_state::<Studio>() {
                    state.close(true);
                }
            }
        });
    }
}
