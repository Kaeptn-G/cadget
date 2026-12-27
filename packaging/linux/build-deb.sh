#!/bin/sh
# Makes cadget-amd64.deb and cadget-arm64.deb from the Linux archives of a
# release, which dist has put into target/distrib, and a .sha256 file for each.
# Nothing is compiled here.
set -eu
cd "$(dirname "$0")/../.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

for pair in amd64:x86_64 arm64:aarch64; do
    arch=${pair%%:*}
    name=cadget-app-${pair#*:}-unknown-linux-gnu
    root=$work/$arch
    mkdir -p "$work/$name" "$root/DEBIAN"
    tar -xJf "target/distrib/$name.tar.xz" -C "$work/$name" --strip-components=1

    install -Dm755 "$work/$name/cadget" "$root/usr/bin/cadget"
    install -Dm644 packaging/linux/cadget.desktop "$root/usr/share/applications/cadget.desktop"
    install -Dm644 packaging/linux/cadget.xml "$root/usr/share/mime/packages/cadget.xml"
    icons=$root/usr/share/icons/hicolor
    install -Dm644 crates/cadget-app/assets/cadget.svg "$icons/scalable/apps/cadget.svg"
    install -Dm644 crates/cadget-app/assets/cadget.png "$icons/256x256/apps/cadget.png"
    doc=$root/usr/share/doc/cadget
    mkdir -p "$doc"
    {
        cat NOTICE
        echo
        echo "License: Apache-2.0, see /usr/share/common-licenses/Apache-2.0"
        echo
        cat crates/cadget-app/assets/licenses.txt
    } >"$doc/copyright"
    chmod 644 "$doc/copyright"

    # Most libraries are loaded when the window opens, so no tool finds them.
    cat >"$root/DEBIAN/control" <<CONTROL
Package: cadget
Version: $version
Architecture: $arch
Maintainer: Kaeptn-G <68873358+Kaeptn-G@users.noreply.github.com>
Installed-Size: $(du -sk "$root/usr" | cut -f1)
Depends: libc6 (>= 2.35), libgcc-s1, libxkbcommon0, libxkbcommon-x11-0, libwayland-client0, libwayland-egl1, libwayland-cursor0, libx11-6, libx11-xcb1, libxcursor1, libxi6, libegl1, libdbus-1-3
Recommends: libvulkan1, mesa-vulkan-drivers, xdg-desktop-portal
Section: graphics
Priority: optional
Homepage: https://github.com/Kaeptn-G/cadget
Description: CAD for 3D printing
 Draw flat shapes, type their sizes and pull them into solids, exact to
 0.01 mm. Reads STL, writes 3MF and STL files. AI agents can use it over MCP.
CONTROL
    find "$root" -type d -exec chmod 755 {} +
    dpkg-deb --root-owner-group -Zxz --build "$root" "cadget-$arch.deb"
    sha256sum --binary "cadget-$arch.deb" >"cadget-$arch.deb.sha256"
done
