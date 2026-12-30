set -eu
source env.sh
sha=$(git -C work rev-parse HEAD)
test -z "$(git -C work status --porcelain)"
git -C work archive "$sha" | docker exec -i cavetto-p0 tar xf -
docker cp work/pkg/. cavetto-p0:/src/pkg
docker exec cavetto-p0 bash -ec "echo $sha >target/revision.txt; source /opt/qa/bin/activate; node tools/verify-web-abi.mjs --wasm=pkg/cavetto_rune_web_host_bg.wasm --video=pkg/cavetto_video.wasm --binding=pkg/cavetto_rune_web_host.js; python -B -m unittest discover -s tools/tests -v"
