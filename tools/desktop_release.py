"""Windows and macOS packaging for the bundled Cavetto desktop (FTR-PLT-001).

The release entry point has no control server. Verify the executable from the
archive, outside the checkout, before making either the archive or checksum visible.
"""
from contextlib import contextmanager, nullcontext
import gzip
import hashlib
import json
import mmap
import os
from pathlib import Path
import plistlib
import re
import shutil
import struct
import subprocess
import sys
import tarfile
import tempfile
import tomllib
import zipfile

if __package__:
    from . import build_media, verify_mozjs_prebuilt as mozjs, verify_package
else:
    import build_media
    import verify_mozjs_prebuilt as mozjs
    import verify_package

ROOT = Path(__file__).resolve().parents[1]
ROLES = ("shell", "shell-deck", "feed-reader", "staging-board", "file-manager",
         "home", "images", "books", "video")
EXE = {"windows": "Cavetto.exe", "macos": "Contents/MacOS/Cavetto"}
HOSTS = {"windows": "win32", "macos": "darwin"}
TRIPLES = {"windows": {"x86_64": "x86_64-pc-windows-msvc"},
           "macos": {"arm64": "aarch64-apple-darwin", "x86_64": "x86_64-apple-darwin"}}


def release_assets(verified_bundle):
    """Read only the exact Foundation slots from bundled.rs, including the alternate skin."""
    scripts = {role: ROOT / "dist" / (role + ".js") for role in ROLES}
    paths = [ROOT / "apps/foundation/welcome.xml"]
    for script in scripts.values():
        paths.extend((script, script.with_suffix(".js.manifest.json")))
    if any(p.resolve() != p or not p.is_file() or not p.stat().st_size for p in paths):
        raise ValueError("Missing or redirected desktop resources")
    assets = {p: build_media.digest(p) for p in paths}
    modules = {}
    for role, script in scripts.items():
        expected_manifest = script.with_suffix(".js.manifest.json")
        manifest, info = verified_bundle(script, manifest_digest=assets[expected_manifest])
        if manifest != expected_manifest or info["artifact_digest"] != assets[script]:
            raise ValueError(f"Changed desktop release for {role}")
        expected = {"framework": role, "artifact_id": role + ":release", "build_profile": "release",
                    "artifact_format": "source_js", "sourcemap_file": None}
        if any(info.get(k) != v for k, v in expected.items()):
            raise ValueError(f"Unexpected desktop release manifest for {role}")
        seen = set()
        for item in info["modules"]:
            name = item["module_id"]
            path = ROOT / name
            if (name in seen or "\\" in name or ":" in name or path.resolve() != path
                    or not path.is_relative_to(ROOT) or path.relative_to(ROOT).as_posix() != name):
                raise ValueError(f"Unexpected desktop module in {role}")
            seen.add(name)
            if name not in modules:
                modules[name] = build_media.digest(path)
            if modules[name] != item["digest"]:
                raise ValueError(f"Stale desktop module {name}")
        if f"apps/foundation/{role}.tsx" not in seen:
            raise ValueError(f"Missing entry for {role}")
    if any(p.resolve() != p or build_media.digest(p) != digest for p, digest in assets.items()):
        raise ValueError("Changed desktop release inputs")
    return assets


def check_embedded(exe, assets):
    with exe.open("rb") as stream, mmap.mmap(stream.fileno(), 0, access=mmap.ACCESS_READ) as image:
        for marker in (b"cavetto-debugger-inspector.js", b"__cavettoDebugEvalWithPermit"):
            if image.find(marker) != -1:
                raise ValueError("Unexpected desktop debugger")
        regions = [(0, len(image))]
        magic = int.from_bytes(image[:4], "big")
        if magic in (0xCAFEBABE, 0xCAFEBABF):
            # A signed universal input skips the per-architecture builds. Search
            # only inside each verified Mach-O range, never in the other slice.
            arches = verify_package._macho_slices(stream, len(image))
            stride, fmt = (20, ">II") if magic == 0xCAFEBABE else (32, ">QQ")
            regions = [struct.unpack_from(fmt, image, 16 + i * stride) for i in range(len(arches))]
        for path, digest in assets.items():
            contents = path.read_bytes()
            if (hashlib.sha256(contents).hexdigest() != digest
                    or any(image.find(contents, start, start + size) < 0 for start, size in regions)):
                raise ValueError(f"Missing or changed desktop resource {path.name}")


