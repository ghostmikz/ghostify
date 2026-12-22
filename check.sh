#!/bin/sh
# Checks formatting, lints and tests. Run it before every commit.
set -e
cd "$(dirname "$0")"
cargo fmt --check
cargo clippy --all-targets ${JOBS:+-j "$JOBS"} -- -D warnings
cargo test ${JOBS:+-j "$JOBS"}
