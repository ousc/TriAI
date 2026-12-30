#!/bin/bash
set -eu
o="$1"; shift
mkdir -p "$o"
dep=target/release/deps
for name in "$@"; do
rustc --edition=2021 -C opt-level=1 "tools/alignment/va/$name.rs" -Ldependency=$dep --extern serde_json="$(ls -t "$dep"/libserde_json-*.rlib|head -1)" --extern sha2="$(ls -t "$dep"/libsha2-*.rlib|head -1)" -o "$o/$name"
done
