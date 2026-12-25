#!/bin/zsh
set -eu
cd "${0:A:h}"
source ./env.sh
if ! docker info >/dev/null 2>&1; then ./start.sh; fi
if [[ "$(docker inspect --format '{{.State.Running}}' cavetto-p0)" == false ]]; then
  docker start cavetto-p0
fi
python3 -Bu runqa.py "$@"
exec python3 -B evidence.py "$1"
