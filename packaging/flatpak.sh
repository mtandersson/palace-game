#!/usr/bin/env bash
# Keep the regular desktop binary for the tarball and AppImage.
set -euo pipefail
if [[ $# != 1 ]]; then
  echo "Usage: $0 OUTPUT.flatpak" >&2
  exit 2
fi
cargo build --locked --release --no-default-features --features desktop \
  --bin palace --target-dir target/flatpak
id=io.github.mtandersson.Palace
arch=$(flatpak --default-arch)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
app="$work/app"
files="$app/files"
install -Dm755 target/flatpak/release/palace "$files/bin/palace"
# NixOS embeds a loader path that is unavailable inside Freedesktop.
if [[ $arch == x86_64 && -e /etc/NIXOS ]]; then
  patchelf --remove-rpath --set-interpreter /lib64/ld-linux-x86-64.so.2 "$files/bin/palace"
fi
install -Dm644 packaging/"$id.desktop" -t "$files/share/applications"
mkdir -p "$files/share/icons/hicolor/128x128/apps"
rsvg-convert "packaging/$id.svg" -o "$files/share/icons/hicolor/128x128/apps/$id.png"
install -Dm644 assets/fonts/{LICENSE.txt,README.md} -t "$files/share/doc/palace/fonts"
install -Dm644 LICENSE "$files/share/doc/palace/LICENSE"
cat > "$app/metadata" <<META
[Application]
name=$id
runtime=org.freedesktop.Platform/$arch/25.08
sdk=org.freedesktop.Sdk/$arch/25.08
META
flatpak build-finish --command=palace --socket=x11 --share=ipc --device=dri "$app"
flatpak build-export "$work/repo" "$app" stable
flatpak build-bundle --runtime-repo=https://flathub.org/repo/flathub.flatpakrepo \
  "$work/repo" "$1" "$id" stable
