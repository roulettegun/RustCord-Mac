#!/bin/sh
# Packs a release build into all universal Linux distribution formats (+ .sha256):
#   - dist/AirCord-<version>-linux-<arch>.tar.gz     (universal, all distros, OTA-capable)
#   - dist/AirCord-<version>-linux-<arch>.AppImage   (universal self-mounting SquashFS disk image)
#   - dist/AirCord-<version>-linux-<arch>.iso        (mountable Linux disk image with AppImage + installer)
#   - dist/aircord-<version>-1-<arch>.pkg.tar.zst    (Arch Linux / Manjaro / EndeavourOS / CachyOS / SteamOS)
#   - dist/aircord_<version>_<amd64|arm64>.deb       (Debian / Ubuntu / Mint / Pop!_OS)
#   - dist/aircord-<version>-1.<arch>.rpm            (Fedora / RHEL / openSUSE / Rocky)
set -eu

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
arch=$(uname -m)
case "$arch" in
    x86_64)  deb_arch="amd64" ;;
    aarch64) deb_arch="arm64" ;;
    *) echo "Unsupported architecture: $arch" >&2; exit 1 ;;
esac

name="AirCord-$version-linux-$arch"
stage="dist/$name"

# 1. Universal .tar.gz (all Linux distros)
rm -rf "$stage"
mkdir -p "$stage"
install -m 755 target/release/rustcord "$stage/rustcord"
install -m 644 apps/rustcord/assets/icon-256.png "$stage/rustcord.png"
install -m 644 packaging/linux/rustcord.desktop "$stage/rustcord.desktop"
install -m 755 packaging/linux/install.sh "$stage/install.sh"
install -m 644 LICENSE "$stage/LICENSE"
install -m 644 THIRD_PARTY_NOTICES.md "$stage/THIRD_PARTY_NOTICES.md"

tar -C dist -czf "dist/$name.tar.gz" "$name"
(cd dist && sha256sum "$name.tar.gz" > "$name.tar.gz.sha256")
rm -rf "$stage"
echo "dist/$name.tar.gz"

# 2. Native .deb (Ubuntu / Debian / Mint / Pop!_OS / Kali)
if command -v dpkg-deb >/dev/null 2>&1; then
    deb_stage="dist/deb-stage"
    deb_file="aircord_${version}_${deb_arch}.deb"
    rm -rf "$deb_stage" "dist/$deb_file" "dist/$deb_file.sha256"
    mkdir -p "$deb_stage/DEBIAN" \
             "$deb_stage/usr/bin" \
             "$deb_stage/usr/share/applications" \
             "$deb_stage/usr/share/icons/hicolor/256x256/apps" \
             "$deb_stage/usr/share/doc/aircord"
    install -m 755 target/release/rustcord "$deb_stage/usr/bin/rustcord"
    ln -s rustcord "$deb_stage/usr/bin/aircord"
    install -m 644 apps/rustcord/assets/icon-256.png "$deb_stage/usr/share/icons/hicolor/256x256/apps/rustcord.png"
    sed 's|^Exec=.*|Exec=/usr/bin/rustcord %u|' packaging/linux/rustcord.desktop > "$deb_stage/usr/share/applications/rustcord.desktop"
    chmod 644 "$deb_stage/usr/share/applications/rustcord.desktop"
    install -m 644 LICENSE "$deb_stage/usr/share/doc/aircord/LICENSE"
    install -m 644 THIRD_PARTY_NOTICES.md "$deb_stage/usr/share/doc/aircord/THIRD_PARTY_NOTICES.md"
    installed_kb=$(du -sk "$deb_stage/usr" | awk '{print $1}')
    cat > "$deb_stage/DEBIAN/control" <<EOF
