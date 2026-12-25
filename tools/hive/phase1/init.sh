#!/bin/zsh
set -eu
cd "${0:A:h}"
source ../../activate-cavetto.sh
case "${1:-}" in
  evidence) exec python3 -B evidence.py ;;
  assemble) shift; exec python3 -B verify.py "$@" ;;
  verify)
    shift
    if [[ $# != 1 ]]; then echo "Usage: ./init.sh verify FULL_TRUSTED_SHA" >&2; exit 2; fi
    if [[ -x "$PWD/runs/5cf8753a9fd7/tools-bin/chromium" ]]; then
      export PATH="$PWD/runs/5cf8753a9fd7/tools-bin:$PATH"
    fi
    exec python3 -B verify.py --verify "$1" ;;
  *) exec python3 -B swarm.py "$@" ;;
esac
