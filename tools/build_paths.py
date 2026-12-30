"""Shared Rust build path mapping for release packages."""

import os
from pathlib import Path
import shlex


def build_paths(source, target, **extra):
    home = Path.home()
    roots = {"home": home, "source": source, "target": target,
             "cargo": source / (os.environ.get("CARGO_HOME") or home / ".cargo"),
             "rustup": source / (os.environ.get("RUSTUP_HOME") or home / ".rustup"),
             **extra}
    # Cargo can emit either the configured path or its symlink destination.
    return {p: label for label, root in roots.items() for p in (root, root.resolve()) if p.parent != p}


def remap_build_paths(env, directory, build_paths):
    # Let Cargo resolve rustflags (including target-specific settings) first.
    # rustc uses the last matching prefix, so map nested caches last.
    paths = sorted(build_paths.items(), key=lambda pair: len(pair[0].parts))
    flags = [f"--remap-path-prefix={path}=cavetto/{label}" for path, label in paths]
    prior = env.get("RUSTC_WRAPPER", env.get("CARGO_BUILD_RUSTC_WRAPPER"))
    command = shlex.quote(prior) + " " if prior else ""
    wrapper = Path(directory) / "rustc-wrapper"
    wrapper.write_text('#!/bin/sh\nexec ' + command + '"$@" ' + shlex.join(flags) + '\n')
    wrapper.chmod(0o700)
    env["RUSTC_WRAPPER"] = str(wrapper)
