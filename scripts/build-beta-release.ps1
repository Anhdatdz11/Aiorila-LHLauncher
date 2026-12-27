<#
Production build of the Beta Test binaries (no dev-bypass), then packaging.

    powershell -ExecutionPolicy Bypass -File scripts\build-beta-release.ps1

-TargetDir lets the ~3 GB Cargo cache live on another drive.
-OutDir is emptied first; the default is dist-release, which may hold the previous release.
#>
param(
    [string]$TargetDir = "",
    [string]$PubKeyPath = "",
    [string]$OutDir = "",
    [switch]$IncludeWebInstaller
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
if (-not $TargetDir) { $TargetDir = Join-Path $root "target\beta" }
New-Item -ItemType Directory -Path $TargetDir -Force | Out-Null
$TargetDir = (Resolve-Path $TargetDir).Path

function Invoke-Checked([string]$Exe, [string[]]$Arguments) {
    & $Exe @Arguments
    if ($LASTEXITCODE -ne 0) { throw "$Exe $($Arguments -join ' ') failed with exit code $LASTEXITCODE" }
}

# Panic messages and PDB references would otherwise carry this machine's user name and folders.
$cargoHome  = if ($env:CARGO_HOME)  { $env:CARGO_HOME }  else { Join-Path $env:USERPROFILE ".cargo" }
$rustupHome = if ($env:RUSTUP_HOME) { $env:RUSTUP_HOME } else { Join-Path $env:USERPROFILE ".rustup" }
$flags = @(
    "--remap-path-prefix=$env:USERPROFILE=home",
    "--remap-path-prefix=$rustupHome=rustup",
    "--remap-path-prefix=$cargoHome=cargo",
    "--remap-path-prefix=$TargetDir=target",
    "--remap-path-prefix=$root=src",
    "-Clink-arg=/PDBALTPATH:%_PDB%",
    # The Tauri programs get a static VC runtime from tauri-build; this covers Updater.exe too.
    "-Ctarget-feature=+crt-static"
)

$saved = @{}
# The web installer is a single download and the uninstaller ships in every release, so both are built for size.
$smallProfile = [ordered]@{
    CARGO_PROFILE_RELEASE_OPT_LEVEL     = "s"
    CARGO_PROFILE_RELEASE_LTO           = "true"
    CARGO_PROFILE_RELEASE_CODEGEN_UNITS = "1"
    CARGO_PROFILE_RELEASE_PANIC         = "abort"
    CARGO_PROFILE_RELEASE_STRIP         = "true"
}
foreach ($name in @("CARGO_ENCODED_RUSTFLAGS", "CARGO_TARGET_DIR", "OVERFIELD_ED25519_PUBKEY_HEX") + $smallProfile.Keys) {
    $saved[$name] = [Environment]::GetEnvironmentVariable($name)
}
Push-Location $root
try {
    $env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]0x1f
    $env:CARGO_TARGET_DIR = $TargetDir
    if ($PubKeyPath) {
        if (-not (Test-Path -LiteralPath $PubKeyPath)) {
            throw "Provided -PubKeyPath does not exist: $PubKeyPath"
        }
        $pubHex = (Get-Content -LiteralPath $PubKeyPath -Raw).Trim().ToLowerInvariant()
        if ($pubHex -notmatch '^[0-9a-f]{64}$') {
            throw "Public key file '$PubKeyPath' must contain a 64-character hex Ed25519 public key."
        }
        if ($pubHex -eq "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a") {
            throw "Refusing to build with the forbidden RFC 8032 test-vector public key."
        }
        $env:OVERFIELD_ED25519_PUBKEY_HEX = $pubHex
    } else {
        # Clear any stray shell override so the embedded production anchor in lh-tuf-core is used.
        $env:OVERFIELD_ED25519_PUBKEY_HEX = $null
    }

    Push-Location (Join-Path $root "src-tauri")
    try { Invoke-Checked "cargo" @("tauri", "build", "--no-bundle", "--", "--locked") } finally { Pop-Location }

    Invoke-Checked "cargo" @("build", "--release", "--locked", "-p", "overfield-updater")

    foreach ($setting in $smallProfile.GetEnumerator()) { [Environment]::SetEnvironmentVariable($setting.Key, $setting.Value) }
    $smallApps = @("uninstaller")
    if ($IncludeWebInstaller) { $smallApps += "installer" }
    foreach ($app in $smallApps) {
        Push-Location (Join-Path $root $app)
        try { Invoke-Checked "cargo" @("tauri", "build", "--no-bundle", "--", "--locked") } finally { Pop-Location }
    }
}
finally {
    foreach ($name in $saved.Keys) {
        # Newer PowerShell would turn $null into an empty value, which cargo rejects.
        if ($null -eq $saved[$name]) { Remove-Item "Env:$name" -ErrorAction SilentlyContinue }
        else { Set-Item "Env:$name" $saved[$name] }
    }
    Pop-Location
}

& (Join-Path $PSScriptRoot "package-beta-release.ps1") `
    -ReleaseDir (Join-Path $TargetDir "release") `
    -PubKeyPath $PubKeyPath `
    -OutDir $OutDir `
    -IncludeWebInstaller:$IncludeWebInstaller
