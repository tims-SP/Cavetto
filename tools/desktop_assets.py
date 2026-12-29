"""Release assets and publication shared by the bundled desktops (FTR-PLT-001)."""
from contextlib import contextmanager
import hashlib
import os
from pathlib import Path
import re
import sys

if __package__:
    from . import verify_mozjs_prebuilt as mozjs
    from .build_media import digest
else:
    import verify_mozjs_prebuilt as mozjs
    from build_media import digest


ROLES = ("shell", "shell-deck", "feed-reader", "staging-board", "file-manager",
         "home", "images", "books", "video")
HOST_FEATURES = ("bundled-desktop", "spidermonkey")
DEVKIT_BINARIES = ("cavetto-dev", "cavetto-dev-host", "cavetto-web-bridge")


def check_release_target(name):
    if name == "cavetto_dev_mcp" or name in DEVKIT_BINARIES:
        raise ValueError(f"Unexpected development tool or control server in desktop build: {name}")


def check_desktop_options(help_text):
    """Reject developer flags even in aliases. Require complete option names in the CLI."""
    if set(re.findall(r"--[\w-]+", help_text)) & {
            "--listen", "--token", "--bundle", "--ready-file", "--web-root", "--framework"}:
        raise ValueError("Developer control flags are exposed by this binary")
    # The --trusted-save-mounts description itself mentions "--check,".
    flags = {word.partition("=")[0] for word in help_text.split() if word.startswith("--")}
    if not {"--app", "--apps", "--feed", "--check", "--install", "--publisher-key"} <= flags:
        raise ValueError("Missing desktop application, manager or reader support")


def check_cargo_features(record, expected):
    """Check the features Cargo actually enabled, independent of their order."""
    actual = record.get("features")
    if (not isinstance(actual, list) or len(actual) != len(expected)
            or any(feature not in actual for feature in expected)):
        raise ValueError(f"Unexpected Cargo desktop features for {record['target']['name']}")


def configure_mozjs(env, target, key):
    """Keep desktop builds on the pinned archive, including offline."""
    manifest = mozjs.load_manifest()
    if key not in manifest["targets"]:
        # Linux arm64 and Intel macOS use the locked source crate.
        env.pop("MOZJS_ARCHIVE", None)
        env["MOZJS_FROM_SOURCE"] = "1"
        return

    entry = manifest["targets"][key]
    if entry["kind"] != "prebuilt":
        raise ValueError(f"Expected a desktop prebuilt for {key}")
    name = entry["asset"]
    override = env.get("MOZJS_ARCHIVE")
    archive = Path(override).resolve() if override else target / "mozjs-prebuilt" / name
    if archive.name != name:
        raise ValueError(f"Expected pinned SpiderMonkey archive {name}")
    local = override or env.get("CARGO_NET_OFFLINE") == "true"
    check = mozjs.verify_archives if local else mozjs.fetch_archives
    report = check(manifest, archive.parent, targets=[key])
    if not report["ok"]:
        raise ValueError(", ".join(report["errors"]))
    env["MOZJS_ARCHIVE"] = str(archive)
    env.pop("MOZJS_FROM_SOURCE", None)


def release_input(root, name):
    """Accept canonical project-relative files, including nested npm dependencies."""
    if not isinstance(name, str) or not name or re.search(r"[:\\\x00-\x1f\x7f]", name):
        raise ValueError(f"Invalid release input path: {name!r}")
    relative = Path(name)
    if relative.is_absolute() or relative.as_posix() != name or ".." in relative.parts:
        raise ValueError(f"Non-canonical release input path: {name!r}")
    path = root
    for part in relative.parts:
        path /= part
        if path.is_symlink():
            raise ValueError(f"Redirected release input: {name}")
    if path.resolve() != path:
        raise ValueError(f"Redirected release input: {name}")
    if not path.is_file():
        raise ValueError(f"Missing release input: {name}")
    return path


def _path_key(name):
    return name.casefold() if sys.platform in ("darwin", "win32") else name


def verify_modules(root, role, modules, digests):
    """Check the original source bytes that app-build.mjs hashed before transformation."""
    if not isinstance(modules, list) or not modules:
        raise ValueError(f"Missing release modules for {role}")
    seen = set()
    for module in modules:
        name = module.get("module_id") if isinstance(module, dict) else None
        if not isinstance(name, str) or name in seen:
            raise ValueError(f"Invalid or duplicate release module in {role}: {name!r}")
        path = _path_key(name)
        if path.startswith("packages/cavetto-test-sdk/") or "/node_modules/@cavetto/test-sdk/" in "/" + path:
            raise ValueError(f"Unexpected test SDK module in {role}: {name}")
        seen.add(name)
        if name not in digests:
            digests[name] = digest(release_input(root, name))
        if module.get("digest") != digests[name]:
            raise ValueError(f"Stale release module in {role}: {name}. Rebuild the desktop assets.")
    if f"apps/foundation/{role}.tsx" not in seen:
        raise ValueError(f"Missing release entry module for {role}")


