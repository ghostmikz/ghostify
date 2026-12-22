#!/bin/sh
# Builds Ghostly and adds it to your apps. "./install.sh remove" takes it out again.
set -e
cd "$(dirname "$0")"
bin="$HOME/.local/bin/ghostly"
app="$HOME/.local/share/applications/dev.ghostmikz.Ghostly.desktop"
icon="$HOME/.local/share/icons/hicolor/scalable/apps/dev.ghostmikz.Ghostly.svg"
if [ "$1" = remove ]; then
    rm -f "$bin" "$app" "$icon"
    echo "Removed. Settings are still in ~/.config/ghostly-desktop."
    exit
fi
cargo build --release ${JOBS:+-j "$JOBS"}
install -Dm755 target/release/ghostly "$bin"
install -Dm644 assets/ghostly.svg "$icon"
install -d "$(dirname "$app")"
sed "s|^Exec=.*|Exec=$bin|" dev.ghostmikz.Ghostly.desktop > "$app"
echo "Installed. Open Ghostly from your apps."
