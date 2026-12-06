# AMDL Studio

AMDL Studio 是 AMDL Web 的独立桌面版。Tauri 提供桌面窗口和系统文件夹选择器，Go 提供原有网页、任务、SQLite、播放和下载器控制。桌面版在本机随机回环端口启动，不需要 Docker 或 WSL，也不读取现有 AMDL Web Docker 服务的数据目录。

首次启动在「设置 → 下载目录」选择一个本机文件夹。选择前不会加入下载任务。后端只检查目录是否存在且可写，不检查磁盘类型、挂载点或 NAS 地址。更改目录只影响新任务。

配置、SQLite、登录会话和应用自己管理的缓存统一放在桌面版的用户数据目录下。Windows 使用本地目录，不使用漫游目录。

| 平台 | 默认用户数据文件夹 |
| --- | --- |
| Linux | `~/.amdl-studio` |
| macOS | `~/Library/com.shioon.amdl-studio` |
| Windows | `%LocalAppData%\AMDL-Studio` |

试听缓存放在该用户数据文件夹的 `cache/playback-cache`，Go 构建缓存也在同一 `cache` 下。下载文件夹不存放数据库或缓存。在「设置 → 下载目录」下的「用户数据」卡片可以打开当前目录，或选择一个可写的空目录。下次启动会迁移用户数据和试听缓存，保留旧目录供核对，下载文件不随之移动。Go 构建缓存可以重新生成，不参与迁移。备份前先退出应用，再复制当前用户数据文件夹。若改过路径，默认目录下的 `.profile/userdata.json` 记录当前路径。

桌面版自带 Go 后端、AMDL、目录查询工具、FFmpeg 和 wrapper-lite 的来宾系统。若安装包未包含主机版 QEMU，则需安装本平台的 `qemu-system-x86_64`。macOS 的 Homebrew 路径、Windows 的默认 QEMU 安装目录和各平台的 PATH 均可自动识别。可指定 `AMDL_QEMU` 覆盖查找结果。Apple Silicon 需要 macOS arm64 原生编译，并用 QEMU 的 TCG 运行原来的 x86_64 来宾。首次在桌面版登录从「设置 → 下载器」操作。

运行日志保存在当前用户数据目录的 `logs/` 下，可以从「设置 → 下载器 → 打开运行日志」查看。`launcher.log` 记录桌面程序和后端启动错误，`amdl-studio.log` 记录后端、QEMU 及登录阶段。密码、验证码和登录终端的原始内容不会写入日志。更改用户数据目录时，已有日志会一同迁移。

正常退出时会让下载器先写入会话盘并关机。再次打开会使用原会话盘自动连接，Apple 会话过期后才需要重新登录。来源链接在侧边栏的「来源页」中预览，可返回原来的 Studio 页面，也可改用系统浏览器。来源预览不共享下载器的 Apple Music 登录。

## 构建安装包

先在项目根目录运行 `bash scripts/prepare-build-assets.sh desktop`，下载并校验来宾系统构建输入。Windows 可在 Git Bash 执行。然后进入 `desktop`，安装 Node.js、Git、Go 1.23.1 或更新版、Rust 稳定版，以及对应的 [Tauri 编译依赖](https://v2.tauri.app/start/prerequisites/)。安装包不要求终端用户安装 Node.js 或 Go。

| 目标 | 命令 | 产物 |
| --- | --- | --- |
| Ubuntu 或 Debian x86_64 | `npm ci && npm run build -- --bundles deb` | `src-tauri/target/release/bundle/deb/` 下的 .deb |
| macOS Intel / Apple Silicon | `npm ci && npm run build -- --bundles dmg` | `src-tauri/target/release/bundle/dmg/` 下的 .dmg |
| Windows x86_64 | `npm ci; npm run build -- --bundles nsis` | `src-tauri/target/release/bundle/nsis/` 下的安装 EXE（PowerShell） |

macOS 按当前机器架构生成包，需 Xcode Command Line Tools。Windows 使用 MSVC Rust 工具链、Visual Studio C++ 构建工具和 WebView2。需要向其他人分发时，可在发布机器上使用签名证书。默认不自动上传或公开发布任何内容。

构建脚本锁定对应的 AMDL 源码提交，应用现有进度和覆盖保护补丁，并校验目标平台 FFmpeg 下载包。它只打包程序、默认配置和干净的来宾模板，不读取本机配置、SQLite、登录会话或音乐目录。

构建时如已有可移植的 QEMU 主机运行目录，用 `AMDL_QEMU_BUNDLE` 指定它，内容需要包含 QEMU 程序及所需共享库和固件。Linux 源码树若已经有 `container-runtime/qemu`，构建会使用该运行目录。其他情况下可在目标机先安装 QEMU。桌面版仍可网页检查 AMDL 更新。如果选择在网页内从源码安装新版 AMDL，目标机需要能运行 Git 和 Go；否则可安装新版桌面安装包，数据目录独立保留。
