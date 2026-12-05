# AMDL Studio 与 AMDL Web

AMDL Studio 是 Tauri 桌面应用，AMDL Web 是同一套工作台的浏览器与 Docker 版本。两者共用 Go 后端、下载队列、搜索、历史记录和网页界面。

## 安装 AMDL Studio

在 [GitHub Releases](https://github.com/CodeWeaver13/amdl/releases) 按系统下载安装包。

| 系统 | 安装包 |
| --- | --- |
| Windows x64 | `windows_x64-setup.exe` |
| macOS 14 或更新版本，Apple Silicon | `macos_arm64.dmg` |
| macOS 14 或更新版本，Intel | `macos_x86_64.dmg` |
| Ubuntu 26.04 x86_64 | `linux_amd64.deb` |

下载的是完整桌面应用，已包含 AMDL、FFmpeg 和 QEMU。安装包不包含任何用户数据。首次打开应用，在「设置」中选择本机下载目录和完成 Apple Music 登录。Apple 请求双重认证时，应用会显示验证码输入框。

Windows 安装包未使用代码签名证书。macOS 安装包使用本地签名，未经过 Apple 公证。

## AMDL Web

Web 版本可在 Linux amd64 上用 Docker Compose 启动。以下命令从当前版本的目录执行，下载构建输入、编译 Go 服务并创建独立的数据目录。

~~~sh
bash scripts/prepare-build-assets.sh web
docker build -t amdl-web:go1 .
mkdir -p data downloads
cp -n docker.env.example docker.env
docker compose --env-file docker.env up -d --wait
~~~

默认只监听宿主机回环地址，打开 `http://127.0.0.1:8787`。若要开放给指定内网客户端，在自己的 `docker.env` 中设置 `AMDL_LAN_ADDRESS` 和 `AMDL_LAN_CLIENT`。宿主机的数据和下载目录由 `AMDL_STATE_DIR` 和 `AMDL_MUSIC_DIR` 指定。现有部署升级时沿用原来挂载的这两个目录。

## 源码结构

- `backend/` 是 Go 服务和 SQLite 数据层。
- `static/` 是桌面版和 Web 共用的界面。
- `desktop/` 是 Tauri 桌面宿主，详见 [桌面构建说明](desktop/README.md)。
- 根目录的 `Dockerfile` 和 `compose.yaml` 用于构建、部署 Web 版本。

在仓库中维护源码和版本标签。安装包、构建输入及 SHA-256 校验文件放在 Releases，运行配置、SQLite、登录状态、试听缓存和下载文件留在自己的设备。
