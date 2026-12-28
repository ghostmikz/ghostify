#!/bin/sh
# Makes a package for Debian, Ubuntu and Mint.
set -e
cd "$(dirname "$0")"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
out="$PWD/target/linux"
root="$out/root"
cargo build --release ${JOBS:+-j "$JOBS"}
rm -rf "$root"
install -Dm755 target/release/ghostify "$root/usr/bin/ghostify"
install -Dm644 dev.ghostmikz.Ghostify.desktop -t "$root/usr/share/applications"
# The dark-background logo with empty space around it, so it is as big as other app icons.
install -Dm644 assets/icons/launcher.svg \
    "$root/usr/share/icons/hicolor/scalable/apps/dev.ghostmikz.Ghostify.svg"
install -d "$root/usr/share/doc/ghostify" "$root/DEBIAN"
cat > "$root/usr/share/doc/ghostify/copyright" <<END
Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/
Upstream-Name: Ghostify
Source: https://github.com/ghostmikz/ghostify

Files: *
Copyright: ghostmikz
License: GPL-3.0-or-later
 The full text is in /usr/share/common-licenses/GPL-3.

Files: the Inter font inside the program
Copyright: The Inter Project Authors (https://github.com/rsms/inter)
License: OFL-1.1
 The full text is at https://openfontlicense.org.
END
chmod 644 "$root/usr/share/doc/ghostify/copyright"

# The oldest glibc that has everything the program asks for.
glibc=$(objdump -T target/release/ghostify | grep -o 'GLIBC_[0-9.]*' | sort -Vu | tail -1)
# Most of these are only opened while the program runs, so no tool finds them. Spotify's player,
# which is downloaded later, needs libatomic1 and libpulse0.
depends="libc6 (>= ${glibc#GLIBC_}), libgcc-s1, libegl1, libgl1, libwayland-client0,
 libwayland-egl1, libxkbcommon0, libxkbcommon-x11-0, libx11-6, libx11-xcb1, libxcursor1, libxi6,
 libfontconfig1, libdbus-1-3, xdg-utils, libatomic1, libpulse0"
cat > "$root/DEBIAN/control" <<END
Package: ghostify
Version: $version
Architecture: amd64
Maintainer: ghostmikz <ghostmikz@users.noreply.github.com>
Installed-Size: $(du -sk "$root/usr" | cut -f1)
Depends: $depends
Recommends: pipewire-pulse, pipewire-bin, xdg-desktop-portal, gnome-keyring | kwalletmanager
Section: sound
Priority: optional
Homepage: https://github.com/ghostmikz/ghostify
Description: calm Spotify player
 Plays your Spotify music, with lyrics that follow the song, a visualizer and a
 mini player, in colours taken from the album.
 .
 It needs Spotify Premium.
END
package="$out/ghostify_${version}_amd64.deb"
dpkg-deb --root-owner-group --build "$root" "$package" > /dev/null
rm -r "$root"
echo "$package"
