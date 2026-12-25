#!/bin/sh
# Prints the text for the release of this version: its part of CHANGELOG.md, and docs/release.md.
set -e
cd "$(dirname "$0")"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
changes=$(awk -v title="## $version" '/^## /{found = $0 == title; next} found' CHANGELOG.md)
if [ -z "$changes" ]; then
    echo "CHANGELOG.md says nothing about $version. Add \"## $version\" and what is new." >&2
    exit 1
fi
printf '%s\n\n' "$changes" | sed '/./,$!d'
cat docs/release.md
