#!/bin/bash
# Makes Ghostify.app and a zip of it. Runs on a Mac with an Apple chip.
set -euo pipefail
cd "$(dirname "$0")"
export MACOSX_DEPLOYMENT_TARGET=13.0
cargo build --release
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
OUT=target/mac
APP=$OUT/Ghostify.app
rm -rf "${OUT:?}"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources" "$OUT/Ghostify.iconset"
cp target/release/ghostify "$APP/Contents/MacOS/Ghostify"
cp LICENSE "$APP/Contents/Resources/"
sed "s/VERSION/$VERSION/" assets/macos/Info.plist > "$APP/Contents/Info.plist"
for size in 16 32 128 256 512; do
    sips -z $size $size assets/macos/icon.png --out "$OUT/Ghostify.iconset/icon_${size}x$size.png" > /dev/null
    double=$((size * 2))
    sips -z $double $double assets/macos/icon.png --out "$OUT/Ghostify.iconset/icon_${size}x$size@2x.png" > /dev/null
done
iconutil -c icns "$OUT/Ghostify.iconset" -o "$APP/Contents/Resources/Ghostify.icns"
# Apple chips refuse unsigned programs. This signature names nobody.
codesign --force --sign - "$APP"
codesign --verify --strict "$APP"
ditto -c -k --keepParent "$APP" "$OUT/Ghostify-mac.zip"
echo "$OUT/Ghostify-mac.zip"
