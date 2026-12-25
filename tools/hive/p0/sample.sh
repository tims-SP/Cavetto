source env.sh
docker cp capture_trace.py cavetto-p0:/tmp/observe.py
sed "s@python3 tools/e2e/run-uikit-cli-suite.py@python3 /tmp/observe.py /tmp/$1.jsonl@" ui.sh |docker exec -i -w /candidate cavetto-p0 bash -s linux "$1" 48 >"logs/$1.log" 2>&1
r=$?
docker cp cavetto-p0:/tmp/$1.jsonl "logs/$1.jsonl"
tail -7 "logs/$1.log" |cut -c1-220
exit $r
