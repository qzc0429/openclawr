param(
    [string]$ProjectRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path,
    [string]$OpenClawModule = "$env:APPDATA\\npm\\node_modules\\openclaw",
    [string]$WindowsNodeExe = "$env:ProgramFiles\\nodejs\\node.exe",
    [string]$NodeVersion = ""
)

$ErrorActionPreference = "Stop"

if (-not $NodeVersion) {
    $rawVersion = (& node -v).Trim()
    $NodeVersion = $rawVersion.TrimStart("v")
}

if (-not (Test-Path $OpenClawModule)) {
    throw "OpenClaw module not found: $OpenClawModule"
}
if (-not (Test-Path $WindowsNodeExe)) {
    throw "Windows node.exe not found: $WindowsNodeExe"
}

$payloadRoot = Join-Path $ProjectRoot "payload\\openclaw-startup"
$openclawTarget = Join-Path $payloadRoot "openclaw"
$nodeTargetRoot = Join-Path $payloadRoot "node"
$cacheDir = Join-Path $ProjectRoot "dist\\node-cache"
$tmpDir = Join-Path $ProjectRoot "dist\\node-tmp"

function Download-IfMissing {
    param([string]$Url, [string]$OutFile)
    if (Test-Path $OutFile) {
        return
    }
    Invoke-WebRequest -Uri $Url -OutFile $OutFile
}

function Extract-NodeFromTarArchive {
    param([string]$ArchivePath, [string]$OutPath)
    if (Test-Path $OutPath) {
        Remove-Item -LiteralPath $OutPath -Force
    }
    if (Test-Path $tmpDir) {
        Remove-Item -LiteralPath $tmpDir -Recurse -Force
    }
    New-Item -ItemType Directory -Force -Path $tmpDir | Out-Null
    & tar -xf $ArchivePath -C $tmpDir
    $nodePath = Get-ChildItem -Path $tmpDir -Recurse -File -Filter node |
        Where-Object { $_.FullName -match "\\bin\\node$" } |
        Select-Object -First 1 -ExpandProperty FullName
    if (-not $nodePath) {
        throw "Cannot find node binary in archive: $ArchivePath"
    }
    Copy-Item -LiteralPath $nodePath -Destination $OutPath -Force
}

Write-Host "Prepare payload root: $payloadRoot"
if (Test-Path $payloadRoot) {
    Remove-Item -LiteralPath $payloadRoot -Recurse -Force
}
New-Item -ItemType Directory -Force -Path $openclawTarget, $nodeTargetRoot, $cacheDir | Out-Null

Write-Host "Copy OpenClaw module..."
& robocopy $OpenClawModule $openclawTarget /E /R:2 /W:1 /NFL /NDL /NJH /NJS /NP | Out-Null
$rc = $LASTEXITCODE
if ($rc -ge 8) {
    throw "robocopy failed with exit code: $rc"
}

Write-Host "Copy Windows node runtime..."
$nodeWinDir = Join-Path $nodeTargetRoot "windows"
New-Item -ItemType Directory -Force -Path $nodeWinDir | Out-Null
Copy-Item -LiteralPath $WindowsNodeExe -Destination (Join-Path $nodeWinDir "node.exe") -Force
Copy-Item -LiteralPath $WindowsNodeExe -Destination (Join-Path $nodeTargetRoot "node.exe") -Force

Write-Host "Download/extract Linux node runtime..."
$linuxArchive = Join-Path $cacheDir "node-v$NodeVersion-linux-x64.tar.xz"
Download-IfMissing -Url "https://nodejs.org/dist/v$NodeVersion/node-v$NodeVersion-linux-x64.tar.xz" -OutFile $linuxArchive
$linuxOutDir = Join-Path $nodeTargetRoot "linux-x64"
New-Item -ItemType Directory -Force -Path $linuxOutDir | Out-Null
Extract-NodeFromTarArchive -ArchivePath $linuxArchive -OutPath (Join-Path $linuxOutDir "node")

Write-Host "Download/extract macOS arm64 node runtime..."
$macArmArchive = Join-Path $cacheDir "node-v$NodeVersion-darwin-arm64.tar.gz"
Download-IfMissing -Url "https://nodejs.org/dist/v$NodeVersion/node-v$NodeVersion-darwin-arm64.tar.gz" -OutFile $macArmArchive
$macArmDir = Join-Path $nodeTargetRoot "macos-arm64"
New-Item -ItemType Directory -Force -Path $macArmDir | Out-Null
Extract-NodeFromTarArchive -ArchivePath $macArmArchive -OutPath (Join-Path $macArmDir "node")

Write-Host "Download/extract macOS x64 node runtime..."
$macX64Archive = Join-Path $cacheDir "node-v$NodeVersion-darwin-x64.tar.gz"
Download-IfMissing -Url "https://nodejs.org/dist/v$NodeVersion/node-v$NodeVersion-darwin-x64.tar.gz" -OutFile $macX64Archive
$macX64Dir = Join-Path $nodeTargetRoot "macos-x64"
New-Item -ItemType Directory -Force -Path $macX64Dir | Out-Null
Extract-NodeFromTarArchive -ArchivePath $macX64Archive -OutPath (Join-Path $macX64Dir "node")

if (Test-Path $tmpDir) {
    Remove-Item -LiteralPath $tmpDir -Recurse -Force
}

@"
Runtime payload source:
- OpenClaw module: $OpenClawModule
- Windows node: $WindowsNodeExe
- Linux node: node-v$NodeVersion-linux-x64
- macOS arm64 node: node-v$NodeVersion-darwin-arm64
- macOS x64 node: node-v$NodeVersion-darwin-x64
"@ | Set-Content -Path (Join-Path $payloadRoot "RUNTIME_SOURCE.txt") -Encoding UTF8

Write-Host "Done. Payload prepared: $payloadRoot"
