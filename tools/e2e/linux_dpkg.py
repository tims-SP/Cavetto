"""A private package root shared read-only with the GUI and writable only by dpkg."""

import json
import os
from pathlib import Path
import subprocess
import sys

ROOT = Path("/run/installation")
PHASES = (b"I", b"R")


def isolation(*, writer=False):
    """Only the short-lived dpkg namespace maps our unprivileged caller to UID 0."""
    proc = Path("/proc/self")
    fields = dict(line.split(":", 1) for line in (proc / "status").read_text().splitlines() if ":" in line)
    uid, gid = os.geteuid(), os.getegid()
    caps = int(fields["CapEff"], 16)
    locked = int(fields["NoNewPrivs"])
    readonly = bool(os.statvfs(ROOT).f_flag & os.ST_RDONLY)
    if (uid == 0) != writer or caps or not locked or readonly == writer:
        raise RuntimeError("Unexpected package-root privileges")
    for name, expected in (("uid_map", uid), ("gid_map", gid)):
        mapping = (proc / name).read_text().split()
        if len(mapping) != 3 or int(mapping[0]) != expected or mapping[2] != "1":
            raise RuntimeError("Expected a single mapped account")
    denied = subprocess.run(["/usr/bin/unshare", "--map-root-user", "--", "/usr/bin/true"],
                            stdin=subprocess.DEVNULL, capture_output=True, timeout=10)
    if denied.returncode == 0:
        raise RuntimeError("Nested user namespaces allowed in installation test")
    return {"uid": uid, "gid": gid, "cap_eff": caps, "no_new_privs": locked,
            "readonly_installation": readonly, "nested_userns_denied": True}


def request(pipes, phase):
    send, receive = pipes
    if phase not in PHASES or os.write(send, phase) != 1 or os.read(receive, 1) != phase:
        raise RuntimeError("Private dpkg operation failed")


if __name__ == "__main__":
    # Run in a separate bubblewrap, without any desktop files, devices,
    # user data, live dpkg database or caller-provided command arguments.
    print(json.dumps(isolation(writer=True)), flush=True)
    action, = sys.argv[1:]
    commands = {"I": ["--install", "/package.deb"], "R": ["--remove", "cavetto"]}
    argv = ["/usr/bin/dpkg", f"--root={ROOT}", f"--log={ROOT}/dpkg.log", "--no-triggers", *commands[action]]
    os.execv(argv[0], argv)
