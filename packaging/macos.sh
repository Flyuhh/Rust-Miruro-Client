#!/usr/bin/env bash
# Builds dist/Miruro.dmg for Apple silicon and Intel Macs. Run on macOS.
set -euo pipefail
cd "$(dirname "$0")/.."
export MACOSX_DEPLOYMENT_TARGET=11.0

version=$(cargo metadata --no-deps --format-version 1 | jq -r '.packages[0].version')
targets=(aarch64-apple-darwin x86_64-apple-darwin)
rustup target add "${targets[@]}"
for target in "${targets[@]}"; do
  cargo build --release --locked --target "$target"
done

rm -rf dist
app=dist/dmg/Miruro.app
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" dist/icon.iconset
lipo -create -output "$app/Contents/MacOS/miruro" \
  target/aarch64-apple-darwin/release/miruro target/x86_64-apple-darwin/release/miruro

for size in 16 32 128 256 512; do
  sips -z $size $size assets/icon-mac.png --out "dist/icon.iconset/icon_${size}x${size}.png" >/dev/null
  double=$((size * 2))
  sips -z $double $double assets/icon-mac.png --out "dist/icon.iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns dist/icon.iconset -o "$app/Contents/Resources/icon.icns"

sed "s/VERSION/$version/" packaging/Info.plist > "$app/Contents/Info.plist"
plutil -lint "$app/Contents/Info.plist"

# An ad-hoc signature costs nothing; Apple silicon refuses to run apps without one.
codesign --force --sign - "$app"
codesign --verify --strict "$app"

ln -s /Applications dist/dmg/Applications
hdiutil create -volname Miruro -srcfolder dist/dmg -ov -format UDZO dist/Miruro.dmg