def cargo_binary(output, binary):
    records = [json.loads(line) for line in output.split("\n") if line]
    if not records or records[-1].get("reason") != "build-finished" or records[-1].get("success") is not True:
        raise ValueError("Incomplete Cargo desktop build")
    artifacts = [e for e in records if e["reason"] == "compiler-artifact"]
    if any(e["target"]["name"] == "cavetto_dev_mcp" for e in artifacts):
        raise ValueError("Unexpected desktop control server")
    for name, crate, entry, features in (
        ("cavetto_spidermonkey", "cavetto-spidermonkey", "lib.rs", []),
        ("cavetto_host_video", "cavetto-host-video", "lib.rs", None),
        ("cavetto", "cavetto-dev-host", "bin/cavetto.rs", ["bundled-desktop", "spidermonkey"]),
    ):
        selected = [e for e in artifacts if e["target"]["name"] == name]
        if len(selected) != 1:
            raise ValueError(f"Expected one Cargo desktop artifact for {name}")
        record = selected[0]
        source = ROOT / "crates" / crate
        if (Path(record["manifest_path"]) != source / "Cargo.toml"
                or Path(record["target"]["src_path"]) != source / "src" / entry
                or (features is not None and sorted(record["features"]) != features)):
            raise ValueError(f"Wrong source or features for {name}")
        if name == "cavetto_host_video":
            scripts = [e for e in records if e["reason"] == "build-script-executed"
                       and e["package_id"] == record["package_id"]]
            libs = {"static=" + lib for lib in ("cavetto_media", *build_media.LIBS)}
            if len(scripts) != 1 or not libs.issubset(scripts[0]["linked_libs"]):
                raise ValueError("Missing static media libraries")
    profile = record["profile"]
    if (record["target"]["kind"] != ["bin"] or profile["test"] or profile["debug_assertions"]
            or profile["opt_level"] != "3" or record.get("executable") != str(binary)
            or not binary.is_file() or binary.resolve() != binary):
        raise ValueError("Unexpected Cargo desktop executable")
    return binary


def build_target():
    return (ROOT / os.getenv("CARGO_TARGET_DIR", "target") / "desktop-v1").resolve()


def build(system, arch, assets, *, target=None):
    triple = TRIPLES[system][arch]
    if target is None:
        target = build_target()
    env = dict(os.environ, CARGO_TARGET_DIR=str(target), PYTHON=sys.executable)
    manifest = mozjs.load_manifest()
    key = next((name for name, value in mozjs.TARGET_TRIPLES.items() if value == triple), None)
    if key:
        entry = manifest["targets"][key]
        archive = target / "mozjs-prebuilt" / entry["asset"]
        if env.get("MOZJS_ARCHIVE"):
            archive = Path(env["MOZJS_ARCHIVE"]).resolve()
            if archive.name != entry["asset"]:
                raise ValueError(f"Expected {entry['asset']}")
        elif env.get("CARGO_NET_OFFLINE") != "true":
            mozjs.fetch_archives(manifest, archive.parent, targets=[key])
        report = mozjs.verify_archives(manifest, archive.parent, targets=[key])
        if not report["ok"]:
            raise ValueError(", ".join(report["errors"]))
        env["MOZJS_ARCHIVE"] = str(archive)
        env.pop("MOZJS_FROM_SOURCE", None)
    else:
        # No x86_64 Darwin archive is pinned. Use Cargo's locked source crate.
        env.pop("MOZJS_ARCHIVE", None)
        env["MOZJS_FROM_SOURCE"] = "1"
    args = ["cargo", "build", "--locked", "--release", "--message-format=json-render-diagnostics",
            "-p", "cavetto-dev-host", "--target", triple, "--bin", "cavetto",
            "--no-default-features", "--features", "bundled-desktop"]
    output = subprocess.run(args, cwd=ROOT, env=env, check=True, stdout=subprocess.PIPE, encoding="utf-8")
    name = "cavetto.exe" if system == "windows" else "cavetto"
    binary = cargo_binary(output.stdout, target / triple / "release" / name)
    check_embedded(binary, assets)
    return binary


