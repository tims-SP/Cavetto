"""Validate the paired desktop packages and install into disposable user-owned roots."""

import io
import os
from pathlib import Path
import platform
import re
import shutil
import subprocess
import sys
import tarfile

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import linux_desktop as desktop
import linux_dpkg
from project_sdk import require, sha256
from project_x11 import desktop_env

ENTRY = Path("share/applications") / desktop.installer.ENTRY
DOCS = Path("share/doc/cavetto")
ICON = Path("share/icons/hicolor/scalable/apps") / (desktop.installer.APP + ".svg")


def checksums(packages):
    """Use the exact artifact pair from this build, ignoring any older builds in --out."""
    sums = packages / desktop.installer.SUMS
    require(sums.is_file() and not sums.is_symlink() and sums.stat().st_size <= 4096, "Invalid package file list")
    files = {}
    for line in sums.read_text("ascii").splitlines():
        digest, sep, name = line.partition("  ")
        require(sep and re.fullmatch("[0-9a-f]{64}", digest)
                and re.fullmatch("[a-zA-Z0-9_+.\\-]+", name) and name not in files,
                "Unexpected or duplicate package entry")
        path = packages / name
        require(path.is_file() and not path.is_symlink() and sha256(path) == digest,
                f"Invalid desktop checksum for {name}")
        files[name] = digest
    require(len(files) == 2, "Expected a verified tarball and Debian package")
    return files


def artifact_names(files):
    arch = platform.machine()
    archive = next((name for name in files if name.endswith(".tar.gz")), "")
    match = re.fullmatch(r"Cavetto-(\d+\.\d+\.\d+)-linux-" + re.escape(arch) + r"\.tar\.gz", archive)
    require(match, "Expected a native Linux desktop archive")
    version = match[1]
    deb = next(name for name in files if name != archive)
    expected = rf"cavetto_{re.escape(version)}\+local\d+\.{files[archive][:10]}_{desktop.ARCHITECTURES[arch]}\.deb"
    require(re.fullmatch(expected, deb), "Debian package and archive are from different builds")
    return archive, deb, arch, version


def artifacts(packages, work, files):
    archive, deb, arch, version = artifact_names(files)
    for field, wanted in (("Version", deb.split("_")[1]), ("Architecture", desktop.ARCHITECTURES[arch])):
        actual = desktop.run("dpkg-deb", "-f", packages / deb, field)
        require(actual == wanted, f"Unexpected Debian {field}: {actual}")
    depends = desktop.run("dpkg-deb", "-f", packages / deb, "Depends")
    require("libxkbcommon-x11-0" in depends.split(", "), "Missing X11 keyboard runtime dependency")
    recommendations = desktop.run("dpkg-deb", "-f", packages / deb, "Recommends").split(", ")
    require(desktop.ALSA in recommendations and "mpv" not in recommendations, "Unexpected desktop audio dependencies")
    release = desktop.extract_archive(packages / archive, archive.removesuffix(".tar.gz"), work)
    desktop.read_notices(release / "README.txt")
    desktop.verify_binary(release / "cavetto", arch, version, work)
    return release, packages / deb


def user_env(session):
    """Exercise the desktop installer's CPU path on an isolated login session."""
    return dict(desktop_env(session), RUNE_CPU_FIRST="only", VK_DRIVER_FILES="/dev/null")


def command(arguments, work, env):
    result = subprocess.run(arguments, cwd=work, env=env, capture_output=True,
                            text=True, timeout=150, stdin=subprocess.DEVNULL)
    require(not result.returncode, f"{Path(arguments[0]).name} failed: {result.stderr[-1200:]}")
    return result.stdout.strip()


def portable(release, work, env):
    local = Path(env["HOME"]) / ".local"
    binary, manager = local / "bin/cavetto", local / "bin/cavetto-manage"
    entry, icon = local / ENTRY, local / ICON
    command([release / "install"], work, env)
    current = desktop.installer.verify(release)
    require(command([manager, "--status"], work, env).splitlines()
            == [f"Current: {current}", "Previous: none"], "Unexpected portable installation state")
    command(["desktop-file-validate", entry], work, env)
    require(icon.read_bytes() == (release / "cavetto.svg").read_bytes(), "Missing desktop icon")
    require(sha256(binary) == sha256(release / "cavetto"), "Installed portable ELF differs")
    return binary, entry


def remove_portable(work, env):
    local = Path(env["HOME"]) / ".local"
    manager = local / "bin/cavetto-manage"
    command([manager, "--uninstall"], work, env)
    for file in (manager, local / "bin/cavetto", local / ENTRY, local / ICON, local / "lib/cavetto-desktop"):
        require(not os.path.lexists(file), "Uninstall left a portable launch path behind")


