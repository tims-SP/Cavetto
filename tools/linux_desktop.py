"""Build the Linux desktop application from release inputs and verify both packages."""

import gzip
import hashlib
import importlib.util
import json
import mmap
import os
from pathlib import Path
import platform
import re
import shlex
import shutil
import stat
import subprocess
import sys
import tarfile
import tempfile
import tomllib
from urllib.parse import unquote

import build_media
import verify_mozjs_prebuilt as mozjs
from verify_package import inspect_elf

ROOT = Path(__file__).resolve().parents[1]
LINUX = ROOT / "platforms/linux"
ICON = ROOT / "assets/brand/cavetto/app-icons/cavetto-app-icon-light-1024.svg"
SPEC = importlib.util.spec_from_file_location("cavetto_install", LINUX / "install.py")
installer = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(installer)

ROLES = ("shell", "shell-deck", "feed-reader", "staging-board", "file-manager",
         "home", "images", "books", "video")
ARCHITECTURES = {"x86_64": "amd64", "aarch64": "arm64"}
MEDIA_LIBS = ("cavetto_media", "avformat", "avcodec", "swresample", "swscale", "avutil")
SHARED_MEDIA = re.compile(r"lib(?:avcodec|avformat|avutil|swscale|swresample|avresample|avfilter|"
                          r"avdevice|postproc|mpv|miniaudio|cavetto_media|asound|pulse)(?=[^a-z]|$)", re.I)
MEDIA_NOTICES = {"FFmpeg.LICENSE.txt": b"GNU LESSER GENERAL PUBLIC LICENSE",
                 "FFmpeg.RELINK.txt": b"tools/build_media.py",
                 "miniaudio.LICENSE.txt": b"MIT No Attribution"}
DEB_DOCUMENTS = ("README", "copyright", *MEDIA_NOTICES)
ALSA = "libasound2t64 | libasound2"


def run(*args, cwd=ROOT, env=None, timeout=120):
    return subprocess.run(args, cwd=cwd, env=env, check=True, text=True,
                          stdout=subprocess.PIPE, timeout=timeout).stdout.strip()


