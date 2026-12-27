#!/bin/sh
# Makes the PKGBUILD for Arch. It downloads the released .deb, so run this with the very file that is
# released, which ./make-linux-deb.sh makes.
set -e
cd "$(dirname "$0")"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
out="$PWD/target/linux"
checksum=$(sha256sum "$out/ghostify_${version}_amd64.deb" | cut -d' ' -f1)
cat > "$out/PKGBUILD" <<END
# Maintainer: ghostmikz <ghostmikz@users.noreply.github.com>
pkgname=ghostify-bin
pkgver=$version
pkgrel=1
pkgdesc='Calm Spotify player with lyrics, a visualizer and a mini player (needs Spotify Premium)'
arch=('x86_64')
url='https://github.com/ghostmikz/ghostify'
license=('GPL-3.0-or-later' 'OFL-1.1')
# Most of these are only opened while the program runs. Spotify's player, which is downloaded later,
# needs libpulse and libatomic, a part of gcc-libs.
depends=('dbus' 'fontconfig' 'gcc-libs' 'glibc' 'hicolor-icon-theme' 'libglvnd' 'libpulse' 'libx11'
         'libxcursor' 'libxi' 'libxkbcommon' 'libxkbcommon-x11' 'wayland' 'xdg-utils')
optdepends=('pipewire-pulse: sound through PipeWire'
            'pipewire-audio: visualizer'
            'xdg-desktop-portal: follow the light or dark style of the desktop'
            'gnome-keyring: keep you signed in'
            'kwallet: keep you signed in on KDE')
provides=('ghostify')
conflicts=('ghostify')
# The program is finished already, so makepkg shouldn't change it.
options=('!strip' '!debug')
source=("\$url/releases/download/v\$pkgver/ghostify_\${pkgver}_amd64.deb")
noextract=("\${source[0]##*/}")
sha256sums=('$checksum')

package() {
    bsdtar -xOf "\${source[0]##*/}" 'data.tar.*' | bsdtar -xf - -C "\$pkgdir"
    # It names paths that only Debian has.
    rm -r "\$pkgdir/usr/share/doc"
}
END
echo "$out/PKGBUILD"
