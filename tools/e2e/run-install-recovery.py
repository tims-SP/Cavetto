#!/usr/bin/env python3
"""FTR-ECO-005. Interrupt Linux package writes, then reopen and retry offline.

Use --dev-home KIT --ecosystem RUN --out NEW. RUN must be a complete
run-ecosystem.py result. No app executes. SIGXFSZ tests process interruption
during archive and selection record writes, not storage durability after hardware power loss.
"""
import argparse
from importlib import import_module
import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import tempfile

from manager_publisher import package
from project_sdk import require, sha256
import signed_notes

if sys.platform == "linux":
    import resource
    ecosystem = import_module("run-ecosystem")
    registry = ecosystem.registry


def check_cut(result, profile, version, archive, limit):
    """Observe the partial write before any command can reopen the store."""
    require(result.returncode == -signal.SIGXFSZ and not result.stdout, "expected interrupted installer")
    partials = list(profile.rglob(".pending"))
    require(len(partials) == 1, "expected exactly one unfinished archive")
    partial = partials[0]
    require(0 < limit < archive.stat().st_size and not partial.is_symlink() and partial.is_file()
            and partial.read_bytes() == archive.read_bytes()[:limit], "wrong partial archive")
    require(not any(profile.rglob(f"release-{version}.bin")), "interrupted version was published")
    return partial


def check_selected(profile, state, version, publisher, digest):
    require(state["id"] == registry.APP and state["publisher"] == publisher and state["digest"] == digest
            and type(state["version"]) is int and state["version"] == version
            and type(state["highest"]) is int and state["highest"] == version
            and state["installed"] is True and state["enabled"] is True
            and state["previous"] is None and state["needs_confirmation"] is True,
            "unexpected unlaunched selection")
    files = list(profile.rglob(f"release-{version}.bin"))
    require(len(files) == 1 and files[0].is_file() and not files[0].is_symlink() and sha256(files[0]) == digest,
            "selected archive differs from signed download")


def check_record_cut(result, profile, record, old, limit):
    """The selected record must still be the old one at the interruption."""
    require(result.returncode == -signal.SIGXFSZ and not result.stdout, "expected interrupted selection")
    staged = record.with_name(".pending")
    require(list(profile.rglob(".pending")) == [staged] and staged.is_file() and not staged.is_symlink(),
            "missing or ambiguous unfinished record")
    prefix = staged.read_bytes()
    require(0 < limit < len(old) and len(prefix) == limit and prefix != old[:limit]
            and record.is_file() and not record.is_symlink() and record.read_bytes() == old,
            "selection changed or write did not reach a distinct record")
    return prefix


def check_retry(prefix, record):
    require(0 < len(prefix) < len(record) and record.startswith(prefix),
            "unfinished selection did not match the committed retry")


def invoke(cli, root, env, profile, *options, cut=None):
    def limit_child():
        resource.setrlimit(resource.RLIMIT_CORE, (0, 0))
        resource.setrlimit(resource.RLIMIT_FSIZE, (cut, cut))
        signal.signal(signal.SIGXFSZ, signal.SIG_DFL)

    # Only the single-threaded runner's installer child is limited.
    return subprocess.run([cli, "package", "install", *options, "--data-dir", profile],
                          cwd=root, env=env, stdin=subprocess.DEVNULL, capture_output=True,
                          timeout=90, preexec_fn=limit_child if cut is not None else None)


def record_update(cli, root, env, events):
    """A tiny signed update fits the file limit. Its selection record does not."""
    root.mkdir()
    dist = root / "dist"
    dist.mkdir()
    profile = root / "profile"
    public, secret = root / "publisher.pub", root / "publisher.pk8"
    archives = {}

    def run(operation, *options):
        return package(cli, root, env, operation, *options)

    def inputs(version):
        return "--package", archives[version], "--public", public

    def status():
        return run("status", "--id", registry.APP, "--data-dir", profile)

    run("keygen", "--public", public, "--secret", secret)
    # Mirror the CLI package test's source-only release. Never run the app.
    for version in (1, 2):
        script = dist / "app.js"
        script.write_text(f"globalThis.version={version}")
        digest = sha256(script)
        manifest = dict(artifact_id=registry.APP, name="Notes", version=version, capabilities=["storage.app"],
                        artifact_digest=digest, code_revision="rev-" + digest[:12], framework="solid",
                        build_profile="release", artifact_format="source_js", sourcemap_file=None,
                        sourcemap_digest=None, modules=[])
        (dist / "app.js.manifest.json").write_text(json.dumps(manifest))
        archives[version] = root / f"v{version}.cavetto"
        run("pack", "--dist", dist, "--secret", secret, "--out", archives[version])
    run("install", *inputs(1), "--data-dir", profile)
    prior = status()
    publisher = sha256(public)
    check_selected(profile, prior, 1, publisher, sha256(archives[1]))
    record, = profile.rglob("record.json")
    old = record.read_bytes()
    limit = len(old) - 1
    size = archives[2].stat().st_size
    require(0 < size < limit, "small release must fit before the interrupted record")
    result = invoke(cli, root, env, profile, *inputs(2), cut=limit)
    prefix = check_record_cut(result, profile, record, old, limit)
    previous = record.with_name("release-1.bin")
    update = record.with_name("release-2.bin")
    require(sha256(previous) == sha256(archives[1]) and sha256(update) == sha256(archives[2]),
            "both complete releases must be present before reopen")
    events.append(dict(event="record-interrupted", exit=result.returncode, version=2,
                       signed_bytes=size, prefix_bytes=limit, old_bytes=len(old)))
    require(status() == prior and record.read_bytes() == old and not update.exists()
            and not any(profile.rglob(".pending")), "reopen failed to discard unpublished update")
    check_selected(profile, prior, 1, publisher, sha256(archives[1]))
    events.append(dict(event="record-reopened", selected=1, pending=False, unpublished=False))
    run("install", *inputs(2), "--data-dir", profile)
    check_selected(profile, status(), 2, publisher, sha256(archives[2]))
    committed = record.read_bytes()
    check_retry(prefix, committed)
    require(not previous.exists() and not any(profile.rglob(".pending")), "incomplete cleanup after retry")
    events.append(dict(event="record-retry", selected=2, record_bytes=len(committed), prefix_matched=True))