def digest_file(path):
    with path.open("rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def sums(directory, names):
    return "".join(f"{digest_file(directory / name)}  {name}\n" for name in sorted(names))


def release_input(name):
    """Accept canonical project-relative files, including nested npm dependencies."""
    if not isinstance(name, str) or not name or re.search(r"[:\\\x00-\x1f\x7f]", name):
        raise ValueError(f"Invalid release input path: {name!r}")
    relative = Path(name)
    if relative.is_absolute() or relative.as_posix() != name or ".." in relative.parts:
        raise ValueError(f"Non-canonical release input path: {name!r}")
    path = ROOT
    for part in relative.parts:
        path /= part
        if path.is_symlink():
            raise ValueError(f"Redirected release input: {name}")
    if not path.is_file():
        raise ValueError(f"Missing release input: {name}")
    return path


def verify_modules(role, modules, digests):
    """Check the original source bytes that app-build.mjs hashed before transformation."""
    if not isinstance(modules, list) or not modules:
        raise ValueError(f"Missing release modules for {role}")
    seen = set()
    for module in modules:
        name = module.get("module_id") if isinstance(module, dict) else None
        if not isinstance(name, str) or name in seen:
            raise ValueError(f"Invalid or duplicate release module in {role}: {name!r}")
        seen.add(name)
        if name not in digests:
            digests[name] = digest_file(release_input(name))
        if module.get("digest") != digests[name]:
            raise ValueError(f"Stale release module in {role}: {name}. Rebuild the desktop assets.")
    if f"apps/foundation/{role}.tsx" not in seen:
        raise ValueError(f"Missing release entry module for {role}")


def verify_inputs(verified_bundle):
    assets = [release_input("apps/foundation/welcome.xml")]
    digests = {}
    for role in ROLES:
        source = release_input(f"dist/{role}.js")
        expected_manifest = release_input(f"dist/{role}.js.manifest.json")
        manifest, info = verified_bundle(source)
        if manifest != expected_manifest:
            raise ValueError(f"Unexpected release manifest for {role}")
        for key, expected in (("build_profile", "release"), ("artifact_id", role + ":release"),
                              ("framework", role), ("artifact_format", "source_js"),
                              ("sourcemap_file", None), ("sourcemap_digest", None)):
            if info.get(key) != expected:
                raise ValueError(f"Invalid {key} in {manifest}")
        verify_modules(role, info.get("modules"), digests)
        assets.extend((source, manifest))
    return assets


def build_paths():
    home = Path.home()
    roots = {"home": home, "source": ROOT,
             "target": ROOT / os.environ.get("CARGO_TARGET_DIR", "target"),
             "cargo": ROOT / (os.environ.get("CARGO_HOME") or home / ".cargo"),
             "rustup": ROOT / (os.environ.get("RUSTUP_HOME") or home / ".rustup"),
             "media": build_media.cache_dir()}
    # Cargo can emit either the configured path or its symlink destination.
    return {p: label for label, root in roots.items() for p in (root, root.resolve()) if p.parent != p}


def remap_build_paths(env, directory):
    # Let Cargo resolve rustflags (including target-specific settings) first.
    # rustc uses the last matching prefix, so map nested caches last.
    paths = sorted(build_paths().items(), key=lambda pair: len(pair[0].parts))
    flags = [f"--remap-path-prefix={path}=cavetto/{label}" for path, label in paths]
    prior = env.get("RUSTC_WRAPPER", env.get("CARGO_BUILD_RUSTC_WRAPPER"))
    command = shlex.quote(prior) + " " if prior else ""
    wrapper = Path(directory) / "rustc-wrapper"
    wrapper.write_text('#!/bin/sh\nexec ' + command + '"$@" ' + shlex.join(flags) + '\n')
    wrapper.chmod(0o700)
    env["RUSTC_WRAPPER"] = str(wrapper)


def verify_embedded(binary, assets):
    """Check the actual packaged bytes, including each manifest and the offline feed."""
    with binary.open("rb") as file, mmap.mmap(file.fileno(), 0, access=mmap.ACCESS_READ) as image:
        # The inspector is a script compiled into the adapter. Stripping symbols
        # must not hide an accidental development build in the staged payload.
        for marker in (b"cavetto-debugger-inspector.js", b"__cavettoDebugEvalWithPermit"):
            if image.find(marker) >= 0:
                raise ValueError("SpiderMonkey debugger present in the desktop payload")
        # The pinned SpiderMonkey archive can have the same CI home directory.
        # Check this build's source, toolchain and cache roots, not the entire account.
        for path, label in build_paths().items():
            if label != "home" and image.find(os.fsencode(path) + b"/") >= 0:
                raise ValueError(f"Private {label} build path in the desktop payload")
        for path in assets:
            data = path.read_bytes()
            if not data or path.is_symlink() or image.find(data) < 0:
                raise ValueError(f"Missing or stale embedded release asset: {path.name}")


def check_crate(artifact, crate, source_path):
    manifest = release_input(f"crates/{crate}/Cargo.toml")
    source = release_input(f"crates/{crate}/{source_path}")
    version = tomllib.loads(manifest.read_text("utf-8"))["package"]["version"]
    package = artifact.get("package_id")
    if (not isinstance(package, str) or unquote(package) != f"path+file://{manifest.parent}#{version}"
            or artifact.get("manifest_path") != str(manifest)
            or artifact["target"].get("src_path") != str(source)):
        raise ValueError(f"Cargo {crate} artifact comes from an unexpected source")


def media_sources():
    """Check the files that control native compilation, including external Cargo inputs."""
    prefix = "crates/cavetto-host-video"
    paths = {"tools/build_media.py", f"{prefix}/Cargo.toml", f"{prefix}/build.rs"}
    native = release_input(f"{prefix}/native/audio.c").parent
    paths.update(f"{prefix}/native/{name}" for name in
                 ("audio.c", "audio.h", "convert.c", "decoder.c", "decoder.h", "internal.h"))
    for path in native.rglob("*"):
        if path.is_symlink():
            raise ValueError("Redirected native media input")
        if path.suffix in {".c", ".h"}:
            paths.add(path.relative_to(ROOT).as_posix())
    return {name: digest_file(release_input(name)) for name in sorted(paths)}


def verify_media_link(video, scripts, target_dir):
    if video is None:
        raise ValueError("Missing Cargo video adapter")
    events = [event for event in scripts if event.get("package_id") == video["package_id"]]
    if len(events) != 1:
        raise ValueError("Expected one Cargo video build script")
    script = events[0]
    libs = script.get("linked_libs")
    expected = {f"static={name}" for name in MEDIA_LIBS}
    if (not isinstance(libs, list) or not all(isinstance(lib, str) for lib in libs)
            or not expected.issubset(libs)
            or any(lib not in expected and lib.rsplit("=", 1)[-1] in MEDIA_LIBS for lib in libs)):
        raise ValueError("Expected static media archives in the Cargo link receipt")
    out = script.get("out_dir")
    if not isinstance(out, str):
        raise ValueError("Missing Cargo video output directory")
    archive = Path(out) / "libcavetto_media.a"
    if (archive.resolve() != archive or not archive.is_relative_to(target_dir / "release/build")
            or not archive.is_file()):
        raise ValueError("Missing or redirected native media archive")
    with archive.open("rb") as stream:
        if stream.read(8) != b"!<arch>\n" or not stream.read(1):
            raise ValueError("Invalid static media archive")


def verify_dynamic(dynamic):
    """Use the existing C-locale readelf report before invoking the staged executable."""
    if re.search(r"\((?:RPATH|RUNPATH)\)|\(NEEDED\)[^\n]*\[[^\]\n]*/", dynamic):
        raise ValueError("Desktop ELF refers to a private library path")
    needed = 0
    for line in dynamic.splitlines():
        if not re.search(r"\(\s*NEEDED\b", line, re.I):
            continue
        entry = re.fullmatch(r"\s*(?:0x[\da-fA-F]+\s+)?\(NEEDED\)\s+Shared library:\s*"
                             r"\[([a-zA-Z0-9_+.-]+)\]\s*", line)
        if not entry:
            raise ValueError("Malformed desktop ELF dependency")
        if SHARED_MEDIA.match(entry[1]):
            raise ValueError(f"Unexpected shared media dependency: {entry[1]}")
        needed += 1
    if not needed:
        raise ValueError("No dependencies found in the Linux desktop ELF")


def append_notices(readme):
    """The portable v1 installer verifies a fixed file set, including README.txt."""
    with tempfile.TemporaryDirectory(dir=readme.parent.parent) as temp:
        run(sys.executable, ROOT / "tools/build_media.py", "notices", "--offline", "--out", temp)
        with readme.open("ab") as output:
            for name in MEDIA_NOTICES:
                path = Path(temp) / name
                if path.is_symlink() or not path.is_file() or path.stat().st_size > 256 * 1024:
                    raise ValueError(f"Invalid media notice {name}")
                output.write(f"\n===== BEGIN {name} =====\n".encode() + path.read_bytes()
                             + f"\n===== END {name} =====\n".encode())
    read_notices(readme)


def read_notices(readme):
    """Extract each exact original notice, preserving its bytes and final newline."""
    if readme.is_symlink() or not readme.is_file() or readme.stat().st_size > 1024 * 1024:
        raise ValueError("Invalid package README")
    rest = readme.read_bytes()
    result = {}
    for name, marker in MEDIA_NOTICES.items():
        before, start, rest = rest.partition(f"\n===== BEGIN {name} =====\n".encode())
        text, end, rest = rest.partition(f"\n===== END {name} =====\n".encode())
        if (not start or not end or (result and before) or marker not in text or b"\x00" in text
                or b"\n===== BEGIN " in before or b"\n===== END " in before
                or b"\n===== BEGIN " in text or b"\n===== END " in text):
            raise ValueError(f"Missing or malformed media notice {name}")
        text.decode("utf-8")
        result[name] = text
    if rest:
        raise ValueError("Unexpected data after media notices")
    return result


def deb_documents(guide):
    """Minimal Debian images often keep only /usr/share/doc/*/copyright."""
    notices = read_notices(guide)
    combined = b"Cavetto desktop\nThird-party licenses and relinking instructions for embedded media\n"
    for name, contents in notices.items():
        combined += b"\n===== " + name.encode("ascii") + b" =====\n" + contents + b"\n"
    return {"README": guide.read_bytes(), "copyright": combined, **notices}


def cargo_release(output, target_dir):
    """Bind the package to Cargo's actual desktop binary from this successful build."""
    artifact = None
    engine = None
    video = None
    scripts = []
    finished = False
    # Other Unicode separators can occur in a valid path within one JSON record.
    for line in output.split("\n"):
        if not line:
            continue
        event = json.loads(line)
        if finished or not isinstance(event, dict):
            raise ValueError("Invalid Cargo message sequence")
        if event.get("reason") == "build-finished":
            if event.get("success") is not True:
                raise ValueError("Cargo did not confirm a successful build")
            finished = True
        elif event.get("reason") == "build-script-executed":
            scripts.append(event)
        elif event.get("reason") == "compiler-artifact":
            target = event.get("target")
            if not isinstance(target, dict):
                raise ValueError("Invalid Cargo target")
            # Cargo unifies dependency features separately from the host's flags.
            # Inspect this build's actual dependency, including cached artifacts.
            if target.get("name") == "cavetto_spidermonkey":
                if engine is not None:
                    raise ValueError("Ambiguous SpiderMonkey adapters in Cargo messages")
                if (target.get("kind") != ["lib"] or target.get("crate_types") != ["lib"]
                        or event.get("features") != []):
                    raise ValueError("Expected a minimal SpiderMonkey adapter without development features")
                check_crate(event, "cavetto-spidermonkey", "src/lib.rs")
                engine = event
            if target.get("name") == "cavetto_host_video":
                if video is not None or target.get("kind") != ["lib"] or target.get("crate_types") != ["lib"]:
                    raise ValueError("Unexpected or duplicate Cargo video adapter")
                check_crate(event, "cavetto-host-video", "src/lib.rs")
                video = event
            if target.get("name") == "cavetto_dev_mcp":
                raise ValueError("Unexpected development control server in the desktop build")
            if target.get("name") != "cavetto" or target.get("kind") != ["bin"]:
                continue
            if artifact is not None:
                raise ValueError("Ambiguous Cavetto desktop binaries in Cargo messages")
            artifact = event
    if not finished or artifact is None or engine is None:
        raise ValueError("Incomplete Cargo desktop build receipt")

    check_crate(artifact, "cavetto-dev-host", "src/bin/cavetto.rs")
    target = artifact["target"]
    if target.get("crate_types") != ["bin"] or target.get("required-features") != ["bundled-desktop"]:
        raise ValueError("Cargo desktop artifact comes from an unexpected source")
    features = artifact.get("features")
    if (not isinstance(features, list) or len(features) != 2
            or "bundled-desktop" not in features or "spidermonkey" not in features):
        raise ValueError("Unexpected Cargo desktop features")
    # target.test describes test support. Only profile.test identifies a test build.
    profile = artifact.get("profile")
    if (not isinstance(profile, dict) or profile.get("test") is not False
            or profile.get("debug_assertions") is not False or profile.get("opt_level") != "3"):
        raise ValueError("Expected an optimized Cargo release binary with debug assertions disabled")
    binary = target_dir / "release/cavetto"
    if (artifact.get("executable") != str(binary) or artifact.get("filenames") != [str(binary)]
            or binary.resolve() != binary or not binary.is_file() or not os.access(binary, os.X_OK)):
        raise ValueError("Unexpected or missing Cargo release executable")
    verify_media_link(video, scripts, target_dir)
    return binary


def build(arch, verified_bundle):
    env = os.environ.copy()
    # Both Cargo and the asset build run from ROOT, even when invoked from a subdirectory.
    # RUSTC_WRAPPER does not invalidate cached dependencies. Keep the mapped
    # desktop separate from regular Cargo builds, including the development CLI.
    target = (ROOT / env.get("CARGO_TARGET_DIR", "target") / "desktop-v1").resolve()
    env["CARGO_TARGET_DIR"] = str(target)
    pin = "linux-" + arch
    manifest = mozjs.load_manifest()
    if pin in manifest["targets"]:
        entry = manifest["targets"][pin]
        if archive := env.get("MOZJS_ARCHIVE"):
            path = Path(archive).resolve()
            if path.name != entry["asset"]:
                raise ValueError(f"Expected pinned SpiderMonkey archive {entry['asset']}")
        else:
            path = target / "mozjs-prebuilt" / entry["asset"]
            mozjs.fetch_archives(manifest, path.parent, targets=[pin])
        report = mozjs.verify_archives(manifest, path.parent, targets=[pin])
        if not report["ok"]:
            raise ValueError(", ".join(report["errors"]))
        env["MOZJS_ARCHIVE"] = str(path)
        env.pop("MOZJS_FROM_SOURCE", None)
    else:
        env.pop("MOZJS_ARCHIVE", None)
        env["MOZJS_FROM_SOURCE"] = "1"
    subprocess.run(["node", "tools/build.mjs", "--all"], cwd=ROOT, check=True, env=env)
    verify_inputs(verified_bundle)
    target.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=target) as directory:
        remap_build_paths(env, directory)
        result = subprocess.run(
            ["cargo", "build", "--locked", "--release", "--message-format=json-render-diagnostics",
             "-p", "cavetto-dev-host", "--no-default-features", "--features", "bundled-desktop",
             "--bin", "cavetto"], cwd=ROOT, check=True, env=env, stdout=subprocess.PIPE, encoding="utf-8",
        )
    return cargo_release(result.stdout, target)


