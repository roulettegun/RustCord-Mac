#!/bin/sh
# Makes dist/AirCord-<version>-macos-universal.dmg (AirCord.app for Apple
# Silicon and Intel Macs, next to a link to Applications) and its .sha256,
# or when LOCAL_ARCH_ONLY=1 (or the x86_64 binary is missing) packages the
# native single-arch dist/AirCord.app and dist/AirCord-<version>-<arch>.zip.
#
# Run on a Mac from the repository root, after
#   cargo build --release -p rustcord -p nowplaying-mac-helper --target aarch64-apple-darwin
#   cargo build --release -p rustcord -p nowplaying-mac-helper --target x86_64-apple-darwin
# or for a local native build:
#   LOCAL_ARCH_ONLY=1 packaging/macos/package.sh
# or give the two programs: package.sh <arm64 rustcord> <x86_64 rustcord>. The
# Now Playing helper (libnowplaying_mac_helper.dylib) is taken from next to each.
set -eu

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
arm=${1:-target/aarch64-apple-darwin/release/rustcord}
intel=${2:-target/x86_64-apple-darwin/release/rustcord}
helper=libnowplaying_mac_helper.dylib
stage="dist/macos"
app="$stage/AirCord.app"

default_identity="059FD44C83B178C95D47C7878EFCE30E0F7EDB12"
if [ -n "${SIGN_IDENTITY+x}" ]; then
    identity="$SIGN_IDENTITY"
elif security find-identity -v -p codesigning 2>/dev/null | grep -q "$default_identity"; then
    identity="$default_identity"
else
    identity="-"
fi

local_only=0
if [ "${LOCAL_ARCH_ONLY:-0}" = "1" ] || [ ! -f "$intel" ]; then
    local_only=1
fi

rm -rf "$stage"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Frameworks" "$app/Contents/Resources"

if [ "$local_only" = "1" ]; then
    arch=$(uname -m)
    if [ -n "${1:-}" ] && [ -f "$1" ]; then
        native="$1"
    elif [ "$arch" = "arm64" ] && [ -f "$arm" ]; then
        native="$arm"
    elif [ "$arch" = "x86_64" ] && [ -f "$intel" ]; then
        native="$intel"
    else
        native="target/release/rustcord"
    fi
    if [ ! -f "$native" ]; then
        echo "Missing rustcord binary at $native" >&2
        exit 1
    fi
    cp "$native" "$app/Contents/MacOS/rustcord"
    chmod 755 "$app/Contents/MacOS/rustcord"
    native_helper="$(dirname "$native")/$helper"
    if [ -f "$native_helper" ]; then
        cp "$native_helper" "$app/Contents/Frameworks/$helper"
        chmod 755 "$app/Contents/Frameworks/$helper"
    fi
else
    if [ ! -f "$arm" ]; then
        echo "Missing arm64 rustcord binary at $arm" >&2
        exit 1
    fi
    lipo -create -output "$app/Contents/MacOS/rustcord" "$arm" "$intel"
    chmod 755 "$app/Contents/MacOS/rustcord"
    # What reads macOS's Now Playing for AirCord: Apple's /usr/bin/perl loads it
    # (see crates/nowplaying-mac-helper).
    arm_helper="$(dirname "$arm")/$helper"
    intel_helper="$(dirname "$intel")/$helper"
    if [ -f "$arm_helper" ] && [ -f "$intel_helper" ]; then
        lipo -create -output "$app/Contents/Frameworks/$helper" "$arm_helper" "$intel_helper"
        chmod 755 "$app/Contents/Frameworks/$helper"
    fi
fi

sed "s/@VERSION@/$version/g" packaging/macos/Info.plist > "$app/Contents/Info.plist"
cp LICENSE THIRD_PARTY_NOTICES.md "$app/Contents/Resources/"

if [ -f packaging/macos/AirCord.icns ]; then
    cp packaging/macos/AirCord.icns "$app/Contents/Resources/AirCord.icns"
else
    icon_src="branding/aircord/aircord-icon-ember.svg.png"
    [ -f "$icon_src" ] || icon_src="apps/rustcord/assets/icon-256.png"
    iconset="$stage/AirCord.iconset"
    mkdir -p "$iconset"
    for size in 16 32 128 256 512; do
        sips -z "$size" "$size" "$icon_src" --out "$iconset/icon_${size}x${size}.png" >/dev/null
        sips -z "$((size * 2))" "$((size * 2))" "$icon_src" --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
    done
    iconutil -c icns "$iconset" -o "$app/Contents/Resources/AirCord.icns"
    rm -rf "$iconset"
fi

# Sign nested frameworks before the outer .app bundle.
if [ -f "$app/Contents/Frameworks/$helper" ]; then
    codesign --force --sign "$identity" "$app/Contents/Frameworks/$helper"
fi
codesign --force --deep --sign "$identity" "$app"
codesign --verify --deep --strict "$app"

if [ "$local_only" = "1" ]; then
    arch=$(uname -m)
    zip_name="AirCord-$version-$arch.zip"
    rm -rf "dist/AirCord.app" "dist/$zip_name" "dist/$zip_name.sha256"
    ditto "$app" "dist/AirCord.app"
    codesign --verify --deep --strict "dist/AirCord.app"
    (cd dist && ditto -c -k --sequesterRsrc --keepParent "AirCord.app" "$zip_name" && shasum -a 256 "$zip_name" > "$zip_name.sha256")
    rm -rf "$stage"
    echo "dist/AirCord.app"
    echo "dist/$zip_name"
else
    name="AirCord-$version-macos-universal"
    ln -s /Applications "$stage/Applications"
    rm -f "dist/$name.dmg"
    # hdiutil now and then finds the disk image busy on GitHub's Macs: try again.
    for attempt in 1 2 3; do
        hdiutil create -volname AirCord -srcfolder "$stage" -fs HFS+ -format UDZO "dist/$name.dmg" >/dev/null && break
        echo "hdiutil failed (attempt $attempt), trying again"
        sleep 10
    done
    [ -f "dist/$name.dmg" ]
    (cd dist && shasum -a 256 "$name.dmg" > "$name.dmg.sha256")
    rm -rf "$stage"
    echo "dist/$name.dmg"
fi