def bundle_names(roles):
    for role in roles:
        script = f"dist/{role}.js"
        yield role, script, script + ".manifest.json"


def check_overlap(out, reserved, label, *, allow_parent=False):
    # Even an output that does not yet exist can alias a build path on
    # case-insensitive volumes. Keep independent sibling directories usable.
    def canonical(path):
        return Path(_path_key(str(path.resolve())))

    output = canonical(out)
    for path in reserved:
        source = canonical(path)
        if output.is_relative_to(source) or (not allow_parent and source.is_relative_to(output)):
            raise ValueError(f"Desktop output overlaps the {label}")


def check_output(root, roles, out):
    # tools/build.mjs also emits this SDK entry on a Foundation-only build.
    assets = [root / "packages/cavetto-test-sdk/index.mjs"]
    assets.extend(root / name for _, script, manifest in bundle_names(roles) for name in (script, manifest))
    check_overlap(out, assets, "Foundation build")


def package_files(directory):
    """Record every packaged file and reject redirects or unexpected directories."""
    files, folders = {}, set()
    if directory.is_symlink() or not directory.is_dir():
        raise ValueError("Missing or redirected desktop payload")
    for path in directory.rglob("*"):
        name = path.relative_to(directory)
        if path.is_symlink() or not (path.is_file() or path.is_dir()):
            raise ValueError(f"Unexpected desktop package member {name}")
        if path.is_dir():
            folders.add(name)
        elif path.stat().st_nlink != 1:
            raise ValueError(f"Linked desktop package member {name}")
        else:
            files[name] = digest(path)
    if folders != {parent for name in files for parent in name.parents if parent != Path(".")}:
        raise ValueError("Unexpected desktop package directory")
    return files


def check_launched_files(directory, expected):
    """A resource check must leave the inspected distribution unchanged."""
    if package_files(directory) != expected:
        raise ValueError("Desktop package changed during launch verification")


def release_assets(root, roles, verified_bundle):
    """Verify one set of inputs and bind the byte checks in the packaged image."""
    paths = [release_input(root, "apps/foundation/welcome.xml")]
    slots = {}
    for role, script, manifest in bundle_names(roles):
        slots[role] = release_input(root, script), release_input(root, manifest)
        paths.extend(slots[role])
    if any(not p.stat().st_size for p in paths):
        raise ValueError("Missing or redirected desktop resources")
    assets = {p: digest(p) for p in paths}
    if hashlib.sha256(b"").hexdigest() in assets.values():
        raise ValueError("Empty desktop resource")
    modules = {}
    for role, (source, expected_manifest) in slots.items():
        manifest, info = verified_bundle(source, manifest_digest=assets[expected_manifest])
        if manifest != expected_manifest or info.get("artifact_digest") != assets[source]:
            raise ValueError(f"Changed desktop release for {role}")
        for key, expected in (("build_profile", "release"), ("artifact_id", role + ":release"),
                              ("framework", role), ("artifact_format", "source_js"),
                              ("sourcemap_file", None), ("sourcemap_digest", None)):
            if info.get(key) != expected:
                raise ValueError(f"Invalid {key} in {manifest}")
        verify_modules(root, role, info.get("modules"), modules)
    # A module may be shared by several roles. Reopen its canonical path
    # once after all roles have been checked, even on a cache hit.
    for name, original in modules.items():
        if digest(release_input(root, name)) != original:
            raise ValueError(f"Stale release module: {name}. Rebuild the desktop assets.")
    if any(p.resolve() != p or digest(p) != original for p, original in assets.items()):
        raise ValueError("Changed desktop release inputs")
    return assets


def check_embedded(image, assets, regions):
    """Require actual release bytes in each executable slice, even after stripping."""
    for marker in (b"cavetto-debugger-inspector.js", b"__cavettoDebugEvalWithPermit"):
        if image.find(marker) >= 0:
            raise ValueError("Unexpected desktop debugger")
    for path, expected in assets.items():
        data = path.read_bytes()
        if (not data or path.resolve() != path or hashlib.sha256(data).hexdigest() != expected
                or any(image.find(data, start, start + size) < 0 for start, size in regions)):
            raise ValueError(f"Missing or stale embedded release asset: {path.name}")