def check_deb(package, env):
    """Accept exactly the shipped files and media notices, without maintainer scripts."""
    require(subprocess.check_output(["dpkg-deb", "-f", package, "Package"], env=env,
                                    timeout=30, text=True).strip() == "cavetto", "Wrong Debian package")
    raw = subprocess.check_output(["dpkg-deb", "--ctrl-tarfile", package], env=env, timeout=30)
    with tarfile.open(fileobj=io.BytesIO(raw)) as tar:
        members = [entry for entry in tar if not (entry.name == "." and entry.isdir())]
        require(len(members) == 1 and members[0].name == "./control" and members[0].isfile(),
                "Unexpected Debian control files")
    expected = {"./usr/bin/cavetto", f"./usr/{ENTRY}", f"./usr/{ICON}"}
    expected.update(f"./usr/{DOCS}/{name}" for name in desktop.DEB_DOCUMENTS)
    parents = {"./" + str(p) for item in expected for p in Path(item).parents} | {"."}
    with subprocess.Popen(["dpkg-deb", "--fsys-tarfile", package],
                          env=env, stdout=subprocess.PIPE) as process:
        with tarfile.open(fileobj=process.stdout, mode="r|") as tar:
            for entry in tar:
                if entry.isdir() and entry.name in parents:
                    continue
                require(entry.isfile() and entry.name in expected and entry.mode & 0o7000 == 0,
                        "Unexpected Debian payload")
                expected.remove(entry.name)
        while process.stdout.read(65536):
            pass
        require(not process.wait(timeout=30) and not expected, "Incomplete Debian payload")


def copy_dpkg_inventory(source, db):
    """Copy metadata, never host maintainer scripts or locks, to a fresh private root."""
    require(source.is_dir() and not source.is_symlink() and (source / "info").is_dir()
            and not (source / "info").is_symlink(), "Invalid dpkg metadata directory")
    (db / "info").mkdir(parents=True)
    # Without info/format modern dpkg silently looks up libc6.list instead
    # of libc6:ARCH.list. Older installations can lack the format marker.
    optional = ("info/format", "arch", "arch-native")
    paths = [source / "status", *(source / "info").glob("*.list")]
    paths.extend(source / name for name in optional if os.path.lexists(source / name))
    for path in paths:
        require(path.is_file() and not path.is_symlink(), f"Invalid dpkg metadata: {path.name}")
        shutil.copyfile(path, db / path.relative_to(source))


def verify_dpkg_inventory(db, env):
    """Make dpkg read the lists. Its exit status alone does not reject missing files."""
    result = subprocess.run(["dpkg-query", f"--admindir={db}", "--search", "*/libc.so.6"],
                            stdin=subprocess.DEVNULL, capture_output=True, env=env, text=True, timeout=90)
    arch = desktop.ARCHITECTURES[platform.machine()]
    owners = {line.partition(": ")[0] for line in result.stdout.splitlines() if line.endswith("/libc.so.6")}
    require(result.returncode == 0 and not result.stderr.strip() and owners & {"libc6", f"libc6:{arch}"},
            f"Incomplete dpkg inventory for {arch}: {result.stderr[:500]}")


def dpkg(package, release, work, env, *, pipes=None):
    """Keep the live host read-only. Let dpkg check real dependencies under a private root."""
    require(os.geteuid() != 0, "Run the desktop acceptance as a normal user")
    check_deb(package, env)
    root = linux_dpkg.ROOT if pipes else work / "dpkg-root"
    db = root / "var/lib/dpkg"
    if not pipes:
        copy_dpkg_inventory(Path("/var/lib/dpkg"), db)
    verify_dpkg_inventory(db, env)
    require(b"\nPackage: cavetto\n" not in b"\n" + (db / "status").read_bytes(),
            "Run the Debian test on a system without Cavetto installed")
    arguments = ["dpkg", f"--root={root}", f"--log={root / 'dpkg.log'}", "--force-not-root", "--no-triggers"]
    if pipes:
        linux_dpkg.request(pipes, b"I")
    else:
        # An outer minimal image can exclude all documentation except copyright.
        # Request the full Cavetto set only inside this disposable installation.
        command([*arguments, f"--path-include=/usr/{DOCS}/*", "--install", package],
                work, dict(env, PATH="/usr/sbin:/usr/bin:/sbin:/bin"))
    status = command(["dpkg-query", f"--admindir={db}", "-W", "-f", "${Status}", "cavetto"], work, env)
    require(status == "install ok installed", "dpkg did not configure Cavetto")
    usr = root / "usr"
    binary = usr / "bin/cavetto"
    require(binary.stat().st_uid == os.geteuid() and sha256(binary) == sha256(release / "cavetto"),
            "Debian and portable ELF differ in ownership or content")
    require((usr / ICON).read_bytes() == (release / "cavetto.svg").read_bytes(), "Debian icon differs")
    guide = release / "README.txt"
    for name, expected in desktop.deb_documents(guide).items():
        path = usr / DOCS / name
        require(path.is_file() and not path.is_symlink() and path.stat().st_size == len(expected)
                and path.read_bytes() == expected, f"Debian and portable {name} differ")
    command(["desktop-file-validate", usr / ENTRY], work, env)
    require("Exec=/usr/bin/cavetto" in (usr / ENTRY).read_text().splitlines(), "Wrong Debian launcher")
    return binary, arguments


def remove_deb(arguments, work, env, *, pipes=None):
    if pipes:
        linux_dpkg.request(pipes, b"R")
    else:
        command([*arguments, "--remove", "cavetto"], work, dict(env, PATH="/usr/sbin:/usr/bin:/sbin:/bin"))
    usr = (linux_dpkg.ROOT if pipes else work / "dpkg-root") / "usr"
    for path in ("bin/cavetto", ENTRY, ICON, *(DOCS / name for name in desktop.DEB_DOCUMENTS)):
        require(not os.path.lexists(usr / path), "dpkg retained a removed file")
