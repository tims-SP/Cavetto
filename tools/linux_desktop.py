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
import shutil
import stat
import subprocess
import sys
import tarfile
import tempfile
import tomllib
from urllib.parse import unquote

if __package__:
    from . import build_han, build_media, desktop_assets
    from . import build_paths as compiler_paths
    from .verify_package import inspect_elf
else:
    import build_han
    import build_media
    import build_paths as compiler_paths
    import desktop_assets
    from verify_package import inspect_elf

ROOT = Path(__file__).resolve().parents[1]
LINUX = ROOT / "platforms/linux"
ICON = ROOT / "assets/brand/cavetto/app-icons/cavetto-app-icon-light-1024.svg"
SPEC = importlib.util.spec_from_file_location("cavetto_install", LINUX / "install.py")
installer = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(installer)

ROLES = desktop_assets.ROLES
ARCHITECTURES = {"x86_64": "amd64", "aarch64": "arm64"}
MEDIA_LIBS = ("cavetto_media", "avformat", "avcodec", "swresample", "swscale", "avutil")
SHARED_MEDIA = re.compile(r"lib(?:avcodec|avformat|avutil|swscale|swresample|avresample|avfilter|"
                          r"avdevice|postproc|mpv|miniaudio|cavetto_media|asound|pulse)(?=[^a-z]|$)", re.I)
FONT_NOTICE = "CavettoHan.LICENSE.txt"
NOTICES = {"FFmpeg.LICENSE.txt": b"GNU LESSER GENERAL PUBLIC LICENSE",
           "FFmpeg.RELINK.txt": b"tools/build_media.py",
           "miniaudio.LICENSE.txt": b"MIT No Attribution",
           FONT_NOTICE: b"SIL OPEN FONT LICENSE Version 1.1"}
DEB_DOCUMENTS = ("README", "copyright", *NOTICES)
ALSA = "libasound2t64 | libasound2"


def run(*args, cwd=ROOT, env=None, timeout=120):
    return subprocess.run(args, cwd=cwd, env=env, check=True, text=True,
                          stdout=subprocess.PIPE, timeout=timeout).stdout.strip()


digest_file = build_media.digest


def sums(directory, names):
    return desktop_assets.checksums({name: digest_file(directory / name) for name in names})


def release_input(name):
    return desktop_assets.release_input(ROOT, name)


def verify_inputs(verified_bundle):
    assets = desktop_assets.release_assets(ROOT, ROLES, verified_bundle)
    assets[build_han.asset(build_han.FONT)] = build_han.OTF
    return assets


def build_paths():
    target = ROOT / os.environ.get("CARGO_TARGET_DIR", "target")
    return compiler_paths.build_paths(ROOT, target, media=build_media.cache_dir())


def remap_build_paths(env, directory):
    compiler_paths.remap_build_paths(env, directory, build_paths())


def verify_embedded(binary, assets):
    """Check the actual packaged bytes, including each manifest and the offline feed."""
    with binary.open("rb") as file, mmap.mmap(file.fileno(), 0, access=mmap.ACCESS_READ) as image:
        desktop_assets.check_embedded(image, assets, [(0, len(image))])
        # The pinned SpiderMonkey archive can have the same CI home directory.
        # Check this build's source, toolchain and cache roots, not the entire account.
        for path, label in build_paths().items():
            if label != "home" and image.find(os.fsencode(path) + b"/") >= 0:
                raise ValueError(f"Private {label} build path in the desktop payload")
        return hashlib.sha256(image).hexdigest()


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
    if not isinstance(libs, list) or not all(isinstance(lib, str) for lib in libs):
        raise ValueError("Expected static media archives in the Cargo link receipt")
    # Cargo permits [KIND[:MODIFIERS]=]NAME[:RENAME]. Each media library
    # must appear once under its own name, even alongside system libraries.
    media = [lib for lib in libs
             if any(name in MEDIA_LIBS for name in lib.rsplit("=", 1)[-1].split(":"))]
    if len(media) != len(expected) or set(media) != expected:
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
    if re.search(r"\(\s*(?:FILTER|AUXILIARY|AUDIT|DEPAUDIT)\s*\)", dynamic, re.I):
        raise ValueError("Unexpected desktop ELF filter or audit dependency")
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
            for name in NOTICES:
                path = build_han.asset("OFL.txt") if name == FONT_NOTICE else Path(temp) / name
                if path.is_symlink() or not path.is_file() or path.stat().st_size > 256 * 1024:
                    raise ValueError(f"Invalid notice {name}")
                output.write(f"\n===== BEGIN {name} =====\n".encode() + path.read_bytes()
                             + f"\n===== END {name} =====\n".encode())
    read_notices(readme)


