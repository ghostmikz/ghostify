#!/bin/sh
# Makes Ghostify.exe and Ghostify-Setup.exe, on Linux.
# Needs: sudo apt install gcc-mingw-w64-x86-64 nsis, and rustup target add x86_64-pc-windows-gnu.
set -e
cd "$(dirname "$0")"
target=x86_64-pc-windows-gnu
out="$PWD/target/windows"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
cargo build --release --target "$target" ${JOBS:+-j "$JOBS"}
mkdir -p "$out"
cp "target/$target/release/ghostify.exe" "$out/Ghostify.exe"
makensis -V2 -WX "-DVERSION=$version" "-DOUT=$out" assets/windows/setup.nsi
echo "$out/Ghostify.exe"
echo "$out/Ghostify-Setup.exe"