def stage(root, system, binaries, version):
    destination = root / EXE[system]
    destination.parent.mkdir(parents=True, exist_ok=True)
    if len(binaries) == 1:
        shutil.copyfile(binaries[0], destination)
    elif system == "macos" and len(binaries) == 2:
        subprocess.run(["/usr/bin/lipo", "-create", *binaries, "-output", destination], check=True)
    else:
        raise ValueError("Invalid desktop binary selection")
    destination.chmod(0o755)
    if system == "macos":
        info = {
            "CFBundleDevelopmentRegion": "en", "CFBundleDisplayName": "Cavetto",
            "CFBundleExecutable": "Cavetto", "CFBundleIdentifier": verify_package.DESKTOP_BUNDLE_ID,
            "CFBundleInfoDictionaryVersion": "6.0", "CFBundleName": "Cavetto", "CFBundlePackageType": "APPL",
            "CFBundleShortVersionString": version, "CFBundleVersion": version,
            "CFBundleSupportedPlatforms": ["MacOSX"], "NSHighResolutionCapable": True,
        }
        (root / "Contents/Info.plist").write_bytes(plistlib.dumps(info))
    # Keep the notices inside the installed app on macOS.
    notices = root / "Contents/Resources" if system == "macos" else root
    write_notices(notices, system, version)


def write_notices(notices, system, version):
    notices.mkdir(exist_ok=True)
    subprocess.run([sys.executable, ROOT / "tools/build_media.py", "notices", "--offline",
                    "--out", notices], cwd=ROOT, check=True)
    executable = "Cavetto.app/Contents/MacOS/Cavetto" if system == "macos" else "Cavetto.exe"
    profile = "~/Library/Application Support/Cavetto" if system == "macos" else r"%LOCALAPPDATA%\Cavetto"
    (notices / "README.txt").write_text(
        f"Cavetto {version}\n\nOpen Cavetto to use the bundled workspace. No development server is required.\n"
        "In Reader choose Add to board, then Save as and Documents or Archive. Reopen the saved item in Files.\n"
        f"To review a signed app, use the app manager or run {executable} --apps.\n"
        f"Keep your data in {profile} when replacing or removing this copy of Cavetto.\n"
        "Use only a verified distribution. A checksum alone does not identify the publisher.\n", encoding="utf-8")


def inspect_launch(root, system, arches, version, work):
    """A resource check tests the installed entry point, not a window, GPU or input."""
    with tempfile.TemporaryDirectory(dir=work) as home:
        env = {"HOME": home, "PATH": "/usr/bin:/bin", "LANG": "en_US.UTF-8"}
        if system == "windows":
            env.update(SystemRoot=os.environ["SystemRoot"], LOCALAPPDATA=home, USERPROFILE=home,
                       PATH=str(Path(os.environ["SystemRoot"]) / "System32"))
        for arch in arches:
            prefix = ["/usr/bin/arch", "-" + arch] if system == "macos" else []
            def run(flag):
                return subprocess.run([*prefix, root / EXE[system], flag], cwd=work, env=env, check=True,
                                      stdout=subprocess.PIPE, timeout=90, encoding="utf-8").stdout.strip()
            if run("--version") != "cavetto " + version:
                raise ValueError("Desktop version mismatch")
            options = set(re.findall(r"--[a-z-]+", run("--help")))
            if (options & {"--listen", "--token", "--bundle", "--ready-file", "--web-root", "--framework"}
                    or not {"--apps", "--app", "--install", "--publisher-key", "--check", "--feed"} <= options):
                raise ValueError("Unexpected desktop command surface")
            if run("--check") != f"Cavetto {version} desktop resources verified" or any(Path(home).iterdir()):
                raise ValueError("Failed isolated desktop resource check")


def archive_and_unpack(root, system, output, work):
    """Round-trip our own staged tree and compare the resulting file set and bytes."""
    def files(directory):
        found = {}
        for path in directory.rglob("*"):
            if path.is_symlink() or not (path.is_file() or path.is_dir()):
                raise ValueError(f"Unexpected desktop package member {path.name}")
            if path.is_file():
                found[path.relative_to(directory)] = build_media.digest(path)
        return found
    original = files(root)
    if system == "windows":
        with zipfile.ZipFile(output, "x", zipfile.ZIP_DEFLATED, compresslevel=6) as archive:
            for path in sorted(original):
                archive.write(root / path, Path(root.name) / path)
        with zipfile.ZipFile(output) as archive:
            archive.extractall(work)
    else:
        with tarfile.open(output, "x:gz", compresslevel=6) as archive:
            archive.add(root, root.name)
        try:
            with gzip.open(output, "rb") as compressed:
                with tarfile.open(fileobj=compressed, mode="r:") as archive:
                    archive.extractall(work, filter="data")
                # Tar can stop before gzip has verified its trailer.
                while compressed.read(64 * 1024):
                    pass
        except (EOFError, gzip.BadGzipFile) as error:
            raise ValueError(f"Invalid macOS gzip archive: {error}") from error
    unpacked = work / root.name
    if files(unpacked) != original:
        raise ValueError("Archive differs from staged desktop")
    return unpacked


