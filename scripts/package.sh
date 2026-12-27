#!/usr/bin/env bash
# Builds every plugin and writes dist/<id>/, dist/<id>-<version>.zip and dist/SHA256SUMS.
# Needs cargo with the wasm32-wasip2 target, and python3 for the ZIPs.
set -euo pipefail
cd "$(dirname "$0")/.."

# Keeps the builder's home folder out of the panic messages in the released files.
RUSTFLAGS="--remap-path-prefix=$HOME=~" \
    cargo build --release --locked --target wasm32-wasip2 --target-dir target/package

rm -rf dist
for dir in plugins/*/; do
    id=$(basename "$dir")
    version=$(sed -n 's/^version = "\(.*\)"$/\1/p' "$dir/plugin.toml")
    mkdir -p "dist/$id"
    cp "$dir/plugin.toml" LICENSE README.md "dist/$id/"
    cp "target/package/wasm32-wasip2/release/$id.wasm" "dist/$id/plugin.wasm"
    [ -d "$dir/i18n" ] && cp -r "$dir/i18n" "dist/$id/"
    (cd "dist/$id" && python3 -m zipfile -c "../$id-$version.zip" ./*)
done
(cd dist && sha256sum ./*.zip | sed 's# \./# #' > SHA256SUMS && cat SHA256SUMS)
