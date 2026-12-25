#!/bin/bash
# Regenerate the checked-in app icons from the SVG master.
# Run in a shell with librsvg, ImageMagick and libicns:
#   nix shell nixpkgs#librsvg nixpkgs#imagemagick nixpkgs#libicns -c bash packaging/icons.sh
set -euo pipefail
svg=packaging/io.github.mtandersson.Palace.svg
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

# Game window icon (title bar, taskbar, Dock while running).
for size in 16 32 64 192 512; do
    rsvg-convert -w "$size" -h "$size" "$svg" -o "assets/icon/icon-$size.png"
done

# Home screen icons for phones: opaque, square and safe to mask.
square=packaging/io.github.mtandersson.Palace-square.svg
rsvg-convert -w 180 -h 180 "$square" -o assets/icon/apple-touch-icon.png
rsvg-convert -w 512 -h 512 "$square" -o assets/icon/icon-maskable-512.png

# Windows executable icon.
for size in 16 24 32 48 64 128 256; do
    rsvg-convert -w "$size" -h "$size" "$svg" -o "$tmp/win-$size.png"
done
magick "$tmp"/win-{16,24,32,48,64,128,256}.png packaging/windows/palace.ico

# macOS app icon, following Apple's macOS icon grid: the rounded square
# fills 824 of a 1024 canvas, centred, with the template's soft shadow
# underneath. Smaller sizes are scaled down from that master.
# The SVG square spans 120 of its 128 units, so render at 824 * 128 / 120.
rsvg-convert -w 879 -h 879 "$svg" -o "$tmp/art.png"
magick "$tmp/art.png" -background none -gravity center -extent 1024x1024 "$tmp/body.png"
magick -size 1024x1024 xc:none \
    \( "$tmp/body.png" -background black -shadow 30x14+0+12 \) \
    "$tmp/body.png" -background none -layers flatten "$tmp/mac-1024.png"
for size in 16 32 128 256 512; do
    magick "$tmp/mac-1024.png" -filter Lanczos -resize "${size}x${size}" "$tmp/mac-$size.png"
done
png2icns packaging/macos/Palace.icns "$tmp"/mac-{16,32,128,256,512,1024}.png
