# OpenClaw 一键离线安装包生成器（Rust + Bun）

这个目录已经包含一套可运行流程：
- Rust 跨平台安装器（离线安装、`--passive`、可选重启、启动参数透传）
- PowerShell 打包脚本（压缩启动内容、生成离线安装包、生成下载清单）
- Bun 下载网页（根据访问者系统推荐对应包）

## 目录结构

- `installer/`: Rust 安装器
- `packaging/package.ps1`: 一键打包脚本
- `payload/openclaw-startup/`: 放你的 OpenClaw 启动/运行文件
- `config/ui.toml`: 安装器界面文案配置
- `web/`: Bun 下载页
- `web/public/downloads/manifest.json`: 打包产物清单

## 1. 放入 OpenClaw 启动内容

把你的运行文件放到：

`payload/openclaw-startup/`

例如：
- `openclaw.exe`（Windows）
- `openclaw`（Linux/macOS）
- 运行时依赖文件

如果你使用本机已安装的 OpenClaw（npm 全局模块）来自动准备跨平台运行时，可执行：

```powershell
.\packaging\prepare-universal-runtime.ps1
```

该脚本会把：
- 本机 `openclaw` 模块复制到 `payload/openclaw-startup/openclaw`
- 本机 Windows `node.exe` 复制到 `payload/openclaw-startup/node/windows`
- 下载 Linux/macOS Node 运行时到 `payload/openclaw-startup/node/linux-x64`、`node/macos-*`

## 2. 生成离线安装包

在 `D:\openclawr` 执行：

```powershell
.\packaging\package.ps1 -Version 1.0.0
```

同时打 Windows + Linux（推荐）：

```powershell
.\packaging\package.ps1 -Version 1.0.0 -Targets x86_64-pc-windows-msvc,x86_64-unknown-linux-musl
```

可选参数：
- `-StartupDir <path>`: 指定启动内容目录
- `-Targets <target[]>`: 指定 Rust 目标三元组（默认仅当前主机目标）
- `-SkipBuild`: 跳过构建，仅重新打包已存在二进制

说明：
- 在 Windows 主机上，`x86_64-unknown-linux-musl` 已做无 GCC 链接兼容。
- `aarch64-apple-darwin` 需要在 macOS 主机（Xcode SDK 环境）构建。

打包后输出：
- `dist/release/`：各系统离线包
- `web/public/downloads/`：下载页使用的安装包与 `manifest.json`

## 3. 启动网页分发（Bun）

```powershell
Set-Location .\web
bun run dev -- --host 0.0.0.0 --port 8787
```

访问地址示例：

`http://<你的IP>:8787`

页面会自动识别 Windows / macOS / Linux，并推荐对应离线包。

## 4. 安装器使用方式

Windows 示例：

```powershell
.\openclaw-installer.exe --archive .\payload\openclaw-runtime.zip --passive --launch-args "--mode quick"
```

双击无参数安装：
- 直接双击 `openclaw-installer`（或离线包内的 `OpenClaw-OneClick.*`）即可按默认配置安装。
- 需要自定义时再传参数。

通用参数：
- `--archive`: 离线压缩包路径（必需有文件）
- `--install-dir`: 自定义安装目录
- `--ui`: 自定义界面配置文件（TOML）
- `--passive`: 被动/静默运行（不交互确认）
- `--launch-args`: 写入启动脚本默认参数
- `--reboot`: 安装后触发系统重启（可选）

安装后会生成启动脚本：
- `run-openclaw.ps1`
- `run-openclaw.cmd`
- `run-openclaw.sh`

都支持额外参数透传。

## 5. 界面自定义

### 安装器文案

编辑 `config/ui.toml`：

```toml
app_name = "OpenClaw"
welcome = "OpenClaw 一键离线安装程序"
success = "OpenClaw 安装完成。"
confirm_before_install = true
```

### 下载页样式

编辑 `web/public/site.config.json`：
- `title`
- `subtitle`
- `accent`
- `backgroundA`
- `backgroundB`

## 6. GitHub Actions 远端构建 macOS 包（在 Windows 发起）

已内置工作流：

- `.github/workflows/build-macos-offline.yml`

使用方式：

1. 把当前目录初始化并推送到 GitHub 仓库。
2. 安装并启用 Git LFS（`payload/openclaw-startup/node/**` 已在 `.gitattributes` 配置为 LFS）。
3. 确保仓库里包含 `payload/openclaw-startup/`（工作流会校验该目录非空）。
4. 打开 GitHub `Actions`，选择 `Build macOS Offline Packages`。
5. 点击 `Run workflow`，输入版本号（如 `1.0.10`）。
6. 构建完成后，在该次运行的 `Artifacts` 下载：
   - `openclaw-offline-aarch64-apple-darwin-v<version>.tar.gz`
   - `openclaw-offline-x86_64-apple-darwin-v<version>.tar.gz`
   - `manifest.json`

提示：
- 远端 runner 需要从仓库读到 `payload/openclaw-startup`，否则会失败。
- 下载 Artifact 后，将 macOS 包和最新 `manifest.json` 放回 `web/public/downloads/` 供下载页使用。
- 若首次使用 Git LFS，可先执行：

```powershell
git lfs install
git add .gitattributes
git add payload/openclaw-startup
git commit -m "chore: track payload runtime with git lfs"
```
