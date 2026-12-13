#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
out="$PWD/results/node-compat";mkdir -p "$out";T="$(mktemp -d)"
trap 'docker rm -f cavetto-node-redis cavetto-node-pg cavetto-node-mysql >/dev/null 2>&1 ||true;rm -rf "$T"' EXIT
openssl req -x509 -newkey rsa:2048 -nodes -sha256 -days 2 -subj '/CN=Cavetto test CA' -addext 'basicConstraints=critical,CA:TRUE' -keyout "$T/ca.key" -out "$T/ca.pem" >/dev/null 2>&1
openssl req -new -newkey rsa:2048 -nodes -subj '/CN=localhost' -keyout "$T/server.key" -out "$T/server.csr" >/dev/null 2>&1
printf 'basicConstraints=critical,CA:FALSE\nsubjectAltName=DNS:localhost,IP:127.0.0.1\nextendedKeyUsage=serverAuth\n' >"$T/ext.cnf"
openssl x509 -req -in "$T/server.csr" -CA "$T/ca.pem" -CAkey "$T/ca.key" -CAcreateserial -days 2 -extfile "$T/ext.cnf" -out "$T/server.pem" >/dev/null 2>&1
chmod 755 "$T";chmod 644 "$T/server.key" "$T/server.pem" "$T/ca.pem"
docker run -d --name cavetto-node-redis -p 127.0.0.1:16379:16379 -v "$T:/tls:ro" redis:8.0.2 --bind 0.0.0.0 --port 0 --tls-port 16379 --tls-cert-file /tls/server.pem --tls-key-file /tls/server.key --tls-ca-cert-file /tls/ca.pem --tls-auth-clients no --requirepass isolated-lab-only --save '' --appendonly no --maxclients 3000
docker run -d --name cavetto-node-pg -p 127.0.0.1:15432:5432 -e POSTGRES_USER=lab -e POSTGRES_PASSWORD=isolated-lab-only -v "$T:/tls:ro" postgres:17 bash -c 'cp /tls/server.key /tmp/cavetto.key;chown postgres:postgres /tmp/cavetto.key;chmod 600 /tmp/cavetto.key;exec docker-entrypoint.sh postgres -c max_connections=1100 -c ssl=on -c ssl_cert_file=/tls/server.pem -c ssl_key_file=/tmp/cavetto.key'
docker run -d --name cavetto-node-mysql -p 127.0.0.1:13306:3306 -e MYSQL_ROOT_PASSWORD=isolated-lab-only -e MYSQL_USER=lab -e MYSQL_PASSWORD=isolated-lab-only -e MYSQL_DATABASE=lab -v "$T:/tls:ro" mysql:8.4 --max-connections=1100 --ssl-ca=/tls/ca.pem --ssl-cert=/tls/server.pem --ssl-key=/tls/server.key
for n in {1..120};do
 if docker exec cavetto-node-redis redis-cli --tls --cacert /tls/ca.pem -p 16379 -a isolated-lab-only ping 2>/dev/null|grep -q PONG && docker exec cavetto-node-pg pg_isready -Ulab >/dev/null && docker exec cavetto-node-mysql mysqladmin ping -uroot -pisolated-lab-only --silent 2>/dev/null;then break;fi;sleep 1
done
docker exec cavetto-node-redis redis-server --version|tee "$out/redis-version.txt"
docker exec cavetto-node-pg postgres --version|tee "$out/pg-version.txt"
docker exec cavetto-node-mysql mysqld --version|tee "$out/mysql-version.txt"
export BENCH_PASSWORD=isolated-lab-only BENCH_TLS=1 BENCH_HOST_CA="$(cat "$T/ca.pem")"
exe=crates/cavetto-spidermonkey/target/release/examples/node_async
sql_connections="${NODE_ASYNC_SQL_CONNECTIONS:-64}"
pool_queries="${NODE_ASYNC_POOL_QUERIES:-0}"
for p in redis:16379:1000 "pg:15432:$sql_connections" "mysql2:13306:$sql_connections";do
 IFS=: read -r BENCH_DRIVER BENCH_PORT BENCH_CONNECTIONS <<<"$p";export BENCH_DRIVER BENCH_PORT BENCH_CONNECTIONS
 export BENCH_REVOKE=0
 timeout 190s node tools/node-compat/node-baseline.cjs|tee "$out/$BENCH_DRIVER-node.log"
 timeout 190s "$exe" tools/node-compat/dist/bootstrap.js tools/node-compat/dist/driver.js "$RUNNER_TEMP/node-core" |tee "$out/$BENCH_DRIVER-core.log"
 export BENCH_REVOKE=1
 timeout 190s "$exe" tools/node-compat/dist/bootstrap.js tools/node-compat/dist/driver.js "$RUNNER_TEMP/node-core" |tee "$out/$BENCH_DRIVER-revoke.log"
 if [ "$pool_queries" -gt 0 ]; then
  export BENCH_REVOKE=0 BENCH_CONNECTIONS="$pool_queries"
  timeout 190s "$exe" tools/node-compat/dist/bootstrap.js tools/node-compat/dist/pool.js "$RUNNER_TEMP/node-core" |tee "$out/$BENCH_DRIVER-pool.log"
  python - "$out/$BENCH_DRIVER-pool.log" <<'PYPOOL'
import json,sys
lines = open(sys.argv[1]).read().splitlines()
result = next(json.loads(line[7:]) for line in lines if line.startswith("result="))
end = next(json.loads(line[12:]) for line in lines if line.startswith("after_close="))
assert result["status"] == "PASS" and 0 < end["peak_sockets"] <= result["pool_limit"]
PYPOOL
 fi
done
