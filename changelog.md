# 0.11.0

## Modpacks

- Packwiz packs can now be built on top of a pinned CurseForge or Modrinth modpack. Add a `brassworks.toml` next to `pack.toml` naming the base pack and version, and the launcher installs the base first and your packwiz pack on top. Packwiz always wins: its files replace base files at the same path, its mods replace base mods from the same project, and a `remove` list drops base files you don't want. Other launchers just see the packwiz part.
- Sharing an edited CurseForge or Modrinth instance now publishes only your changes, layered over the original pack, instead of rehosting the whole thing.
- Added **Decouple from modpack** in Instance Settings. It turns a modpack instance into a normal one: your mods, configs and worlds stay, updates stop, and every setting unlocks.
- Added **Duplicate** to the instance menu. Featured packs get **Make an editable copy**, giving you a normal instance with the same content that you can change freely.
- Modpack versions picked at install are now kept instead of being updated to the latest on the next sync.
- Two modpack installs can no longer run at once, and an instance can't be changed while it's running or busy with another task.
- Pack files that point outside the game folder are now rejected.

## Sharing

- Added a **.packwiz generator** in Settings that makes `.packwiz` files and install links for any packwiz pack hosted online. It reads the name, author and icon from the pack, and can open an existing `.packwiz` file or link to edit it.

## Multiple games

- Running several instances at once now has proper UI support. The sidebar lists every running game with its own logs and stop buttons, logs open for the right instance, and a crash in a game you're not looking at shows a notification naming it.

## Updates

- On Windows, launcher updates now install silently and restart the launcher, with no installer window. Installs from the setup.exe also update without a UAC prompt. MSI installs always ask for admin rights because Windows installs them for every user; install the setup.exe version once to get silent updates.

## Fixes

- Fixed the 3D skin preview staying invisible (only the cape showed) after picking a texture when adding a skin.
- The game running banner now uses your accent colour.
- Microsoft accounts can now play offline when the login servers can't be reached.
- Closing the Microsoft login window now cancels the login instead of leaving it waiting in the background.
- Discord status no longer resets while another game is still running.
- Java runtimes are extracted atomically, so an interrupted download can't leave a broken runtime.
- Settings and instance files are written atomically, and a corrupt settings file is set aside instead of breaking the launcher.
- Deleting an instance no longer leaves half-deleted folders behind when files are locked.

# 0.10.1

## Fixes

- Fixed instances sometimes disappearing from the Instances page on the first launch after updating to 0.10.0. The featured servers refresh at startup could rewrite instance files while the list was being read, and one half-written file hid every instance. Instance files are now written atomically, an unreadable instance no longer hides the others, and the featured sync can't run twice at once. Your instances were never deleted; restarting brought them back.

# 0.10.0

## Security

- Fixed Java4Shell: every launch on Java 17 or newer on x86_64 now gets the same JVM mitigation Mojang shipped (`-XX:+UnlockDiagnosticVMOptions -XX:-UseBASE64Intrinsics`), including modpacks and loaders whose version files don't carry Mojang's patched arguments. Older Java versions are unaffected and are left alone, since the flags would crash them.
- Fixed Minecraft2Shell, the FreeType font-hinting exploit that a malicious resource pack or server pack could trigger. Minecraft 1.20.5 to 1.21.11 still ship the vulnerable stock FreeType 2.13.2, so the launcher now swaps in Mojang's patched FreeType 2.15.0 natives (verified by size and SHA-1) for every platform. Versions that already use the patched build, and 1.20.4 and older (which don't use FreeType), are untouched.

## Sandboxing

