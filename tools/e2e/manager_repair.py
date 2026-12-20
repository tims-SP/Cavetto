"""Separate recovery scenario for the signed-app manager, always in a disposable profile."""

from copy import copy
import os
from pathlib import Path
import shutil
import tempfile

from manager_publisher import Publisher
from manager_x11 import app_child, fingerprint, running
from project_sdk import require, sha256
from project_x11 import X11
from shell_x11 import corrupt_archive, installed_archive, selected_command


PRIMARY, NEIGHBOR = "org.example.notes", "org.example.scribe"
NOTES = {PRIMARY: "maple syrup", NEIGHBOR: "ginger tea"}
# cavetto_core::app::MAX_PACKAGE_BYTES includes the 64-byte signature.
OVERSIZED_BYTES = (32 << 20) + 64 + 1


def archive_state(path):
    return path.stat().st_size, sha256(path)


def inject_fault(driver, digest, evidence, *, oversized):
    if oversized:
        path = installed_archive(driver.files, digest)
        require(0 < path.stat().st_size < OVERSIZED_BYTES, "Invalid original package size")
        with path.open("r+b") as archive:
            archive.truncate(OVERSIZED_BYTES)
        stat = path.stat()
        require(stat.st_size == OVERSIZED_BYTES and stat.st_blocks * 512 < stat.st_size,
                "A sparse file on the private Linux filesystem is required")
        fault = "sparse-zero-extension"
    else:
        path, altered = corrupt_archive(driver.files, digest)
        (evidence / "fault.bin").write_bytes(altered)
        fault = "bit-flip"
    damaged = archive_state(path)
    require(damaged[1] != digest, "Failed to change the test archive")
    driver.record("damaged", id=PRIMARY, enabled=False, fault=fault, original_sha256=digest,
                  bytes=damaged[0], sha256=damaged[1])
    return path, damaged


def publish_neighbor(args, files):
    options = copy(args)
    options.out = args.out / "neighbor"
    options.out.mkdir(mode=0o700)
    published = files / NEIGHBOR
    published.mkdir(mode=0o700)
    with tempfile.TemporaryDirectory(prefix="cavetto-neighbor-") as source:
        project = Publisher(options, Path(source), "linux-manager-neighbor", ["bin/cavetto-dev"])
        project.sign(published, app_id=NEIGHBOR, label="Pocket Scribe")


def current(driver, app_id):
    return driver.fetch("status", "--data-dir", driver.profile, "--id", app_id)


def prepare(driver, app_id):
    """Write a distinct note through each real application before injecting the fault."""
    source = driver.files if app_id == PRIMARY else driver.files / app_id
    archive, key = source / "Journal 1.cavetto", source / "publisher.pub"
    info = driver.fetch("install", "--data-dir", driver.profile, "--package", archive, "--public", key)
    require(info["id"] == app_id and info["version"] == 1 and info["publisher"] == sha256(key)
            and info["digest"] == sha256(archive), "Wrong application prepared for repair")
    require(current(driver, app_id)["needs_confirmation"], "Expected an initial launch trial")
    command = [driver.desktop, "--data-dir", driver.profile, "--app", app_id,
               "--expect-digest", info["digest"]]
    with running(command, driver.files, driver.desktop_env) as process:
        app = X11(driver.env, process.pid)
        driver.observe_note(app, app_id, 1, edit=NOTES[app_id])
        app.close()
        require(process.wait(timeout=60) == 0, "The initial application did not exit normally")
    stable = current(driver, app_id)
    require(stable["enabled"] and not stable["needs_confirmation"] and stable["digest"] == info["digest"],
            "The initial launch must be confirmed before the fault")
    driver.record("confirmed", id=app_id, digest=info["digest"], publisher=info["publisher"])
    return stable


def launch(driver, stage, info):
    """Open a particular card, check the child identity and observe the stored text."""
    driver.click("Open", under=info["name"])
    with app_child(driver.window, driver.desktop) as app:
        selected_command(int(app.command("getwindowpid", app.wid)), info["id"], info["digest"])
        driver.observe_note(app, stage, 1, note=NOTES[info["id"]])
    driver.read(stage + "-closed", "Open", "Manage", conditions=("App closed",))
    require(current(driver, info["id"]) == info, "Unexpected change to a confirmed installation")
    driver.record("restored", id=info["id"], digest=info["digest"])


def reject(driver, stage, path, damaged, candidate):
    driver.read(stage + "-rejected", "Choose package", conditions=("Cannot verify this installation",),
                missing=("Repair app", "Trust and update", "Trust and install"))
    require(archive_state(path) == damaged, "Rejecting an ineligible release changed the damaged file")
    driver.record("rejected", version=candidate["version"], digest=candidate["digest"], unchanged=True)


def alternate(driver):
    changed = driver.files / "Changed.cavetto"
    candidate = driver.fetch("verify", "--package", changed, "--public", driver.keys)
    original = driver.versions[1]
    require(all(candidate[key] == original[key] for key in ("id", "name", "capabilities", "version", "publisher"))
            and candidate["digest"] != original["digest"] and candidate["digest"] == sha256(changed),
            "Expected the same publisher and version but a different signed payload")
    return changed, candidate