Package: aircord
Version: ${version}
Section: net
Priority: optional
Architecture: ${deb_arch}
Installed-Size: ${installed_kb}
Maintainer: Revan (roulettegun) <https://github.com/roulettegun/AirCord>
Depends: libgtk-3-0, libwebkit2gtk-4.1-0, libasound2, libdbus-1-3, libgstreamer1.0-0, libgstreamer-plugins-base1.0-0
Recommends: gnome-keyring | kwalletmanager, gstreamer1.0-plugins-good, gstreamer1.0-libav
Homepage: https://roulettegun.github.io/AirCord/
Description: AirCord — As light as air. Native Rust Discord client for Linux
 Native Discord client written in Rust with egui. Zero Electron, zero bundled
 Chromium runtime, native GStreamer media, Ghost Mode, Split-View, and docked
 Inspect Element.
EOF
    dpkg-deb --build --root-owner-group "$deb_stage" "dist/$deb_file" >/dev/null
    (cd dist && sha256sum "$deb_file" > "$deb_file.sha256")
    rm -rf "$deb_stage"
    echo "dist/$deb_file"
fi

# 3. Native .rpm (Fedora / RHEL / openSUSE / Rocky)
if command -v rpmbuild >/dev/null 2>&1; then
    rpm_top="$(pwd)/dist/rpmbuild"
    rpm_file="aircord-${version}-1.${arch}.rpm"
    rm -rf "$rpm_top" "dist/$rpm_file" "dist/$rpm_file.sha256"
    mkdir -p "$rpm_top/BUILD" "$rpm_top/RPMS" "$rpm_top/SOURCES" "$rpm_top/SPECS" "$rpm_top/SRPMS"
    cp target/release/rustcord "$rpm_top/SOURCES/rustcord"
    cp apps/rustcord/assets/icon-256.png "$rpm_top/SOURCES/rustcord.png"
    cp packaging/linux/rustcord.desktop "$rpm_top/SOURCES/rustcord.desktop"
    cp LICENSE "$rpm_top/SOURCES/LICENSE"
    cp THIRD_PARTY_NOTICES.md "$rpm_top/SOURCES/THIRD_PARTY_NOTICES.md"
    cat > "$rpm_top/SPECS/aircord.spec" <<EOF
%define debug_package %{nil}
%define _build_id_links none
Name:           aircord
Version:        ${version}
Release:        1
Summary:        AirCord — As light as air. Native Rust Discord client for Linux
License:        PolyForm-Noncommercial-1.0.0
URL:            https://roulettegun.github.io/AirCord/

%description
Native Discord client written in Rust with egui. Zero Electron, zero bundled
Chromium runtime, native GStreamer media, Ghost Mode, Split-View, and docked
Inspect Element.

%install
mkdir -p %{buildroot}/usr/bin
mkdir -p %{buildroot}/usr/share/applications
mkdir -p %{buildroot}/usr/share/icons/hicolor/256x256/apps
mkdir -p %{buildroot}/usr/share/doc/aircord
install -m 755 %{_sourcedir}/rustcord %{buildroot}/usr/bin/rustcord
ln -s rustcord %{buildroot}/usr/bin/aircord
install -m 644 %{_sourcedir}/rustcord.png %{buildroot}/usr/share/icons/hicolor/256x256/apps/rustcord.png
sed 's|^Exec=.*|Exec=/usr/bin/rustcord %u|' %{_sourcedir}/rustcord.desktop > %{buildroot}/usr/share/applications/rustcord.desktop
chmod 644 %{buildroot}/usr/share/applications/rustcord.desktop
install -m 644 %{_sourcedir}/LICENSE %{buildroot}/usr/share/doc/aircord/LICENSE
install -m 644 %{_sourcedir}/THIRD_PARTY_NOTICES.md %{buildroot}/usr/share/doc/aircord/THIRD_PARTY_NOTICES.md

