<#
Stages the portable Beta Test tree, checks it, and writes the ZIP plus SHA256SUMS.txt.
Normally called by build-beta-release.ps1. Uploads nothing.
#>
param(
    [string]$Version = "1.2.1",
    [string]$ReleaseDir = "",
    [string]$OutDir = "",
    [string]$PubKeyPath = "",
    [switch]$IncludeWebInstaller
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
if (-not $ReleaseDir) { $ReleaseDir = Join-Path $root "target\beta\release" }
if (-not $OutDir)     { $OutDir = Join-Path $root "dist-release" }

$launcherExe = Join-Path $ReleaseDir "AiorilaLH.exe"
$updaterExe  = Join-Path $ReleaseDir "Updater.exe"
$uninstallerExe = Join-Path $ReleaseDir "Uninstaller.exe"
$setupExe    = Join-Path $ReleaseDir "AiorilaLH-Setup.exe"
$required = @($launcherExe, $updaterExe, $uninstallerExe)
if ($IncludeWebInstaller) { $required += $setupExe }
foreach ($req in $required) {
    if (-not (Test-Path -LiteralPath $req)) { throw "Required release binary missing: $req" }
}

# ---------- Release gate: refuse to package a binary that is unsafe to hand out ----------
$latin1 = [System.Text.Encoding]::GetEncoding(28591)
$forbidden = [ordered]@{
    "developer path"     = [regex]::Escape($env:USERPROFILE) + "|" + [regex]::Escape($env:USERPROFILE.Replace("\", "/")) + "|" + [regex]::Escape($root) + "|" + [regex]::Escape($root.Replace("\", "/"))
    "dev-bypass code"    = "devDisableSha256|dev_disable_sha256|devFeedbackApiUrl|dev_feedback_api_url"
    "private key"        = "-----BEGIN [A-Z ]*PRIVATE KEY-----"
    "GitHub token"       = "(ghp|gho|ghs|ghu|ghr)_[A-Za-z0-9]{36}|github_pat_[A-Za-z0-9_]{60,}"
    "cloud or API key"   = "AKIA[0-9A-Z]{16}|sk-(ant|proj)-[A-Za-z0-9_-]{20,}|xox[baprs]-[A-Za-z0-9-]{10,}"
    "test vector pubkey" = "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a"
}
function Assert-Shippable([string]$Path) {
    $bytes = [System.IO.File]::ReadAllBytes($Path)
    # Read as Latin-1, then with NULs removed so UTF-16 strings are covered too.
    $text = $latin1.GetString($bytes)
    foreach ($view in @($text, $text.Replace("`0", ""))) {
        foreach ($rule in $forbidden.GetEnumerator()) {
            $hit = [regex]::Match($view, $rule.Value, "IgnoreCase")
            if ($hit.Success) { throw "$(Split-Path -Leaf $Path) contains a $($rule.Key) at offset $($hit.Index)." }
        }
    }
    return $text
}
foreach ($exe in $required) { $null = Assert-Shippable $exe }
$launcherText = $latin1.GetString([System.IO.File]::ReadAllBytes($launcherExe))
if (-not $launcherText.Contains("https://feedback.aiorila.xyz/v1/feedback")) {
    throw "AiorilaLH.exe does not point Feedback at the production endpoint."
}
# Confirm launcher and updater embed the exact same valid production Ed25519 public key.
$expectedPubHex = ""
if ($PubKeyPath) {
    $expectedPubHex = (Get-Content -LiteralPath $PubKeyPath -Raw).Trim().ToLowerInvariant()
} else {
    $libRs = Get-Content -LiteralPath (Join-Path $root "crates\lh-tuf-core\src\lib.rs") -Raw
    $m = [regex]::Match($libRs, 'DEFAULT_EMBEDDED_PUBLIC_KEY_HEX\s*:\s*&str\s*=\s*"([0-9a-fA-F]{64})"')
    if (-not $m.Success) { throw "Could not extract DEFAULT_EMBEDDED_PUBLIC_KEY_HEX from lh-tuf-core." }
    $expectedPubHex = $m.Groups[1].Value.ToLowerInvariant()
}
if ($expectedPubHex -eq "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a") {
    throw "Refusing to package binaries with the forbidden RFC 8032 test-vector public key."
}
if (-not $launcherText.ToLowerInvariant().Contains($expectedPubHex)) {
    throw "AiorilaLH.exe does not embed the expected production public key."
}
$updaterPubHex = (& $updaterExe --print-pubkey).Trim().ToLowerInvariant()
if ($LASTEXITCODE -ne 0 -or $updaterPubHex -ne $expectedPubHex) {
    throw "Updater.exe embedded public key mismatch (got '$updaterPubHex', expected '$expectedPubHex')."
}

# ---------- Stage ----------
# Emptied, not deleted: Windows refuses to delete a folder that is open in Explorer.
if (Test-Path -LiteralPath $OutDir) { Get-ChildItem -LiteralPath $OutDir -Force | Remove-Item -Recurse -Force }
$stageName = "Aiorila-LHLauncher-$Version-BetaTest-win64"
$stageRoot = Join-Path $OutDir $stageName
$verDir    = Join-Path $stageRoot $Version
# Only folders that hold files: the launcher creates Backend, Saves, Logs, Cache and games itself.
New-Item -ItemType Directory -Path $verDir -Force | Out-Null
Copy-Item -LiteralPath $launcherExe -Destination (Join-Path $stageRoot "AiorilaLH.exe")
Copy-Item -LiteralPath $updaterExe  -Destination (Join-Path $verDir "Updater.exe")
Copy-Item -LiteralPath $uninstallerExe -Destination (Join-Path $verDir "Uninstaller.exe")

# Optional: filled by prepare-everything-portable.ps1. Without it the launcher uses a running
# Everything, downloads the portable build on demand, or accepts a path typed by the user.
$everything = Join-Path $root "src-tauri\resources\everything"
if (Test-Path -LiteralPath $everything) {
    $toolsDir = Join-Path $verDir "tools\everything"
    New-Item -ItemType Directory -Path $toolsDir -Force | Out-Null
    Get-ChildItem -LiteralPath $everything -File | Copy-Item -Destination $toolsDir
}

& node (Join-Path $PSScriptRoot "generate-third-party-notices.mjs") (Join-Path $stageRoot "THIRD-PARTY-NOTICES.txt")
if ($LASTEXITCODE -ne 0) { throw "Could not generate THIRD-PARTY-NOTICES.txt" }

$readme = @"
Aiorila-LHLauncher v$Version - Beta Test (Windows x64)
======================================================

1. YÊU CẦU
- Windows 10 (1809 trở lên) hoặc Windows 11, 64-bit.
- Microsoft Edge WebView2 Runtime: có sẵn trên Windows 11 và hầu hết máy Windows 10.
  Nếu launcher không mở được cửa sổ, cài tại:
  https://developer.microsoft.com/microsoft-edge/webview2/
- Không cần cài Visual C++ Redistributable, Node.js, Rust hay công cụ lập trình nào.

2. CÁCH CHẠY
- Giải nén TOÀN BỘ file ZIP ra một thư mục (ví dụ D:\Aiorila\). Không chạy trực tiếp trong ZIP.
- Mở AiorilaLH.exe. Lần đầu, launcher hỏi thư mục gốc rồi tự tạo các thư mục cần thiết.
- Launcher chưa có hồ sơ nào: hãy tạo hồ sơ mới hoặc import file save (.sqlite3) có sẵn.
- File exe chưa có chữ ký số nên Windows SmartScreen có thể cảnh báo.
  Máy Windows 11 đang bật Smart App Control sẽ chặn hẳn file này; khi đó hãy thử trên máy khác
  và báo lại cho nhóm phát triển.
  Chỉ chạy nếu bạn nhận ZIP trực tiếp từ nhóm phát triển và mã SHA-256 khớp với SHA256SUMS.txt.

3. PHẠM VI BẢN BETA NÀY
- Gói này là launcher và trình cập nhật. Game và máy chủ cục bộ được tải riêng trong launcher;
  máy chủ cục bộ (khoảng 35 MB) tự tải ở lần bấm Chơi đầu tiên. Không cần cài Python.
- Nếu kênh phân phối chưa mở, các nút "Cập nhật" / "Kiểm tra cập nhật" sẽ báo lỗi tải. Đây là
  hành vi dự kiến; launcher vẫn chạy bình thường.

4. CẤU TRÚC THƯ MỤC
Trong ZIP (giữ nguyên vị trí các file):
- AiorilaLH.exe            Launcher
- $Version\Updater.exe        Trình tự cập nhật launcher (tự khôi phục nếu lỗi)
- $Version\Uninstaller.exe    Trình gỡ cài đặt, chạy được cả khi launcher hỏng hoặc không có mạng
- THIRD-PARTY-NOTICES.txt  Giấy phép của các thành phần bên thứ ba
Launcher tự tạo trong thư mục gốc bạn chọn:
- Cache\ Logs\ Saves\      Bộ đệm tải, nhật ký, file save
- Backend\                 Máy chủ cục bộ, launcher tự tải
- games\OverField\         Nơi cài game

5. GỠ CÀI ĐẶT
- Mở Cài đặt > Cài đặt trình khởi chạy > Gỡ cài đặt, hoặc chạy trực tiếp $Version\Uninstaller.exe.
- Bạn xem trước đường dẫn, số file và dung lượng rồi mới xác nhận; có thể chỉ dọn bộ đệm,
  backend, game hoặc nhật ký mà vẫn giữ launcher.
- Trình gỡ chỉ xóa file do launcher tạo hoặc tải về. Game có sẵn của bạn, mod và file lạ được giữ lại.
- Dữ liệu game tự tạo (LocalLow, Registry) cũng có thể gỡ, trừ khi game chính thức đang dùng chung.
- Đừng tự xóa thư mục Saves\ nếu còn muốn giữ tiến trình chơi.

6. GỬI PHẢN HỒI
- Bấm biểu tượng phản hồi ở góc trên bên phải launcher.
- Log và thông tin hệ thống chỉ được gửi khi bạn tự bật; có nút xem trước dữ liệu.
- Phản hồi được gửi tới https://feedback.aiorila.xyz/v1/feedback

------------------------------------------------------
ENGLISH: Extract the whole ZIP, then run AiorilaLH.exe and create a profile. Requires 64-bit Windows 10 1809+ and the
WebView2 Runtime. The executable is unsigned, so SmartScreen may warn, and PCs with
Smart App Control turned on will block it. The game client is downloaded inside the launcher, and the local server (about 35 MB) is downloaded the first time you press Play. Python is not required. To uninstall, open Settings > Launcher Settings > Uninstall or run $Version\Uninstaller.exe; it lists everything it will delete first and leaves your own game copy, mods and other files alone. Report problems with the feedback button at the top right.
"@
$utf8Bom = New-Object System.Text.UTF8Encoding($true)
[System.IO.File]::WriteAllText((Join-Path $stageRoot "README-BetaTest.txt"), ($readme -replace "`r?`n", "`r`n"), $utf8Bom)

# ---------- ZIP ----------
# Written entry by entry: Compress-Archive stores "\" separators on older hosts.
Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem
$zipPath = Join-Path $OutDir "$stageName.zip"
$zip = [System.IO.Compression.ZipFile]::Open($zipPath, [System.IO.Compression.ZipArchiveMode]::Create)
try {
    foreach ($item in Get-ChildItem -LiteralPath $stageRoot -Recurse -Force -File | Sort-Object FullName) {
        $entry = "$stageName/" + $item.FullName.Substring($stageRoot.Length + 1).Replace("\", "/")
        $null = [System.IO.Compression.ZipFileExtensions]::CreateEntryFromFile(
            $zip, $item.FullName, $entry, [System.IO.Compression.CompressionLevel]::Optimal)
    }
}
finally { $zip.Dispose() }
Remove-Item -LiteralPath $stageRoot -Recurse -Force

$artifacts = @($zipPath)
if ($IncludeWebInstaller) {
    # Needs signed channel metadata on launcher.aiorila.xyz before it can install anything.
    $outSetup = Join-Path $OutDir "AiorilaLH-Setup-$Version-win64.exe"
    Copy-Item -LiteralPath $setupExe -Destination $outSetup
    $artifacts += $outSetup
}

$sums = foreach ($artifact in $artifacts) {
    "$((Get-FileHash -Algorithm SHA256 -LiteralPath $artifact).Hash.ToLowerInvariant())  $(Split-Path -Leaf $artifact)"
}
# LF endings, so `sha256sum -c` works as well.
[System.IO.File]::WriteAllText((Join-Path $OutDir "SHA256SUMS.txt"), (($sums -join "`n") + "`n"), (New-Object System.Text.UTF8Encoding($false)))

Write-Host "Beta Test package ready (nothing was uploaded):"
foreach ($artifact in $artifacts) { Write-Host "  $artifact  ($((Get-Item -LiteralPath $artifact).Length) bytes)" }
