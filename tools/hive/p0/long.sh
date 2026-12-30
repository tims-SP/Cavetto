source env.sh
docker exec -i -w /candidate cavetto-p0 /opt/qa/bin/python - "target/reports/$1" "$2" <longevity.py >"logs/$1.log" 2>&1
r=$?
docker cp "cavetto-p0:/candidate/target/reports/$1" logs/
tail -6 "logs/$1.log"
exit $r