%files
/usr/bin/rustcord
/usr/bin/aircord
/usr/share/applications/rustcord.desktop
/usr/share/icons/hicolor/256x256/apps/rustcord.png
/usr/share/doc/aircord/LICENSE
/usr/share/doc/aircord/THIRD_PARTY_NOTICES.md
EOF
    rpmbuild --define "_topdir $rpm_top" -bb "$rpm_top/SPECS/aircord.spec" >/dev/null
    built_rpm=$(find "$rpm_top/RPMS" -name '*.rpm' | head -n 1)
    cp "$built_rpm" "dist/$rpm_file"
    (cd dist && sha256sum "$rpm_file" > "$rpm_file.sha256")
    rm -rf "$rpm_top"
    echo "dist/$rpm_file"
fi

# 4. Universal .AppImage (single-file click-to-run on any Linux distro)
if command -v appimagetool >/dev/null 2>&1; then
    appdir="dist/AirCord.AppDir"
    appimage="AirCord-${version}-linux-${arch}.AppImage"
    rm -rf "$appdir" "dist/$appimage" "dist/$appimage.sha256"
    mkdir -p "$appdir/usr/bin" \
             "$appdir/usr/share/applications" \
             "$appdir/usr/share/icons/hicolor/256x256/apps"
    install -m 755 target/release/rustcord "$appdir/usr/bin/rustcord"
    install -m 644 apps/rustcord/assets/icon-256.png "$appdir/rustcord.png"
    install -m 644 apps/rustcord/assets/icon-256.png "$appdir/usr/share/icons/hicolor/256x256/apps/rustcord.png"
    install -m 644 apps/rustcord/assets/icon-256.png "$appdir/.DirIcon"
    install -m 644 packaging/linux/rustcord.desktop "$appdir/rustcord.desktop"
    install -m 644 packaging/linux/rustcord.desktop "$appdir/usr/share/applications/rustcord.desktop"
    cat > "$appdir/AppRun" <<'EOF'
#!/bin/sh
HERE="$(dirname "$(readlink -f "$0")")"
exec "$HERE/usr/bin/rustcord" "$@"
EOF
    chmod 755 "$appdir/AppRun"
    ARCH="$arch" APPIMAGE_EXTRACT_AND_RUN=1 appimagetool --no-appstream "$appdir" "dist/$appimage" >/dev/null
    chmod 755 "dist/$appimage"
    (cd dist && sha256sum "$appimage" > "$appimage.sha256")
    rm -rf "$appdir"
    echo "dist/$appimage"
fi

# 5. Native Arch Linux package (.pkg.tar.zst for pacman -U on Arch/Manjaro/EndeavourOS/CachyOS/SteamOS)
if command -v zstd >/dev/null 2>&1; then
    arch_stage="dist/arch-stage"
    arch_pkg="aircord-${version}-1-${arch}.pkg.tar.zst"
    rm -rf "$arch_stage" "dist/$arch_pkg" "dist/$arch_pkg.sha256"
    mkdir -p "$arch_stage/usr/bin" \
             "$arch_stage/usr/share/applications" \
             "$arch_stage/usr/share/icons/hicolor/256x256/apps" \
             "$arch_stage/usr/share/licenses/aircord" \
             "$arch_stage/usr/share/doc/aircord"
    install -m 755 target/release/rustcord "$arch_stage/usr/bin/rustcord"
    ln -s rustcord "$arch_stage/usr/bin/aircord"
    install -m 644 apps/rustcord/assets/icon-256.png "$arch_stage/usr/share/icons/hicolor/256x256/apps/rustcord.png"
    sed 's|^Exec=.*|Exec=/usr/bin/rustcord %u|' packaging/linux/rustcord.desktop > "$arch_stage/usr/share/applications/rustcord.desktop"
    chmod 644 "$arch_stage/usr/share/applications/rustcord.desktop"
    install -m 644 LICENSE "$arch_stage/usr/share/licenses/aircord/LICENSE"
    install -m 644 THIRD_PARTY_NOTICES.md "$arch_stage/usr/share/doc/aircord/THIRD_PARTY_NOTICES.md"
    installed_bytes=$(du -sb "$arch_stage/usr" | awk '{print $1}')
    builddate=$(date +%s)
    cat > "$arch_stage/.PKGINFO" <<EOF
