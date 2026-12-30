#!/bin/zsh
set -eu
cd "${0:A:h}"
source ./env.sh
mkdir -p "$DOCKER_CONFIG"
env -u DOCKER_HOST colima start -p p0 --cpu 5 --memory 7 --disk 44 --vm-type vz --runtime docker --mount none --activate=false --ssh-config=false --port-forwarder none "$@"
docker info --format '{{.ServerVersion}} {{.OSType}} {{.Architecture}}'