def verify_linux_elf(binary, arch, cwd):
    if not stat.S_ISREG(binary.lstat().st_mode) or not os.access(binary, os.X_OK):
        raise ValueError("Expected an executable desktop file")
    with binary.open("rb") as file:
        header = file.read(64)
    if inspect_elf(header) != arch:
        raise ValueError("Desktop package architecture mismatch")
    dynamic = run("readelf", "-dW", binary, cwd=cwd, env={**os.environ, "LC_ALL": "C"})
    verify_dynamic(dynamic)


def verify_binary(binary, arch, version, cwd):
    verify_linux_elf(binary, arch, cwd)
    with tempfile.TemporaryDirectory(dir=cwd) as profile:
        # No developer HOME, project configuration, library path or display server.
        env = {"HOME": profile, "PATH": "/usr/bin:/bin", "LANG": "C.UTF-8"}
        if run(binary, "--version", cwd=cwd, env=env) != "cavetto " + version:
            raise ValueError("Unexpected desktop version")
        help_text = run(binary, "--help", cwd=cwd, env=env)
        flags = set(re.findall(r"--[a-z-]+", help_text))
        if flags.intersection(("--listen", "--token", "--bundle", "--ready-file", "--web-root", "--framework")):
            raise ValueError("Developer control flags are exposed by this binary")
        if not {"--app", "--apps", "--feed", "--check", "--install", "--publisher-key"} <= flags:
            raise ValueError("Missing desktop application, manager or reader support")
        run(binary, "--check", cwd=cwd, env=env)
        if any(Path(profile).iterdir()):
            raise ValueError("Resource verification wrote to the user profile")


