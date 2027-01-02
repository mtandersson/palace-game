{
  description = "Palace card game and development shell";
  inputs.nixpkgs.url = "github:nixos/nixpkgs/nixos-26.11";
  # Provides the Rust version pinned in rust-toolchain.toml, which CI uses too.
  inputs.rust-overlay = {
    url = "github:oxalica/rust-overlay";
    inputs.nixpkgs.follows = "nixpkgs";
  };

  outputs = { nixpkgs, rust-overlay, ... }:
    let
      systems = [ "x86_64-linux" "aarch64-linux" "aarch64-darwin" ];
      pkgsFor = system: nixpkgs.legacyPackages.${system}.extend rust-overlay.overlays.default;
      rustFor = pkgs: pkgs.rust-bin.fromRustupToolchainFile ./rust-toolchain.toml;
    in
    {
      packages = nixpkgs.lib.genAttrs [ "x86_64-linux" "aarch64-linux" ] (
        system:
        let
          pkgs = pkgsFor system;
          manifest = builtins.fromTOML (builtins.readFile ./Cargo.toml);
          rustPlatform = pkgs.makeRustPlatform { cargo = rustFor pkgs; rustc = rustFor pkgs; };
          palace = rustPlatform.buildRustPackage {
            pname = "palace";
            version = manifest.package.version;
            src = ./.;
            cargoLock.lockFile = ./Cargo.lock;
            cargoLock.outputHashes."cardkit-0.1.0" = "sha256-96zQ9Vt7U9IT3IEAh84nSMZTnC2mj7//jJqqhbXeYf4=";
            # Only the game: the tablebase and RL benchmark tools are for development.
            cargoBuildFlags = [ "--bin" "palace" ];
            nativeBuildInputs = [ pkgs.makeWrapper pkgs.pkg-config ];
            # TLS for the move table download links the system AWS-LC.
            buildInputs = [ pkgs.zstd pkgs.aws-lc ];
            postInstall = ''
              wrapProgram "$out/bin/palace" \
                --prefix LD_LIBRARY_PATH : "/run/opengl-driver/lib:${pkgs.lib.makeLibraryPath (with pkgs; [ libglvnd libx11 libxi libxkbcommon alsa-lib ])}"
              install -Dm644 packaging/*.desktop -t "$out/share/applications"
              install -Dm644 packaging/*.svg -t "$out/share/icons/hicolor/scalable/apps"
              install -Dm644 assets/fonts/{LICENSE.txt,README.md} -t "$out/share/doc/palace/fonts"
              install -Dm644 LICENSE "$out/share/doc/palace/LICENSE"
            '';
            meta.mainProgram = "palace";
          };
        in
        { inherit palace; default = palace; }
      );

      devShells = nixpkgs.lib.genAttrs systems (
        system:
        let
          pkgs = pkgsFor system;
          isLinux = pkgs.stdenv.hostPlatform.isLinux;
          rust = rustFor pkgs;
          linuxLibraries = with pkgs; [ libglvnd libx11 libxi libxkbcommon alsa-lib ];
          rlShell = torch: extraHook: pkgs.mkShell {
            packages = [
              (pkgs.python3.withPackages (p: [ (torch p) ] ++ (with p; [ numpy tensorboard matplotlib ])))
            ] ++ [ rust ] ++ (with pkgs; [ pkg-config ffmpeg-headless ]);
            buildInputs = [ pkgs.zstd ];
            shellHook = ''
              export PYTHONPATH="$PWD/rl''${PYTHONPATH:+:$PYTHONPATH}"
            '' + extraHook;
          };
        in
        {
          web = pkgs.mkShell { packages = [ (rust.override { targets = [ "wasm32-unknown-unknown" ]; }) pkgs.python3 pkgs.bash ]; };
          default = pkgs.mkShell {
            packages = [ rust ] ++ (with pkgs; [ pkg-config bash python3 ]);
            buildInputs = [ pkgs.zstd ] ++ pkgs.lib.optionals isLinux linuxLibraries;
            # Miniquad loads X11 and OpenGL libraries at runtime.
            shellHook = pkgs.lib.optionalString isLinux ''
              export LD_LIBRARY_PATH="${pkgs.lib.makeLibraryPath (linuxLibraries ++ [ pkgs.zstd ])}''${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
              if [ -d /run/opengl-driver/lib ]; then
                export LD_LIBRARY_PATH="/run/opengl-driver/lib:$LD_LIBRARY_PATH"
              fi
            '';
          };
          # Reinforcement-learning training, headless. `nix develop .#rl` uses
          # CPU PyTorch; `.#rl-rocm` uses PyTorch built for ROCm (AMD GPUs,
          # exposed through torch's `cuda` API). Same tools otherwise.
          rl = rlShell (p: p.torch) "";
        } // pkgs.lib.optionalAttrs (system == "x86_64-linux") {
          # ROCm PyTorch is only built for x86-64 Linux.
          # Only the first GPU: on this machine the discrete Radeon. The CPU's
          # integrated GPU is otherwise listed as a second device. Override
          # HIP_VISIBLE_DEVICES before entering to choose differently.
          rl-rocm = rlShell (p: p.torchWithRocm) ''
            export HIP_VISIBLE_DEVICES="''${HIP_VISIBLE_DEVICES:-0}"
          '';
        }
      );
    };
}
