use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use clap::Parser;
use dialoguer::{Confirm as DialoguerConfirm, Input, Select, theme::ColorfulTheme};
use serde::Deserialize;
use zip::ZipArchive;

const INSTALL_MANIFEST_FILE: &str = ".openclaw-install-manifest";

#[derive(Parser, Debug)]
#[command(
    name = "openclaw-installer",
    about = "OpenClaw offline one-click installer"
)]
struct Cli {
    #[arg(long, default_value = "payload/openclaw-runtime.zip")]
    archive: PathBuf,
    #[arg(long, default_value = "config/ui.toml")]
    ui: PathBuf,
    #[arg(long)]
    install_dir: Option<PathBuf>,
    #[arg(long)]
    passive: bool,
    #[arg(long)]
    reboot: bool,
    #[arg(long, default_value = "", allow_hyphen_values = true)]
    launch_args: String,
    #[arg(long)]
    launch_after_install: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
struct UiConfig {
    app_name: String,
    welcome: String,
    success: String,
    confirm_before_install: bool,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            app_name: "OpenClaw".to_string(),
            welcome: "Welcome to OpenClaw offline installer.".to_string(),
            success: "Installation completed.".to_string(),
            confirm_before_install: true,
        }
    }
}

#[derive(Debug, Clone)]
struct InstallOptions {
    archive_path: PathBuf,
    install_dir: PathBuf,
    launch_args: String,
    launch_after_install: bool,
    reboot_after_install: bool,
    skip_reboot_confirmation: bool,
}

fn main() -> Result<()> {
    let no_args = std::env::args_os().len() == 1;
    let cli = Cli::parse();
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|v| v.to_path_buf()));
    let ui_path = resolve_input_path(&cli.ui, exe_dir.as_deref());
    let archive_path = resolve_input_path(&cli.archive, exe_dir.as_deref());
    let ui = load_ui_config(&ui_path)?;

    print_banner(&ui);

    if no_args {
        let Some(options) = prompt_install_options(&ui, &archive_path)? else {
            println!("Cancelled by user.");
            return Ok(());
        };
        run_install(&ui, &options)?;
        return Ok(());
    }

    let options = install_options_from_cli(&cli, archive_path)?;

    println!("Install dir: {}", options.install_dir.display());
    println!("Archive: {}", options.archive_path.display());

    if !cli.passive
        && ui.confirm_before_install
        && !confirm("Continue installation? [y/N] ")? {
        println!("Cancelled by user.");
        return Ok(());
    }

    run_install(&ui, &options)?;
    Ok(())
}

fn print_banner(ui: &UiConfig) {
    println!("== {} ==", ui.app_name);
    println!("{}", ui.welcome);
}

fn install_options_from_cli(cli: &Cli, archive_path: PathBuf) -> Result<InstallOptions> {
    if cli.launch_after_install && cli.reboot {
        bail!("--launch-after-install 和 --reboot 不能同时使用。");
    }

    Ok(InstallOptions {
        archive_path,
        install_dir: cli.install_dir.clone().unwrap_or_else(default_install_dir),
        launch_args: cli.launch_args.clone(),
        launch_after_install: cli.launch_after_install,
        reboot_after_install: cli.reboot,
        skip_reboot_confirmation: cli.passive,
    })
}

