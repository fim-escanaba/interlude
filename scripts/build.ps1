# Builds the app (with the frontend embedded) and the Windows installer.
# Output: dist\Interlude-Setup-<version>.exe
#
#   powershell -ExecutionPolicy Bypass -File scripts\build.ps1 [-SkipInstaller]

param(
    [switch]$SkipInstaller
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot

function Invoke-Step([string]$name, [scriptblock]$block) {
    Write-Host "==> $name" -ForegroundColor Cyan
    & $block
    if ($LASTEXITCODE -ne 0) { throw "$name failed (exit code $LASTEXITCODE)" }
}

Push-Location "$root\web"
try {
    Invoke-Step 'Installing frontend dependencies' { npm ci }
    Invoke-Step 'Linting frontend' { npm run lint }
} finally { Pop-Location }

Push-Location "$root\app"
try {
    Invoke-Step 'Running backend tests' { cargo test --release }
} finally { Pop-Location }

# `tauri build` builds the frontend (beforeBuildCommand runs `npm run build`)
# and compiles the exe with it embedded. A plain `cargo build --release` would
# leave out the custom-protocol feature, and the exe would look for the Vite dev
# server instead. --no-bundle: Inno Setup packages it, below.
Push-Location "$root\web"
try {
    Invoke-Step 'Building app' { npm run tauri -- build --no-bundle }
} finally { Pop-Location }

if ($SkipInstaller) { return }

# Microsoft's WebView2 Evergreen bootstrapper, which setup runs on machines
# without the runtime. Downloaded, not committed.
$bootstrapper = "$root\installer\redist\MicrosoftEdgeWebview2Setup.exe"
if (-not (Test-Path $bootstrapper)) {
    Write-Host '==> Downloading the WebView2 bootstrapper' -ForegroundColor Cyan
    New-Item -ItemType Directory -Force (Split-Path $bootstrapper) | Out-Null
    Invoke-WebRequest 'https://go.microsoft.com/fwlink/p/?LinkId=2124703' -OutFile $bootstrapper -UseBasicParsing
    $signature = Get-AuthenticodeSignature $bootstrapper
    if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -notmatch 'O=Microsoft Corporation') {
        Remove-Item $bootstrapper
        throw "The downloaded WebView2 bootstrapper isn't signed by Microsoft ($($signature.Status))."
    }
}

$version = (Select-String -Path "$root\app\Cargo.toml" -Pattern '^version\s*=\s*"([^"]+)"' |
    Select-Object -First 1).Matches[0].Groups[1].Value

$iscc = @(
    (Get-Command ISCC.exe -ErrorAction SilentlyContinue).Source,
    "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
    "$env:ProgramFiles\Inno Setup 6\ISCC.exe"
) | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1
if (-not $iscc) { throw 'Inno Setup 6 (ISCC.exe) not found. Install it from https://jrsoftware.org/isdl.php' }

Invoke-Step "Building installer v$version" { & $iscc "/DAppVersion=$version" "$root\installer\setup.iss" }
Write-Host "Installer written to $root\dist" -ForegroundColor Green