# Generated by AirCord packaging/linux/package.sh
pkgname = aircord
pkgbase = aircord
pkgver = ${version}-1
pkgdesc = AirCord — As light as air. Native Rust Discord client for Linux
url = https://roulettegun.github.io/AirCord/
builddate = ${builddate}
packager = Revan (roulettegun) <https://github.com/roulettegun/AirCord>
size = ${installed_bytes}
arch = ${arch}
license = custom:PolyForm-Noncommercial-1.0.0
provides = rustcord
conflicts = rustcord
depend = gtk3
depend = webkit2gtk-4.1
depend = alsa-lib
depend = dbus
depend = gstreamer
depend = gst-plugins-base-libs
optdepend = libsecret: store Discord login token in system keyring
optdepend = gst-plugins-good: additional media codec playback
optdepend = gst-libav: H.264 inline video playback
EOF
    tar --format=gnutar --numeric-owner --owner=0 --group=0 -C "$arch_stage" -cf - .PKGINFO usr | zstd -T0 -19 -q -o "dist/$arch_pkg"
    (cd dist && sha256sum "$arch_pkg" > "$arch_pkg.sha256")
    rm -rf "$arch_stage"
    echo "dist/$arch_pkg"
fi

# 6. Mountable Linux Disk Image (.iso — works like macOS .dmg across all Linux distros)
if command -v xorriso >/dev/null 2>&1; then
    iso_stage="dist/iso-stage"
    iso_file="AirCord-${version}-linux-${arch}.iso"
    rm -rf "$iso_stage" "dist/$iso_file" "dist/$iso_file.sha256"
    mkdir -p "$iso_stage"
    install -m 755 target/release/rustcord "$iso_stage/rustcord"
    install -m 644 apps/rustcord/assets/icon-256.png "$iso_stage/rustcord.png"
    install -m 644 packaging/linux/rustcord.desktop "$iso_stage/rustcord.desktop"
    install -m 755 packaging/linux/install.sh "$iso_stage/install.sh"
    install -m 644 packaging/linux/PKGBUILD "$iso_stage/PKGBUILD"
    install -m 644 LICENSE "$iso_stage/LICENSE"
    install -m 644 THIRD_PARTY_NOTICES.md "$iso_stage/THIRD_PARTY_NOTICES.md"
    if [ -f "dist/AirCord-${version}-linux-${arch}.AppImage" ]; then
        cp "dist/AirCord-${version}-linux-${arch}.AppImage" "$iso_stage/AirCord.AppImage"
        chmod 755 "$iso_stage/AirCord.AppImage"
    fi
    if [ -f "dist/aircord-${version}-1-${arch}.pkg.tar.zst" ]; then
        cp "dist/aircord-${version}-1-${arch}.pkg.tar.zst" "$iso_stage/"
    fi
    cat > "$iso_stage/README.txt" <<EOF
AirCord ${version} — Linux Disk Image (${arch})
As light as air.

Option 1 — Instant Run (Any Distro):
  Double-click or run: ./AirCord.AppImage

Option 2 — Install to ~/.local/bin + App Menu + Auto-Updates (Any Distro):
  ./install.sh

Option 3 — Arch Linux / Manjaro / EndeavourOS / CachyOS / SteamOS:
  sudo pacman -U ./aircord-${version}-1-${arch}.pkg.tar.zst

Homepage: https://roulettegun.github.io/AirCord/
Releases: https://github.com/roulettegun/AirCord/releases
EOF
    xorriso -as mkisofs -R -J -V "AIRCORD_${version}" -o "dist/$iso_file" "$iso_stage" >/dev/null 2>&1
    (cd dist && sha256sum "$iso_file" > "$iso_file.sha256")
    rm -rf "$iso_stage"
    echo "dist/$iso_file"
fi
