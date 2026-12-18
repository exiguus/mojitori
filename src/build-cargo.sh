#!/bin/sh
set -eu

cargo="$1"
manifest="$2"
target_dir="$3"
profile="$4"
output="$5"

"$cargo" build \
    --locked \
    --manifest-path "$manifest" \
    --target-dir "$target_dir" \
    --"$profile"
cp "$target_dir/$profile/mojitori" "$output"
