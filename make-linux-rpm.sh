#!/bin/sh
# Makes a package for Fedora, with the program from the .deb. Run ./make-linux-deb.sh first.
set -e
cd "$(dirname "$0")"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
out="$PWD/target/linux"
deb="$out/ghostify_${version}_amd64.deb"
work="$out/rpm"
rm -rf "$work"
mkdir -p "$work"
dpkg-deb -x "$deb" "$work/files"
# It names paths that only Debian has. The license itself goes in instead.
rm -r "$work/files/usr/share/doc"
install -Dm644 LICENSE -t "$work/files/usr/share/licenses/ghostify"

# rpmbuild finds the C library by itself. The others are only opened while the program runs. Spotify's
# player, which is downloaded later, needs libatomic and libpulse.
requires=
for library in libEGL.so.1 libGL.so.1 libwayland-client.so.0 libwayland-egl.so.1 libxkbcommon.so.0 \
    libxkbcommon-x11.so.0 libX11.so.6 libX11-xcb.so.1 libXcursor.so.1 libXi.so.6 \
    libfontconfig.so.1 libdbus-1.so.3 libatomic.so.1 libpulse.so.0; do
    requires="${requires}Requires: $library()(64bit)
"
done
cat > "$work/ghostify.spec" <<END
# The program is finished already, so rpmbuild shouldn't change it.
%global debug_package %{nil}
%global __os_install_post %{nil}
%global _build_id_links none

Name: ghostify
Version: $version
Release: 1
Summary: Calm Spotify player
License: GPL-3.0-or-later AND OFL-1.1
URL: https://github.com/ghostmikz/ghostify
${requires}Requires: hicolor-icon-theme
Requires: xdg-utils
Recommends: pipewire-pulseaudio
Recommends: pipewire-utils
Recommends: xdg-desktop-portal
Recommends: (gnome-keyring or kf6-kwallet)

%description
Plays your Spotify music, with lyrics that follow the song, a visualizer and a
mini player, in colours taken from the album.

It needs Spotify Premium.

%install
cp -a "$work/files/." "%{buildroot}"

%files
/usr/bin/ghostify
/usr/share/applications/dev.ghostmikz.Ghostify.desktop
/usr/share/icons/hicolor/scalable/apps/dev.ghostmikz.Ghostify.svg
%dir /usr/share/licenses/ghostify
%license /usr/share/licenses/ghostify/LICENSE
END
rpmbuild -bb --quiet --target x86_64-linux --define "_topdir $work/build" \
    --define "_rpmdir $out" --define "_rpmfilename ghostify-%{version}.x86_64.rpm" \
    "$work/ghostify.spec"
rm -r "$work"
echo "$out/ghostify-$version.x86_64.rpm"
