set -e
source /root/.cargo/env
source /opt/qa/bin/activate
export CARGO_PROFILE_DEV_DEBUG=0 CARGO_BUILD_JOBS=4
cargo build --release --locked -p cavetto-dev-host --bin cavetto-web-bridge --bin cavetto-dev-host -p cavetto-dev-cli --bin cavetto-dev
