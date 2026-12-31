#!/usr/bin/env bash
# Rebuild the static files. No server, npm or C compiler needed to build.
set -euo pipefail
cd "$(dirname "$0")"
if [[ "$(wasm-bindgen --version)" != "wasm-bindgen 0.2.114" ]]; then
    echo 'Install the matching CLI with cargo install wasm-bindgen-cli --version 0.2.114 --locked' >&2
    exit 1
fi
cargo build --locked --release --target wasm32-unknown-unknown -p fbx-browser
target=$(cargo metadata --locked --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')
mkdir -p site
# Keep the release download small. Leave debug names in the Cargo output.
wasm-bindgen --target web --no-typescript --remove-name-section --out-dir site "$target/wasm32-unknown-unknown/release/fbx_browser.wasm"
# File URLs have opaque origins. Bundle a classic worker that has no
# module dependencies and initializes straight from embedded bytes.
wasm-bindgen --target no-modules --no-typescript --remove-name-section --out-dir target/portable "$target/wasm32-unknown-unknown/release/fbx_browser.wasm"
cp web/* site/
python3 - <<'PY'
import gzip, pathlib
for file in ['fbx_browser_bg.wasm', 'fbx_browser.js']:
    data = (pathlib.Path('site') / file).read_bytes()
    print(file, len(data), 'bytes,', len(gzip.compress(data, compresslevel=9, mtime=0)), 'gzip bytes')
PY
