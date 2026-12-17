{
  description = "Palace card game and development shell";
  inputs.nixpkgs.url = "github:nixos/nixpkgs/nixos-26.11";

  outputs = { nixpkgs, ... }:
    let
      systems = [ "x86_64-linux" "aarch64-linux" "aarch64-darwin" ];
    in
    {
      packages = nixpkgs.lib.genAttrs [ "x86_64-linux" "aarch64-linux" ] (
        system:
        let
          pkgs = nixpkgs.legacyPackages.${system};
          manifest = builtins.fromTOML (builtins.readFile ./Cargo.toml);
          palace = pkgs.rustPlatform.buildRustPackage {
            pname = "palace";
            version = manifest.package.version;
            src = ./.;
            cargoLock.lockFile = ./Cargo.lock;
            nativeBuildInputs = [ pkgs.makeWrapper pkgs.pkg-config ];
            buildInputs = [ pkgs.zstd ];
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
          pkgs = nixpkgs.legacyPackages.${system};
          isLinux = pkgs.stdenv.hostPlatform.isLinux;
          linuxLibraries = with pkgs; [ libglvnd libx11 libxi libxkbcommon alsa-lib ];
        in
        {
          default = pkgs.mkShell {
            packages = with pkgs; [ cargo rustc rustfmt clippy pkg-config bash python3 ];
            buildInputs = [ pkgs.zstd ] ++ pkgs.lib.optionals isLinux linuxLibraries;
            # Miniquad loads X11 and OpenGL libraries at runtime.
            shellHook = pkgs.lib.optionalString isLinux ''
              export LD_LIBRARY_PATH="${pkgs.lib.makeLibraryPath (linuxLibraries ++ [ pkgs.zstd ])}''${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
              if [ -d /run/opengl-driver/lib ]; then
                export LD_LIBRARY_PATH="/run/opengl-driver/lib:$LD_LIBRARY_PATH"
              fi
            '';
          };
        }
      );
    };
}
