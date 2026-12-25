set -eu
dir=$1; message=$2; shift 2
git -C "$dir" add -- "$@"
git -C "$dir" diff --cached --check
git -C "$dir" -c user.name='Cavetto Local Swarm' -c user.email=swarm@localhost commit -m "$message"
