#!/bin/bash
set -euo pipefail
exe=$1
out=$2
here=$(cd "$(dirname "$0")" && pwd)
app="$out/GigaLite.app/Contents"
version=$(grep -m1 '^version' "$here/../Cargo.toml" | cut -d'"' -f2)
mkdir -p "$app/MacOS" "$app/Resources"
cp "$exe" "$app/MacOS/gigalite"
set_dir=$(mktemp -d)/icone.iconset
mkdir -p "$set_dir"
for n in 16 32 128 256; do
  sips -z $n $n "$here/icone.png" --out "$set_dir/icon_${n}x${n}.png" >/dev/null
  sips -z $((n * 2)) $((n * 2)) "$here/icone.png" --out "$set_dir/icon_${n}x${n}@2x.png" >/dev/null
done
iconutil -c icns "$set_dir" -o "$app/Resources/icone.icns"
cat > "$app/Info.plist" <<P
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>GigaLite</string>
<key>CFBundleIdentifier</key><string>local.gigalite</string>
<key>CFBundleExecutable</key><string>gigalite</string>
<key>CFBundleIconFile</key><string>icone</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>$version</string>
<key>CFBundleVersion</key><string>$version</string>
<key>LSMinimumSystemVersion</key><string>11.0</string>
<key>NSHighResolutionCapable</key><true/>
</dict></plist>
P
codesign --force --deep --sign - "$out/GigaLite.app"
hdiutil create -volname GigaLite -srcfolder "$out/GigaLite.app" -ov -format UDZO "$out/GigaLite.dmg"