def copy(source, target, mode=0o644):
    target.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(source, target)
    target.chmod(mode)


def stage(root, binary, *, strip=False):
    root.mkdir(mode=0o755)
    original = digest_file(binary) if strip else None
    copy(binary, root / "cavetto", 0o755)
    if strip:
        if digest_file(root / "cavetto") != original:
            raise ValueError("Cargo executable changed while staging")
        # Only the staged copy is stripped. Keep the original Cargo artifact
        # for debugging without forcing a rebuild of every dependency.
        run("strip", "--strip-unneeded", root / "cavetto")
    copy(LINUX / "install.py", root / "install", 0o755)
    copy(ICON, root / "cavetto.svg")
    copy(LINUX / "cavetto.desktop.in", root / "cavetto.desktop.in")
    copy(LINUX / "README.txt", root / "README.txt")
    if strip:
        append_notices(root / "README.txt")
    (root / installer.SUMS).write_text(sums(root, installer.PAYLOAD), encoding="ascii")
    installer.verify(root)


def write_archive(root, archive, epoch):
    def clean(entry):
        entry.mtime = epoch
        entry.uid = entry.gid = 0
        entry.uname = entry.gname = "root"
        entry.mode = 0o755 if entry.isdir() or entry.mode & 0o111 else 0o644
        return entry

    with archive.open("wb") as out, gzip.GzipFile(
        filename="", fileobj=out, mode="wb", compresslevel=6, mtime=epoch
    ) as compressed, tarfile.open(fileobj=compressed, mode="w") as tar:
        tar.add(root, arcname=root.name, filter=clean)


