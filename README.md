# Gantry

A launcher and updater for [larp](https://github.com/larpcity/larp) on Linux / Proton and Windows, in Rust
with egui.

- **Updates**: checks larp's GitHub releases on startup (and every 6 hours while open), downloads the
  Linux/Proton `UPDATE` zip (`linux`; `linux-proton` before v1.2.0), verifies `bin/larp.exe` against the
  SHA-256 in the package's `BUILD.txt`, backs up the files it replaces to `~/.cache/gantry/backup`, and
  extracts over the Larp folder.
- **Fresh installs**: without larp, installs the latest `FULL` package (default `~/.local/share/gantry/larp`),
  runs `linux/setup.sh` (Proton prefix, DLSS) and fixes `d3dcompiler_47.dll` (below).
- **Play**: runs `linux/run.sh`. The game, Proton and graphics defaults come from larp's own
  `~/.config/larp/linux.env`, which Gantry edits in place (game path, Proton), so launching from a terminal
  behaves the same.
- **System**: the report of `linux/setup.sh --check`, plus the d3dcompiler build and the GPU.

## Windows

The same app, built for Windows (see [CI](#ci)), works with larp's Windows packages:

- **Build**: larp has an NVIDIA build (`windows`; `windows-nvidia` before v1.2.0) and, from v1.2.0, an AMD
  Radeon one for RX 6000 and newer (`windows-amd`). Gantry asks Windows for the display adapters and takes the
  NVIDIA build when there is an NVIDIA GPU (a laptop's Ryzen iGPU beside it does not count), else the AMD build
  when there is an AMD one, else the NVIDIA build. Settings → Build overrides it. When the installed build
  (from `BUILD.txt`) is not the one wanted, the update card offers to switch: the other build's `UPDATE` zip,
  with `bin\shader-replace` emptied into the backup first, since the two builds differ only in `larp.exe` and
  those shaders.
- **Updates and fresh installs** as above, with that build's `UPDATE` / `FULL` zips. A fresh install goes to
  `%LOCALAPPDATA%\gantry\data\larp`.
- **Play** runs `bin\launch.ps1`, as `series-x.cmd` does. The game comes from `game-dir.txt` in the Larp folder
  (what larp's `configure.cmd` writes), which Gantry's Game card sets; frame-rate cap and stream budget stay in
  larp's `options.ini`.
- **System** shows the game folder, the build, its DLSS DLLs (FSR for the AMD build) and the GPU. No Proton,
  prefix or d3dcompiler: Windows has its own.

Gantry's own settings are in `%APPDATA%\gantry\config\config.toml`, its cache (last run's log, backup) in
`%LOCALAPPDATA%\gantry\cache`. The exe is not signed, so the first start shows SmartScreen's "Windows protected
your PC": **More info → Run anyway**.

## Pre-releases

larp publishes some builds as GitHub pre-releases first, tagged after the version they are built on: the
Linux / Proton and AMD builds of a release are often `[Test]` builds such as `v1.2.4-linux` or
`v1.2.3-amd.2`. Gantry offers only regular releases unless Settings → Updates → **Offer pre-releases** is on.
Then it takes the newest release or pre-release with a package for your build. A test build's revision counts
(`v1.2.3-amd.2` is newer than `v1.2.3-amd.1`, shown as `v1.2.3.2`), and of two with the same version the later
published wins. Turning it off again does not downgrade: Gantry waits for a regular release newer than the
installed one.

## Tray while playing

When the game starts, Gantry closes its window into a tray icon (Settings → While playing turns this off). The
window comes back when the game exits, from a click on the icon, or from its menu's **Show Gantry**; **Quit Gantry**
quits and leaves the game running. Closing the window yourself still quits Gantry.

On Linux the icon is a StatusNotifierItem: KDE, most Wayland bars (Waybar, niri / Hyprland shells), and GNOME
with the AppIndicator extension show it. Without a tray Gantry stays open (and asks to be minimized). The window
is closed rather than hidden because Wayland has no way to hide a window, and niri none to minimize one. On
Windows it is a notification-area icon.

## d3dcompiler_47.dll

larp's `setup.sh` installs d3dcompiler with winetricks, which gives Microsoft's 2013 build. That build cannot
compile shader model 5.1, so larp's shaders fail and ray tracing stays off. Gantry looks through the Steam
libraries' game folders and Proton prefixes for the newest x64 Windows 10+ copy (Edge WebView, CEF and many
launchers ship one), copies it into the prefix and sets the DLL override.

## NixOS fix-ups after an update

Release zips lose the scripts' executable bit when extracted by some tools, and `linux/common.sh` re-runs
itself under `nix develop` on NixOS although the zips have no `flake.nix`. After every install Gantry marks the
scripts executable and makes that fallback check for a `flake.nix` first.

## Files

Linux paths:

| Path | What |
| --- | --- |
| `~/.config/gantry/config.toml` | Larp folder, update check on startup, pre-releases, tray while playing |
| `~/.config/larp/linux.env` | larp's settings (read by `run.sh`) |
| `~/.cache/gantry/last-run.log` | output of the last launch |
| `~/.cache/gantry/backup/` | files the last update replaced |

## Fonts

`assets/fonts` bundles the design's typefaces from Google Fonts, each under the SIL Open Font License 1.1
(licence text beside each file): Anton (the wordmark, headings, Play), Inter (text; a variable font) and
JetBrains Mono (versions, paths, status values).

## Build and run

```sh
nix run path:.            # build and run the package
nix develop -c cargo run  # dev shell
```

Install into your profile (adds `gantry`, a desktop entry and its icon), and update after new commits:

```sh
nix profile add git+file://$PWD
nix profile upgrade Gantry
```

Cross-build the Windows exe from Linux (Rust's `x86_64-pc-windows-gnu` target and a MinGW toolchain), e.g. to
run it under Wine; `build.rs` embeds the icon with MinGW's `windres`:

```sh
cargo build --release --target x86_64-pc-windows-gnu
```

## CI

`.github/workflows/windows.yml` runs on Windows for every push and pull request: clippy (warnings are errors),
the tests and a release build, uploaded as the run's `gantry-windows-x64` artifact. Pushing a `v*` tag also
attaches `gantry-windows-x64.exe` to a GitHub release of that tag:

```sh
git tag v0.1.0 && git push origin v0.1.0
```

Opt-in tests against real data:

```sh
cargo test -- --ignored --nocapture                                   # GitHub API, d3dcompiler search
GANTRY_TEST_LARP_DIR=/path/to/Larp cargo test -- --ignored            # setup.sh --check on an install
GANTRY_TEST_INSTALL_DIR=/copy/of/Larp cargo test -- --ignored         # full update into a COPY
```
