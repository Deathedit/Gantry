{
  description = "Gantry: a launcher and updater for larp on Linux / Proton";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs =
    { self, nixpkgs }:
    let
      systems = [ "x86_64-linux" ];
      forAllSystems = f: nixpkgs.lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});

      # dlopen()ed at runtime by eframe (GL / Vulkan) and winit (xkbcommon,
      # Wayland, X11). In the package they go into the binary's RUNPATH, not a
      # wrapper's LD_LIBRARY_PATH, because Gantry starts run.sh and Proton,
      # which must not inherit them.
      runtimeLibs =
        pkgs: with pkgs; [
          vulkan-loader
          libGL
          libxkbcommon
          wayland
          libx11
          libxcursor
          libxi
          libxrandr
        ];
    in
    {
      devShells = forAllSystems (pkgs: {
        default = pkgs.mkShell {
          packages = with pkgs; [
            cargo
            rustc
            clippy
            rustfmt
            rust-analyzer
            pkg-config
          ];
          RUST_SRC_PATH = "${pkgs.rustPlatform.rustLibSrc}";
          LD_LIBRARY_PATH = pkgs.lib.makeLibraryPath (runtimeLibs pkgs);
        };
      });

      packages = forAllSystems (pkgs: {
        default = pkgs.rustPlatform.buildRustPackage {
          pname = "gantry";
          version = (fromTOML (builtins.readFile ./Cargo.toml)).package.version;

          src = pkgs.lib.fileset.toSource {
            root = ./.;
            fileset = pkgs.lib.fileset.unions [
              ./Cargo.toml
              ./Cargo.lock
              ./build.rs
              ./src
              ./assets
            ];
          };
          cargoLock.lockFile = ./Cargo.lock;
          nativeBuildInputs = with pkgs; [
            pkg-config
            copyDesktopItems
          ];

          desktopItems = [
            (pkgs.makeDesktopItem {
              name = "gantry";
              desktopName = "Gantry";
              genericName = "Game Launcher";
              comment = "Launch and update larp";
              exec = "gantry";
              icon = "gantry";
              # The Wayland app_id / X11 class (main.rs), so docks match the window.
              startupWMClass = "gantry";
              categories = [ "Game" ];
              keywords = [
                "larp"
                "proton"
                "xbox"
                "launcher"
              ];
            })
          ];

          postInstall = ''
            install -Dm644 assets/icon/gantry.svg $out/share/icons/hicolor/scalable/apps/gantry.svg
            install -Dm644 assets/icon/gantry-256.png $out/share/icons/hicolor/256x256/apps/gantry.png
          '';

          # After the fixup phase, whose --shrink-rpath would drop them as unused.
          postFixup = ''
            patchelf --add-rpath ${pkgs.lib.makeLibraryPath (runtimeLibs pkgs)} $out/bin/gantry
          '';

          meta = {
            description = "A launcher and updater for larp on Linux / Proton";
            mainProgram = "gantry";
            platforms = systems;
          };
        };
      });

      apps = forAllSystems (pkgs: {
        default = {
          type = "app";
          program = "${self.packages.${pkgs.stdenv.hostPlatform.system}.default}/bin/gantry";
        };
      });

      formatter = forAllSystems (pkgs: pkgs.nixfmt);
    };
}
