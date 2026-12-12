# 0.10.0

## Security

- Fixed Java4Shell: every launch on Java 17 or newer on x86_64 now gets the same JVM mitigation Mojang shipped (`-XX:+UnlockDiagnosticVMOptions -XX:-UseBASE64Intrinsics`), including modpacks and loaders whose version files don't carry Mojang's patched arguments. Older Java versions are unaffected and are left alone, since the flags would crash them.
- Fixed Minecraft2Shell, the FreeType font-hinting exploit that a malicious resource pack or server pack could trigger. Minecraft 1.20.5 to 1.21.11 still ship the vulnerable stock FreeType 2.13.2, so the launcher now swaps in Mojang's patched FreeType 2.15.0 natives (verified by size and SHA-1) for every platform. Versions that already use the patched build, and 1.20.4 and older (which don't use FreeType), are untouched.

## Sandboxing

- Minecraft now runs in a sandbox by default, built on the Modrinth App's open-source sandbox: Windows AppContainers, macOS Seatbelt, and bubblewrap on Linux (the Flatpak portal inside Flatpak).
- The game can read and write its own instance folder and read the shared game libraries and assets. It can't see the rest of your files, browser data, or other launchers, and your Microsoft account tokens and launcher settings are hard-blocked.
- The game no longer receives your real Microsoft access token. It gets a dummy token, and the launcher answers Mojang session requests on its behalf, so a malicious mod can't steal your account.
- Added a global Sandbox toggle in Settings and a per-instance override (Launcher default / On / Off) in Instance Settings → Sandbox, for mods that need files outside the instance.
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

## Linux

- Fixed the AppImage failing to start or showing a blank window on newer distributions (Arch, Fedora, Ubuntu 24.04+, and others). The AppImage bundles old Wayland libraries from its build system that clash with current Mesa and EGL drivers, so it now uses the system's own Wayland libraries when they're available. Set `BRASSWORKS_BUNDLED_WAYLAND=1` to opt out.
- Fixed transparent secondary windows on NVIDIA under Wayland (thanks @LIUKRAST).
- Instance drag and drop now uses pointer events on Wayland, where native drag and drop is unreliable (thanks @LIUKRAST).
- AppImage and launcher-only environment variables no longer leak into the game process (thanks @LIUKRAST).

## Fixes

- Fixed Quilt instances failing to install on Minecraft 26.x, whose Quilt metadata no longer includes intermediary mappings.