fn prompt_install_options(ui: &UiConfig, archive_path: &Path) -> Result<Option<InstallOptions>> {
    let theme = ColorfulTheme::default();
    let default_dir = default_install_dir();

    println!("Archive: {}", archive_path.display());
    println!("默认安装目录: {}", default_dir.display());

    if ui.confirm_before_install
        && !DialoguerConfirm::with_theme(&theme)
            .with_prompt("开始安装吗？")
            .default(true)
            .interact()? {
        return Ok(None);
    }

    let install_mode_items = [
        "默认安装",
        "自定义安装目录",
        "取消",
    ];
    let install_mode = Select::with_theme(&theme)
        .with_prompt("安装方式")
        .items(&install_mode_items)
        .default(0)
        .interact()?;

    let install_dir = match install_mode {
        0 => default_dir,
        1 => {
            let input: String = Input::with_theme(&theme)
                .with_prompt("安装目录")
                .with_initial_text(default_dir.display().to_string())
                .interact_text()?;
            let trimmed = input.trim();
            if trimmed.is_empty() {
                bail!("安装目录不能为空。");
            }
            PathBuf::from(trimmed)
        }
        _ => return Ok(None),
    };

    let launch_args: String = Input::with_theme(&theme)
        .with_prompt("默认启动参数（可选）")
        .with_initial_text("")
        .allow_empty(true)
        .interact_text()?;

    let post_install_items = [
        "仅安装",
        "安装后立即启动 OpenClaw",
        "安装后重启系统",
    ];
    let post_install = Select::with_theme(&theme)
        .with_prompt("安装完成后执行")
        .items(&post_install_items)
        .default(0)
        .interact()?;

    let (launch_after_install, reboot_after_install) = match post_install {
        1 => (true, false),
        2 => (false, true),
        _ => (false, false),
    };

    let options = InstallOptions {
        archive_path: archive_path.to_path_buf(),
        install_dir,
        launch_args,
        launch_after_install,
        reboot_after_install,
        skip_reboot_confirmation: true,
    };

    print_install_summary(&options);
    if !DialoguerConfirm::with_theme(&theme)
        .with_prompt("确认按以上配置继续安装吗？")
        .default(true)
        .interact()? {
        return Ok(None);
    }

    Ok(Some(options))
}

fn print_install_summary(options: &InstallOptions) {
    println!();
    println!("安装摘要");
    println!("  安装包: {}", options.archive_path.display());
    println!("  安装目录: {}", options.install_dir.display());
    println!(
        "  默认启动参数: {}",
        if options.launch_args.trim().is_empty() {
            "<无>"
        } else {
            options.launch_args.trim()
        }
    );
    println!(
        "  安装后动作: {}",
        if options.launch_after_install {
            "启动 OpenClaw"
        } else if options.reboot_after_install {
            "重启系统"
        } else {
            "无"
        }
    );
    println!();
}

fn run_install(ui: &UiConfig, options: &InstallOptions) -> Result<()> {
    if !options.archive_path.exists() {
        bail!(
            "找不到离线安装包: {}。请将安装包放在安装器旁边，或通过 --archive 指定路径。",
            options.archive_path.display()
        );
    }

    fs::create_dir_all(&options.install_dir)
        .with_context(|| format!("Failed to create {}", options.install_dir.display()))?;

    let archive_entries = collect_archive_entries(&options.archive_path)?;
    cleanup_previous_install(&options.install_dir, &archive_entries)?;
    let mut managed_paths = extract_archive(&options.archive_path, &options.install_dir)?;
    generate_launchers(&options.install_dir, &options.launch_args)?;
    managed_paths.extend(generated_launcher_paths());
    write_install_manifest(&options.install_dir, &managed_paths)?;
    if let Err(err) = try_create_global_command_shim(&options.install_dir) {
        eprintln!("警告: 创建全局命令 shim 失败: {err}");
    }

    println!("{}", ui.success);
    println!(
        "启动脚本: {}",
        options
            .install_dir
            .join(default_launcher_name())
            .display()
    );

    if options.launch_after_install {
        println!("正在启动 OpenClaw...");
        launch_installed_app(&options.install_dir)?;
    }

    if options.reboot_after_install {
        trigger_reboot(options.skip_reboot_confirmation)?;
    }

    Ok(())
}

fn resolve_input_path(path: &Path, exe_dir: Option<&Path>) -> PathBuf {
    if path.is_absolute() || path.exists() {
        return path.to_path_buf();
    }
    if let Some(base) = exe_dir {
        let joined = base.join(path);
        if joined.exists() {
            return joined;
        }
    }
    path.to_path_buf()
}

