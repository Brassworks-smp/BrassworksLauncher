<div align="center">

<img src="assets/BrassworksLogo.png" alt="Brassworks Launcher" width="70%">

The official launcher for the Brassworks SMP. Built with Rust and Tauri under the hood, plus a React (Vite) frontend, it makes installing, managing, and launching our custom modpack as simple as possible.

### [**Download for macOS, Windows and Linux**](https://brassworks.opnsoc.org/launcher)

[![Website](https://img.shields.io/badge/Download-brassworks.opnsoc.org-22C55E.svg)](https://brassworks.opnsoc.org/launcher)
[![License: GPL v3](https://img.shields.io/badge/License-GPL_v3-blue.svg)](LICENSE)
![Rust](https://img.shields.io/badge/Rust-1.88+-orange.svg)
![Tauri](https://img.shields.io/badge/Tauri-2-24C8DB.svg)
![Platform](https://img.shields.io/badge/Platform-macOS_%7C_Windows_%7C_Linux-lightgrey.svg)
[![Crowdin](https://badges.crowdin.net/brassworks-launcher/localized.svg)](https://crowdin.com/project/brassworks-launcher)

</div>

---

## Install on Linux

Every format ships as a file on the [latest release](https://github.com/Brassworks-smp/BrassworksLauncher/releases/latest), download the one for your distro and install it directly. The **AppImage** auto-updates in place; the package-manager formats below are updated by downloading the new file from a later release.

| Format | Install |
| --- | --- |
| **AppImage** (any distro, auto-updates) | `chmod +x Brassworks.Launcher_*_amd64.AppImage && ./Brassworks.Launcher_*_amd64.AppImage` |
| **Debian / Ubuntu** (`.deb`) | `sudo apt install ./Brassworks.Launcher_*_amd64.deb` |
| **Fedora / RHEL** (`.rpm`) | `sudo dnf install ./Brassworks.Launcher-*.x86_64.rpm` |
| **Arch** (`.pkg.tar.zst`) | `sudo pacman -U ./brassworks-launcher-bin-*-x86_64.pkg.tar.zst` |
| **Flatpak** (`.flatpak`) | `flatpak install ./brassworks-launcher_*_amd64.flatpak` |
| **Snap** (`.snap`) | `sudo snap install ./brassworks-launcher_*_amd64.snap --dangerous` |
| **Void** (`.xbps`) | put the file in a folder, then `xbps-rindex -a *.xbps && sudo xbps-install --repository=. brassworks-launcher` |

The `.deb`, `.rpm` and AppImage are produced by the release build; the Flatpak,
pacman, snap and xbps files are added by `.github/workflows/packages.yml`, which
repacks the release `.deb` and attaches them to the same release.

---

## Technical Architecture

To keep the launcher fast and reliable, it builds on existing open-source projects while making significant changes and improvements behind the scenes.

- Built on top of [portablemc](https://github.com/theorzr/portablemc) for resolving and launching Minecraft versions.
- Includes a from-scratch rewrite of the [packwiz](https://github.com/packwiz/packwiz) installer logic in Rust, with the [unsup](https://github.com/unascribed/unsup) update specification implemented on top for resumable, hash-verified pack updates.
- The core is a Cargo workspace of focused Rust crates (`brassworks-core`, `packwiz`, `portablemc`, `java`) behind a Tauri shell, so the heavy lifting stays native while the UI stays a thin React (Vite) layer.
- Java runtimes are provisioned automatically from Adoptium, and mod content resolves against both Modrinth and CurseForge.
- Schematic browsing uses the Brassworks cache proxy at `https://api.opnsoc.org/createmodschem` by default. Set `SCHEMATICS_CACHE_BASE` (or the legacy `CREATEMOD_CACHE_BASE`) to another mirror.

---

## Features

<table>
<tr>
<td width="50%">
<img src="assets/PlayScreen.png" alt="Play screen" width="100%">
</td>
<td width="50%" valign="middle">
<h3>One click to play</h3>
The Play screen pulls together everything for the active instance - launch state, playtime, pack version, and the latest news from the server - so you are one button away from jumping in.
</td>
</tr>

<tr>
<td width="50%" valign="middle">
<h3>Instances and folders</h3>
Run as many instances as you like, side by side. Featured modpacks sit up top, while your own NeoForge, Forge, Fabric, and Vanilla setups stay tidy in collapsible folders.
</td>
<td width="50%">
<img src="assets/Instances.png" alt="Instances" width="100%">
</td>
</tr>

<tr>
<td width="50%">
<img src="assets/Content.png" alt="Content browser" width="100%">
</td>
<td width="50%" valign="middle">
<h3>Browse and manage content</h3>
Search, install, and toggle mods, resource packs, shaders, and datapacks from one place. Filter by loader and source, and keep everything for an instance organised in a single view.
</td>
</tr>

<tr>
<td width="50%" valign="middle">
<h3>Skins and capes</h3>
Build skin presets as full loadouts - each with its own cape - then preview them on a live 3D model and apply with a single click.
</td>
<td width="50%">
<img src="assets/SkinSelector.png" alt="Skin selector" width="100%">
</td>
</tr>

<tr>
<td width="50%">
<img src="assets/Worlds.png" alt="Worlds" width="100%">
</td>
<td width="50%" valign="middle">
<h3>Worlds and backups</h3>
See every world for an instance at a glance, with gamemode, seed, size, and last-played details. Take backups, manage datapacks, and jump straight into a save.
</td>
</tr>

<tr>
<td width="50%" valign="middle">
<h3>Servers at a glance</h3>
Star your favourites and keep an eye on live player counts and ping. The Brassworks SMP is featured front and centre, with room for any other server you play on.
</td>
<td width="50%">
<img src="assets/Servers.png" alt="Servers" width="100%">
</td>
</tr>
</table>

---

## Global Files

<table>
<tr>
<td width="55%">
<img src="assets/GlobalFiles.png" alt="Global Files profiles and per-instance access" width="100%">
</td>
<td width="45%" valign="middle">
<h3>Share once, use everywhere</h3>
Keep a file or complete folder-configs, schematics, screenshots, shaders, and more-in shared storage, then symlink it into every instance on the same profile.
<br><br>
Each instance can use a different profile or opt out, which leaves a normal local copy behind. Brassworks backs up collisions and repairs links automatically before launch.
<br><br>
Launcher metadata travels with shared content too, preserving provider details, versions, artwork, descriptions, and schematic conversion history.
</td>
</tr>
</table>

---

## Schematics

<table>
<tr>
<td width="45%" valign="middle">
<h3>Browse, install, and convert</h3>
Browse compatible builds from CreateMod.com, Abfielder, and Minecraft Schematics, or import your own files. Providers are detected from Create, Litematica/Forgematica, and WorldEdit installations and can be overridden in Instance Settings.
<br><br>
Built-in conversion works in either direction between:
<ul>
<li><code>.nbt</code> - Create and vanilla</li>
<li><code>.litematic</code> - Litematica and Forgematica</li>
<li><code>.schem</code> - WorldEdit and Sponge</li>
<li><code>.schematic</code> - legacy Schematica/WorldEdit</li>
</ul>
<code>.mcstructure</code> files can also be installed, but are not currently convertible. Converted copies keep their provider metadata and original format, use collision-safe filenames, never overwrite the source, and show cancellable download and conversion progress.
</td>
<td width="55%">
<img src="assets/CreateModCom.png" alt="Browse and convert schematics" width="100%">
</td>
</tr>
</table>

---

## Command palette & CLI

<table>
<tr>
<td width="55%">
<img src="assets/CommandPallete.png" alt="Command palette" width="100%">
</td>
<td width="45%" valign="middle">

Press <kbd>⌘K</kbd> / <kbd>Ctrl K</kbd> to open the command palette. Start typing to
fuzzy-find any action, or type <kbd>/</kbd> to enter **command mode** - Discord-style
slash commands with per-argument autocomplete for everything the UI can do.

</td>
</tr>
</table>

Command mode covers the whole UI, with per-argument autocomplete as you type:

```
/instance launch survival --world "My Base"
/content install sodium --source modrinth
/modpack sync
/world backup survival
/skin apply knight
/settings set max-memory 8192
/theme brass-ocean
```

Press <kbd>Tab</kbd> to accept a suggestion, <kbd>Enter</kbd> to run. As you fill each
argument the palette shows its name and description, Discord-style. Type `/help` to
browse every command, pin the ones you use most, and chain several with `;` to
script them in sequence (`/go worlds ; /world backup survival`).

The same commands work from your terminal. Run **Settings → Launcher → Install
`brassworks` command** once, then:

```bash
brassworks help
brassworks instance launch survival
brassworks go settings
brassworks "content install sodium"
```

If the launcher is already running the command is forwarded to that window;
otherwise it starts the app and runs once the UI is ready. On macOS/Linux the
installer symlinks the executable onto your `PATH`; on Windows it writes a
`brassworks.cmd` shim you add to `PATH`. Settings → Launcher shows whether the
command is installed and lets you remove it again at any time.

---

## Export to any launcher

<table>
<tr>
<td width="45%" valign="middle">

Turn any instance into a shareable pack in **three formats** - packwiz, Modrinth `.mrpack`, or CurseForge `.zip` - straight from the launcher. A guided window lets you choose a format, pick exactly which mods, configs, and files to include, and name the pack with its author and version, then writes the finished pack to your Downloads folder.

Flip on **unsup flavors** to extend a packwiz pack with flavor groups, so players can choose variants (different mods or assets) when they install, and optionally **sign** the pack so installers can verify it's genuine. Save any setup as a reusable **export config** and re-export with a single click whenever the pack changes - blocked CurseForge mods are bundled in automatically so packs verify cleanly everywhere.

</td>
<td width="55%">
<img src="assets/ExportMenu.png" alt="Export modpack window" width="100%">
</td>
</tr>
</table>

---

## Publish and share your pack

<table>
<tr>
<td width="55%">
<img src="assets/SharingMenu.png" alt="Share modpack window" width="100%">
</td>
<td width="45%" valign="middle">

Turn any instance into a link you can hand to friends. Connect a GitHub or GitLab account once with an access token (stored only on your computer), and Brassworks publishes the pack to a repo for you and hands back a share link. When a friend opens it, the launcher installs an auto-updating copy that re-syncs every time you publish a change - or save the pack as a `.packwiz` file to share by hand.

A built-in **content editor** lets you pick exactly which mods, configs, and files go into the shared pack, author **flavor groups** so players can choose variants at install time, and mark mods as **optional**. The **Details** tab carries the pack description, RAM, JVM args, news and player-count sources; the **Changes** tab shows precisely what the next publish will push. **Publish update** pushes your edits, **Sync from shared** pulls the live pack back into your copy, and **Disconnect** unlinks at any time.

Instances installed from CurseForge or Modrinth can be shared the same way: only your edits are uploaded, layered over the original pack (see [Extend a CurseForge or Modrinth pack](#extend-a-curseforge-or-modrinth-pack)). To cut an instance loose from its modpack entirely, use **Decouple from modpack** in its settings. Featured packs can be copied into a normal, editable instance with **Make an editable copy**.

</td>
</tr>
</table>

> While you're hosting a pack, flavors and optional mods are locked on your **local** copy so the published version always contains every mod. You design the flavor and optional choices *for your players* in the Share window's content editor - linking an existing repo even re-enables anything local toggling had switched off, so nothing is missing from the published pack.

---

## The `.packwiz` share format

<table>
<tr>
<td width="45%" valign="middle">

Small servers that want to share their packwiz modpack with players can hand them a single file - or link - that opens the launcher straight to an install. A `.packwiz` file is a small JSON pointer to your [packwiz](https://packwiz.infra.link/) pack: double-clicking it opens Brassworks to a confirmation screen with the pack's name, icon, description, and settings, then walks through the normal flavour and optional-content steps. The launcher registers itself as the handler for `.packwiz` files on macOS, Windows, and Linux, so they show up as branded documents.

</td>
<td width="55%">
<img src="assets/PackwizUrlImport.png" alt="Packwiz pack install screen" width="100%">
</td>
</tr>
</table>

Only `pack_url` is required - everything else is optional and falls back to the pack's own defaults:

```json
{
  "pack_url": "https://packs.example.com/mypack/pack.toml",
  "name": "My SMP Pack",
  "description": "A cosy trains-and-rails server pack.",
  "unsup": true,
  "icon": "https://packs.example.com/mypack/icon.png",
  "banner": "https://packs.example.com/mypack/banner.png",
  "signing_key": "<ed25519 public key>",
  "news_url": "https://packs.example.com/mypack/news.json",
  "playercount_url": "https://packs.example.com/mypack/status.json",
  "min_memory_mb": 2048,
  "max_memory_mb": 6144,
  "jvm_args": ["-XX:+UseG1GC"]
}
```

The `news_url` and `playercount_url` fields point at small JSON endpoints the launcher polls and shows on the instance's Play screen. `news_url` returns a single news item:

```json
{
  "title": "Weekend event",
  "body": "Build contest starts Saturday at 3pm."
}
```

`playercount_url` returns live counts for your main server, plus an optional queue server. Every field defaults sensibly, so drop `queue` and `timestamp` if you don't need them:

```json
{
  "main": { "online": true, "players_online": 12, "players_max": 100 },
  "queue": { "online": false, "players_online": 0, "players_max": 0 },
  "timestamp": "2025-06-23T18:00:00Z"
}
```

A website can trigger the exact same install with a `brassworks://install?...` URL - no download needed. This script turns a pack file into one:

```python
import json, sys, urllib.parse

data = json.load(open(sys.argv[1]))
params = {}
for key, value in data.items():
    if value is None:
        continue
    if isinstance(value, bool):
        params[key] = "true" if value else "false"
    elif isinstance(value, list):
        params[key] = " ".join(map(str, value))
    else:
        params[key] = str(value)
print("brassworks://install?" + urllib.parse.urlencode(params))
```

Run it with the pack file as the argument:

```bash
python pack2url.py mypack.packwiz
```

Or skip the script: **Settings → .packwiz generator** builds the same `.packwiz` file or install link from a form. It reads the pack's name, author and icon from `pack.toml`, and can open an existing `.packwiz` file or link so you can edit it.

### Extend a CurseForge or Modrinth pack

You can build a packwiz pack on top of a pinned CurseForge or Modrinth modpack without rehosting it. Add a `brassworks.toml` next to `pack.toml`, and list it in `.packwizignore` so packwiz doesn't index it:

```toml
[base]
source = "modrinth"        # or "curseforge"
project = "1KVo5zza"       # project id (CurseForge: numeric id)
version = "E3pH7c0V"       # version id (CurseForge: file id)
name = "Fabulously Optimized"
remove = ["mods/entityculling-*.jar", "resourcepacks/ChatReportingHelper.zip"]
```

Brassworks installs the base pack first and then your packwiz pack on top, with packwiz always winning:

- A file in your packwiz pack replaces the base file at the same path, so configs can be tweaked freely.
- A mod with the same CurseForge or Modrinth project as one in the base pack replaces the base version, even if the filename differs.
- `remove` takes paths or globs (`*`, `**`, `?`) for base files to leave out.
- Changing `version` updates the base pack. Removing `brassworks.toml` removes the base files.
- The base pack must target the same Minecraft version as `pack.toml`.

Other launchers ignore `brassworks.toml` and only see the packwiz part.

Sharing an edited CurseForge or Modrinth instance from the launcher does this for you: it publishes only your changes as a packwiz pack plus a `brassworks.toml` that points at the pinned base version.

---

## Make it yours

A handful of built-in themes and a customisable accent colour let you set the mood. Pick a look that matches how you play.

<table>
<tr>
<td width="25%" align="center">
<img src="assets/OledTheme.png" alt="OLED theme" width="100%">
<br><sub><b>OLED</b></sub>
</td>
<td width="25%" align="center">
<img src="assets/MochaTheme.png" alt="Mocha theme" width="100%">
<br><sub><b>Mocha</b></sub>
</td>
<td width="25%" align="center">
<img src="assets/OceanTheme.png" alt="Ocean theme" width="100%">
<br><sub><b>Ocean</b></sub>
</td>
<td width="25%" align="center">
<img src="assets/NordTheme.png" alt="Nord theme" width="100%">
<br><sub><b>Nord</b></sub>
</td>
</tr>
<tr>
<td width="25%" align="center">
<img src="assets/AmethystTheme.png" alt="Amethyst theme" width="100%">
<br><sub><b>Amethyst</b></sub>
</td>
<td width="25%" align="center">
<img src="assets/CrimsonTheme.png" alt="Crimson theme" width="100%">
<br><sub><b>Crimson</b></sub>
</td>
<td width="25%" align="center">
<img src="assets/ForestTheme.png" alt="Forest theme" width="100%">
<br><sub><b>Forest</b></sub>
</td>
<td width="25%" align="center">
<img src="assets/RoseTheme.png" alt="Rose theme" width="100%">
<br><sub><b>Rose</b></sub>
</td>
</tr>
</table>

<table>
<tr>
<td width="50%" align="center">
<img src="assets/SettingsCustomization.png" alt="Customisable settings" width="100%">
<br><sub><b>Customisable settings and accent colours</b></sub>
</td>
<td width="50%" align="center">
<img src="assets/Import.png" alt="Import instances" width="100%">
<br><sub><b>Import from Prism Launcher and Modrinth</b></sub>
</td>
</tr>
</table>

---

## Translations

[![Crowdin](https://badges.crowdin.net/brassworks-launcher/localized.svg)](https://crowdin.com/project/brassworks-launcher)

Brassworks Launcher is translated on **[Crowdin](https://crowdin.com/project/brassworks-launcher)**. Want the launcher in your language, or spot a wording that's off? Head to the Crowdin project, pick a language (or request a new one), and start translating - no coding required.

How it fits together:

- English is the source language and lives in [`frontend/lib/i18n/locales/en.json`](frontend/lib/i18n/locales/en.json) - the single source of truth, and the file Crowdin uploads as its source. Edit copy there.
- Finished translations come back as `frontend/lib/i18n/locales/<language>.json` and are loaded automatically. Anything not yet translated falls back to English.
- Only languages **more than 40% translated** are offered in the language picker, so users never land on a half-English UI. Per-language completeness is tracked in `frontend/lib/i18n/progress.json`.
- A GitHub Action keeps Crowdin in sync: it uploads new English strings, downloads translations, refreshes `progress.json`, and opens a pull request when anything changes.

---

## Development

The project is a Cargo workspace (Rust crates in `crates/` plus the Tauri shell in `frontend/src-tauri/`) with a React (Vite) frontend in `frontend/`.

Use the workspace command to update every release-version source at once:

```bash
cargo bump-version patch
cargo bump-version 0.10.0
```

Use `major`, `minor`, or `patch` to increment the current semantic version, or pass an exact version. The command updates the Cargo workspace and lockfile, frontend package, Tauri configuration, and current changelog heading. Review the diff and run the build checks before committing the release bump.

### Prerequisites

- **Rust** 1.88 or newer
- **Node.js** 20 or newer
- **pnpm**

On Linux you also need the Tauri/WebKitGTK system libraries - `libwebkit2gtk-4.1-dev`, `libgtk-3-dev`, `libayatana-appindicator3-dev`, `librsvg2-dev`, and `patchelf`.

### To run the app

```bash
cd frontend
pnpm install
pnpm tauri dev
```

`pnpm tauri dev` starts the react and vite dev server and the Tauri window together; it rebuilds on changes to both the Rust and frontend code.

### Build installers

```bash
cd frontend
pnpm tauri build
```

The output is written to `target/release/bundle/`

### Quick checks

```bash
cargo check --workspace
```

---

## License

Brassworks Launcher is licensed under the **GNU General Public License v3.0 or later** (GPL-3.0-or-later). See [LICENSE](LICENSE) for the full text.
