#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
out="$PWD/results/node-compat"; mkdir -p "$out"; T="$(mktemp -d)"; pid=""
trap 'if [ -n "$pid" ]; then kill "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null||true; fi; rm -rf "$T"' EXIT
openssl req -x509 -newkey rsa:2048 -nodes -sha256 -days 2 -subj '/CN=Cavetto fixture CA' -addext 'basicConstraints=critical,CA:TRUE' -keyout "$T/ca.key" -out "$T/ca.pem" >/dev/null 2>&1
openssl req -new -newkey rsa:2048 -nodes -subj '/CN=localhost' -keyout "$T/server.key" -out "$T/server.csr" >/dev/null 2>&1
printf 'basicConstraints=critical,CA:FALSE\nsubjectAltName=DNS:localhost,IP:127.0.0.1\nextendedKeyUsage=serverAuth\n' > "$T/ext.cnf"
openssl x509 -req -in "$T/server.csr" -CA "$T/ca.pem" -CAkey "$T/ca.key" -CAcreateserial -days 2 -extfile "$T/ext.cnf" -out "$T/server.pem" >/dev/null 2>&1
export BENCH_HOST_CA="$(cat "$T/ca.pem")" NODE_EXTRA_CA_CERTS="$T/ca.pem" BENCH_APP_FILES=1 BENCH_DNS_HOSTS=localhost BENCH_CONNECTIONS=1000
for mode in http https; do
 if [ "$mode" = http ]; then export BENCH_TLS=0 BENCH_PORT=18181; else export BENCH_TLS=1 BENCH_PORT=18443; fi
 FIXTURE_PORT="$BENCH_PORT" FIXTURE_TLS="$BENCH_TLS" FIXTURE_KEY="$T/server.key" FIXTURE_CERT="$T/server.pem" node tools/node-compat/http-fixture.cjs >"$out/p0-$mode-server.log" 2>&1 & pid=$!
 for i in {1..100}; do if grep -q READY "$out/p0-$mode-server.log"; then break; fi;sleep .1;done
 grep -q READY "$out/p0-$mode-server.log"
 timeout 90s node tools/node-compat/p0-node-baseline.cjs |tee "$out/p0-$mode-node.log"
 timeout 90s crates/cavetto-spidermonkey/target/release/examples/node_async tools/node-compat/dist/bootstrap.js tools/node-compat/dist/p0-smoke.js "$T/core-$mode" |tee "$out/p0-$mode-core.log"
 kill "$pid";wait "$pid" 2>/dev/null||true;pid=""
done