def _read_guide(readme):
    """Keep the original guide and its embedded notices from a single read."""
    if readme.is_symlink() or not readme.is_file() or readme.stat().st_size > 1024 * 1024:
        raise ValueError("Invalid package README")
    guide = rest = readme.read_bytes()
    result = {}
    for name, marker in NOTICES.items():
        before, start, rest = rest.partition(f"\n===== BEGIN {name} =====\n".encode())
        text, end, rest = rest.partition(f"\n===== END {name} =====\n".encode())
        if (not start or not end or (result and before) or marker not in text or b"\x00" in text
                or (name == FONT_NOTICE and hashlib.sha256(text).hexdigest() != build_han.OFL)
                or b"\n===== BEGIN " in before or b"\n===== END " in before
                or b"\n===== BEGIN " in text or b"\n===== END " in text):
            raise ValueError(f"Missing or malformed notice {name}")
        text.decode("utf-8")
        result[name] = text
    if rest:
        raise ValueError("Unexpected data after notices")
    return guide, result


def read_notices(readme):
    return _read_guide(readme)[1]


def deb_documents(guide):
    """Minimal Debian images often keep only /usr/share/doc/*/copyright."""
    original, notices = _read_guide(guide)
    combined = b"Cavetto desktop\nThird-party licenses and FFmpeg relinking instructions\n"
    for name, contents in notices.items():
        combined += b"\n===== " + name.encode("ascii") + b" =====\n" + contents + b"\n"
    return {"README": original, "copyright": combined, **notices}


def cargo_release(output, target_dir, *, build_dir=None):
    """Bind the package to Cargo's actual desktop binary from this successful build."""
    artifact = None
    required = {"cavetto_spidermonkey": (), "cavetto_foundation_host": (),
                "cavetto_dev_host": desktop_assets.HOST_FEATURES}
    adapters = set()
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
            if not isinstance(target, dict) or not isinstance(target.get("name"), str):
                raise ValueError("Invalid Cargo target")
            # Check Cargo's unified dependency features even on cache hits.
            name = target.get("name")
            if name in required:
                if name in adapters:
                    raise ValueError(f"Ambiguous {name} adapters in Cargo messages")
                if target.get("kind") != ["lib"] or target.get("crate_types") != ["lib"]:
                    raise ValueError(f"Expected a Cargo library for {name}")
                desktop_assets.check_cargo_features(event, required[name])
                check_crate(event, name.replace("_", "-"), "src/lib.rs")
                adapters.add(name)
            if name == "cavetto_host_video":
                if video is not None or target.get("kind") != ["lib"] or target.get("crate_types") != ["lib"]:
                    raise ValueError("Unexpected or duplicate Cargo video adapter")
                check_crate(event, "cavetto-host-video", "src/lib.rs")
                video = event
            desktop_assets.check_release_target(name)
            if name != "cavetto" or target.get("kind") != ["bin"]:
                if event.get("executable") is not None:
                    raise ValueError(f"Unexpected Cargo desktop executable: {name}")
                continue
            if artifact is not None:
                raise ValueError("Ambiguous Cavetto desktop binaries in Cargo messages")
            artifact = event
    if not finished or artifact is None or len(adapters) != len(required):
        raise ValueError("Incomplete Cargo desktop build receipt")

    check_crate(artifact, "cavetto-dev-host", "src/bin/cavetto.rs")
    target = artifact["target"]
    if target.get("crate_types") != ["bin"] or target.get("required-features") != ["bundled-desktop"]:
        raise ValueError("Cargo desktop artifact comes from an unexpected source")
    desktop_assets.check_cargo_features(artifact, desktop_assets.HOST_FEATURES)
    # target.test describes test support. Only profile.test identifies a test build.
    profile = artifact.get("profile")
    if (not isinstance(profile, dict) or profile.get("test") is not False
            or profile.get("debug_assertions") is not False or profile.get("opt_level") != "3"):
        raise ValueError("Expected an optimized Cargo release binary with debug assertions disabled")
    binary = target_dir / "release/cavetto"
    if (artifact.get("executable") != str(binary) or artifact.get("filenames") != [str(binary)]
            or binary.resolve() != binary or not binary.is_file() or not os.access(binary, os.X_OK)):
        raise ValueError("Unexpected or missing Cargo release executable")
    verify_media_link(video, scripts, target_dir if build_dir is None else build_dir)
    return binary


