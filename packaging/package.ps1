param(
    [string]$ProjectRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path,
    [string]$StartupDir = "",
    [string]$Version = "0.1.0",
    [string[]]$Targets = @(),
    [switch]$SkipBuild
)

$ErrorActionPreference = "Stop"

function Write-Utf8NoBomFile {
    param(
        [Parameter(Mandatory = $true)][string]$Path,
        [Parameter(Mandatory = $true)][string]$Content
    )
    $utf8NoBom = New-Object System.Text.UTF8Encoding($false)
    [System.IO.File]::WriteAllText($Path, $Content, $utf8NoBom)
}

function Get-GnuTarPath {
    $tar = Get-Command tar -ErrorAction SilentlyContinue
    if ($tar) {
        $help = (& $tar.Source --help 2>$null | Out-String)
        if ($help -match "--mode") {
            return $tar.Source
        }
    }

    $git = Get-Command git -ErrorAction SilentlyContinue
    if ($git) {
        $gitRoot = Split-Path (Split-Path $git.Source -Parent) -Parent
        $candidate = Join-Path $gitRoot "usr\\bin\\tar.exe"
        if (Test-Path -LiteralPath $candidate) {
            $help = (& $candidate --help 2>$null | Out-String)
            if ($help -match "--mode") {
                return $candidate
            }
        }
    }

    return $null
}

function Compress-ArchiveWithRetry {
    param(
        [Parameter(Mandatory = $true)][string]$SourcePath,
        [Parameter(Mandatory = $true)][string]$DestinationPath,
        [int]$Retries = 4,
        [int]$DelaySeconds = 2
    )

    $attempt = 1
    while ($true) {
        try {
            Compress-Archive -Path $SourcePath -DestinationPath $DestinationPath -CompressionLevel Optimal -Force
            return
        }
        catch {
            if ($attempt -ge $Retries) {
                throw
            }
            Start-Sleep -Seconds $DelaySeconds
            $attempt++
        }
    }
}

if (-not $StartupDir) {
    $StartupDir = Join-Path $ProjectRoot "payload\\openclaw-startup"
}

if ($Targets.Count -eq 0) {
    $hostLine = (& rustc -vV | Select-String "^host:").ToString()
    $hostTarget = $hostLine.Split(":")[1].Trim()
    if (-not $hostTarget) {
        throw "Cannot detect host target from rustc -vV"
    }
    $Targets = @($hostTarget)
    Write-Host "No -Targets specified, use host target: $hostTarget"
}

if (-not (Test-Path $StartupDir)) {
    throw "StartupDir not found: $StartupDir"
}

$startupFiles = Get-ChildItem -Path $StartupDir -Force -Recurse | Where-Object { -not $_.PSIsContainer }
if ($startupFiles.Count -eq 0) {
    throw "StartupDir is empty: $StartupDir"
}

$distDir = Join-Path $ProjectRoot "dist"
$assetsDir = Join-Path $distDir "assets"
$bundleBuildDir = Join-Path $distDir "build"
$releaseDir = Join-Path $distDir "release"
$webDownloadsDir = Join-Path $ProjectRoot "web\\public\\downloads"
$installerDir = Join-Path $ProjectRoot "installer"
$uiConfigPath = Join-Path $ProjectRoot "config\\ui.toml"

New-Item -ItemType Directory -Force -Path $distDir, $assetsDir, $bundleBuildDir, $releaseDir, $webDownloadsDir | Out-Null

Write-Host "[1/4] Compress OpenClaw startup payload..."
$payloadZip = Join-Path $assetsDir "openclaw-runtime-$Version.zip"
if (Test-Path $payloadZip) {
    Remove-Item -LiteralPath $payloadZip -Force
}
Compress-ArchiveWithRetry -SourcePath (Join-Path $StartupDir "*") -DestinationPath $payloadZip

Write-Host "[2/4] Build installer binaries..."
$installedTargets = (& rustup target list --installed) | ForEach-Object { $_.Trim() }
$packages = New-Object System.Collections.Generic.List[object]

