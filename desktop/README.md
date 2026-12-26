# AMDL Studio

AMDL Studio 使用 Rust 和 Tauri，桌面主进程内置本机 HTTP 服务。它绑定随机回环端口，通过每次启动新建的会话和同源校验保护本机接口。文件夹选择、打开目录和来源页预览使用进程内事件。用户无需安装 Docker、WSL 或 Go，Studio 不读取 AMDL Web 的配置或数据库。

首次启动在「设置 → 下载目录」选择一个本机文件夹。选择前不会加入下载任务。后端只检查目录是否存在且可写，不检查磁盘类型、挂载点或 NAS 地址。更改目录只影响新任务。

配置、SQLite、登录会话和应用自己管理的缓存统一放在桌面版的用户数据目录下。Windows 使用本地目录，不使用漫游目录。

| 平台 | 默认用户数据文件夹 |
| --- | --- |
| Linux | `~/.amdl-studio` |
| macOS | `~/Library/com.shioon.amdl-studio` |
| Windows | `%LocalAppData%\AMDL-Studio` |

试听缓存放在该用户数据文件夹的 `cache/playback-cache`，Go 构建缓存也在同一 `cache` 下。下载文件夹不存放数据库或缓存。在「设置 → 下载目录」下的「用户数据」卡片可以打开当前目录，或选择一个可写的空目录。下次启动会迁移用户数据和试听缓存，保留旧目录供核对，下载文件不随之移动。Go 构建缓存可以重新生成，不参与迁移。备份前先退出应用，再复制当前用户数据文件夹。若改过路径，默认目录下的 `.profile/userdata.json` 记录当前路径。

Studio 直接运行 Rust 业务模块。AMDL 引擎、目录查询工具、FFmpeg 和来宾系统仍然是独立组件。前两项沿用上游 Go 运行程序。若安装包未包含主机版 QEMU，则需安装本平台的 `qemu-system-x86_64`。macOS 的 Homebrew 路径、Windows 的默认 QEMU 安装目录和各平台的 PATH 均可自动识别。可指定 `AMDL_QEMU` 覆盖查找结果。Apple Silicon 需要 macOS arm64 原生编译，并用 QEMU 的 TCG 运行原来的 x86_64 来宾。首次在桌面版登录从「设置 → 下载器」操作。

运行日志保存在当前用户数据目录的 `logs/` 下，可以从「设置 → 下载器 → 打开运行日志」查看。`launcher.log` 记录桌面程序和后端启动错误，`amdl-studio.log` 记录桌面服务启停和异常。密码、验证码和登录终端的原始内容不会写入日志。更改用户数据目录时，已有日志会一同迁移。

正常退出时会让下载器先写入会话盘并关机。再次打开会使用原会话盘自动连接，Apple 会话过期后才需要重新登录。来源链接在侧边栏的「来源页」中预览，可返回原来的 Studio 页面，也可改用系统浏览器。来源预览不共享下载器的 Apple Music 登录。

## 软件更新

