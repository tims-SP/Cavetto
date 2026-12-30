set -e
export PATH=/opt/test-browser:$PATH
source /opt/qa/bin/activate
export RUNE_CPU_FIRST=only VK_DRIVER_FILES=/dev/null
case "$1" in
linux) args=(--native-host target/release/cavetto-dev-host --native-height 800);;
web) args=(--bridge-bin target/release/cavetto-web-bridge);;
esac
python3 tools/e2e/run-uikit-cli-suite.py --cli-bin target/release/cavetto-dev "${args[@]}" --remount-cycles "${3:-3}" --screenshots-dir "target/reports/$2/remount/screens" --out "target/reports/$2/remount/report.json"
