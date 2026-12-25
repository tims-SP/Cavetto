"""Replay the P0 Linux/Web gates on a staged, local-only Docker checkout."""

import os, sys, json, subprocess as sp, re, time, hashlib
from pathlib import Path

root = Path(__file__).resolve().parent
os.chdir(root)
sys.path.insert(0, str(root.parent / "phase2"))
from scheduler import execute, Job

sha = sp.check_output(["git", "-C", "work", "rev-parse", "HEAD"], text=True).strip()
tag = sys.argv[1]
if not re.fullmatch(r"[a-z0-9-]{1,30}", tag):
    raise ValueError(tag)
run = root / "logs" / tag
run.mkdir(exist_ok=True)
destination = "/candidate/target/reports/" + tag
docker = ["docker", "exec", "-i", "-w", "/candidate", "cavetto-p0"]


def cmd(path, args, data=None):
    with path.open("wb") as f:
        proc = sp.run(args, stdout=f, stderr=sp.STDOUT, input=data, timeout=600)
    if proc.returncode:
        raise RuntimeError(f"{path.name} exit {proc.returncode}")
    return {"sha256": hashlib.sha256(path.read_bytes()).hexdigest()}


def script(key, file, args=(), python=False):
    command = ["/opt/qa/bin/python", "-"] if python else ["bash", "-s"]
    return cmd(run / (key + ".log"), docker + command + list(args), (root / file).read_bytes())


def stage():
    if sp.check_output(["git", "-C", "work", "status", "--porcelain"]).strip():
        raise ValueError("dirty checkout")
    actual = sp.check_output(docker + ["cat", "/src/target/revision.txt"], text=True).strip()
    if sha != actual:
        raise ValueError(actual)
    # Verify the extracted application files against the committed tree.
    names = sp.check_output(["git", "-C", "work", "ls-files", "-z"]).decode().split("\0")
    sums = "".join(
        hashlib.sha256((root / "work" / p).read_bytes()).hexdigest() + "  " + p + "\n"
        for p in names
        if p and not (root / "work" / p).is_symlink()
    )
    cmd(run / "sources.log", docker + ["sha256sum", "--quiet", "-c", "-"], sums.encode())
    (run / "revision.txt").write_text(sha + "\n")
    return script("stage", "stage.sh", [destination])


def boot(mode):
    pressure = (
        ""
        if mode == "idle"
        else """
for i in 1 2 3; do timeout 260s sha256sum /dev/zero >/dev/null & loads="$loads $!"; done
trap 'kill $loads 2>/dev/null || true' EXIT
"""
    )
    return cmd(
        run / (mode + ".log"),
        docker
        + [
            "bash",
            "-ec",
            pressure
            + f"""
cat /proc/loadavg
/opt/qa/bin/python tools/e2e/run-preview-startup.py --kit . --out {destination}/{mode}
cat /proc/loadavg
""",
        ],
    )


def collect():
    cmd(run / "copy.log", ["docker", "cp", "cavetto-p0:" + destination + "/.", str(run)])
    return cmd(run / "pair.log", [sys.executable, "-B", "pair.py", str(run)])


def jobs():
    yield Job("stage", "integrate", stage)
    for host in ("linux", "web"):
        yield Job(
            "remount-" + host,
            "test",
            lambda host=host: script(host, "ui.sh", [host, tag + "/" + host, "10"]),
            ("stage",),
            "display",
        )
    yield Job(
        "native-kit",
        "test",
        lambda: script(
            "native-kit", "native_kit.py", [destination + "/kit-linux", destination + "/native-kit"], True
        ),
        ("stage",),
        "display",
    )
    yield Job(
        "recover",
        "test",
        lambda: script("fault", "fault.py", [destination + "/kit-web", destination + "/fault"], True),
        ("stage",),
        "display",
    )
    for mode in ("idle", "busy"):
        yield Job(mode, "test", lambda mode=mode: boot(mode), ("stage",), "display")
    yield Job(
        "evidence",
        "integrate",
        collect,
        ("remount-linux", "remount-web", "native-kit", "recover", "idle", "busy"),
    )


if __name__ == "__main__":
    states = execute(run, list(jobs()), sha, limit=3, retry="--retry" in sys.argv)
    print(states)
    sys.exit(any(s != "done" for s in states.values()))
