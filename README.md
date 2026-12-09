<p align="center">
  <img src="assets/icon/icon-256.png" alt="Larp Launcher" width="128" height="128">
</p>

<p align="center">
  <strong>English</strong> | <a href="README.tr.md">Türkçe</a>
</p>

<h1 align="center">Larp Launcher</h1>

<p align="center">
  A live source builder, version archive, and game launcher for <strong>LarpCity</strong> and <strong>LarpCity Neo</strong>.
</p>

<p align="center">
  <a href="https://github.com/kadiratesdev/larp-launcher/releases/latest"><img src="https://img.shields.io/github/v/release/kadiratesdev/larp-launcher?style=flat-square" alt="Release"></a>
  <img src="https://img.shields.io/badge/Rust-edition%202024-orange?style=flat-square&logo=rust" alt="Rust">
  <img src="https://img.shields.io/badge/platform-Windows-0078D4?style=flat-square&logo=windows&logoColor=white" alt="Windows">
</p>

Larp Launcher builds and starts two projects. **LarpCity** is [larpcity/larp](https://github.com/larpcity/larp). **LarpCity Neo** is [larpcity/larpcity-neo](https://github.com/larpcity/larpcity-neo). You pick one when the launcher opens. Each has its own folder, source copy, and settings, so one never writes into the other's install. No `.cmd` or `.ps1` script is required.

This is not an official larp tool. It is an independent community launcher.

## Choose a project

| | LarpCity | LarpCity Neo |
| --- | --- | --- |
| What it is | The regular build | The newer C++ build |
| Source | [larpcity/larp](https://github.com/larpcity/larp) | [larpcity/larpcity-neo](https://github.com/larpcity/larpcity-neo) |
| Folder | Your existing Larp folder | `%LOCALAPPDATA%\LarpNeo` |
| Mods, Turkish patch, release packages | Yes | No. Those stay on LarpCity |

**Switch project** in the title bar goes back to this screen. It stays off while the game, a build, or an install is running. Set `LARP_EDITION` to `larp` or `neo` if you want to skip the screen.

**Save Editor** opens in its own workspace. Open a GTA VI `7952987A` profile from a folder or ZIP, or open a single `.viss` slot. Profile exports keep `saves` and `storage` together. For configured LarpCity and Neo profiles, **Save to game** updates the selected slot while the game is closed and keeps a `.viss` backup of the previous version. Other sources open as working copies you can export. Use **Reload from disk** to refresh the profile already open in the editor.

The **Characters**, **World**, and **Money and inventory** tabs edit supported values in the launcher, including the relationship, both criminal profiles, ability meters, health, money and ammo. The save's story locks and known field limits are shown next to their values. **Save blocks** opens the indexed game data, including vehicles, outfits, statistics and progress, with JSON editing and import/export per block. Linked changes across game systems require corresponding data edits.

The launcher reads and writes save files with its built-in Rust codec. Story edits use the local `game_scarlett_master.exe` from build 1.0.2.1 as a source of cipher data. The codec preserves compatibility with existing `.viss` archives and includes code adapted from [OpenRage](https://github.com/ragetools/openrage) under the [MIT license](src/save_editor/LICENSE-OpenRage.txt).

## Screenshots

<p align="center">
  <img src="docs/screenshots/en/dashboard.png" alt="Dashboard" width="900">
</p>

| Build | Settings | Logs and tools | Versions |
| --- | --- | --- | --- |
| <img src="docs/screenshots/en/build.png" alt="Build view with one-click tool installer"> | <img src="docs/screenshots/en/settings.png" alt="Settings view"> | <img src="docs/screenshots/en/tools.png" alt="Logs and tools view"> | <img src="docs/screenshots/en/versions.png" alt="Versions view with release list, notes and rollback"> |

## Features

- **Two projects, kept apart.** Startup asks for LarpCity or LarpCity Neo. Switching does not mix their folders or settings.
- **Live source builds.** On LarpCity, without waiting for a release, it fetches the latest commit from [larpcity/larp](https://github.com/larpcity/larp) on `main`, `amd-test`, or any pull request number you enter, then produces the binary with an incremental `cargo` build. Optionally it can run `cargo test --workspace` before building, and sync compiled replacement shaders into `bin\shader-replace`.
- **LarpCity Neo.** Builds [larpcity/larpcity-neo](https://github.com/larpcity/larpcity-neo) and installs it only in `%LOCALAPPDATA%\LarpNeo`. Your LarpCity folder is left alone. If Neo does not have its shader folder yet, the launcher copies one from LarpCity into Neo's own folder.
- **Fixed exe name, preserved pipeline cache.** Each new build is always installed under the name you chose (for example `larp-tr.exe`). D3D12 / NVIDIA shader and pipeline caches, the `nv-profile` setting, MFG Unlocker, and the Turkish patch (`winmm.dll` / `victory.exe` host) stay intact. The Cargo `target` directory is also kept, so later updates compile faster.
- **Version archive.** Before every new build, the current active binary is verified with SHA-256 and archived. From the sidebar you can switch back to an older version in one click, add a label, pin it, or delete it. Legacy `larp-tr-prev*.exe` backups can be imported as well.
- **Profiles and parameters.** Console mode (Series S / Series X), FPS, MFG Unlocker, Streamline FG, D3D12 DRED, skip intro, the performance overlay, display / upscaler / Reflex / HDR10, audio and memory, keyboard-mouse-DualSense settings, and custom `LARP_*` environment variables are all edited in the UI. You can import an existing `launch-mfg.ps1` or `.cmd` file and keep multiple launch profiles. `game-dir.txt` and `options.ini` can also be synced from here.
- **Built-in tools.** Pipeline preload (`LARP_PRELOAD=1`), NVIDIA shader-heap (`nv-profile`) checks and applying 1024 / 2048 MB with administrator elevation, `zip-logs`, disk and cache usage, a live session log, an on-disk log viewer, and a `controls.ini` editor.
- **One-click build tools.** The Build tab detects Git, MSVC C++ Build Tools, the Windows SDK (DXC), and Rust, and can install whatever is missing. On LarpCity Neo it also checks CMake and Ninja. Tools that are already present can be reinstalled or repaired, which is useful for testing the installer.
- **Automatic runtime components installer.** Before launching the game, Larp Launcher checks your working folder (`<Larp>\bin\`) for required **NVIDIA Streamline FG**, **MFG Unlocker** (`bin\mfg\winmm.dll`), **D3D12 Agility SDK & VC++ Runtime**, **DLSS**, and **FSR** DLLs. If anything required by your launch settings is missing, a pre-launch prompt offers one-click **Auto-install & launch** using selective HTTP Range downloads from official GitHub releases (~5–6 MB for Streamline instead of 276 MB, CRC-32 / SHA-256 verified) while leaving `bin\winmm.dll` (Turkish patch) untouched. You can also inspect or reinstall any component under **Logs & tools → Tools & disk**.
- **Turkish patch installer (bring your own zip).** **Logs & tools → Turkish patch**, the **Build** tab quick bar, and **Settings → Display & MFG** let you download the Sirius Çeviri Turkish patch zip, pick it, and automatically install `winmm.dll` + `siriusceviri.com.bin` into `bin\` with `LARP_HOST_NAME=victory.exe` enabled. See [Turkish patch](#turkish-patch-sirius-çeviri).
- **9 UI languages.** English, Türkçe, 中文 (简体), Español, Русский, Français, Polski, Português and Deutsch. The language follows your Windows display language on first run and can be switched instantly from the title bar or Settings. Any text missing from a translation falls back to English.
- **Self-updating.** On startup the launcher checks the latest [GitHub release](https://github.com/kadiratesdev/larp-launcher/releases), downloads `Larp-Launcher.exe`, verifies its SHA-256 (`Larp-Launcher.exe.sha256`), swaps itself in place and restarts. It never updates while the game, a build or an install is running. Turn it off on the Versions screen.
- **Version management.** The **Versions** tab shows the installed version, whether you are up to date, and the full GitHub release list with rendered release notes. Each release has a **Switch to this version** button for a one-click upgrade or rollback (the download is verified with SHA-256; older releases without a verifiable hash are disabled). Rolling back turns auto-update off so the launcher does not jump straight back. The auto-update switch, **Check for updates** and the update log live here too.
- **Gentle on the GitHub API.** Results are cached with ETags (304 responses are free), the startup check is skipped when the last one is fresh, branches are fetched only when the picker opens, a token from `GITHUB_TOKEN` / `GH_TOKEN`, `gh auth token` or Settings raises the limit to 5000/h, and a rate limit is waited out instead of retried.

## Requirements

The launcher itself runs on Windows 10 or 11 (x64).

To build LarpCity from source you also need:

- [Git](https://git-scm.com/)
- [Rust](https://rustup.rs/) (Cargo) — the build can follow the repo's `rust-toolchain.toml`, or you can pin a stable or custom toolchain
- The **DXC** shader compiler from the Windows SDK
- **Visual Studio C++ Build Tools** (recommended)

If any of these are missing, the **Build** tab can install them for you. See [One-click build tools](#one-click-build-tools).

To build LarpCity Neo you also need Visual Studio 2022, CMake, and Ninja, plus Rust `1.98.1`. The Build tab can install CMake and Ninja. Neo still needs the Visual Studio C++ tools.

The game directory, the project folder, and the fixed exe name are set on the Settings screen. Each project has its own.

## One-click build tools

<p align="center">
  <img src="docs/screenshots/en/build.png" alt="Build tools card" width="900">
</p>

On the **Build** tab, the **Build tools** card checks for Git, MSVC C++ Build Tools, the Windows SDK shader compiler (DXC), and Rust. LarpCity Neo also checks CMake and Ninja. Use **Install missing tools** to set up whatever is absent. Tick **Reinstall / repair even if already installed**, or use a per-tool **Reinstall / repair** button, to run the same flow when the tools are already present.

Installation prefers `winget` and falls back to official installers if winget is missing. After Rust is installed, the toolchain pinned by the larp repo (currently `1.98.1`) is installed as well. The Visual Studio Build Tools step downloads several gigabytes, asks for administrator permission (UAC), and can take several minutes. Nothing is uninstalled.

## Turkish patch (Sirius Çeviri)

<p align="center">
  <img src="docs/screenshots/en/patch.png" alt="Turkish patch card" width="900">
</p>

The Turkish patch is made by [Sirius Çeviri](https://siriusceviri.com/threads/grand-theft-auto-vi-turkce-yama-ps5-pc.20/) and is **not** included in this repository or in the launcher. Open **Logs & tools → Turkish patch** (or the quick bar on **Build**, or **Settings → Display & MFG**):

1. Click **Download Turkish patch** to download the zip from the link.
2. Click **Pick zip & auto-install** (or pick a folder / the two loose files). The file dialog opens in your Downloads folder. The zip is read in place, nothing is extracted, and both payload files are hashed (a match with the known package shows **Official package verified**; anything else is accepted with a warning).
3. The launcher automatically copies only `winmm.dll` and `siriusceviri.com.bin` into `<Larp>\mods\` (temp file + rename; an existing install in `bin\` is updated where it is) and enables `LARP_HOST_NAME=victory.exe` so the game starts in Turkish on the next launch. If a different file with the same name is already there, for example an MFG Unlocker `winmm.dll`, it is backed up to `patch-backup\<timestamp>\` in the same folder first and you get a warning. Identical files are left alone.
4. **Verify** checks that both files are present and that `tr_yama.log` next to the patch is newer than the last launch from the launcher (the patch rewrites it when it loads).
5. **Remove** deletes only known or launcher-installed files and restores the backup, if any.

Install and Remove are disabled while the game or a build is running. `bin\mfg\winmm.dll` (MFG Unlocker) is never touched.

> The patch only activates when the game runs as `victory.exe` and `host_name::apply` runs before the NVIDIA query. That fix landed in `main` on 7 December 2026 ([larpcity/larp#1751](https://github.com/larpcity/larp/pull/1751)). The Build tab shows source compatibility alongside the download and one-click zip install buttons.

## Mods folder

The Mods page is part of LarpCity. LarpCity Neo does not load mods, the Turkish patch, or the trainer.

larp has its own mods loader: at start it loads every `.dll` and `.asi` that sits directly in `<Larp>\mods\` (also `<Larp>\bin\mods\` and `%LOCALAPPDATA%\larp\mods\`), unless `LARP_NO_MODS=1`. The **Mods** page manages that folder; the launcher itself never injects anything.

- **Installed mods** lists the `.dll`/`.asi` files. **Disable** moves a file to `mods\disabled\` (sub-folders are not loaded), **Enable** moves it back. Nothing is ever deleted and a different file with the same name is never overwritten.
- **Add mod** copies picked `.dll`/`.asi` files or a mod zip into `mods\` (a single top folder in the zip is stripped, unsafe paths are skipped). A Turkish patch zip is routed to the Turkish patch installer.
- **Turkish patch**: new installs go to `mods\winmm.dll` + `mods\siriusceviri.com.bin` (the patch reads its `.bin` and writes `tr_yama.log` next to its own DLL). An existing install in `bin\` keeps working where it is; **Move the patch from bin\ into mods\** is an explicit action that copies and verifies the files first and then moves the originals to `bin\patch-backup\<date>-mods\`.
- **MFG Unlocker**: new installs go to `mods\mfg\winmm.dll`. It must load before the D3D12 device and is itself a `winmm.dll`, so it does not sit in `mods\` itself; with MFG Unlocker on, the launcher passes it to larp as `LARP_MFG_UNLOCKER_DLL`. An existing `bin\mfg\winmm.dll` is updated in place and larp keeps finding it by itself.
- **Kerosene**: the Mods page installs the official [Kerosene](https://github.com/ACDevkit/Kerosene) larp package (`Kerosene-*-larp.zip`) after a SHA-256 check. It places `mods\ViceHook.dll`, `mods\Kerosene.asi`, the `mods\Kerosene\` data folder, and the `bin\xinput1_4.dll` loader. The in-game menu opens with F5. Disable moves the modules to `mods\disabled\`; settings in `mods\Kerosene\` stay. A `bin\xinput1_4.dll` that was already there is set aside and put back on remove.

## Installation

1. Download `Larp-Launcher.exe` or `Larp-Launcher-v*-windows-x64.zip` from the [Releases](https://github.com/kadiratesdev/larp-launcher/releases/latest) page.
2. Place the exe in any folder you like and run it. There is no installer.

To build from source:

```powershell
git clone https://github.com/kadiratesdev/larp-launcher.git
cd larp-launcher
cargo build --release
.\target\release\larp-launcher.exe
```

## Usage

1. When the launcher opens, choose **LarpCity** or **LarpCity Neo**.
2. Under **Settings → Directories**, confirm that project's folder, the game directory, and the fixed exe name.
3. From the dashboard or the **Build** tab, pick a branch (`main`, `amd-test`, …) or enter a PR number, then use **Fetch, build, and install** to produce the latest version. A PR number applies to LarpCity.
4. Change quick options such as profile, console mode, and FPS on the dashboard; the full set lives under Settings.
5. Click **Launch game** to play. On LarpCity, **Pipeline Preload** can pre-build the shader / pipeline cache.
6. To roll back a LarpCity build, choose **Make active** on an entry in the sidebar **Version archive**. You cannot switch versions while the game or a build is running. Official larp release packages are installed from **Game versions**, and only into LarpCity.

Settings are stored in `%LOCALAPPDATA%\Larp-Launcher\config.json`. LarpCity's default source copy is `%LOCALAPPDATA%\Larp-Launcher\repo`. Neo's is `%LOCALAPPDATA%\Larp-Launcher\repo-neo`, and its runtime folder is `%LOCALAPPDATA%\LarpNeo`. The LarpCity version archive stays in that project's `bin\larp-archive\`.

## Project layout

```
Larp-Launcher/
├── assets/icon/          # App icon and sidebar mark
├── assets/fonts/         # Bundled Inter font (OFL)
├── docs/screenshots/     # README screenshots (en/ and tr/)
├── src/
│   ├── main.rs           # Window and startup
│   ├── app.rs            # Application state
│   ├── theme.rs          # Theme, typography, icon loading
│   ├── config.rs         # Settings and profiles
│   ├── edition.rs        # LarpCity and LarpCity Neo, kept separate
│   ├── builder.rs        # Git + cargo, or CMake for Neo
│   ├── archive.rs        # Version archive and SHA-256
│   ├── github.rs         # Repo status and commit list
│   ├── runner.rs         # Game launch and larp tools
│   ├── installer.rs      # One-click build-tool installer
│   ├── deps.rs           # Automatic runtime DLL detector & selective HTTP Range installer
│   ├── patch.rs          # Turkish patch installer (user-supplied zip)
│   ├── mods.rs           # mods\ folder: list, enable/disable, install, patch move
│   ├── kerosene.rs       # Kerosene install on the Mods page (LarpCity)
│   └── ui/               # Picker, dashboard, build, settings, tools, sidebar
├── Cargo.toml
├── README.md
└── README.tr.md
```

## Credits

- [larpcity/larp](https://github.com/larpcity/larp) — LarpCity, the project this launcher builds and runs
- [larpcity/larpcity-neo](https://github.com/larpcity/larpcity-neo) — LarpCity Neo
- The [Inter](https://github.com/rsms/inter) font, under the [SIL Open Font License](assets/fonts/Inter-LICENSE.txt)

## Disclaimer

Larp Launcher is not an official product and is not affiliated with Rockstar Games, Take-Two Interactive, or the authors of the larp project. GTA 6 and related marks belong to their respective owners. This tool is provided for use on files you already own, on your own machine, and at your own risk.
