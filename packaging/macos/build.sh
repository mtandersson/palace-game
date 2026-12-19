#!/bin/bash
set -euo pipefail
sdk=$(mktemp -d)
trap 'rm -rf "$sdk"' EXIT
curl -fsSL --retry 3 https://github.com/sparkle-project/Sparkle/releases/download/2.11.0/Sparkle-2.11.0.tar.xz -o "$sdk/sdk.tar.xz"
echo "34940e60a4f8a0b1c3bcbb8a6ecc15a0708b55d0b667e9a3bfc732df354bb89e  $sdk/sdk.tar.xz" | shasum -a 256 -c -
tar xf "$sdk/sdk.tar.xz" -C "$sdk"
export MACOSX_DEPLOYMENT_TARGET=12.0
clang -fobjc-arc -F"$sdk" -c packaging/macos/Updater.m -o "$sdk/Updater.o"
cargo rustc --locked --release --bin palace -- --cfg palace_sparkle \
    -C "link-arg=$sdk/Updater.o" -L "framework=$sdk" \
    -C link-arg=-Wl,-framework,Sparkle,-rpath,@executable_path/../Frameworks
app="$sdk/Palace.app"
contents="$app/Contents"
mkdir -p "$contents"/{MacOS,Frameworks,Resources/fonts} dist
ditto "$sdk/Sparkle.framework" "$contents/Frameworks/Sparkle.framework"
cp target/release/palace "$contents/MacOS/Palace"
cp LICENSE packaging/macos/Palace.icns "$contents/Resources/"
cp "$sdk/LICENSE" "$contents/Resources/Sparkle-LICENSE"
cp assets/fonts/{LICENSE.txt,README.md} "$contents/Resources/fonts/"
python3 packaging/macos/plist.py "$contents/Info.plist"
codesign --force --sign - "$app"
codesign --verify --deep --strict "$app"
ditto -c -k --keepParent "$app" dist/Palace-macOS-ARM64.zip
# The DMG is for first installs; Sparkle keeps updating from the signed ZIP.
mkdir "$sdk/dmg"
ditto "$app" "$sdk/dmg/Palace.app"
ln -s /Applications "$sdk/dmg/Applications"
for attempt in 1 2 3; do
    hdiutil create -volname Palace -srcfolder "$sdk/dmg" -fs HFS+ -format UDZO \
        -ov dist/Palace-macOS-ARM64.dmg && break
    [[ $attempt == 3 ]] && exit 1
    sleep 5
done
hdiutil verify dist/Palace-macOS-ARM64.dmg
mkdir "$sdk/mnt"
detach() {
    hdiutil detach "$sdk/mnt" || { sleep 5; hdiutil detach -force "$sdk/mnt"; }
}
hdiutil attach -readonly -nobrowse -mountpoint "$sdk/mnt" dist/Palace-macOS-ARM64.dmg
trap 'detach >/dev/null 2>&1; rm -rf "$sdk"' EXIT
codesign --verify --deep --strict "$sdk/mnt/Palace.app"
if [[ ! -L "$sdk/mnt/Applications" ]]; then
    echo "The DMG has no Applications shortcut" >&2
    exit 1
fi
detach
trap 'rm -rf "$sdk"' EXIT
ditto -x -k dist/Palace-macOS-ARM64.zip "$sdk/test"
python3 - "$sdk/test/Palace.app/Contents/MacOS/Palace" <<'PY'
import subprocess, sys
subprocess.run([sys.argv[1], '--test-updater'], check=True, timeout=30)
PY