fn load_ui_config(path: &Path) -> Result<UiConfig> {
    if !path.exists() {
        return Ok(UiConfig::default());
    }
    let raw = fs::read_to_string(path)
        .with_context(|| format!("Failed to read {}", path.display()))?;
    let parsed: UiConfig =
        toml::from_str(&raw).with_context(|| format!("Invalid TOML in {}", path.display()))?;
    Ok(parsed)
}

fn default_install_dir() -> PathBuf {
    let os = std::env::consts::OS;
    if let Some(mut base) = dirs::data_local_dir() {
        let folder = if os == "windows" { "OpenClaw" } else { "openclaw" };
        base.push(folder);
        return base;
    }

    std::env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join("openclaw")
}

fn confirm(prompt: &str) -> Result<bool> {
    print!("{prompt}");
    io::stdout().flush()?;
    let mut input = String::new();
    io::stdin().read_line(&mut input)?;
    let value = input.trim().to_ascii_lowercase();
    Ok(value == "y" || value == "yes")
}

fn collect_archive_entries(archive_path: &Path) -> Result<Vec<PathBuf>> {
    let file = File::open(archive_path)
        .with_context(|| format!("Failed to open archive {}", archive_path.display()))?;
    let mut archive = ZipArchive::new(file)
        .with_context(|| format!("Invalid zip archive {}", archive_path.display()))?;
    let mut entries = Vec::with_capacity(archive.len());

    for i in 0..archive.len() {
        let entry = archive.by_index(i)?;
        let enclosed = entry
            .enclosed_name()
            .map(PathBuf::from)
            .with_context(|| format!("Unsafe path detected inside archive: {}", entry.name()))?;
        entries.push(enclosed);
    }

    Ok(entries)
}

fn extract_archive(archive_path: &Path, install_dir: &Path) -> Result<Vec<PathBuf>> {
    let file = File::open(archive_path)
        .with_context(|| format!("Failed to open archive {}", archive_path.display()))?;
    let mut archive = ZipArchive::new(file)
        .with_context(|| format!("Invalid zip archive {}", archive_path.display()))?;
    let mut extracted = Vec::with_capacity(archive.len());

    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        let enclosed = entry
            .enclosed_name()
            .map(PathBuf::from)
            .with_context(|| format!("Unsafe path detected inside archive: {}", entry.name()))?;
        let outpath = install_dir.join(&enclosed);

        if entry.is_dir() {
            fs::create_dir_all(&outpath)?;
            extracted.push(enclosed);
            continue;
        }

        if let Some(parent) = outpath.parent() {
            fs::create_dir_all(parent)?;
        }

        let mut outfile = File::create(&outpath)?;
        io::copy(&mut entry, &mut outfile)?;

        #[cfg(unix)]
        if let Some(mode) = entry.unix_mode() {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&outpath, fs::Permissions::from_mode(mode))?;
        }

        extracted.push(enclosed);
    }

    Ok(extracted)
}

fn cleanup_previous_install(install_dir: &Path, archive_entries: &[PathBuf]) -> Result<()> {
    let mut managed_paths = read_install_manifest(install_dir)?;
    if managed_paths.is_empty() {
        managed_paths = fallback_managed_paths(archive_entries);
    }
    managed_paths.extend(generated_launcher_paths());

    let mut unique_paths = Vec::new();
    for path in managed_paths {
        if path.as_os_str().is_empty() {
            continue;
        }
        if !unique_paths.iter().any(|existing: &PathBuf| existing == &path) {
            unique_paths.push(path);
        }
    }

    unique_paths.sort_by(|a, b| {
        path_depth(b)
            .cmp(&path_depth(a))
            .then_with(|| b.as_os_str().len().cmp(&a.as_os_str().len()))
    });

    for relative in unique_paths {
        let target = install_dir.join(&relative);
        if !target.exists() {
            continue;
        }

        let metadata = fs::symlink_metadata(&target)?;
        if metadata.file_type().is_dir() {
            fs::remove_dir_all(&target)
                .with_context(|| format!("Failed to remove {}", target.display()))?;
        } else {
            fs::remove_file(&target)
                .with_context(|| format!("Failed to remove {}", target.display()))?;
        }
    }

    let manifest_path = install_dir.join(INSTALL_MANIFEST_FILE);
    if manifest_path.exists() {
        fs::remove_file(&manifest_path)
            .with_context(|| format!("Failed to remove {}", manifest_path.display()))?;
    }

    Ok(())
}