def desktop_build_dir():
    # RUSTC_WRAPPER does not invalidate cached dependencies. Isolate remapped builds.
    return (ROOT / os.environ.get("CARGO_TARGET_DIR", "target") / "desktop-v1").resolve()


def build(arch, verified_bundle, *, package_target=None):
    env = os.environ.copy()
    build_dir = desktop_build_dir()
    target = build_dir if package_target is None else package_target
    env["CARGO_TARGET_DIR"] = str(target)
    if package_target is not None:
        env["CARGO_BUILD_BUILD_DIR"] = str(build_dir)
    desktop_assets.configure_mozjs(env, build_dir, "linux-" + arch)
    subprocess.run(["node", "tools/build.mjs", "--foundation"], cwd=ROOT, check=True, env=env)
    assets = verify_inputs(verified_bundle)
    target.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=target) as directory:
        remap_build_paths(env, directory)
        result = subprocess.run(
            ["cargo", "build", "--locked", "--release", "--message-format=json-render-diagnostics",
             "-p", "cavetto-dev-host", "--no-default-features", "--features", "bundled-desktop",
             "--bin", "cavetto"], cwd=ROOT, check=True, env=env, stdout=subprocess.PIPE, encoding="utf-8",
        )
    return cargo_release(result.stdout, target, build_dir=build_dir), assets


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
        desktop_assets.check_desktop_options(run(binary, "--help", cwd=cwd, env=env))
        run(binary, "--check", cwd=cwd, env=env)
        if any(Path(profile).iterdir()):
            raise ValueError("Resource verification wrote to the user profile")


def copy(source, target, mode=0o644):
    target.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(source, target)
    target.chmod(mode)


def stage(root, binary, *, strip=False, cargo_digest=None):
    root.mkdir(mode=0o755)
    original = digest_file(binary) if strip else None
    if strip and cargo_digest is not None and original != cargo_digest:
        raise ValueError("Cargo executable changed before staging")
    copy(binary, root / "cavetto", 0o755)
    stripped_digest = None
    if strip:
        if digest_file(root / "cavetto") != original:
            raise ValueError("Cargo executable changed while staging")
        # Keep the original Cargo artifact for debugging.
        run("strip", "--strip-unneeded", root / "cavetto")
        stripped_digest = digest_file(root / "cavetto")
    copy(LINUX / "install.py", root / "install", 0o755)
    copy(ICON, root / "cavetto.svg")
    copy(LINUX / "cavetto.desktop.in", root / "cavetto.desktop.in")
    copy(LINUX / "README.txt", root / "README.txt")
    if strip:
        append_notices(root / "README.txt")
    (root / installer.SUMS).write_text(sums(root, installer.PAYLOAD), encoding="ascii")
    installer.verify(root)
    return stripped_digest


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


def _inspection_copy(source, directory, checksum):
    """Keep every reader on the same receipt-bound bytes until inspection ends."""
    if not stat.S_ISREG(source.lstat().st_mode):
        raise ValueError(f"Invalid desktop package: {source.name}")
    snapshot = directory / source.name
    with source.open("rb") as incoming, snapshot.open("xb") as output:
        shutil.copyfileobj(incoming, output)
    if digest_file(snapshot) != checksum:
        raise ValueError(f"Desktop package changed before inspection: {source.name}")
    return snapshot


