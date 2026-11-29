#!/bin/sh
# Build the Rust binary into Meson's expected output path.
set -eu

manifest="$1"
target_dir="$2"
output="$3"

CARGO_TARGET_DIR="$target_dir" cargo build --release --manifest-path "$manifest"
cp "$target_dir/release/gextension-manager" "$output"
