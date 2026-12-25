#!/bin/sh
# Checks formatting, lints, tests and that CHANGELOG.md has this version. Run it before every commit.
set -e
WINDOWS=x86_64-pc-windows-gnu
cd "$(dirname "$0")"
./make-release-notes.sh > /dev/null
cargo fmt --check
cargo clippy --all-targets ${JOBS:+-j "$JOBS"} -- -D warnings
# The Windows half doesn't compile here otherwise, so mistakes in it would go unseen.
if rustup target list --installed | grep -q "^$WINDOWS$"; then
    cargo clippy --all-targets --target "$WINDOWS" ${JOBS:+-j "$JOBS"} -- -D warnings
else
    echo "Windows not checked: rustup target add $WINDOWS (and install gcc-mingw-w64-x86-64)"
fi
cargo test ${JOBS:+-j "$JOBS"}