@contextmanager
def output_lock(out, purpose="output"):
    """Serialize cooperating packagers targeting the same existing directory."""
    directory = out.resolve(strict=True)
    identity = directory.stat()
    lock = directory.with_name(f".cavetto-desktop-{identity.st_dev:x}-{identity.st_ino:x}.lock")
    # Keep the sidecar in place. Removing it can split the kernel lock across two files.
    with lock.open("a+b") as guard:
        try:
            if os.name == "nt":
                import msvcrt
                guard.seek(0)
                msvcrt.locking(guard.fileno(), msvcrt.LK_NBLCK, 1)
            else:
                import fcntl
                fcntl.flock(guard, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except OSError as error:
            raise OSError(f"Cannot lock desktop {purpose} directory: {out}") from error
        yield


def publish_file(source, destination):
    # Windows rename fails on collision. On POSIX publish a complete file
    # exclusively, leaving its staging name for TemporaryDirectory to remove.
    if os.name == "nt":
        source.rename(destination)
    else:
        os.link(source, destination)


def checksums(files):
    return "".join(f"{files[name]}  {name}\n" for name in sorted(files))


def _previous_receipt(receipt, allowed):
    if receipt.is_symlink():
        raise ValueError("Redirected desktop checksums")
    if not receipt.exists():
        return {}
    if not receipt.is_file() or receipt.stat().st_size > 4096:
        raise ValueError("Invalid desktop checksums")
    raw = receipt.read_bytes()
    prior = {}
    for line in raw.decode("ascii").splitlines():
        checksum, _, name = line.partition("  ")
        if (not re.fullmatch("[0-9a-f]{64}", checksum) or not re.fullmatch(allowed, name)
                or name in prior):
            raise ValueError("Unexpected desktop checksums")
        prior[name] = checksum
    if not prior:
        raise ValueError("Empty desktop checksums")
    prior[receipt.name] = hashlib.sha256(raw).hexdigest()
    return prior


def _rollback(attempts, error):
    """Only undo our own unchanged output. An interrupted call may not have landed."""
    for target, incoming, original, checksum in reversed(attempts):
        try:
            try:
                current = target.lstat()
            except FileNotFoundError:
                continue
            if (os.path.samestat(current, incoming) and current.st_size == incoming.st_size
                    and current.st_mtime_ns == incoming.st_mtime_ns and digest(target) == checksum
                    and os.path.samestat(incoming, target.lstat())):
                if original is None:
                    target.unlink()
                else:
                    original.replace(target)
        except Exception as cleanup:
            error.add_note(f"Could not restore desktop output {target}: {cleanup}")


def development_output(out):
    if out.is_symlink():
        raise ValueError("Redirected development output directory")
    directory = out.resolve()
    directory.mkdir(parents=True, exist_ok=True)
    return directory


def publish_packages(out, staged, files, *, allowed=None):
    """Keep new distributions separate and update only recognized prior packages."""
    manifest = staged / "SHA256SUMS"
    manifest.write_bytes(checksums(files).encode("ascii"))
    out.mkdir(exist_ok=True)
    with output_lock(out):
        # The DevKit stages inside its otherwise empty destination.
        if out.is_symlink() or (allowed is None and any(path != staged for path in out.iterdir())):
            raise ValueError("Desktop output directory changed")
        publish_update(out, staged, files, manifest, allowed)


def _check_output_file(path, checksum):
    if path.is_symlink() or not path.is_file() or digest(path) != checksum:
        raise ValueError(f"Desktop package changed after verification: {path.name}")


def publish_update(out, staged, files, manifest, allowed=None):
    """Publish verified archives first, checksums last, under the output lock.

    Create exclusively unless an update pattern permits replacing a file
    still matching the previous receipt. Leave unlisted packages intact.
    """
    prior = _previous_receipt(out / manifest.name, allowed) if allowed is not None else {}
    verified = {**files, manifest.name: hashlib.sha256(checksums(files).encode("ascii")).hexdigest()}
    attempts = []
    try:
        for name, checksum in verified.items():
            source, target = staged / name, out / name
            incoming = source.lstat()
            _check_output_file(source, checksum)
            original = None
            if allowed is not None and target.is_symlink():
                raise ValueError(f"Redirected desktop output: {name}")
            if allowed is not None and target.exists():
                if not target.is_file():
                    raise ValueError(f"Invalid desktop output: {name}")
                previous = digest(target)
                if previous == checksum:
                    continue
                if prior.get(name) != previous:
                    raise ValueError(f"Changed or unrelated desktop output: {name}")
                original = staged / (".old-" + name)
                os.link(target, original)
                if original.is_symlink() or digest(original) != previous or not original.samefile(target):
                    raise ValueError(f"Desktop output changed while publishing: {name}")
            # A signal can interrupt Python after the syscall but before it returns.
            attempts.append((target, incoming, original, checksum))
            if original is not None:
                source.replace(target)
            else:
                try:
                    publish_file(source, target)
                except FileExistsError:
                    attempts.pop()  # The exclusive operation lost a race.
                    raise
        # A writer outside the lock can replace a published member while
        # the other files are moving. Check the actual destinations as a set.
        for name, checksum in verified.items():
            _check_output_file(out / name, checksum)
    except BaseException as error:
        _rollback(attempts, error)
        raise