Windows x64 从 0.2.0 开始支持程序更新。启动后和运行期间每 12 小时检查一次 [GitHub 最新正式版](https://github.com/CodeWeaver13/amdl/releases/latest)，检查失败会在一小时后重试。打开「设置 → 软件更新」可随时检查。默认自动下载较新的 Windows 安装包，校验 SHA-256、签名以及签名中的版本号和文件名。验证通过后，程序会在正常退出时再次验签并调用安装程序，完成后不自动重启。网络中断、下载不完整或验签失败时会继续使用当前程序。

自动更新只查询公开发布数据和下载所需文件。检查时不提交账号、链接、下载历史或设备目录。安装缓存和开关在默认配置目录的 `.profile/studio-updates` 下。关闭自动更新会取消待安装标记，手动检查并下载仍可使用。引擎更新是另一项独立操作。

## 构建安装包

先在项目根目录运行 `bash scripts/prepare-build-assets.sh desktop`，下载并校验来宾系统构建输入。Windows 可在 Git Bash 执行。然后进入 `desktop`，安装 Node.js、Git、Go 1.23.1 或更新版、Rust 稳定版，以及对应的 [Tauri 编译依赖](https://v2.tauri.app/start/prerequisites/)。安装包不要求终端用户安装 Node.js 或 Go。

| 目标 | 命令 | 产物 |
| --- | --- | --- |
| Ubuntu 或 Debian x86_64 | `npm ci && npm run build -- --bundles deb` | `src-tauri/target/release/bundle/deb/` 下的 .deb |
| macOS Intel / Apple Silicon | `npm ci && npm run build -- --bundles dmg` | `src-tauri/target/release/bundle/dmg/` 下的 .dmg |
| Windows x86_64 | `npm ci; npm run build -- --bundles nsis` | `src-tauri/target/release/bundle/nsis/` 下的安装 EXE（PowerShell） |

macOS 按当前机器架构生成包，需 Xcode Command Line Tools。Windows 使用 MSVC Rust 工具链、Visual Studio C++ 构建工具和 WebView2。需要向其他人分发时，可在发布机器上使用签名证书。默认不自动上传或公开发布任何内容。

构建脚本锁定对应的 AMDL 源码提交，应用现有进度和覆盖保护补丁，并校验目标平台 FFmpeg 下载包。它只打包程序、默认配置和干净的来宾模板，不读取本机配置、SQLite、登录会话或音乐目录。

构建时如已有可移植的 QEMU 主机运行目录，用 `AMDL_QEMU_BUNDLE` 指定它，内容需要包含 QEMU 程序及所需共享库和固件。Linux 源码树若已经有 `container-runtime/qemu`，构建会使用该运行目录。其他情况下可在目标机先安装 QEMU。在设置中手动从源码更新外部 AMDL 引擎时，目标机需安装 Git 和 Go。Studio 自身的更新只需安装包和验签公钥。

### 复用 Windows 运行组件

0.2.0 的 Windows x64 包可以直接从已发布的 0.1.4 安装程序获取相同的外部工具、许可文件和空白来宾系统。构建脚本先校验整个安装包的固定摘要，再按清单用 7-Zip 解包。界面、Rust 主程序及默认配置来自本次源码。无需取用任何已安装的个人应用目录。

在 `desktop` 下准备 Node 依赖和 Rust 工具链。设置 `AMDL_WINDOWS_BASE` 为原始 `amdl-studio_0.1.4_windows_x64-setup.exe` 的完整路径。若使用 `7zz`，将 `AMDL_7Z` 设为它的路径。Windows 上可用 MSVC 按上表编译。在其他系统用 MinGW 交叉构建时，还需安装 Rust 的 `x86_64-pc-windows-gnu` 目标、该平台的 GCC 和 windres、NSIS。构建时使用与 Cargo.lock 对应的 WebView2Loader.dll。下列示例使用 POSIX shell。

~~~sh
npm ci --ignore-scripts
export AMDL_TARGET_TRIPLE=x86_64-pc-windows-gnu
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc
export CC_x86_64_pc_windows_gnu=x86_64-w64-mingw32-gcc
export AR_x86_64_pc_windows_gnu=x86_64-w64-mingw32-ar
export RC_x86_64_pc_windows_gnu=x86_64-w64-mingw32-windres
npm run build -- --ci --target "$AMDL_TARGET_TRIPLE" --config src-tauri/tauri.windows-gnu.json
~~~

### 测试及制作更新包

在 `desktop/src-tauri` 内运行 `cargo test --locked -p amdl-studio-core`。测试使用临时目录和模拟组件。浏览器联调所用的 `browser_fixture` 需要显式指定测试目录，默认跳过。

在 `desktop` 内执行 `node release-windows.mjs <安装程序路径> <新的输出目录>`。通过 `TAURI_SIGNING_PRIVATE_KEY_PATH` 提供仓库外的签名私钥，密码通过 `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` 提供。脚本先签名，再调用 Studio 的 Rust 验签逻辑，用仓库内的 `core/studio.key.pub` 核验版本、文件名和安装包内容。私钥不能进入构建资源、Git、发布附件或日志。请独立保管私钥备份，后续版本需要保持相同的信任链。

使用与程序版本一致的 `vX.Y.Z` 标签发布 GitHub 正式版。在草稿中上传脚本生成的安装包、`.exe.sig`、`.exe.sha256` 和 `latest.json`，确认文件完整后再公开。更新程序只接受本仓库中对应标签的 Windows x64 安装包。独立复核可在 `desktop/src-tauri` 内执行下列命令。

~~~sh
cargo run --release --locked -p amdl-studio-core --example verify_release -- /path/to/latest.json /path/to/setup.exe
~~~
