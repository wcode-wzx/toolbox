#!/bin/bash
# Test with a unique named pasteboard, a temporary key, two versions and an isolated HOME.
set -euo pipefail
cd "$(dirname "$0")/.."
. ./env.sh
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target}"
mkdir -p "$CARGO_TARGET_DIR"
clang -fobjc-arc -framework AppKit plugins/clipboard/tests/pasteboard.m -o "$CARGO_TARGET_DIR/test-pasteboard"
"$CARGO_TARGET_DIR/test-pasteboard"
cargo test --locked -p plugin-clipboard
scripts/package-clipboard.py --test
cargo build --locked -p toolbox-desktop --example smoke --features custom-protocol
export TOOLBOX_TEST_CLIPBOARD="$(cat "$CARGO_TARGET_DIR/clipboard-fixture")"
unset TOOLBOX_TEST_SOURCE TOOLBOX_TEST_UPDATES TOOLBOX_SIGNING_KEY_PATH
"$CARGO_TARGET_DIR/debug/examples/smoke"
