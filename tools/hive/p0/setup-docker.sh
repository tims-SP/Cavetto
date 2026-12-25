set -e
apt-get install -y -qq clang cmake ninja-build libx11-dev libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libfontconfig1-dev fonts-noto-cjk libfreetype6-dev libasound2-dev libpulse0 libvulkan1 mesa-vulkan-drivers libgl1-mesa-dri xauth xdotool imagemagick x11-utils xfwm4 dbus-daemon libglib2.0-bin chromium
python3 -m venv /opt/test
/opt/test/bin/pip install -r tools/tests/requirements.txt playwright >/tmp/pip.log 2>&1 || tail /tmp/pip.log
curl -fsSL --retry 2 https://sh.rustup.rs -o /tmp/rustup.sh
sh /tmp/rustup.sh -y --profile minimal
source /root/.cargo/env
export CARGO_PROFILE_DEV_DEBUG=0 CARGO_BUILD_JOBS=4
cargo build --locked -p cavetto-dev-host --bin cavetto-web-bridge --bin cavetto-dev-host -p cavetto-dev-cli --bin cavetto-dev
