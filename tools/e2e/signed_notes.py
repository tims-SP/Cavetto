"""Pin the Web trials to a verified SDK run or the original offline Notes fixtures."""

import argparse
from hashlib import sha256
from importlib import import_module
import json
from pathlib import Path

from project_sdk import require


def arguments(parser: argparse.ArgumentParser) -> None:
    parser.add_argument("--ecosystem", type=Path, help="Output of run-ecosystem.py, with its signed downloads")
    parser.add_argument("--cli", type=Path, help="Explicit cavetto-dev binary to verify --ecosystem downloads")
    parser.add_argument("--archived-ecosystem", action="store_true",
                        help="Verify original archived downloads with the documented historical diagnostic vocabulary")
    parser.add_argument("--public", type=Path)
    parser.add_argument("--first", type=Path)


def verified(parser, args, *, upgrade=False):
    """Bind all inputs to one run. Never select an executable from a receipt."""
    archived = getattr(args, "archived_ecosystem", False)
    if archived and args.ecosystem is None:
        parser.error("--archived-ecosystem requires --ecosystem and --cli")
    if args.ecosystem is not None:
        if not args.cli or args.public or args.first or getattr(args, "update", None):
            parser.error("use --ecosystem with --cli and without separate package or key paths")
        suite = import_module("run-ecosystem")
        root = args.ecosystem.resolve(strict=True)
        events = json.loads((root / "summary.json").read_text())["events"]
        files = root / "downloads"
        suite.verify_handoff(events)
        suite.verify_reinstall_frames(root, events)
        if archived:
            suite.verify_downloads(files, events, args.cli.resolve(strict=True), archived=True)
        else:
            suite.verify_downloads(files, events, args.cli.resolve(strict=True))
        args.public = files / "publisher.pub"
        args.first = files / "Journal 1.cavetto"
        if upgrade:
            args.update = files / "Journal 3.cavetto"
        return
    if args.cli or not args.public or not args.first or (upgrade and not args.update):
        parser.error("supply --ecosystem and --cli or the pinned --public, --first and any required --update")

    def pin(path, expected):
        require(sha256(path.read_bytes()).hexdigest() == expected, "unexpected signed Notes fixture")

    pin(args.public, "f6b4a88a08c94a3efadc4def230dfff80864baa348fd792558ce713a974dd436")
    pin(args.first, "b59c6d76ddf36c104772b831659e55d64018bb7628b9418a946191a7265d6b79")
    if upgrade:
        pin(args.update, "547a597525478f886ad543903ee9834918177d7efeea18a9234592edf7b84deb")