def extract_archive(archive, name, temp):
    if not re.fullmatch(r"Cavetto-\d+\.\d+\.\d+-linux-(x86_64|aarch64)", name):
        raise ValueError("Invalid desktop archive name")
    with tarfile.open(archive, "r:gz") as tar:
        members = tar.getmembers()
        wanted = {name} | {f"{name}/{p}" for p in (*installer.PAYLOAD, installer.SUMS)}
        if len(members) != len(wanted) or {m.name for m in members} != wanted or any(
                (not m.isdir() if m.name == name else not m.isfile()) for m in members):
            raise ValueError("Unexpected desktop archive layout")
        tar.extractall(temp, filter="data")
    installer.verify(temp / name)
    return temp / name


def check_archive(archive, name, arch, version):
    with tempfile.TemporaryDirectory() as directory:
        temp = Path(directory)
        release = extract_archive(archive, name, temp)
        read_notices(release / "README.txt")
        verify_binary(release / "cavetto", arch, version, temp)


def deb_dependencies(directory, binary):
    # dpkg-shlibdeps uses the actual ELF versions from this build distribution.
    control = directory / "debian/control"
    control.parent.mkdir()
    control.write_text(
        "Source: cavetto\nSection: utils\nPriority: optional\n\n"
        "Package: cavetto\nArchitecture: any\nDescription: Cavetto desktop\n",
        encoding="utf-8",
    )
    deps = run("dpkg-shlibdeps", "-O", "-e" + str(binary), cwd=directory, timeout=600,
               env={k: v for k, v in os.environ.items() if k != "LD_LIBRARY_PATH"})
    depends = next((line.partition("=")[2] for line in deps.splitlines()
                    if line.startswith("shlibs:Depends=")), "")
    if "libc6" not in depends:
        raise ValueError("dpkg-shlibdeps did not report the runtime C library")
    # Rune loads its window system, fonts and optional GPU drivers on demand.
    return (depends + ", libwayland-client0, libxkbcommon0, libxkbcommon-x11-0, libx11-6, libxcb1, "
            "libfontconfig1, libfreetype6, fonts-dejavu-core | fonts-liberation")


