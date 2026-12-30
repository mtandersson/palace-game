#!/bin/bash
# Builds Palace.app for Apple silicon on Linux, without a Mac or Apple's SDK.
# Zig supplies the C headers, stubs.py stands in for the system libraries, and
# rcodesign makes the same ad hoc signature as codesign. Needs xorriso.
set -euo pipefail
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
fetch() {
    curl -fsSL --retry 3 "$1" -o "$work/download"
    echo "$2  $work/download" | sha256sum -c -
}
fetch https://github.com/sparkle-project/Sparkle/releases/download/2.11.0/Sparkle-2.11.0.tar.xz \
    34940e60a4f8a0b1c3bcbb8a6ecc15a0708b55d0b667e9a3bfc732df354bb89e
mkdir "$work/sparkle"
tar xJf "$work/download" -C "$work/sparkle"
fetch https://github.com/indygreg/apple-platform-rs/releases/download/apple-codesign%2F0.29.0/apple-codesign-0.29.0-x86_64-unknown-linux-musl.tar.gz \
    dbe85cedd8ee4217b64e9a0e4c2aef92ab8bcaaa41f20bde99781ff02e600002
tar xzf "$work/download" -C "$work" --strip-components=1
python3 -m venv "$work/zig"
"$work/zig/bin/pip" install --quiet --only-binary :all: --require-hashes -r packaging/macos/requirements.txt
export PATH="$work/zig/bin:$PATH"

sdk="$work/sdk"
python3 packaging/macos/stubs.py "$sdk"
cp -R "$work/sparkle/Sparkle.framework" "$sdk/System/Library/Frameworks/"
zig=$("$work/zig/bin/python" -c 'import pathlib, ziglang; print(pathlib.Path(ziglang.__file__).parent)')
for name in System c m; do
    cp "$zig/lib/libc/darwin/libSystem.tbd" "$sdk/usr/lib/lib$name.tbd"
done

export MACOSX_DEPLOYMENT_TARGET=12.0 SDKROOT="$sdk"
rustup target add aarch64-apple-darwin
# The SDK version tells macOS which behaviour the app was made for.
sdk_version=$(python3 -c 'import json, sys; print(json.load(open(sys.argv[1]))["Version"])' "$sdk/SDKSettings.json")
flags=(--cfg palace_sparkle -C linker-flavor=ld64.lld)
for arg in -framework Sparkle -rpath @executable_path/../Frameworks \
    -platform_version macos "$MACOSX_DEPLOYMENT_TARGET" "$sdk_version"; do
    flags+=(-C "link-arg=$arg")
done
CARGO_TARGET_AARCH64_APPLE_DARWIN_RUSTFLAGS="${flags[*]}" cargo zigbuild --locked --release --bin palace \
    --target aarch64-apple-darwin --config 'target.aarch64-apple-darwin.linker="rust-lld"'

app="$work/dmg/Palace.app"
contents="$app/Contents"
mkdir -p "$contents"/{MacOS,Frameworks,Resources/fonts} dist
cp -R "$work/sparkle/Sparkle.framework" "$contents/Frameworks/"
cp "${CARGO_TARGET_DIR:-target}/aarch64-apple-darwin/release/palace" "$contents/MacOS/Palace"
cp LICENSE packaging/macos/Palace.icns "$contents/Resources/"
cp "$work/sparkle/LICENSE" "$contents/Resources/Sparkle-LICENSE"
cp assets/fonts/{LICENSE.txt,README.md} "$contents/Resources/fonts/"
python3 packaging/macos/plist.py "$contents/Info.plist"
# Sparkle keeps its own signature, as with codesign without --deep.
"$work/rcodesign" sign --exclude '**' "$app"

out="$PWD/dist"
rm -f "$out"/Palace-macOS-ARM64.{zip,dmg}
(cd "$work/dmg" && zip -qry "$out/Palace-macOS-ARM64.zip" Palace.app)
# The DMG is for first installs; Sparkle keeps updating from the signed ZIP.
ln -s /Applications "$work/dmg/Applications"
xorrisofs -quiet -D -l -R -uid 0 -gid 0 -no-pad -hfsplus -V Palace \
    -o "$out/Palace-macOS-ARM64.dmg" "$work/dmg"
# xorriso gives each file the type and creator "????". codesign rejects files
# that have either, so clear them; the count shows that nothing else matched.
python3 - "$out/Palace-macOS-ARM64.dmg" "$(find "$work/dmg" -type f | wc -l)" <<'PY'
import pathlib, sys
dmg, files = pathlib.Path(sys.argv[1]), int(sys.argv[2])
image = dmg.read_bytes()
unset = b'?' * 8 + bytes(24)
if image.count(unset) != files:
    sys.exit(f'Expected {files} file types in the DMG, found {image.count(unset)}')
dmg.write_bytes(image.replace(unset, bytes(32)))
PY