def exercise(args, root, events):
    profile = root / "profile"
    env = dict(HOME=str(root), TMPDIR=str(root), LANG="C.UTF-8", PATH=os.defpath)
    archives = {1: args.first, 2: args.first.with_name("Journal 2.cavetto"), 3: args.update}
    source = json.loads((args.ecosystem / "summary.json").read_text())
    publisher, digests = ecosystem.published_releases(source["events"])
    events.append(dict(event="verified", signed_sha256=digests, publisher_sha256=publisher))

    def cli(operation, *options):
        return package(args.cli, root, env, operation, *options, "--data-dir", profile)

    def selected(version):
        state = cli("status", "--id", registry.APP)
        require(not any(profile.rglob(".pending")), "unfinished update after reopen")
        check_selected(profile, state, version, publisher, digests[version])
        require(cli("list")["applications"] == [state], "inventory and selection disagree")
        return state

    def inputs(version):
        require(sha256(args.public) == publisher and sha256(archives[version]) == digests[version],
                "signed input changed")
        return "--package", archives[version], "--public", args.public

    def attempt(version, *, cut=None):
        return invoke(args.cli, root, env, profile, *inputs(version), cut=cut)

    prior = None
    for version in (1, 3):
        archive = archives[version]
        size = archive.stat().st_size
        result = attempt(version, cut=size // 2)
        partial = check_cut(result, profile, version, archive, size // 2)
        events.append(dict(event="interrupted", version=version, exit=result.returncode,
                           signed_bytes=size, prefix_bytes=partial.stat().st_size))
        if prior is None:
            require(cli("list")["applications"] == [], "first partial became visible")
            require(check_cut(result, profile, version, archive, size // 2) == partial,
                    "first partial changed on reopen")
        else:
            require(sha256(partial.parent / "release-1.bin") == digests[1], "previous file changed")
            require(selected(1) == prior, "update recovery changed selection")
        events.append(dict(event="reopened", selected=None if prior is None else prior["version"],
                           partial_present=partial.exists()))
        info = cli("install", *inputs(version))
        require(info["id"] == registry.APP and type(info["version"]) is int and info["version"] == version
                and info["publisher"] == publisher and info["digest"] == digests[version],
                "unexpected install receipt")
        require(not any(profile.rglob(".pending")) and (prior is not None or not partial.parent.exists()),
                "retry left staging behind")
        prior = selected(version)
        events.append(dict(event="retry", version=version, highest=prior["highest"],
                           previous=prior["previous"], needs_confirmation=prior["needs_confirmation"]))

    # The intermediate signed release must not displace the retried v3.
    denied = attempt(2)
    require(denied.returncode == 1 and not denied.stdout and denied.stderr.strip() == registry.DOWNGRADE.encode()
            and selected(3) == prior, "downgrade was not rejected with the same selection")
    events.append(dict(event="downgrade-rejected", version=2, selected=3, exit=denied.returncode))
    require(sha256(args.public) == publisher and all(sha256(archives[v]) == h for v, h in digests.items()),
            "signed inputs changed during recovery")
    record_update(args.cli, root / "record-update", env, events)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for flag in ("dev-home", "ecosystem", "out"):
        parser.add_argument("--" + flag, type=Path, required=True)
    parser.add_argument("--archived-ecosystem", action="store_true",
                        help="Allow the historical downgrade diagnostic only in archived input")
    parser.set_defaults(first=None, public=None)
    args = parser.parse_args()
    if sys.platform != "linux":
        parser.error("requires Linux")
    if any(args.out.resolve().is_relative_to(path.resolve()) for path in (args.dev_home, args.ecosystem)):
        parser.error("Keep the output separate from all inputs")
    try:
        args.out.mkdir(parents=True, mode=0o700, exist_ok=False)
    except OSError:
        parser.error("Provide a new writable output directory")
    report = dict(target="linux-install-recovery", events=[])
    try:
        args.cli = (args.dev_home / "bin/cavetto-dev").resolve(strict=True)
        summary = args.ecosystem / "summary.json"
        report.update(cli_sha256=sha256(args.cli), ecosystem_sha256=sha256(summary),
                      archived_ecosystem=args.archived_ecosystem)
        signed_notes.verified(parser, args, upgrade=True)
        with tempfile.TemporaryDirectory(prefix="cavetto-install-") as folder:
            exercise(args, Path(folder), report["events"])
        require(sha256(args.cli) == report["cli_sha256"] and sha256(summary) == report["ecosystem_sha256"],
                "inputs changed during test")
        report["events"].append(dict(event="complete"))
    except Exception as error:
        report["events"].append(dict(event="failure", kind=type(error).__name__))
        raise SystemExit("Install recovery check failed. See the last recorded step.") from None
    finally:
        (args.out / "summary.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    main()