def verify_signer(root, system, signer):
    """Require an independently specified publisher and native trust decision."""
    if sys.platform != HOSTS[system]:
        raise ValueError(f"Signature verification requires a {system} host")
    root = root.resolve(strict=True)
    if system == "macos":
        if not re.fullmatch(r"[A-Z0-9]{10}", signer):
            raise ValueError("Expected an Apple developer Team ID")
        requirement = (f'anchor apple generic and identifier "{verify_package.DESKTOP_BUNDLE_ID}" '
                       f'and certificate leaf[subject.OU] = "{signer}" '
                       'and certificate leaf[field.1.2.840.113635.100.6.1.13] exists')
        subprocess.run(["/usr/bin/codesign", "--verify", "--strict", "--all-architectures",
                        "-R", requirement, root], check=True, timeout=90)
        subprocess.run(["/usr/bin/xcrun", "stapler", "validate", root], check=True, timeout=90)
        subprocess.run(["/usr/sbin/spctl", "--assess", "--type", "execute", root], check=True, timeout=90)
    else:
        if not re.fullmatch(r"[a-fA-F0-9]{64}", signer):
            raise ValueError("Expected a Windows publisher certificate SHA-256 digest")
        system_dir = Path(os.environ["SystemRoot"]) / "System32"
        shell = system_dir / "WindowsPowerShell/v1.0/powershell.exe"
        # LiteralPath and an environment argument keep the file name out of PowerShell code.
        script = """
$ErrorActionPreference = 'Stop'
$sig = Get-AuthenticodeSignature -LiteralPath $env:CAVETTO_SIGNED_IMAGE
if ($sig.Status -ne 'Valid' -or $sig.SignatureType -ne 'Authenticode' -or
    !$sig.TimeStamperCertificate -or !$sig.SignerCertificate) { throw 'Missing valid timestamped signature' }
$sha = [System.Security.Cryptography.SHA256]::Create()
try {
    $hash = [BitConverter]::ToString($sha.ComputeHash($sig.SignerCertificate.RawData)).Replace('-', '')
    if ($hash -ne $env:CAVETTO_PUBLISHER_SHA256) { throw 'Wrong signing certificate' }
} finally { $sha.Dispose() }
"""
        subprocess.run([shell, "-NoProfile", "-NonInteractive", "-Command", script], check=True, timeout=90,
                       cwd=system_dir, env=dict(os.environ, CAVETTO_SIGNED_IMAGE=str(root / EXE[system]),
                                                CAVETTO_PUBLISHER_SHA256=signer))


def signed_tree(source, root, system, version):
    """Import only distribution members. Do not launch the caller's tree."""
    if source.is_symlink() or not source.is_dir():
        raise ValueError("Expected an extracted signed Cavetto directory")
    source = source.resolve()
    docs = Path("Contents/Resources") if system == "macos" else Path(".")
    required = {docs / name for name in ("README.txt", "FFmpeg.LICENSE.txt", "FFmpeg.RELINK.txt",
                                         "miniaudio.LICENSE.txt")}
    required.add(Path(EXE[system]))
    optional = set()
    if system == "macos":
        required.update((Path("Contents/Info.plist"), Path("Contents/_CodeSignature/CodeResources")))
        optional.add(Path("Contents/CodeResources"))  # stapled ticket
    found = set()
    for file in source.rglob("*"):
        name = file.relative_to(source)
        if file.resolve() != file or file.is_symlink():
            raise ValueError("Redirected signed package member")
        if file.is_dir():
            continue
        if name not in required | optional or not file.is_file() or not file.stat().st_size:
            raise ValueError("Unexpected signed package member")
        found.add(name)
    if not required <= found:
        raise ValueError("Incomplete signed desktop package")
    for name in sorted(found):
        dest = root / name
        dest.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(source / name, dest)
        dest.chmod(0o755 if name == Path(EXE[system]) else 0o644)
    # Windows signs only the executable. Both packages must preserve media notices.
    with tempfile.TemporaryDirectory() as temp:
        write_notices(Path(temp), system, version)
        for path in Path(temp).iterdir():
            if (root / docs / path.name).read_bytes() != path.read_bytes():
                raise ValueError("Changed documentation after signing")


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


