#!/usr/bin/env python3
"""FTR-ECO-005. Interrupt Linux package writes, then reopen and retry offline.

Use --dev-home KIT --ecosystem RUN --out NEW. RUN must be a complete
run-ecosystem.py result. No app executes. SIGXFSZ tests process interruption
during archive writes, not storage durability after hardware power loss.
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
        def limit_child():
            resource.setrlimit(resource.RLIMIT_CORE, (0, 0))
            resource.setrlimit(resource.RLIMIT_FSIZE, (cut, cut))
            signal.signal(signal.SIGXFSZ, signal.SIG_DFL)

        # This standalone runner is single-threaded. Never limit the verifier or a retry.
        return subprocess.run([args.cli, "package", "install", *inputs(version), "--data-dir", profile],
                              cwd=root, env=env, stdin=subprocess.DEVNULL, capture_output=True,
                              timeout=90, preexec_fn=limit_child if cut is not None else None)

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