foreach ($target in $Targets) {
    $targetIsWindows = $target -like "*windows*"
    $binName = if ($targetIsWindows) { "installer.exe" } else { "installer" }

    if (-not $SkipBuild) {
        if ($installedTargets -contains $target) {
            Write-Host "  -> cargo build --release --target $target"
            $oldRustFlags = $env:RUSTFLAGS
            try {
                if ($target -eq "x86_64-unknown-linux-musl") {
                    $muslFlags = "-C linker=rust-lld -C link-self-contained=yes"
                    if ([string]::IsNullOrWhiteSpace($oldRustFlags)) {
                        $env:RUSTFLAGS = $muslFlags
                    }
                    else {
                        $env:RUSTFLAGS = "$oldRustFlags $muslFlags"
                    }
                }
                & cargo build --release --target $target --manifest-path (Join-Path $installerDir "Cargo.toml")
            }
            finally {
                $env:RUSTFLAGS = $oldRustFlags
            }
            if ($LASTEXITCODE -ne 0) {
                Write-Warning "Build failed, skip package: $target"
                continue
            }
        }
        else {
            Write-Warning "Target not installed, skip build: $target"
            continue
        }
    }

    $builtBin = Join-Path $installerDir "target\\$target\\release\\$binName"
    if (-not (Test-Path $builtBin)) {
        Write-Warning "Binary missing, skip package: $builtBin"
        continue
    }

    Write-Host "[3/4] Package offline bundle for $target ..."
    $stage = Join-Path $bundleBuildDir $target
    if (Test-Path $stage) {
        Remove-Item -LiteralPath $stage -Recurse -Force
    }
    New-Item -ItemType Directory -Force -Path $stage, (Join-Path $stage "payload"), (Join-Path $stage "config") | Out-Null

    $installerOutName = if ($targetIsWindows) { "openclaw-installer.exe" } else { "openclaw-installer" }
    Copy-Item -LiteralPath $builtBin -Destination (Join-Path $stage $installerOutName) -Force
    Copy-Item -LiteralPath $payloadZip -Destination (Join-Path $stage "payload\\openclaw-runtime.zip") -Force
    if (Test-Path $uiConfigPath) {
        Copy-Item -LiteralPath $uiConfigPath -Destination (Join-Path $stage "config\\ui.toml") -Force
    }

    if ($targetIsWindows) {
        @'
@echo off
setlocal
set "BASE=%~dp0"
"%BASE%openclaw-installer.exe" --passive --archive "%BASE%payload\openclaw-runtime.zip" %*
exit /b %ERRORLEVEL%
        '@ | ForEach-Object { Write-Utf8NoBomFile -Path (Join-Path $stage "install-passive.cmd") -Content $_ }

        @'
$ErrorActionPreference = "Stop"
$base = Split-Path -Parent $MyInvocation.MyCommand.Path
& (Join-Path $base "openclaw-installer.exe") --archive (Join-Path $base "payload/openclaw-runtime.zip") @args
exit $LASTEXITCODE
'@ | ForEach-Object { Write-Utf8NoBomFile -Path (Join-Path $stage "install.ps1") -Content $_ }

        @'
@echo off
setlocal
set "BASE=%~dp0"
echo [OpenClaw] Starting one-click offline installation...
echo.
"%BASE%openclaw-installer.exe" %*
set "RC=%ERRORLEVEL%"
echo.
if not "%RC%"=="0" (
  echo [OpenClaw] Install failed. Exit code: %RC%
  echo [OpenClaw] Press any key to close.
  pause >nul
  exit /b %RC%
)
echo [OpenClaw] Install completed successfully.
echo [OpenClaw] Press any key to close.
pause >nul
exit /b 0
'@ | ForEach-Object { Write-Utf8NoBomFile -Path (Join-Path $stage "OpenClaw-OneClick.cmd") -Content $_ }
    }
    else {
        @'
#!/usr/bin/env sh
set -eu
BASE="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
exec "$BASE/openclaw-installer" --passive --archive "$BASE/payload/openclaw-runtime.zip" "$@"
'@ | ForEach-Object { Write-Utf8NoBomFile -Path (Join-Path $stage "install-passive.sh") -Content $_ }

        @'
#!/usr/bin/env sh
set -eu
BASE="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
exec "$BASE/openclaw-installer" --archive "$BASE/payload/openclaw-runtime.zip" "$@"
'@ | ForEach-Object { Write-Utf8NoBomFile -Path (Join-Path $stage "install.sh") -Content $_ }

        @'
#!/usr/bin/env sh
set -eu
BASE="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
exec "$BASE/openclaw-installer" "$@"
'@ | ForEach-Object { Write-Utf8NoBomFile -Path (Join-Path $stage "OpenClaw-OneClick.sh") -Content $_ }

        @'
#!/usr/bin/env sh
set -eu
BASE="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
exec "$BASE/openclaw-installer" "$@"
'@ | ForEach-Object { Write-Utf8NoBomFile -Path (Join-Path $stage "OpenClaw-OneClick.command") -Content $_ }

        if (Get-Command chmod -ErrorAction SilentlyContinue) {
            & chmod +x (Join-Path $stage "install-passive.sh")
            & chmod +x (Join-Path $stage "install.sh")
            & chmod +x (Join-Path $stage "OpenClaw-OneClick.sh")
            & chmod +x (Join-Path $stage "OpenClaw-OneClick.command")
        }
    }

    $packageName = if ($targetIsWindows) {
        "openclaw-offline-$target-v$Version.zip"
    }
    else {
        "openclaw-offline-$target-v$Version.tar.gz"
    }
    $packagePath = Join-Path $releaseDir $packageName
    if (Test-Path $packagePath) {
        Remove-Item -LiteralPath $packagePath -Force
    }

    if ($targetIsWindows) {
        Compress-Archive -Path (Join-Path $stage "*") -DestinationPath $packagePath -CompressionLevel Optimal -Force
    }
    else {
        $gnuTar = Get-GnuTarPath
        if (-not $gnuTar) {
            throw "GNU tar with --mode support is required to preserve executable bits for Linux/macOS packages."
        }
        $tarOutPath = $packagePath -replace "\\", "/"
        $tarStagePath = $stage -replace "\\", "/"
        & $gnuTar --force-local --mode=755 -czf $tarOutPath -C $tarStagePath .
    }

    $hash = (Get-FileHash -Path $packagePath -Algorithm SHA256).Hash.ToLower()
    $size = (Get-Item $packagePath).Length

    Copy-Item -LiteralPath $packagePath -Destination (Join-Path $webDownloadsDir $packageName) -Force

    $packages.Add([ordered]@{
            target = $target
            file = $packageName
            sha256 = $hash
            size = $size
        })
}

if ($packages.Count -eq 0) {
    throw "No package generated. Ensure rust targets are installed and build succeeds."
}

Write-Host "[4/4] Write manifest for web download..."
$manifest = [ordered]@{
    app = "openclaw"
    version = $Version
    generated_at = (Get-Date).ToString("s")
    packages = $packages
}

$manifestJson = $manifest | ConvertTo-Json -Depth 5
$manifestPath = Join-Path $webDownloadsDir "manifest.json"
$manifestJson | Set-Content -Path $manifestPath -Encoding UTF8

Write-Host "Done."
Write-Host "Release Dir: $releaseDir"
Write-Host "Manifest: $manifestPath"
