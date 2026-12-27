param(
    [Parameter(Mandatory = $true)]
    [string]$KeyPath,
    [string]$PubKeyPath = "",
    [string]$ChannelsDir = "",
    [string]$ReleaseDir = "",
    [string]$CargoTomlPath = "",
    [string]$GameManifestPath = "",
    [string]$GameManifestSigOut = "",
    [switch]$AllowMissingBackend
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
if (-not $ChannelsDir) { $ChannelsDir = Join-Path $root "r2-templates\channels" }
if (-not $ReleaseDir) { $ReleaseDir = Join-Path $root "target\release" }
if (-not $CargoTomlPath) { $CargoTomlPath = Join-Path $root "src-tauri\Cargo.toml" }

function Test-ValidSha256Hex {
    param([string]$Value)
    if ([string]::IsNullOrWhiteSpace($Value)) { return $false }
    $v = $Value.Trim()
    if ($v -notmatch '^[0-9a-fA-F]{64}$') { return $false }
    if ($v -match '^0{64}$') { return $false }
    return $true
}

function Assert-NoDuplicateVersionSegment {
    param([string]$Url, [string]$Version)
    if ([string]::IsNullOrWhiteSpace($Version)) { return }
    $cleanPath = ($Url -split '[?#]')[0]
    $segments = @($cleanPath -split '[/\\]' | Where-Object { -not [string]::IsNullOrEmpty($_) })
    for ($i = 0; $i -lt ($segments.Count - 1); $i++) {
        if ($segments[$i].Equals($Version, [System.StringComparison]::OrdinalIgnoreCase) -and
            $segments[$i + 1].Equals($Version, [System.StringComparison]::OrdinalIgnoreCase)) {
            throw "URL contains duplicated version segment '/$Version/$Version/': $Url"
        }
    }
}

function Assert-NoPlaceholderText {
    param([string]$Label, [string]$Text)
    foreach ($token in @("PENDING_GITHUB_TAG", "REPLACE_ME", "TODO", "EXAMPLE")) {
        if ($Text -match [regex]::Escape($token)) {
            throw "$Label contains placeholder token '$token'."
        }
    }
}

function Invoke-SignAndVerify {
    param(
        [string]$SignerExe,
        [string]$TargetPath,
        [string]$OutSigPath,
        [string]$PrivKeyPath,
        [string]$VerifyPubKeyPath
    )
    if ([string]::IsNullOrEmpty($OutSigPath)) {
        $OutSigPath = "$TargetPath.sig"
    }
    $sigDir = Split-Path -Parent $OutSigPath
    if (-not [string]::IsNullOrEmpty($sigDir) -and -not (Test-Path $sigDir)) {
        New-Item -ItemType Directory -Path $sigDir -Force | Out-Null
    }

    Write-Host "Signing $TargetPath -> $OutSigPath"
    & $SignerExe sign $TargetPath --key $PrivKeyPath --out $OutSigPath
    if ($LASTEXITCODE -ne 0) {
        throw "lh-signer sign failed for '$TargetPath' (exit $LASTEXITCODE)"
    }
    if (-not (Test-Path $OutSigPath)) {
        throw "Expected signature file was not created: $OutSigPath"
    }

    & $SignerExe verify $TargetPath --sig $OutSigPath --pubkey $VerifyPubKeyPath
    if ($LASTEXITCODE -ne 0) {
        throw "lh-signer verify failed for '$TargetPath' (exit $LASTEXITCODE)"
    }
}

try {
    if (-not (Test-Path $KeyPath)) {
        throw "Signing private key not found: $KeyPath"
    }
    if ([string]::IsNullOrWhiteSpace($PubKeyPath)) {
        $PubKeyPath = [System.IO.Path]::ChangeExtension($KeyPath, ".pub")
    }
    if (-not (Test-Path $PubKeyPath)) {
        throw "Matching Ed25519 public key not found at '$PubKeyPath'. Pass -PubKeyPath explicitly for post-sign verification."
    }

    $signerExe = Join-Path $ReleaseDir "lh-signer.exe"
    if (-not (Test-Path $signerExe)) {
        throw "lh-signer.exe not found at '$signerExe'. Run: cargo build --release -p lh-signer"
    }

    if (-not (Test-Path $CargoTomlPath)) {
        throw "Cargo.toml not found at '$CargoTomlPath'."
    }
    $cargoContent = Get-Content -Path $CargoTomlPath -Raw -Encoding UTF8
    $verMatch = [regex]::Match($cargoContent, '(?m)^\s*version\s*=\s*"([^"]+)"')
    if (-not $verMatch.Success) {
        throw "Could not parse package version from '$CargoTomlPath'."
    }
    $expectedLauncherVersion = $verMatch.Groups[1].Value.Trim()
    Write-Host "Launcher version from Cargo.toml: $expectedLauncherVersion"

    $utf8NoBom = New-Object System.Text.UTF8Encoding($false)

    # 1. Validate & populate launcher-stable.json
    $launcherJsonPath = Join-Path $ChannelsDir "launcher-stable.json"
    if (-not (Test-Path $launcherJsonPath)) {
        throw "Missing required channel file: $launcherJsonPath"
    }
    $launcherJson = Get-Content -Path $launcherJsonPath -Raw -Encoding UTF8 | ConvertFrom-Json
    if ($launcherJson.version -ne $expectedLauncherVersion) {
        throw "launcher-stable.json version '$($launcherJson.version)' does not match Cargo.toml '$expectedLauncherVersion'."
    }
    if ([string]::IsNullOrWhiteSpace($launcherJson.base_url)) {
        throw "launcher-stable.json 'base_url' is empty."
    }
    Assert-NoDuplicateVersionSegment -Url $launcherJson.base_url -Version $launcherJson.version
    if (-not $launcherJson.files -or $launcherJson.files.Count -eq 0) {
        throw "launcher-stable.json 'files' list is empty."
    }

    foreach ($entry in $launcherJson.files) {
        $remoteName = if ($entry.PSObject.Properties["remote_path"] -and -not [string]::IsNullOrWhiteSpace($entry.remote_path)) {
            $entry.remote_path
        } else {
            throw "launcher-stable.json entry '$($entry.path)' must specify 'remote_path' to avoid duplicated version segments."
        }
        $joinedUrl = ($launcherJson.base_url.TrimEnd('/')) + "/" + ($remoteName.TrimStart('/'))
        Assert-NoDuplicateVersionSegment -Url $joinedUrl -Version $launcherJson.version

        $artifactName = [System.IO.Path]::GetFileName($remoteName)
        $artifactPath = Join-Path $ReleaseDir $artifactName
        if (-not (Test-Path $artifactPath)) {
            throw "Required launcher release artifact missing: $artifactPath"
        }

        $len = [int64](Get-Item -Path $artifactPath).Length
        if ($len -le 0) {
            throw "Launcher artifact has zero size: $artifactPath"
        }
        $hash = (Get-FileHash -Algorithm SHA256 -Path $artifactPath).Hash.ToLowerInvariant()
        if (-not (Test-ValidSha256Hex $hash)) {
            throw "Invalid SHA-256 computed for $artifactPath"
        }
        $entry.size = $len
        $entry.sha256 = $hash
        Write-Host "Verified $artifactName -> size=$len sha256=$hash"
    }

    $launcherRaw = ($launcherJson | ConvertTo-Json -Depth 10) + "`n"
    Assert-NoPlaceholderText -Label "launcher-stable.json" -Text $launcherRaw
    [System.IO.File]::WriteAllText($launcherJsonPath, $launcherRaw, $utf8NoBom)

    # 2. Validate game-stable.json
    $gameJsonPath = Join-Path $ChannelsDir "game-stable.json"
    if (-not (Test-Path $gameJsonPath)) {
        throw "Missing required channel file: $gameJsonPath"
    }
    $gameRaw = Get-Content -Path $gameJsonPath -Raw -Encoding UTF8
    Assert-NoPlaceholderText -Label "game-stable.json" -Text $gameRaw
    $gameJson = $gameRaw | ConvertFrom-Json
    if ([string]::IsNullOrWhiteSpace($gameJson.version) -or [string]::IsNullOrWhiteSpace($gameJson.manifest_url)) {
        throw "game-stable.json requires non-empty 'version' and 'manifest_url'."
    }
    Assert-NoDuplicateVersionSegment -Url $gameJson.manifest_url -Version $gameJson.version

    # 3. Validate backend-stable.json (strict unless -AllowMissingBackend)
    $backendJsonPath = Join-Path $ChannelsDir "backend-stable.json"
    $signBackend = $false
    if (Test-Path $backendJsonPath) {
        $backendRaw = Get-Content -Path $backendJsonPath -Raw -Encoding UTF8
        Assert-NoPlaceholderText -Label "backend-stable.json" -Text $backendRaw
        $backendJson = $backendRaw | ConvertFrom-Json
        if ([string]::IsNullOrWhiteSpace($backendJson.version) -or [string]::IsNullOrWhiteSpace($backendJson.filename)) {
            throw "backend-stable.json requires non-empty 'version' and 'filename'."
        }
        if ([int64]$backendJson.size -le 0) {
            throw "backend-stable.json 'size' must be > 0."
        }
        if (-not (Test-ValidSha256Hex $backendJson.sha256)) {
            throw "backend-stable.json 'sha256' is invalid or placeholder."
        }
        if (-not $backendJson.urls -or $backendJson.urls.Count -eq 0) {
            throw "backend-stable.json requires at least one download URL."
        }
        foreach ($u in $backendJson.urls) {
            if ($u -match 'api\.github\.com') {
                throw "backend-stable.json must not use api.github.com URL: $u"
            }
            Assert-NoDuplicateVersionSegment -Url $u -Version $backendJson.version
        }
        $signBackend = $true
    } elseif (-not $AllowMissingBackend) {
        throw "Missing '$backendJsonPath'. Publish backend-stable.json or pass -AllowMissingBackend."
    } else {
        Write-Warning "Skipping backend-stable.json because -AllowMissingBackend was specified."
    }

    # 4. Sign & verify all channel JSON files
    Invoke-SignAndVerify -SignerExe $signerExe -TargetPath $launcherJsonPath -OutSigPath "$launcherJsonPath.sig" -PrivKeyPath $KeyPath -VerifyPubKeyPath $PubKeyPath
    Invoke-SignAndVerify -SignerExe $signerExe -TargetPath $gameJsonPath -OutSigPath "$gameJsonPath.sig" -PrivKeyPath $KeyPath -VerifyPubKeyPath $PubKeyPath
    if ($signBackend) {
        Invoke-SignAndVerify -SignerExe $signerExe -TargetPath $backendJsonPath -OutSigPath "$backendJsonPath.sig" -PrivKeyPath $KeyPath -VerifyPubKeyPath $PubKeyPath
    }

    # Optional: the list behind the "My reports" and "Known issues" tabs (scripts/build_known_issues.py).
    $issuesPath = Join-Path $ChannelsDir "known-issues.json"
    if (Test-Path $issuesPath) {
        $issuesRaw = Get-Content -Path $issuesPath -Raw -Encoding UTF8
        if ($issuesRaw -match 'fb-\d{8}-\d{6}-|feedback_ids') {
            throw "known-issues.json contains raw feedback ids. Publish the output of build_known_issues.py, not your private list."
        }
        Invoke-SignAndVerify -SignerExe $signerExe -TargetPath $issuesPath -OutSigPath "$issuesPath.sig" -PrivKeyPath $KeyPath -VerifyPubKeyPath $PubKeyPath
    }

    # 5. Optional raw-byte detached signing of the original game manifest (never re-serialized)
    if (-not [string]::IsNullOrWhiteSpace($GameManifestPath)) {
        if (-not (Test-Path $GameManifestPath)) {
            throw "Game manifest not found: $GameManifestPath"
        }
        $shaBefore = (Get-FileHash -Algorithm SHA256 -Path $GameManifestPath).Hash.ToLowerInvariant()
        $sigOut = if ([string]::IsNullOrWhiteSpace($GameManifestSigOut)) {
            Join-Path (Split-Path -Parent $ChannelsDir) "manifest.json.sig"
        } else {
            $GameManifestSigOut
        }
        Invoke-SignAndVerify -SignerExe $signerExe -TargetPath $GameManifestPath -OutSigPath $sigOut -PrivKeyPath $KeyPath -VerifyPubKeyPath $PubKeyPath
        $shaAfter = (Get-FileHash -Algorithm SHA256 -Path $GameManifestPath).Hash.ToLowerInvariant()
        if ($shaBefore -ne $shaAfter) {
            throw "Original game manifest SHA-256 changed during signing! before=$shaBefore after=$shaAfter"
        }
        Write-Host "Original game manifest preserved unchanged (SHA-256=$shaAfter)."
    }

    Write-Host "Done! Signatures generated and verified locally. No files were uploaded."
    exit 0
}
catch {
    Write-Error $_.Exception.Message
    exit 1
}