def write_deb(payload, destination, arch, version, revision, epoch):
    with tempfile.TemporaryDirectory() as directory:
        work = Path(directory)
        root = work / "package"
        binary = root / "usr/bin/cavetto"
        entry = root / "usr/share/applications" / installer.ENTRY
        icon = root / "usr/share/icons/hicolor/scalable/apps" / (installer.APP + ".svg")
        copy(payload / "cavetto", binary, 0o755)
        copy(payload / "cavetto.svg", icon)
        docs = root / "usr/share/doc/cavetto"
        docs.mkdir(parents=True)
        documents = deb_documents(payload / "README.txt")
        for name, data in documents.items():
            (docs / name).write_bytes(data)
        entry.parent.mkdir(parents=True)
        entry.write_text((payload / "cavetto.desktop.in").read_text("utf-8")
                         .replace("@EXEC@", "/usr/bin/cavetto"), encoding="utf-8")
        run("desktop-file-validate", entry)
        control = root / "DEBIAN/control"
        # dpkg-shlibdeps locates the package root by walking up to DEBIAN/.
        control.parent.mkdir()
        dependencies = deb_dependencies(work, binary)
        installed_size = sum((p.stat().st_size + 1023) // 1024 for p in root.rglob("*"))
        control.write_text(
            f"Package: cavetto\nVersion: {version}+{revision}\n"
            f"Architecture: {ARCHITECTURES[arch]}\nSection: utils\nPriority: optional\n"
            "Maintainer: Cavetto contributors <noreply@github.com>\n"
            f"Installed-Size: {installed_size}\nDepends: {dependencies}\n"
            f"Recommends: libvulkan1, mesa-vulkan-drivers | vulkan-icd, fonts-noto-cjk, {ALSA}, "
            "zenity, gnome-keyring, xdg-utils, xdg-desktop-portal\n"
            "Homepage: https://github.com/tims-SP/Cavetto\n"
            "Description: Cavetto desktop workspace\n"
            " Local reader, staging board, file library and signed applications.\n",
            encoding="utf-8",
        )
        for path in [root, *root.rglob("*")]:
            path.chmod(0o755 if path.is_dir() or path == binary else 0o644)
        run("dpkg-deb", "--root-owner-group", "-Zgzip", "-z6", "--build", root, destination, timeout=600,
            env={**os.environ, "SOURCE_DATE_EPOCH": str(epoch)})
        if run("dpkg-deb", "-f", destination, "Architecture") != ARCHITECTURES[arch]:
            raise ValueError("Wrong Debian package architecture")
        extracted = work / "unpacked"
        run("dpkg-deb", "-x", destination, extracted)
        installed = extracted / "usr/bin/cavetto"
        if digest_file(installed) != digest_file(binary):
            raise ValueError("Debian package did not retain the desktop binary")
        for name in documents:
            path = extracted / docs.relative_to(root) / name
            if path.is_symlink() or path.read_bytes() != (docs / name).read_bytes():
                raise ValueError(f"Debian package did not retain {name}")
        run("desktop-file-validate", extracted / entry.relative_to(root))
        verify_binary(installed, arch, version, work)


def stage_devkit_bins(source, root, arch):
    for name in ("cavetto-dev", "cavetto-dev-host", "cavetto-web-bridge"):
        path = source / name
        if not stat.S_ISREG(path.lstat().st_mode) or not os.access(path, os.X_OK):
            raise ValueError(f"Expected executable development tool: {path}")
        target = root / "bin" / name
        copy(path, target, 0o755)
        verify_linux_elf(target.resolve(), arch, root)


def package_devkit(out, stage_web_assets):
    """Assemble the SDK and both development hosts, without desktop release assets."""
    arch = platform.machine()
    if platform.system() != "Linux" or arch not in ARCHITECTURES:
        raise ValueError("Build the development kit on native x86_64 or aarch64 Linux")
    epoch = int(os.environ.get("SOURCE_DATE_EPOCH") or run("git", "log", "-1", "--format=%ct"))
    out = out.resolve()
    out.mkdir(parents=True, exist_ok=True)
    if any(out.iterdir()):
        raise ValueError("Choose an empty directory for the development kit")
    with tempfile.TemporaryDirectory(dir=out) as directory:
        work = Path(directory)
        root = work / "cavetto-dev"
        stage_web_assets(Path.cwd(), root)
        stage_devkit_bins(Path(os.environ.get("CARGO_TARGET_DIR") or "target") / "debug", root, arch)
        notices = root / "Linux-notices.txt"
        notices.write_text("Cavetto Linux development host\n", encoding="utf-8")
        append_notices(notices)
        copy(ROOT / "packages/cavetto-sdk/README.md", root / "README.md")
        run("npm", "pack", "--workspace=@cavetto/sdk", "--pack-destination", root)
        sdk, = root.glob("cavetto-sdk-*.tgz")
        with tarfile.open(sdk, "r:gz") as package:
            for name in ("package/package.json", "package/dist/cli.mjs", "package/dist/notes.tsx"):
                member = package.getmember(name)
                if not member.isfile() or not member.size:
                    raise ValueError(f"Invalid packed SDK entry: {name}")
        paths = [p.relative_to(root).as_posix() for p in root.rglob("*") if p.is_file()]
        (root / installer.SUMS).write_text(sums(root, paths), encoding="utf-8")
        archive = work / f"Cavetto-DevKit-linux-{arch}.tar.gz"
        write_archive(root, archive, epoch)
        manifest = work / installer.SUMS
        manifest.write_text(sums(work, [archive.name]), encoding="ascii")
        for path in (archive, manifest):
            path.replace(out / path.name)
            print(out / path.name)


def package(out, deb, verified_bundle):
    arch = platform.machine()
    if platform.system() != "Linux" or arch not in ARCHITECTURES:
        raise ValueError("Build Linux desktop packages on native x86_64 or aarch64 Linux")
    media = media_sources()
    binary = build(arch, verified_bundle)
    _assemble(out, deb, verified_bundle, arch, binary, media=media)


def _assemble(out, deb, verified_bundle, arch, binary, *, media=None):
    if binary.name != "cavetto" or binary.parent.name != "release" or binary.is_symlink():
        raise ValueError("Expected Cargo release/cavetto")
    if media is None or media_sources() != media:
        raise ValueError("Media sources changed during the desktop build")
    version = tomllib.loads((ROOT / "crates/cavetto-dev-host/Cargo.toml").read_text())["package"]["version"]
    epoch = int(os.environ.get("SOURCE_DATE_EPOCH") or run("git", "log", "-1", "--format=%ct"))
    if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", version) or not 0 <= epoch < 2**32:
        raise ValueError("Invalid desktop version or SOURCE_DATE_EPOCH")
    out = out.resolve()
    out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=out) as directory:
        work = Path(directory)
        name = f"Cavetto-{version}-linux-{arch}"
        root = work / name
        stage(root, binary, strip=True)
        verify_embedded(root / "cavetto", verify_inputs(verified_bundle))
        archive = work / (name + ".tar.gz")
        write_archive(root, archive, epoch)
        check_archive(archive, name, arch, version)
        files = [archive.name]
        if deb:
            revision = f"local{epoch}.{digest_file(archive)[:10]}"
            filename = f"cavetto_{version}+{revision}_{ARCHITECTURES[arch]}.deb"
            write_deb(root, work / filename, arch, version, revision, epoch)
            files.append(filename)
        if media_sources() != media:
            raise ValueError("Media sources changed during desktop packaging")
        manifest = work / installer.SUMS
        manifest.write_text(sums(work, files), encoding="ascii")
        for name in (*files, manifest.name):
            (work / name).replace(out / name)
            print(out / name)
