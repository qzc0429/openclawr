use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use clap::Parser;
use serde::Deserialize;
use zip::ZipArchive;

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

fn main() -> Result<()> {
    let no_args = std::env::args_os().len() == 1;
    let cli = Cli::parse();
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|v| v.to_path_buf()));
    let ui_path = resolve_input_path(&cli.ui, exe_dir.as_deref());
    let archive_path = resolve_input_path(&cli.archive, exe_dir.as_deref());
    let ui = load_ui_config(&ui_path)?;
    let effective_passive = cli.passive || no_args;

    println!("== {} ==", ui.app_name);
    println!("{}", ui.welcome);

    let install_dir = cli.install_dir.unwrap_or_else(default_install_dir);
    println!("Install dir: {}", install_dir.display());
    println!("Archive: {}", archive_path.display());

    if !effective_passive
        && ui.confirm_before_install
        && !confirm("Continue installation? [y/N] ")? {
        println!("Cancelled by user.");
        return Ok(());
    }

    if !archive_path.exists() {
        bail!(
            "Offline archive not found: {}. Place package next to installer or pass --archive.",
            archive_path.display()
        );
    }

    fs::create_dir_all(&install_dir)
        .with_context(|| format!("Failed to create {}", install_dir.display()))?;

    extract_archive(&archive_path, &install_dir)?;
    generate_launchers(&install_dir, &cli.launch_args)?;
    if let Err(err) = try_create_global_command_shim(&install_dir) {
        eprintln!("Warning: failed to create global command shim: {err}");
    }

    println!("{}", ui.success);
    println!(
        "Launcher script: {}",
        install_dir.join(default_launcher_name()).display()
    );

    if cli.reboot {
        trigger_reboot(effective_passive)?;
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

fn extract_archive(archive_path: &Path, install_dir: &Path) -> Result<()> {
    let file = File::open(archive_path)
        .with_context(|| format!("Failed to open archive {}", archive_path.display()))?;
    let mut archive = ZipArchive::new(file)
        .with_context(|| format!("Invalid zip archive {}", archive_path.display()))?;

    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        let enclosed = entry
            .enclosed_name()
            .map(PathBuf::from)
            .with_context(|| format!("Unsafe path detected inside archive: {}", entry.name()))?;
        let outpath = install_dir.join(enclosed);

        if entry.is_dir() {
            fs::create_dir_all(&outpath)?;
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
    }

    Ok(())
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
    let mut output = String::new();
    for token in args.split_whitespace() {
        output.push_str(token);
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

Write-Error "No runnable OpenClaw entry found (native binary or node runtime)."
exit 1
"#
}

fn windows_cmd_script() -> &'static str {
    r#"@echo off
setlocal enabledelayedexpansion
set "BASE=%~dp0"
set "EXE="
if exist "%BASE%openclaw.exe" set "EXE=%BASE%openclaw.exe"
if not defined EXE if exist "%BASE%bin\openclaw.exe" set "EXE=%BASE%bin\openclaw.exe"
if not defined EXE if exist "%BASE%openclaw\openclaw.exe" set "EXE=%BASE%openclaw\openclaw.exe"
if not defined EXE (
  set "NODE=%BASE%node\windows\node.exe"
  if not exist "!NODE!" set "NODE=%BASE%node\node.exe"
  set "ENTRY=%BASE%openclaw\openclaw.mjs"
  if exist "!NODE!" if exist "!ENTRY!" (
    goto RUN_NODE
  )
  echo No runnable OpenClaw entry found - native binary or node runtime.
  exit /b 1
)

set "DEFAULT_ARGS="
if exist "%BASE%launch.args" (
  for /f "usebackq delims=" %%A in ("%BASE%launch.args") do (
    set "DEFAULT_ARGS=!DEFAULT_ARGS! %%A"
  )
)

"%EXE%" %DEFAULT_ARGS% %*
exit /b %ERRORLEVEL%

:RUN_NODE
"!NODE!" "!ENTRY!" %DEFAULT_ARGS% %*
exit /b %ERRORLEVEL%
"#
}

fn unix_sh_script() -> &'static str {
    r#"#!/usr/bin/env sh
set -eu

BASE="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
ARGS_FILE="$BASE/launch.args"
DEFAULT_ARGS=""
if [ -f "$ARGS_FILE" ]; then
  while IFS= read -r line || [ -n "$line" ]; do
    [ -n "$line" ] && DEFAULT_ARGS="$DEFAULT_ARGS $line"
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
  # shellcheck disable=SC2086
  exec "$EXE" $DEFAULT_ARGS "$@"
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
  # shellcheck disable=SC2086
  exec "$NODE_LOCAL" "$ENTRY" $DEFAULT_ARGS "$@"
fi
if command -v node >/dev/null 2>&1 && [ -f "$ENTRY" ]; then
  # shellcheck disable=SC2086
  exec node "$ENTRY" $DEFAULT_ARGS "$@"
fi

echo "No runnable OpenClaw entry found (native binary or node runtime)." >&2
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
        println!("Command shim: {}", shim.display());
        return Ok(());
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = install_dir;
        Ok(())
    }
}

fn trigger_reboot(passive: bool) -> Result<()> {
    if !passive && !confirm("Reboot now? [y/N] ")? {
        println!("Reboot skipped.");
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
            println!("Unsupported platform for automatic reboot: {os}");
            return Ok(());
        }
    }
    .context("Failed to execute reboot command")?;

    if !status.success() {
        bail!("Reboot command exited with status: {status}");
    }

    println!("Reboot command sent.");
    Ok(())
}
