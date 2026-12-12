set -euo pipefail
for i in $(seq 1 88); do
  ip=$(tailscale status --json | jq -r --arg re "^gh-$1-[0-9]+-sm-$GITHUB_RUN_ID$" '[.Peer[]? | select(.Online and (.HostName|test($re))) | .TailscaleIPs[0]][0] // empty')
  if [ -n "$ip" ]; then
    remote=(ssh -o BatchMode=yes -o ConnectTimeout=8 -o StrictHostKeyChecking=accept-new -o "UserKnownHostsFile=$RUNNER_TEMP/$2.hosts" -i "$RUNNER_TEMP/sm" "runner@$ip")
    if "${remote[@]}" true 2>/dev/null; then break; fi
  fi
  sleep 5
done
test -n "$ip" || { echo "runner not available"; exit 1; }
trap '"${remote[@]}" "touch ~/STOP_DEBUG"' EXIT
echo "SSH connected"
"${remote[@]}" 'uname -sm; cd ~/work/Cavetto/Cavetto && git rev-parse HEAD || true'
tar czf - -C sm-check . | "${remote[@]}" 'mkdir -p ~/sm/evidence; cd ~/sm; tar xzf -'
rc=0
"${remote[@]}" "cd ~/sm && bash $2.sh" || rc=$?
"${remote[@]}" 'cd ~/sm && tar czf - evidence' > "$2.tgz"
exit "$rc"
