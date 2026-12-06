# Gantry

A launcher and updater for [larp](https://github.com/gamingwithhomie/larp) on Linux / Proton, in Rust with egui.

- **Updates**: checks larp's GitHub releases on startup (and every 6 hours while open), downloads the
  Linux/Proton `UPDATE` zip, verifies `bin/larp.exe` against the SHA-256 in the package's `BUILD.txt`,
  backs up the files it replaces to `~/.cache/gantry/backup`, and extracts over the Larp folder.
- **Fresh installs**: without larp, installs the latest `FULL` package (default `~/.local/share/gantry/larp`),
  runs `linux/setup.sh` (Proton prefix, DLSS) and fixes `d3dcompiler_47.dll` (below).
- **Play**: runs `linux/run.sh`. The game, Proton and graphics defaults come from larp's own
  `~/.config/larp/linux.env`, which Gantry edits in place (game path, Proton), so launching from a terminal
  behaves the same.
- **System**: the report of `linux/setup.sh --check`, plus the d3dcompiler build and the GPU.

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

| Path | What |
| --- | --- |
| `~/.config/gantry/config.toml` | Larp folder, update check on startup |
| `~/.config/larp/linux.env` | larp's settings (read by `run.sh`) |
| `~/.cache/gantry/last-run.log` | output of the last launch |
| `~/.cache/gantry/backup/` | files the last update replaced |

## Fonts

`assets/fonts` bundles the design's typefaces as variable fonts from Google Fonts, each under the SIL Open
Font License 1.1 (licence text beside each file): Inter (text), Space Grotesk (headings, Play) and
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

Opt-in tests against real data:

```sh
cargo test -- --ignored --nocapture                                   # GitHub API, d3dcompiler search
GANTRY_TEST_LARP_DIR=/path/to/Larp cargo test -- --ignored            # setup.sh --check on an install
GANTRY_TEST_INSTALL_DIR=/copy/of/Larp cargo test -- --ignored         # full update into a COPY
```
