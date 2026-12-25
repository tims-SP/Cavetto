#!/bin/bash
(set -eu;cd "$I/verified/field-002fedd36b-a3098d8bf657"; test "$(git rev-parse HEAD)" = "002fedd36bb3627f9d93b12526e4785bc90d559a";test -z "$(git status --porcelain)"; git archive HEAD|"$I/run" dx bash -ec '
set -euo pipefail
work=$(mktemp -d /tmp/r22-platform.XXXXXX)
trap "rm -rf \"$work\"" EXIT
cd "$work"
tar --no-same-owner -xf -
echo "pinned-source=002fedd36bb3627f9d93b12526e4785bc90d559a"
sha256sum crates/cavetto-foundation-host/src/{generation.rs,save_mounts.rs,permissions/provider_storage_tests.rs,storage.rs} crates/cavetto-runtime/src/{golden.rs,lib.rs} crates/cavetto-dev-host/src/desktop/managed/mounted.rs
cmp package-lock.json /next/package-lock.json
cmp tools/node-compat/package-lock.json /next/tools/node-compat/package-lock.json
ln -s /next/node_modules node_modules
ln -s /next/tools/node-compat/node_modules tools/node-compat/node_modules
export CARGO_TARGET_DIR=/next/target CARGO_NET_OFFLINE=true CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=3
node tools/build.mjs --all --profile=release
node tools/build.mjs --all --profile=debug
export CAVETTO_TEST_SAVE_MOUNTS_DIST="$work/dist"
sha256sum dist/staging-board.js dist/file-manager.js
export CAVETTO_TEST_EDITOR_BOARD_DIST="$work/dist" CAVETTO_TEST_ISOLATED_XVFB=1
chmod 755 "$work"
mkdir -m700 "$work/private"
chown nobody:nogroup "$work/private"
cat > "$work/unprivileged.sh" <<\EXEC
#!/bin/bash
set -eu
root=$(dirname "$0")
test -r "$root/dist/staging-board.js"
test -r "$root/dist/file-manager.js"
exec setpriv --reuid=nobody --regid=nogroup --clear-groups env -i HOME="$root/private" XDG_RUNTIME_DIR="$root/private" PATH=/usr/local/bin:/usr/bin:/bin CAVETTO_TEST_EDITOR_BOARD_DIST="$root/dist" CAVETTO_TEST_SAVE_MOUNTS_DIST="$root/dist" CAVETTO_TEST_ISOLATED_XVFB=1 RUNE_CPU_FIRST=only VK_DRIVER_FILES=/dev/null xvfb-run -a -s "-screen 0 1440x960x24" dbus-run-session -- "$@"
EXEC
chmod 755 "$work/unprivileged.sh"
export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_RUNNER="$work/unprivileged.sh"
setpriv --reuid=nobody --regid=nogroup --clear-groups id -u
cargo test --offline --locked -p cavetto-foundation-host -p cavetto-dev-host --features cavetto-dev-host/bundled-desktop --lib -- media_exports_keep_the_home_result_when_the_private_index_is_blocked save_mounts::tests:: desktop::managed::mounted:: --include-ignored --skip sender --test-threads=1
chown nobody:nogroup "$work/crates/cavetto-runtime"
cargo test --offline --locked -p cavetto-runtime --lib -- golden::tests:: slice5_capture_render_and_golden_workflow --test-threads=1
')