def check_archive(archive, name, arch, version, verified, *, checksum):
    with tempfile.TemporaryDirectory() as directory:
        temp = Path(directory)
        snapshot = _inspection_copy(archive, temp, checksum)
        release = extract_archive(snapshot, name, temp)
        if desktop_assets.package_files(release) != verified:
            raise ValueError("Portable package differs from the verified desktop")
        read_notices(release / "README.txt")
        verify_binary(release / "cavetto", arch, version, temp)
        desktop_assets.check_launched_files(release, verified)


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


def write_deb_control(root, binary, arch, version, revision):
    control = root / "DEBIAN/control"
    # dpkg-shlibdeps locates the package root by walking up to DEBIAN/.
    control.parent.mkdir()
    dependencies = deb_dependencies(root.parent, binary)
    installed_size = sum((p.stat().st_size + 1023) // 1024 for p in root.rglob("*"))
    control_bytes = (
        f"Package: cavetto\nVersion: {version}+{revision}\n"
        f"Architecture: {ARCHITECTURES[arch]}\nSection: utils\nPriority: optional\n"
        "Maintainer: Cavetto contributors <noreply@github.com>\n"
        f"Installed-Size: {installed_size}\nDepends: {dependencies}\n"
        f"Recommends: libvulkan1, mesa-vulkan-drivers | vulkan-icd, fonts-noto-cjk, {ALSA}, "
        "zenity, gnome-keyring, xdg-utils, xdg-desktop-portal\n"
        "Homepage: https://github.com/tims-SP/Cavetto\n"
        "Description: Cavetto desktop workspace\n"
        " Local reader, staging board, file library and signed applications.\n"
    ).encode("utf-8")
    control.write_bytes(control_bytes)
    return control_bytes


def write_deb(payload, destination, arch, version, revision, epoch, verified):
    with tempfile.TemporaryDirectory() as directory:
        work = Path(directory)
        root = work / "package"
        binary = root / "usr/bin/cavetto"
        entry = root / "usr/share/applications" / installer.ENTRY
        icon = root / "usr/share/icons/hicolor/scalable/apps" / (installer.APP + ".svg")
        # Bind the extracted package to the verified inputs and rendered bytes,
        # independently of changes to the staging tree during dependency checks.
        expected = {}
        for name, path in (("cavetto", binary), ("cavetto.svg", icon)):
            copy(payload / name, path, 0o755 if path == binary else 0o644)
            checksum = verified[Path(name)]
            if digest_file(path) != checksum:
                raise ValueError(f"Changed Debian input: {name}")
            expected[path.relative_to(root)] = checksum
        docs = root / "usr/share/doc/cavetto"
        generated = {docs / name: data for name, data in deb_documents(payload / "README.txt").items()}
        template = (payload / "cavetto.desktop.in").read_bytes()
        if hashlib.sha256(template).hexdigest() != verified[Path("cavetto.desktop.in")]:
            raise ValueError("Changed Debian input: cavetto.desktop.in")
        text = template.decode("utf-8").replace("\r\n", "\n").replace("\r", "\n")
        generated[entry] = text.replace("@EXEC@", "/usr/bin/cavetto").encode("utf-8")
        for path, data in generated.items():
            checksum = hashlib.sha256(data).hexdigest()
            if path == docs / "README" and checksum != verified[Path("README.txt")]:
                raise ValueError("Changed Debian input: README.txt")
            expected[path.relative_to(root)] = checksum
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(data)
        run("desktop-file-validate", entry)
        control_bytes = write_deb_control(root, binary, arch, version, revision)
        for path in [root, *root.rglob("*")]:
            path.chmod(0o755 if path.is_dir() or path == binary else 0o644)
        run("dpkg-deb", "--root-owner-group", "-Zgzip", "-z6", "--build", root, destination, timeout=600,
            env={**os.environ, "SOURCE_DATE_EPOCH": str(epoch)})
        checksum = digest_file(destination)
        snapshot = _inspection_copy(destination, work, checksum)
        if run("dpkg-deb", "-f", snapshot, "Architecture") != ARCHITECTURES[arch]:
            raise ValueError("Wrong Debian package architecture")
        metadata = work / "metadata"
        run("dpkg-deb", "-e", snapshot, metadata)
        if desktop_assets.package_files(metadata) != {Path("control"): hashlib.sha256(control_bytes).hexdigest()}:
            raise ValueError("Debian control archive differs from the staged desktop")
        extracted = work / "unpacked"
        run("dpkg-deb", "-x", snapshot, extracted)
        installed = extracted / "usr/bin/cavetto"
        if desktop_assets.package_files(extracted) != expected:
            raise ValueError("Debian package differs from the staged desktop")
        run("desktop-file-validate", extracted / entry.relative_to(root))
        verify_binary(installed, arch, version, work)
        desktop_assets.check_launched_files(extracted, expected)
        return checksum


def stage_devkit_bins(source, root, arch):
    for name in desktop_assets.DEVKIT_BINARIES:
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
    out = desktop_assets.development_output(out)
    if any(out.iterdir()):
        raise ValueError("Choose an empty directory for the development kit")
    with tempfile.TemporaryDirectory(dir=out) as directory:
        work = Path(directory)
        root = work / "cavetto-dev"
        stage_web_assets(Path.cwd(), root)
        stage_devkit_bins(Path(os.environ.get("CARGO_TARGET_DIR") or "target") / "debug", root, arch)
        build_han.asset(build_han.FONT)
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
        desktop_assets.publish_packages(out, work, {archive.name: digest_file(archive)})
        print(out / archive.name)
        print(out / installer.SUMS)


def package(out, deb, verified_bundle):
    arch = platform.machine()
    if platform.system() != "Linux" or arch not in ARCHITECTURES:
        raise ValueError("Build Linux desktop packages on native x86_64 or aarch64 Linux")
    desktop_assets.check_output(ROOT, ROLES, out)
    media = media_sources()
    build_dir = desktop_build_dir()
    build_dir.mkdir(parents=True, exist_ok=True)
    # Cargo releases its lock before we can digest and stage the executable.
    with tempfile.TemporaryDirectory(prefix="build-", dir=build_dir) as directory:
        binary, assets = build(arch, verified_bundle, package_target=Path(directory))
        _assemble(out, deb, verified_bundle, arch, binary, media=media, assets=assets,
                  cargo_digest=digest_file(binary))


def _assemble(out, deb, verified_bundle, arch, binary, *, media, assets, cargo_digest=None):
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
        stripped_digest = stage(root, binary, strip=True, cargo_digest=cargo_digest)
        if verify_inputs(verified_bundle) != assets:
            raise ValueError("Foundation assets changed during the desktop build")
        verified = desktop_assets.package_files(root)
        if verified[Path("cavetto")] != stripped_digest:
            raise ValueError("Desktop binary changed after stripping")
        if verify_embedded(root / "cavetto", assets) != verified[Path("cavetto")]:
            raise ValueError("Desktop binary changed during verification")
        archive = work / (name + ".tar.gz")
        write_archive(root, archive, epoch)
        files = {archive.name: digest_file(archive)}
        check_archive(archive, name, arch, version, verified, checksum=files[archive.name])
        if deb:
            revision = f"local{epoch}.{files[archive.name][:10]}"
            filename = f"cavetto_{version}+{revision}_{ARCHITECTURES[arch]}.deb"
            files[filename] = write_deb(root, work / filename, arch, version, revision, epoch, verified)
        if media_sources() != media:
            raise ValueError("Media sources changed during desktop packaging")
        if verify_inputs(verified_bundle) != assets:
            raise ValueError("Foundation assets changed during desktop packaging")
        allowed = r"Cavetto-[0-9.]+-linux-\w+\.tar\.gz|cavetto_[0-9.]+\+local[0-9a-f.]+_\w+\.deb"
        desktop_assets.publish_packages(out, work, files, allowed=allowed)
        for name in (*files, installer.SUMS):
            print(out / name)
