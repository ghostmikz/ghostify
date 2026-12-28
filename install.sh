#!/bin/sh
# Builds Ghostify and adds it to your apps. "./install.sh remove" takes it out again.
set -e
cd "$(dirname "$0")"
bin="$HOME/.local/bin/ghostify"
app="$HOME/.local/share/applications/dev.ghostmikz.Ghostify.desktop"
login="$HOME/.config/autostart/dev.ghostmikz.Ghostify.desktop"
icon="$HOME/.local/share/icons/hicolor/scalable/apps/dev.ghostmikz.Ghostify.svg"
if [ "$1" = remove ]; then
    rm -f "$bin" "$app" "$icon" "$login"
    echo "Removed. Settings are still in ~/.config/ghostify."
    exit
fi
cargo build --release ${JOBS:+-j "$JOBS"}
install -Dm755 target/release/ghostify "$bin"
# The dark-background logo with empty space around it, so it is as big as other app icons.
install -Dm644 assets/icons/launcher.svg "$icon"
install -d "$(dirname "$app")"
sed "s|^Exec=.*|Exec=$bin|" dev.ghostmikz.Ghostify.desktop > "$app"
echo "Installed. Open Ghostify from your apps."
