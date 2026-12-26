#!/bin/sh
# Builds a styled, Retina-background macOS drag-to-Applications DMG from dist/AirCord.app:
#   dist/AirCord-<version>-arm64.dmg (+ .sha256)
set -eu

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
arch=$(uname -m)
src_app="${1:-dist/AirCord.app}"
bg_img="packaging/macos/dmg-background.tiff"
vol_name="AirCord"
tmp_stage="dist/dmg-stage"
rw_dmg="dist/AirCord-rw.dmg"
out_dmg="dist/AirCord-${version}-${arch}.dmg"

if [ ! -d "$src_app" ]; then
    echo "Missing app bundle at $src_app" >&2
    exit 1
fi
if [ ! -f "$bg_img" ]; then
    echo "Missing DMG background at $bg_img" >&2
    exit 1
fi

rm -rf "$tmp_stage" "$rw_dmg" "$out_dmg" "${out_dmg}.sha256"
mkdir -p "$tmp_stage/.background"
ditto "$src_app" "$tmp_stage/AirCord.app"
ln -s /Applications "$tmp_stage/Applications"
cp "$bg_img" "$tmp_stage/.background/background.tiff"
if [ -f "packaging/macos/AirCord.icns" ]; then
    cp "packaging/macos/AirCord.icns" "$tmp_stage/.VolumeIcon.icns"
fi

# Create read-write HFS+ DMG with plenty of headroom for .DS_Store & icon layout
hdiutil create -volname "$vol_name" -srcfolder "$tmp_stage" -fs HFS+ -fsargs "-c c=64,a=16,e=16" -format UDRW -size 140m "$rw_dmg" >/dev/null
rm -rf "$tmp_stage"

# Mount read-write volume and apply exact Finder window geometry & icon coordinates
attach_out=$(hdiutil attach -readwrite -noverify -noautoopen "$rw_dmg")
dev=$(printf "%s\n" "$attach_out" | awk '/\/Volumes\// {print $1; exit}')
mnt=$(printf "%s\n" "$attach_out" | awk -F'\t' '/\/Volumes\// {print $3; exit}')
echo "Mounted $dev at $mnt"

# Mark custom volume icon flag if SetFile is present
if command -v SetFile >/dev/null 2>&1; then
    SetFile -a C "$mnt" || true
    SetFile -a V "$mnt/.background" || true
    SetFile -a V "$mnt/.VolumeIcon.icns" || true
fi

# Configure Finder window (660x440 content area; add 28px titlebar = 468px total height)
osascript <<EOF
tell application "Finder"
    tell disk "$vol_name"
        open
        set current view of container window to icon view
        set toolbar visible of container window to false
        set statusbar visible of container window to false
        set the bounds of container window to {200, 140, 860, 608}
        set viewOptions to the icon view options of container window
        set arrangement of viewOptions to not arranged
        set icon size of viewOptions to 108
        set text size of viewOptions to 13
        set background picture of viewOptions to file ".background:background.tiff"
        set position of item "AirCord.app" of container window to {176, 214}
        set position of item "Applications" of container window to {484, 214}
        update without registering applications
        delay 2
        close
    end tell
end tell
EOF

sync
sleep 1
hdiutil detach "$dev" -quiet || hdiutil detach "$dev" -force -quiet

# Compress to final read-only UDZO DMG + SHA-256
hdiutil convert "$rw_dmg" -format UDZO -imagekey zlib-level=9 -o "$out_dmg" >/dev/null
rm -f "$rw_dmg"

(cd dist && shasum -a 256 "$(basename "$out_dmg")" > "$(basename "$out_dmg").sha256")
ls -lh "$out_dmg" "${out_dmg}.sha256"
