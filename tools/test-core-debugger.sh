#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --locked --manifest-path crates/cavetto-core/Cargo.toml --example debugger
if [ "$#" -gt 0 ]; then
    node tools/build.mjs --target=settings-solid
    bash tools/build-core-web.sh settings
    bash tools/build-core-web.sh debugger
fi
python3 crates/cavetto-core/tests/debugger.py "$@"