fn generated_launcher_paths() -> Vec<PathBuf> {
    [
        "launch.args",
        "run-openclaw.ps1",
        "run-openclaw.cmd",
        "run-openclaw.sh",
        INSTALL_MANIFEST_FILE,
    ]
    .into_iter()
    .map(PathBuf::from)
    .collect()
}

fn fallback_managed_paths(archive_entries: &[PathBuf]) -> Vec<PathBuf> {
    let mut top_level = Vec::new();
    for entry in archive_entries {
        let Some(first) = entry.components().next() else {
            continue;
        };
        if let Component::Normal(name) = first {
            let candidate = PathBuf::from(name);
            if !top_level.iter().any(|existing: &PathBuf| existing == &candidate) {
                top_level.push(candidate);
            }
        }
    }
    top_level
}

fn read_install_manifest(install_dir: &Path) -> Result<Vec<PathBuf>> {
    let manifest_path = install_dir.join(INSTALL_MANIFEST_FILE);
    if !manifest_path.exists() {
        return Ok(Vec::new());
    }

    let raw = fs::read_to_string(&manifest_path)
        .with_context(|| format!("Failed to read {}", manifest_path.display()))?;
    let mut entries = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        entries.push(validate_relative_path(trimmed)?);
    }
    Ok(entries)
}

fn write_install_manifest(install_dir: &Path, managed_paths: &[PathBuf]) -> Result<()> {
    let mut unique_paths = Vec::new();
    for path in managed_paths {
        if path.as_os_str().is_empty() {
            continue;
        }
        if !unique_paths.iter().any(|existing: &PathBuf| existing == path) {
            unique_paths.push(path.clone());
        }
    }
    unique_paths.sort();

    let mut output = String::new();
    for path in unique_paths {
        output.push_str(&path.to_string_lossy());
        output.push('\n');
    }

    let manifest_path = install_dir.join(INSTALL_MANIFEST_FILE);
    fs::write(&manifest_path, output)
        .with_context(|| format!("Failed to write {}", manifest_path.display()))?;
    Ok(())
}

fn validate_relative_path(raw: &str) -> Result<PathBuf> {
    let path = Path::new(raw);
    if path.is_absolute() {
        bail!("Managed path must be relative: {raw}");
    }

    let mut validated = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => validated.push(part),
            Component::CurDir => {}
            _ => bail!("Unsafe managed path: {raw}"),
        }
    }

    if validated.as_os_str().is_empty() {
        bail!("Managed path must not be empty");
    }

    Ok(validated)
}

fn path_depth(path: &Path) -> usize {
    path.components().count()
}

