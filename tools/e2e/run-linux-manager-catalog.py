"""Refresh the formal Linux Manager during a damaged selection and a concurrent write."""

from contextlib import contextmanager, nullcontext
import fcntl
from importlib import import_module
import subprocess

from dev_credentials import control_env
from manager_publisher import Publisher, window_check
from manager_repair import NEIGHBOR, PRIMARY, prepare, publish_neighbor
from manager_x11 import portal_desktop, running
from project_sdk import require, sha256
from project_x11 import X11
from shell_x11 import corrupt_archive, installed_archive


@contextmanager
def writer(driver, store):
    # Linux File::try_lock in cavetto_install::Lease uses flock on this existing file.
    path = store / "store.lock"
    require(path.resolve() == path and path.is_file() and path.stat().st_nlink == 1,
            "Expected the private profile lease")
    with path.open("r+b") as lease:
        fcntl.flock(lease, fcntl.LOCK_EX | fcntl.LOCK_NB)
        # Verify contention through the real CLI before changing the disposable archive.
        result = subprocess.run([driver.project.cli, "package", "status", "--data-dir",
                                 driver.profile, "--id", PRIMARY], cwd=driver.files, env=driver.env,
                                capture_output=True, timeout=30)
        require(result.returncode != 0 and b"installation busy" in result.stdout + result.stderr,
                "The profile writer did not exclude Core")
        yield


def snapshot(paths):
    return [(p.stat().st_ino, p.stat().st_mtime_ns, sha256(p)) for p in paths]


def refresh(driver, primary, neighbor):
    a = installed_archive(driver.files, primary["digest"])
    b = installed_archive(driver.files, neighbor["digest"])
    records = [a.with_name("record.json"), b.with_name("record.json"), b]
    original = snapshot(records)
    healthy = ("Field Journal", "Pocket Scribe")
    driver.read("both", "Refresh", "Open", conditions=healthy)
    for stage in ("damaged", "writing"):
        guard = writer(driver, a.parent.parent) if stage == "writing" else nullcontext()
        with guard:
            path, altered = corrupt_archive(driver.files, primary["digest"])
            require(path == a, "Unexpected selection")
            try:
                driver.click("Refresh")
                driver.read(stage, "Refresh", "Open", "Install, update or repair",
                            conditions=("Unavailable installations: 1", "Pocket Scribe"))
                require(len(driver.screen.positions["open"]) == 1, "Stale launch action for A")
            finally:
                intact = snapshot(records) == original and a.read_bytes() == altered
                driver.record("preservation", stage=stage, intact=intact)
                require(intact, "Refresh rewrote an installation")
        if stage == "damaged":
            # Require a fresh healthy frame before testing contention in the same window.
            require(installed_archive(driver.files, sha256(a)) == a, "Unexpected damaged archive")
            a.write_bytes(driver.archive(1).read_bytes())
            driver.click("Refresh")
            driver.read("restored", "Refresh", "Install or update", conditions=healthy)
    return records, original


def run(args, work, root):
    executable = args.desktop.resolve(strict=True)
    project = Publisher(args, work, "linux-manager-catalog", ["bin/cavetto-dev"],
                        report={"desktop_sha256": sha256(executable), "display": "Linux Xvfb"})
    files = root / "consumer"
    files.mkdir(mode=0o700)
    project.sign(files)
    publish_neighbor(args, files)
    with portal_desktop(root, control_env(), args.portal_prefix.resolve(strict=True)) as env:
        driver = import_module("run-linux-manager").Manager(project, executable, files, env, versions=(1,))
        primary = prepare(driver, PRIMARY)
        neighbor = prepare(driver, NEIGHBOR)
        require(primary["publisher"] != neighbor["publisher"], "Expected independent publishers")
        with running([executable, "--data-dir", driver.profile, "--apps"], files, driver.desktop_env) as host:
            driver.window = X11(env, host.pid)
            driver.window.resize(820, 900)
            records, original = refresh(driver, primary, neighbor)
            driver.window.close()
            require(host.wait(timeout=60) == 0, "Manager did not exit normally")
        require(snapshot(records) == original, "Shutdown rewrote an installation")
        driver.record("complete", records_preserved=True, neighbor_visible=True)


if __name__ == "__main__":
    window_check(__doc__, run)
