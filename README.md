# AMDL Studio 与 AMDL Web

AMDL Studio 0.2 使用 Rust 和 Tauri。队列、历史、设置、登录会话管理、播放和软件更新都在桌面主进程内运行。AMDL Web 继续使用独立的 Go 服务，两者共用网页界面。

## 安装 AMDL Studio

[下载 Windows x64 安装包](https://github.com/CodeWeaver13/amdl/releases/download/v0.2.0/amdl-studio_0.2.0_windows_x64-setup.exe) · [查看 0.2.0 发布文件](https://github.com/CodeWeaver13/amdl/releases/tag/v0.2.0)

从 0.1.x 升级请先退出 Studio，手动安装本次更新。安装后沿用原有设置、任务、播放缓存和下载目录。在「设置 → 软件更新」可以手动检查，或让 Studio 自动下载并验证新版本，下次正常退出时完成安装。macOS 和 Linux 安装包仍在 [0.1.4 发布页](https://github.com/CodeWeaver13/amdl/releases/tag/v0.1.4)。

| 系统 | 安装包 |
| --- | --- |
| Windows x64 | `windows_x64-setup.exe` |
| macOS 14 或更新版本，Apple Silicon | `macos_arm64.dmg` |
| macOS 14 或更新版本，Intel | `macos_x86_64.dmg` |
| Ubuntu 26.04 x86_64 | `linux_amd64.deb` |

下载的是完整桌面应用，已包含 AMDL、FFmpeg 和 QEMU。安装包不包含任何用户数据。首次打开应用，在「设置」中选择本机下载目录和完成 Apple Music 登录。Apple 请求双重认证时，应用会显示验证码输入框。

Windows 的自动更新包使用 [Tauri 签名格式](https://v2.tauri.app/plugin/updater/)。本次安装包没有 Windows Authenticode 代码签名证书，首次运行时系统可能会显示未知发布者。macOS 安装包使用本地签名，未经过 Apple 公证。

## AMDL Web

Web 版本可在 Linux amd64 上用 Docker Compose 启动。以下命令从当前版本的目录执行，下载构建输入、编译 Go 服务并创建独立的数据目录。

~~~sh
bash scripts/prepare-build-assets.sh web
docker build -t amdl-web:go1 .
mkdir -p data downloads
cp -n docker.env.example docker.env
docker compose --env-file docker.env up -d --wait
~~~

默认只监听宿主机回环地址，打开 `http://127.0.0.1:8787`。若要开放给指定内网客户端，在自己的 `docker.env` 中设置 `AMDL_LAN_ADDRESS` 和 `AMDL_LAN_CLIENT`。宿主机的数据和下载目录由 `AMDL_STATE_DIR` 和 `AMDL_MUSIC_DIR` 指定。现有部署升级时沿用原来挂载的这两个目录。新部署默认使用容器路径 `/home/amdl/Music`。如果数据库中记录的是旧容器路径，在 `docker.env` 中将 `AMDL_CONTAINER_MUSIC` 指向原容器内的音乐目录以保留历史路径。

## 源码结构

- `backend/` 提供 AMDL Web 的 Go 服务。
- `desktop/src-tauri/core/` 提供桌面版的 Rust 业务逻辑、SQLite 数据层和更新检查。
- `static/` 是桌面版和 Web 共用的界面。
- `desktop/` 是 Tauri 桌面宿主，详见 [桌面构建说明](desktop/README.md)。
- 根目录的 `Dockerfile` 和 `compose.yaml` 用于构建、部署 Web 版本。

在仓库中维护源码和版本标签。安装包、构建输入及 SHA-256 校验文件放在 Releases，运行配置、SQLite、登录状态、试听缓存和下载文件留在自己的设备。