fn generate_launchers(install_dir: &Path, launch_args: &str) -> Result<()> {
    let args_file = install_dir.join("launch.args");
    write_launch_args(&args_file, launch_args)?;

    let ps1 = install_dir.join("run-openclaw.ps1");
    let cmd = install_dir.join("run-openclaw.cmd");
    let sh = install_dir.join("run-openclaw.sh");

    fs::write(&ps1, windows_ps1_script())?;
    fs::write(&cmd, windows_cmd_script())?;
    fs::write(&sh, unix_sh_script())?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut set_exec_if_exists = |relative: &str| -> Result<()> {
            let p = install_dir.join(relative);
            if p.exists() {
                fs::set_permissions(&p, fs::Permissions::from_mode(0o755))?;
            }
            Ok(())
        };
        set_exec_if_exists("run-openclaw.sh")?;
        set_exec_if_exists("node/linux-x64/node")?;
        set_exec_if_exists("node/macos-arm64/node")?;
        set_exec_if_exists("node/macos-x64/node")?;
        set_exec_if_exists("node/node")?;
        set_exec_if_exists("openclaw")?;
        set_exec_if_exists("bin/openclaw")?;
        set_exec_if_exists("openclaw/openclaw")?;
    }

    Ok(())
}

fn write_launch_args(path: &Path, args: &str) -> Result<()> {
    let trimmed = args.trim();
    if trimmed.is_empty() {
        fs::write(path, "")?;
        return Ok(());
    }

    let tokens = shlex::split(trimmed).ok_or_else(|| {
        anyhow::anyhow!(
            "无效的 --launch-args 参数。请使用 shell 风格引号，例如: --launch-args '--message \"hello world\" --mode quick'"
        )
    })?;

    let mut output = String::new();
    for token in tokens {
        output.push_str(&token);
        output.push('\n');
    }
    fs::write(path, output)?;
    Ok(())
}

fn windows_ps1_script() -> &'static str {
    r#"$ErrorActionPreference = "Stop"
$base = Split-Path -Parent $MyInvocation.MyCommand.Path
$argsFile = Join-Path $base "launch.args"
$defaultArgs = @()
if (Test-Path $argsFile) {
  $defaultArgs = Get-Content $argsFile | Where-Object { $_ -and $_.Trim().Length -gt 0 }
}

$candidate = @(
  (Join-Path $base "openclaw.exe"),
  (Join-Path $base "bin\openclaw.exe"),
  (Join-Path $base "openclaw\openclaw.exe")
)
$exe = $candidate | Where-Object { Test-Path $_ } | Select-Object -First 1

if ($exe) {
  & $exe @defaultArgs @args
  exit $LASTEXITCODE
}

$nodeCandidates = @(
  (Join-Path $base "node\windows\node.exe"),
  (Join-Path $base "node\node.exe")
)
$node = $nodeCandidates | Where-Object { Test-Path $_ } | Select-Object -First 1
$entry = Join-Path $base "openclaw\openclaw.mjs"
if ($node -and (Test-Path $entry)) {
  & $node $entry @defaultArgs @args
  exit $LASTEXITCODE
}

Write-Error "未找到可运行的 OpenClaw 入口（原生二进制或 Node 运行时）。"
exit 1
"#
}

fn windows_cmd_script() -> &'static str {
    r#"@echo off
setlocal
set "BASE=%~dp0"
powershell -NoProfile -ExecutionPolicy Bypass -File "%BASE%run-openclaw.ps1" %*
exit /b %ERRORLEVEL%
"#
}

fn unix_sh_script() -> &'static str {
    r#"#!/usr/bin/env bash
set -euo pipefail

BASE="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
ARGS_FILE="$BASE/launch.args"
default_args=()
if [ -f "$ARGS_FILE" ]; then
  while IFS= read -r line || [ -n "$line" ]; do
    [ -n "$line" ] && default_args+=("$line")
  done < "$ARGS_FILE"
fi

if [ -x "$BASE/openclaw" ]; then
  EXE="$BASE/openclaw"
elif [ -x "$BASE/bin/openclaw" ]; then
  EXE="$BASE/bin/openclaw"
elif [ -x "$BASE/openclaw/openclaw" ]; then
  EXE="$BASE/openclaw/openclaw"
else
  EXE=""
fi

if [ -n "${EXE:-}" ]; then
  exec "$EXE" "${default_args[@]}" "$@"
fi

