#!/usr/bin/env bash
# Package the Ubuntu CI binary for the matching Freedesktop runtime.
set -euo pipefail
id=io.github.mtandersson.Palace
arch=$(flatpak --default-arch)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
app="$work/app"
files="$app/files"
install -Dm755 "$1" "$files/bin/palace"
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
flatpak build-finish --command=palace --socket=x11 --share=ipc --share=network --device=dri "$app"
flatpak build-export "$work/repo" "$app" stable
flatpak build-bundle --runtime-repo=https://flathub.org/repo/flathub.flatpakrepo \
  "$work/repo" "$2" "$id" stable
