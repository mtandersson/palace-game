{
  description = "Palace development shell";
  inputs.nixpkgs.url = "github:nixos/nixpkgs/nixos-26.11";

  outputs = { nixpkgs, ... }:
    let
      systems = [ "x86_64-linux" "aarch64-linux" "aarch64-darwin" ];
    in
    {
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