def read_review(driver, path, damaged, stage):
    driver.click("Verify package")
    driver.read(stage, "Repair app", "Cancel", conditions=("Signature verified", PRIMARY, "Version 1",
                "Restore the exact installed file", "storage app"))
    fingerprint(driver.screen.image, driver.publisher, driver.env)
    require(archive_state(path) == damaged, "Review changed the file before approval")
    driver.record("trusted-fingerprint", version=1, sha256=driver.publisher)


def replace_fault(path, damaged):
    """Exercise the identity check even when a replacement has exactly the same bytes."""
    prior = path.stat()
    require(path.resolve() == path and prior.st_nlink == 1 and 0 < prior.st_size < OVERSIZED_BYTES
            and archive_state(path) == damaged, "Expected the reviewed small damaged file")
    with tempfile.TemporaryDirectory(dir=path.parent) as temp:
        replacement = Path(temp) / "copy.bin"
        shutil.copyfile(path, replacement)
        replacement.replace(path)
    require(not os.path.samestat(prior, path.stat()) and archive_state(path) == damaged,
            "Expected a new file identity and unchanged bytes")


def verify_repair(driver, path, damaged, disabled, *, oversized):
    """Both a valid update and a same-version build with a different digest must fail."""
    driver.offer("wrong-version", 2, repair=True)
    reject(driver, "update", path, damaged, driver.versions[2])
    changed, candidate = alternate(driver)
    driver.pick_archive(changed)
    driver.read("changed", "Verify package", conditions=("Changed cavetto", "publisher pub"))
    driver.click("Verify package")
    reject(driver, "same-version", path, damaged, candidate)
    driver.pick_archive(driver.archive(1))
    driver.read("original", "Verify package", conditions=("Journal 1", "publisher pub"))
    read_review(driver, path, damaged, "review")
    if not oversized:
        replace_fault(path, damaged)
        driver.click("Repair app")
        driver.read("expired", "Verify package", conditions=("installation changed", "review the repair again"),
                    missing=("Repair app",))
        require(archive_state(path) == damaged, "A stale approval changed the replacement file")
        driver.record("expired-review-rejected", same_bytes=True, changed_identity=True)
        read_review(driver, path, damaged, "review-again")
    driver.click("Repair app")
    driver.read("repaired", "Manage", "Install or update",
                conditions=("App repaired", "Disabled", "Field Journal", "Pocket Scribe"))
    require(path.stat().st_size == driver.archive(1).stat().st_size
            and path.read_bytes() == driver.archive(1).read_bytes() and current(driver, PRIMARY) == disabled,
            "Repair did not restore the original signed bytes and exact disabled selection")
    driver.record("repaired", version=1, digest=disabled["digest"], enabled=False)


def repair(driver, *, oversized=False):
    # Preserve only synthetic signed samples and public keys. Never collect
    # a directory recursively or copy private keys, profiles or chooser history.
    evidence = driver.project.output / "samples"
    evidence.mkdir(mode=0o700)
    for source in ("Journal 1.cavetto", "Journal 2.cavetto", "Changed.cavetto", "publisher.pub"):
        shutil.copyfile(driver.files / source, evidence / source)
    for source in ("Journal 1.cavetto", "publisher.pub"):
        shutil.copyfile(driver.files / NEIGHBOR / source, evidence / ("neighbor-" + source))
    primary = prepare(driver, PRIMARY)
    neighbor = prepare(driver, NEIGHBOR)
    require(primary["publisher"] != neighbor["publisher"], "The neighbor must be independently signed")
    driver.fetch("disable", "--id", PRIMARY, "--data-dir", driver.profile)
    disabled = current(driver, PRIMARY)
    require(disabled == dict(primary, enabled=False), "Could not isolate the disabled selection")
    # Only the single-link regular archive with this exact digest in the new
    # temporary profile is changed. No installation or app records are edited.
    path, damaged = inject_fault(driver, primary["digest"], evidence, oversized=oversized)
    with running([driver.desktop, "--data-dir", driver.profile, "--apps"], driver.files, driver.desktop_env) as host:
        driver.window = X11(driver.env, host.pid)
        driver.read("isolated", "Install, update or repair", "Open",
                    conditions=("Unavailable installations", "Pocket Scribe", "original signed package"))
        launch(driver, "unaffected", neighbor)
        require(archive_state(path) == damaged, "Opening an unrelated app changed the damaged file")
        verify_repair(driver, path, damaged, disabled, oversized=oversized)
        shutil.copyfile(path, evidence / "restored.cavetto")
        driver.change("enabled", "Enable", "No permissions will be granted", "App enabled",
                      under=primary["name"])
        require(current(driver, PRIMARY) == primary, "Re-enabling changed the original selection")
        launch(driver, "recovered", primary)
        launch(driver, "neighbor", neighbor)
        driver.window.close()
        require(host.wait(timeout=60) == 0, "Manager did not exit normally")
    driver.record("complete", exact_repair=True, disabled_preserved=True, both_notes_restored=True, desktop_exit=0)
