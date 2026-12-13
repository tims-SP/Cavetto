#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
node tools/build.mjs --all
bash tools/build-core-web.sh settings
if [ "$#" -eq 0 ]; then set -- chromium firefox webkit; fi
python3 crates/cavetto-spidermonkey/tests/browser.py "$@"
