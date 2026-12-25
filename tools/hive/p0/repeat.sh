set -eu
source env.sh
docker exec -i -w /candidate cavetto-p0 bash -se <<'END'
source /opt/qa/bin/activate
mkdir target/reports/pairs
for trial in busy-2 idle-2 idle-3 busy-3; do
  (
    if [[ $trial == busy-* ]]; then
      for i in 1 2 3; do timeout 260s sha256sum /dev/zero >/dev/null & workers="$workers $!"; done
      trap 'kill $workers 2>/dev/null || true' EXIT
    fi
    echo "$trial"
    python tools/e2e/run-preview-startup.py --kit . --out target/reports/pairs/"$trial"
  )
done
END
docker cp cavetto-p0:/candidate/target/reports/pairs logs/
