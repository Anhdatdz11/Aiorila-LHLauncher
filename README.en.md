<div align="center">

<img src="docs/readme-assets/mascot-wave.gif" width="112" alt="Mascot waving hello">

# Aiorila-LHLauncher

### The player-facing launcher for OverField-LH

[Tiếng Việt](README.md) &nbsp;·&nbsp; **English**

[![Download launcher](https://img.shields.io/badge/GitHub-Download%20launcher-238636?style=for-the-badge)](https://github.com/Anhdatdz11/Aiorila-LHLauncher/releases/latest)

[![Latest version](https://img.shields.io/github/v/release/Anhdatdz11/Aiorila-LHLauncher?style=flat-square&label=Version&color=238636)](https://github.com/Anhdatdz11/Aiorila-LHLauncher/releases/latest)
![Windows 10/11 x64](https://img.shields.io/badge/Windows-10%20%7C%2011%20x64-2776A8?style=flat-square)
![Beta Test](https://img.shields.io/badge/Status-Beta%20Test-F2C200?style=flat-square)

[Overview](#overview) &nbsp;·&nbsp;
[Installation](#installation) &nbsp;·&nbsp;
[Features](#features) &nbsp;·&nbsp;
[Beta Feedback](#beta-feedback) &nbsp;·&nbsp;
[OverField-LH](https://github.com/Anhdatdz11/OverField-LH)

<img src="docs/readme-assets/launcher-home.webp" width="100%" alt="Aiorila-LHLauncher home screen with game download progress">

<sub>Aiorila-LHLauncher 1.0.0 Beta Test.</sub>

</div>

## Overview

Aiorila-LHLauncher is the companion launcher for **OverField-LH**. It downloads the game, runs the server on your own PC and manages your saves, so you do not need the command line or a Rust build.

| | |
| :--- | :--- |
| **🎮 Download and launch**<br>Manage game downloads and open the game from the launcher UI. | **👤 Player profiles**<br>Manage local login identities and separate saves. |
| **🛡️ Verification and backups**<br>UI for checking game data, backing up saves and managing the backend. | **⚙️ Personalization**<br>Language, background artwork, launch behavior and download configuration. |

This is a Beta Test release. If something breaks, please send [feedback](#beta-feedback) from inside the launcher.

## Installation

Get the latest version from **[GitHub Releases](https://github.com/Anhdatdz11/Aiorila-LHLauncher/releases/latest)**, under **Assets**:

| File | For |
| :--- | :--- |
| `AiorilaLH-Setup-…-win64.exe` | **Recommended.** A 5 MB installer that downloads the launcher and creates a shortcut. |
| `Aiorila-LHLauncher-…-win64.zip` | Portable version: extract everything, then open `AiorilaLH.exe`. |
| `SHA256SUMS.txt` | SHA-256 checksums for the files above. |

If the latest version has no installer yet, use the portable version.

### System requirements

- Windows 10 (1809 or later) or Windows 11, 64-bit.
- [Microsoft Edge WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/), included with Windows 11 and most Windows 10 PCs.
- The game download is about 25 GB; the local server is about 35 MB.

### Installation steps

1. Download `AiorilaLH-Setup-…-win64.exe` from [GitHub Releases](https://github.com/Anhdatdz11/Aiorila-LHLauncher/releases/latest).
2. Open the installer, choose an installation folder and optionally create a desktop shortcut.
3. Select **Download & Install Launcher**. The installer installs the launcher only; it does not include the game.
4. Open the launcher, then create a player profile or import an existing save (`.sqlite3`).
5. Download the game in the launcher, or select a game folder you already have.
6. Press **PLAY**. The first time, the launcher downloads the local server before it opens the game.

If you have 0.9.0, there is no need to reinstall: open **Game & Updates** and select **Check Launcher Update**.

<p align="center">
  <img src="docs/readme-assets/launcher-installer.webp" width="680" alt="Aiorila-LHLauncher installer">
</p>

<details>
<summary><strong>Security warnings when downloading or opening the installer</strong></summary>

The launcher has no Authenticode signature yet, so your browser and Windows SmartScreen may warn you, as shown in the two GIFs below. A warning does not by itself establish whether a file is safe or malicious. Windows 11 PCs with Smart App Control turned on will block the launcher.

Only download from this repository's [GitHub Releases](https://github.com/Anhdatdz11/Aiorila-LHLauncher/releases). Before you open the file, compare its SHA-256 checksum with `SHA256SUMS.txt`:

```powershell
Get-FileHash .\Aiorila-LHLauncher-1.2.3-BetaTest-win64.zip -Algorithm SHA256
```

If the checksum does not match, delete the file and download it again. Do not turn off security software to run a file you cannot verify.

<table>
<tr>
<td width="50%" valign="top">
<strong>Browser download warning</strong><br>
<img src="docs/readme-assets/browser-download-warning.gif" width="100%" alt="Example browser download warning dialog">
</td>
<td width="50%" valign="top">
<strong>Microsoft Defender SmartScreen</strong><br>
<img src="docs/readme-assets/smartscreen-tutorial.gif" width="100%" alt="Example Windows SmartScreen dialog">
</td>
</tr>
</table>

Further reading: [Microsoft guidance on installing apps from the internet](https://support.microsoft.com/en-us/windows/apps/how-to-install-programs-from-online-sources-on-windows) · [SmartScreen](https://support.microsoft.com/en-us/edge/how-can-smartscreen-help-protect-me-in-microsoft-edge).

</details>

## Features

### Player profiles and saves

Manage multiple local profiles, choose the active profile, create a new login identity, import a SQLite save or back up progress. Canonical profiles are protected: they can only be backed up or cloned.

[![Account Profiles interface](docs/readme-assets/launcher-profiles.webp)](docs/readme-assets/launcher-profiles.webp)

### Select a profile and launch

Use the profile selector to choose the local account for your next session. The panel also includes the automatic sign-in toggle, new login identity, save import and access to profile management.

[![Profile selector](docs/readme-assets/launcher-select-profile.webp)](docs/readme-assets/launcher-select-profile.webp)

The menu beside **PLAY** provides quick access to game settings, file verification and repair (including SHA-256), update checks, moving or opening the installation folder, and backup of the active save.

<p align="center">
  <img src="docs/readme-assets/game-options-tutorial.gif" width="420" alt="Game options button beside PLAY">
</p>

### Updates and personalization

<table>
<tr>
<td width="50%" valign="top">
<strong>Game &amp; Updates</strong><br>
<a href="docs/readme-assets/launcher-game-updates.webp"><img src="docs/readme-assets/launcher-game-updates.webp" width="100%" alt="Game & Updates settings"></a><br>
Choose or move the installation folder, configure download speed and workers, check updates, verify/repair game data (SHA-256), and manage backend updates.
</td>
<td width="50%" valign="top">
<strong>Launcher Settings</strong><br>
<a href="docs/readme-assets/launcher-settings.webp"><img src="docs/readme-assets/launcher-settings.webp" width="100%" alt="Launcher settings"></a><br>
Choose the language, launch behavior, default artwork, gradient or custom image; optionally check for backend updates automatically.
</td>
</tr>
</table>

<sub>Click an image to view it at full size. Update channels are signed with Ed25519 and downloads are checked with SHA-256; this is not an independent security audit claim.</sub>

### New in 1.2.3

- **Moves off a busy port:** when another program uses the launcher's port, it picks a free one for that session. The ports in the settings are now the preferred ones, and you no longer have to find out which port is free.
- **Never covers an emptied save:** if the save of a profile you have played is empty (0 bytes), the launcher leaves it alone and asks you to restore a backup. Before, it put a new character in its place.
- **Safer restore:** what is left next to a broken save is kept in the backup folder before the restored one takes its place. Before, it was deleted.

### New in 1.2.2

- **Downloads missing game data:** when the game folder lacks its data (catalog), the main button becomes **Update** and downloads just that part. Before, the launcher still showed **Play** and then wrongly blamed the server.
- **Errors point to the right place:** a file missing on your PC is no longer shown as a problem with the update server.
- **No restart needed** after the game data is downloaded: profiles work right away.

### New in 1.2.1

- **Keeps the game's original files safe:** when two mods that change the same file are both on, the launcher uses only one and writes the reason to the log. Before, the original file could be replaced by a mod's file.
- **Ready for 1.3.0:** shares its mod list with the next version, and switching between the two does not damage the game.

### New in 1.2.0

- **Backend W6.0.0:** the launcher only downloads backends from `W6.0.0` on. An older one already on your PC can still be used, and saves are kept when you update.

### New in 1.1.1

- **Asks before downloading Everything:** the launcher scans your drives by itself first. It downloads the Everything search tool only if you agree, and runs it only if the file matches the publisher's SHA-256.
- **Drop an image** anywhere on the launcher window to attach it to your feedback.
- **Memory-saving mode** in the settings: turns off animation and releases the launcher window while you play.
- **Choose a Backend file on your PC:** play with another `lh-server.exe` and go back to the installed version at any time. Saves are backed up first.
- **Lighter when idle:** the launcher uses almost no CPU while minimised, and background effects cost less than before.
- **Opening the launcher twice** shows the window that is already running.
- **New feedback form:** you choose the feedback type yourself, there is a type for questions, and you can send several reports in a row.

### New in 1.1.0

- **Updates ask first:** the launcher tells you when a new backend is available, at most once a day, and backs up your saves before updating. You can skip a version.
- **Go back to an earlier version:** pick a previous backend or game version in Settings.
- **Mod management:** install, turn on, turn off and remove ZIP mods.
- **Feedback tracking:** review the reports you sent and the list of known issues.

### Selective uninstallation

Open it from **Launcher Settings → Uninstall**, or from Installed apps in Windows if you used the installer. Before you confirm, it shows the paths, file counts and space to be freed.

- **Four choices:** everything, launcher only, launcher + UserData, or pick each component yourself.
- **Clearing only the cache or logs:** the launcher stays open unless it is downloading or a file is in use.
- **Always kept:** your own game copy, mods, unknown files and data that cannot be proven to come from the launcher.

A full uninstall also deletes saves and in-game screenshots. Back them up first if you want to keep them.

[![Uninstaller interface](docs/readme-assets/launcher-uninstaller.webp)](docs/readme-assets/launcher-uninstaller.webp)

## Beta feedback

The **Send Beta Test Feedback** form lets players enter feedback type, title, description, reproduction steps, expected results and optional screenshots.

Open feedback using the speech-bubble button on the launcher's top toolbar.

[![Open beta feedback from the launcher toolbar](docs/readme-assets/feedback-tutorial.gif)](docs/readme-assets/feedback-tutorial.gif)

[![Beta feedback interface](docs/readme-assets/launcher-feedback.webp)](docs/readme-assets/launcher-feedback.webp)

Use it to report bugs, crashes, performance issues and suggestions. Logs and system information are sent only if you turn them on, and you can preview the data first. Do not attach tokens, sign-in details or personal data.

## Community links

The launcher's side toolbar provides shortcuts to project and community resources, including the repositories for [OverField-LH](https://github.com/Anhdatdz11/OverField-LH) and [Aiorila-LHLauncher](https://github.com/Anhdatdz11/Aiorila-LHLauncher).

<p align="center">
  <a href="https://github.com/Anhdatdz11/Aiorila-LHLauncher"><img src="docs/readme-assets/launcher-community-links.webp" width="300" alt="Launcher community toolbar with a shortcut to the GitHub repository"></a>
</p>

## For developers

The launcher uses Tauri 2, Rust, React 18 and Vite, and builds for Windows only. You need [Rust](https://rustup.rs/) (MSVC), Node.js 20 or later, Visual Studio Build Tools with the C++ workload and `tauri-cli` 2.

```powershell
npm ci

# Run the tests (the interfaces have to be built first)
npm run build
npm run build:installer
npm run build:uninstaller
cargo test --workspace --locked

# Run the launcher in development mode
Set-Location src-tauri
cargo tauri dev
```

To create the portable ZIP and the installer in `dist-release`:

```powershell
powershell -ExecutionPolicy Bypass -File scripts/build-beta-release.ps1 -IncludeWebInstaller
```

<details>
<summary><strong>Source layout</strong></summary>

| Folder | Contents |
| :--- | :--- |
| `src/`, `src-tauri/` | The launcher: React interface and Rust core |
| `src-installer/`, `installer/` | Web installer |
| `src-uninstaller/`, `uninstaller/` | Uninstaller |
| `updater/` | `Updater.exe`, which replaces the launcher files and rolls back on failure |
| `crates/lh-tuf-core/` | Ed25519/SHA-256 verification and the list of files the launcher owns |
| `tools/lh-signer/` | Signs the update channels; the private key is not in this repository |
| `scripts/`, `r2-templates/` | Packaging scripts and update channel templates |

</details>

The launcher only accepts updates signed with the project's key. If you publish a fork, use your own key and server.

Some artwork and components have their own licences, see [NOTICE.md](NOTICE.md). Input provenance and backend build reproducibility notes are documented in [docs/RELEASE_REPRODUCIBILITY.md](docs/RELEASE_REPRODUCIBILITY.md).

## The OverField-LH ecosystem

| Project | Role | Status |
| :--- | :--- | :--- |
| [**OverField-LH**](https://github.com/Anhdatdz11/OverField-LH) | Independent Rust server runtime; developer-focused technical documentation | Beta |
| **Aiorila-LHLauncher** | Player-facing companion launcher | [1.2.3 Beta Test](https://github.com/Anhdatdz11/Aiorila-LHLauncher/releases/latest) |

> [!NOTE]
> This is an independent preservation project. It is not affiliated with or endorsed by the developer or publisher of OverField. The game's name, artwork and trademarks belong to their respective owners.

<div align="center">

<img src="docs/readme-assets/mascot-wave.gif" width="72" alt="Mascot waving goodbye">

<sub>Aiorila-LHLauncher · OverField-LH companion project · <a href="docs/readme-assets/ARTWORK.md">Artwork credits</a></sub>

</div>
