#!/usr/bin/env bash
# Build a type-2 AppImage from the x86-64 Ubuntu release executable.
set -euo pipefail
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
app="$work/Palace.AppDir"
id=io.github.mtandersson.Palace
doc="$app/usr/share/doc/palace"
install -Dm755 "$1" "$app/usr/bin/palace"
ln -s usr/bin/palace "$app/AppRun"
install -Dm644 LICENSE "$doc/LICENSE"
install -Dm644 assets/fonts/{LICENSE.txt,README.md} -t "$doc/fonts"
cp "packaging/$id.desktop" "$app/"
rsvg-convert "packaging/$id.svg" -o "$app/$id.png"
ln -s "$id.png" "$app/.DirIcon"

curl -fsSL --retry 3 https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64 -o "$work/runtime"
echo "2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d  $work/runtime" | sha256sum -c -
curl -fsSL --retry 3 https://raw.githubusercontent.com/AppImage/type2-runtime/dd6cebedcbddde9c82f89b011e8e1d40b6e43868/LICENSE -o "$doc/AppImage-LICENSE"
mksquashfs "$app" "$work/filesystem" -noappend -all-root -comp gzip -quiet
cat "$work/runtime" "$work/filesystem" > "$2"
chmod +x "$2"
