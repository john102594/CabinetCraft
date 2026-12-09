#!/usr/bin/env bash
# Builds "CabinetCraft.app" (the program, Info.plist, icon) in DIR. macOS only: needs sips, iconutil, codesign.
# Usage: scripts/macos-app.sh path/to/cabinetcraft VERSION DIR
set -euo pipefail
bin=$1 version=$2 dir=$3
app="$dir/CabinetCraft.app"
icon="$(dirname "$0")/../apps/gui/assets/icon.png"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$bin" "$app/Contents/MacOS/cabinetcraft"
# The PNG render helper is launched by the app and must live beside it.
helper="$(dirname "$bin")/cabinetcraft-render"
[ -f "$helper" ] && cp "$helper" "$app/Contents/MacOS/cabinetcraft-render"

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
set_dir=$tmp/AppIcon.iconset
mkdir "$set_dir"
for s in 16 32 128 256 512; do
  sips -z $s $s "$icon" --out "$set_dir/icon_${s}x${s}.png" >/dev/null
  sips -z $((s * 2)) $((s * 2)) "$icon" --out "$set_dir/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns "$set_dir" -o "$app/Contents/Resources/AppIcon.icns"

cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>CabinetCraft</string>
  <key>CFBundleDisplayName</key><string>CabinetCraft</string>
  <key>CFBundleIdentifier</key><string>io.github.john102594.cabinetcraft</string>
  <key>CFBundleExecutable</key><string>cabinetcraft</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST

# Ad-hoc signature: not a Developer ID, but Apple Silicon refuses to start a bundle without any signature.
# The render helper is nested code: sign it first, or codesign fails on Intel with "code object is not signed at all".
if [ -f "$app/Contents/MacOS/cabinetcraft-render" ]; then
  codesign --force --sign - "$app/Contents/MacOS/cabinetcraft-render"
fi
codesign --force --sign - "$app"
