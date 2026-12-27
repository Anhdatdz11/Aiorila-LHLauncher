param(
    [string]$OutDir = ""
)

$ErrorActionPreference = "Stop"
if (-not $OutDir) { $OutDir = Join-Path (Split-Path -Parent $PSScriptRoot) "src-tauri\resources\everything" }
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

# Same releases and hashes as src-tauri/src/everything_search.rs. The launcher unpacks these
# archives itself and refuses any other file.
$tools = @(
    @{
        Archive = "es.zip"
        Url     = "https://github.com/voidtools/ES/releases/download/1.1.0.30/ES-1.1.0.30.x64.zip"
        Sha256  = "30147feadae528d4bbfb3bcb4597a4c7d9f52a0f9f708ea6577b6028bd8dd268"
    },
    @{
        Archive = "Everything.zip"
        Url     = "https://www.voidtools.com/Everything-1.4.1.1026.x64.zip"
        Sha256  = "8efd75d62eaf73d616ffc1de7ba1e88abe1742dce800aa6b4ddb81e11e5fed79"
    }
)

foreach ($tool in $tools) {
    $dest = Join-Path $OutDir $tool.Archive
    Write-Host "Downloading $($tool.Url) ..."
    Invoke-WebRequest -Uri $tool.Url -OutFile $dest -UseBasicParsing -TimeoutSec 30
    if ((Get-FileHash -LiteralPath $dest -Algorithm SHA256).Hash -ne $tool.Sha256) {
        Remove-Item -LiteralPath $dest
        throw "$($tool.Url) does not match the published SHA-256"
    }
}
Write-Host "Prepared the search tools in $OutDir"