ENTRY="$BASE/openclaw/openclaw.mjs"
OS="$(uname -s 2>/dev/null | tr '[:upper:]' '[:lower:]' || echo unknown)"
ARCH="$(uname -m 2>/dev/null || echo unknown)"

NODE_LOCAL=""
if [ "$OS" = "linux" ] && { [ "$ARCH" = "x86_64" ] || [ "$ARCH" = "amd64" ]; }; then
  NODE_LOCAL="$BASE/node/linux-x64/node"
elif [ "$OS" = "darwin" ] && { [ "$ARCH" = "arm64" ] || [ "$ARCH" = "aarch64" ]; }; then
  NODE_LOCAL="$BASE/node/macos-arm64/node"
elif [ "$OS" = "darwin" ] && [ "$ARCH" = "x86_64" ]; then
  NODE_LOCAL="$BASE/node/macos-x64/node"
elif [ -x "$BASE/node/node" ]; then
  NODE_LOCAL="$BASE/node/node"
fi

if [ -n "$NODE_LOCAL" ] && [ -x "$NODE_LOCAL" ] && [ -f "$ENTRY" ]; then
  exec "$NODE_LOCAL" "$ENTRY" "${default_args[@]}" "$@"
fi
if command -v node >/dev/null 2>&1 && [ -f "$ENTRY" ]; then
  exec node "$ENTRY" "${default_args[@]}" "$@"
fi

echo "未找到可运行的 OpenClaw 入口（原生二进制或 Node 运行时）。" >&2
exit 1
"#
}

fn default_launcher_name() -> &'static str {
    match std::env::consts::OS {
        "windows" => "run-openclaw.ps1",
        _ => "run-openclaw.sh",
    }
}

fn try_create_global_command_shim(install_dir: &Path) -> Result<()> {
    #[cfg(target_os = "windows")]
    {
        let Some(app_data) = dirs::data_dir() else {
            return Ok(());
        };
        let npm_dir = app_data.join("npm");
        fs::create_dir_all(&npm_dir)?;
        let shim = npm_dir.join("openclaw.cmd");
        let launcher = install_dir.join("run-openclaw.cmd");
        let launcher_str = launcher.to_string_lossy().replace('"', "\"\"");
        let content = format!("@echo off\r\n\"{launcher_str}\" %*\r\n");
        fs::write(&shim, content)?;
        println!("全局命令 shim: {}", shim.display());
        return Ok(());
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = install_dir;
        Ok(())
    }
}

fn launch_installed_app(install_dir: &Path) -> Result<()> {
    let status = match std::env::consts::OS {
        "windows" => Command::new("powershell")
            .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
            .arg(install_dir.join("run-openclaw.ps1"))
            .status(),
        "linux" | "macos" => Command::new(install_dir.join("run-openclaw.sh")).status(),
        os => {
            bail!("当前平台不支持自动启动: {os}");
        }
    }
    .context("启动 OpenClaw 失败")?;

    if !status.success() {
        bail!("OpenClaw 启动脚本退出，状态码: {status}");
    }

    Ok(())
}

fn trigger_reboot(skip_confirmation: bool) -> Result<()> {
    if !skip_confirmation && !confirm("Reboot now? [y/N] ")? {
        println!("已跳过重启。");
        return Ok(());
    }

    let os = std::env::consts::OS;
    let status = match os {
        "windows" => Command::new("shutdown").args(["/r", "/t", "8"]).status(),
        "linux" => Command::new("sh")
            .args(["-c", "systemctl reboot || reboot"])
            .status(),
        "macos" => Command::new("sh").args(["-c", "shutdown -r +0"]).status(),
        _ => {
            println!("当前平台不支持自动重启: {os}");
            return Ok(());
        }
    }
    .context("执行重启命令失败")?;

    if !status.success() {
        bail!("重启命令退出，状态码: {status}");
    }

    println!("已发送重启命令。");
    Ok(())
}