- Added an optional sandbox for Minecraft, built on the Modrinth App's open-source sandbox: Windows AppContainers, macOS Seatbelt, and bubblewrap on Linux (the Flatpak portal inside Flatpak).
- The game can read and write its own instance folder and read the shared game libraries and assets. It can't see the rest of your files, browser data, or other launchers, and your Microsoft account tokens and launcher settings are hard-blocked.
- The game no longer receives your real Microsoft access token. It gets a dummy token, and the launcher answers Mojang session requests on its behalf, so a malicious mod can't steal your account.
- The sandbox is off by default. Turn it on for everything in Settings, or per instance in Instance Settings → Sandbox (Launcher default / On / Off). The per-instance setting can also be pinned to Quick settings on the Play screen.
- Each instance gets its own sandbox, so switching between instances doesn't re-grant file access every time. The first sandboxed launch of an instance can take a minute while it gets access to the instance's files; later launches start in about a second.
- The launch screen now says what the sandbox is waiting for, with a running timer, instead of sitting on "Starting Minecraft".
- If the sandbox isn't available (on Linux this means `bwrap` or `xdg-dbus-proxy` is missing), the launcher warns you in Settings and launches normally. An instance explicitly set to On refuses to start without it.
- Global Files links keep working inside the sandbox.
- Windows may ask once for administrator permission so the sandboxed game can reach the launcher over localhost.
- The .deb, .rpm, and AUR packages now depend on `bubblewrap` and `xdg-dbus-proxy`.

## Featured servers

- Added Cobblemon Asteria (`cobblemon.asteria.network`) to the featured servers.
- Featured servers without their own player-count endpoint now show live status and player count on the Play screen by pinging the server directly.
- The featured servers list is now updated from the launcher repository at startup. When the online list differs from the built-in one it's used and cached for offline starts, so new servers show up without a launcher update. The built-in list remains the fallback.

## Packwiz and GitHub rate limits

- Packs hosted on GitHub, GitLab, Codeberg, or Gitea are now installed from a single repository archive instead of hundreds of individual file requests, so first installs no longer hit GitHub's rate limit. The Brassworks pack goes from about 475 GitHub requests to 3.
- Updates use the archive whenever the per-file downloads would exceed the remaining rate-limit budget. Packs on other hosts use it for very large installs.
- If GitHub starts rate-limiting mid-install, the installer switches to the archive automatically instead of failing.
- Every file from the archive is still verified against the pack's hashes, and anything that doesn't match is fetched directly.
- All GitHub traffic in the launcher (pack files, release checks, news, images, skins, the featured list) now counts toward one shared rate-limit budget. The budget follows GitHub's own rate-limit headers and persists across restarts.

## CurseForge modpacks

- Fixed blocked mods and resource packs not being detected when the downloaded filename had spaces, `+`, `%20`, different capitalisation, or a browser copy suffix like ` (1)`. Files whose names don't match at all are recognised by their hash.
- Fixed blocked resource packs and shader packs being placed in the mods folder. Files now go to `mods`, `resourcepacks`, or `shaderpacks` based on their CurseForge category.
- Manually adding a blocked file now accepts any file type (zips for resource and shader packs, not only `.jar`) and supports selecting multiple files at once.
- Added a "Skip missing" button to the blocked-files dialog to install the pack without the files you couldn't download. Skipped files are remembered and don't block later updates.
- Partial browser downloads (`.crdownload`, `.part`, `.tmp`) are ignored while scanning.

## Modpack updates

- CurseForge and Modrinth modpacks no longer redownload the whole modpack zip on every launch. The launcher checks the modpack's latest version through the CurseForge or Modrinth API and only downloads when there's an update or files are missing.
- CurseForge and Modrinth modpacks now update automatically on launch, like packwiz packs. Picking an older version in Instance Settings keeps the instance on that version.
- Launching with no internet connection no longer hangs on "Checking for modpack updates" for packwiz, CurseForge, or Modrinth packs. The launcher notices within a few seconds and starts the installed version.
- Offline launches no longer fail looking up which Java version the game needs.

## Linux

- Fixed the AppImage failing to start or showing a blank window on newer distributions (Arch, Fedora, Ubuntu 24.04+, and others). The AppImage bundles old Wayland libraries from its build system that clash with current Mesa and EGL drivers, so it now uses the system's own Wayland libraries when they're available. Set `BRASSWORKS_BUNDLED_WAYLAND=1` to opt out.
- Fixed transparent secondary windows on NVIDIA under Wayland (thanks @LIUKRAST).
- Instance drag and drop now uses pointer events on Wayland, where native drag and drop is unreliable (thanks @LIUKRAST).
- AppImage and launcher-only environment variables no longer leak into the game process (thanks @LIUKRAST).

## Fixes

- Fixed Quilt instances failing to install on Minecraft 26.x, whose Quilt metadata no longer includes intermediary mappings.