def package(system, out, verified_bundle, universal=False, signed_from=None, signer=None):
    if (signed_from is None) != (signer is None):
        raise ValueError("Signed packaging requires both a source and an independent publisher identity")
    if sys.platform != HOSTS[system]:
        raise ValueError(f"A native {system} build host is required")
    if out.is_symlink() or (out.exists() and any(out.iterdir())):
        raise ValueError("Choose an empty desktop output directory")
    rust = subprocess.check_output(["rustc", "-vV"], text=True)
    host = next(line.removeprefix("host: ") for line in rust.splitlines() if line.startswith("host: "))
    arches = [arch for arch, triple in TRIPLES[system].items() if triple == host]
    if not arches:
        raise ValueError(f"Unsupported desktop host {host}")
    if universal:
        if system != "macos" or arches != ["arm64"]:
            raise ValueError("Universal acceptance requires an Apple Silicon build host with Rosetta")
        arches.append("x86_64")
    target = build_target() if signed_from is None else None
    if target is not None:
        output = out.resolve()
        # Keep sibling destinations available, including a custom packages/ under target.
        roots = [target / "release", target / "mozjs-prebuilt"]
        roots.extend(target / TRIPLES[system][arch] / "release" for arch in arches)
        for root in roots:
            path = root.resolve()
            if path.is_relative_to(output) or output.is_relative_to(path):
                raise ValueError("Desktop output overlaps the build directory")
    version = tomllib.loads((ROOT / "crates/cavetto-dev-host/Cargo.toml").read_text("utf-8"))["package"]["version"]
    if target is not None:
        target.mkdir(parents=True, exist_ok=True)
    out.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=out.parent) as temp, tempfile.TemporaryDirectory() as work:
        root = Path(temp) / ("Cavetto.app" if system == "macos" else "Cavetto")
        # Cargo releases its own lock before copyfile or lipo reads the checked binaries.
        with output_lock(target, "build") if target is not None else nullcontext():
            subprocess.run(["node", "tools/build.mjs", "--foundation"], cwd=ROOT, check=True)
            assets = release_assets(verified_bundle)
            if target is not None:
                binaries = [build(system, arch, assets, target=target) for arch in arches]
                stage(root, system, binaries, version)
            else:
                signed_tree(signed_from, root, system, version)
        info = verify_package.verify_desktop_dir(root, system, arches)
        if info.get("version", version) != version:
            raise ValueError("Unexpected app version")
        arch = "universal" if universal else arches[0]
        extension = "tar.gz" if system == "macos" else "zip"
        result = Path(temp) / "output"
        result.mkdir()
        trust = "unsigned" if signed_from is None else "signed"
        archive = result / f"Cavetto-{version}-{system}-{arch}-{trust}.{extension}"
        unpacked = archive_and_unpack(root, system, archive, Path(work))
        verify_package.verify_desktop_dir(unpacked, system, arches)
        check_embedded(unpacked / EXE[system], assets)
        if signer is not None:
            verify_signer(unpacked, system, signer)
        inspect_launch(unpacked, system, arches, version, Path(work))
        digest = build_media.digest(archive)
        (result / "SHA256SUMS").write_bytes(f"{digest}  {archive.name}\n".encode("ascii"))
        out.mkdir(exist_ok=True)
        with output_lock(out):
            if out.is_symlink() or any(out.iterdir()):
                raise ValueError("Desktop output directory changed")
            staged = archive.lstat()
            delivered = out / archive.name
            publish_file(archive, delivered)
            try:
                publish_file(result / "SHA256SUMS", out / "SHA256SUMS")
            except OSError as error:
                # Leave an unexpectedly replaced or changed file alone.
                try:
                    current = delivered.lstat()
                    if (os.path.samestat(staged, current)
                            and current.st_size == staged.st_size
                            and current.st_mtime_ns == staged.st_mtime_ns
                            and build_media.digest(delivered) == digest
                            and os.path.samestat(staged, delivered.lstat())):
                        delivered.unlink()
                except FileNotFoundError:
                    pass
                except OSError as cleanup:
                    error.add_note(f"Could not remove the incomplete desktop archive: {cleanup}")
                raise
        print(out / archive.name, digest)
