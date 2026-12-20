#!/usr/bin/env python3
"""Run the installed desktop suite without a checkout, login session or network."""

import argparse
import json
import os
from pathlib import Path
import platform
import re
import secrets
import shutil
import subprocess
import tempfile

import linux_packages
from project_sdk import require, sha256

ROOT = Path(__file__).resolve().parents[2]
DRIVER = (
    "platforms/linux/install.py",
    "tools/linux_desktop.py", "tools/verify_package.py", "tools/verify_mozjs_prebuilt.py",
    "tools/e2e/run-linux-desktop.py", "tools/e2e/linux_packages.py", "tools/e2e/manager_x11.py",
    "tools/e2e/project_x11.py", "tools/e2e/project_sdk.py", "tools/e2e/dev_credentials.py",
    "tools/e2e/android_elf.py", "tools/e2e/foundation_exports.py",
)
WAYLAND = ("tools/e2e/run-linux-wayland.py", "tools/e2e/wayland_socket.py")
BWRAP = "/usr/bin/bwrap"
CLEAN = {"PATH": "/usr/bin:/bin", "LANG": "C.UTF-8"}


def private_etc(etc):
    """A disposable login and system font directory. Never export the host's /etc."""
    uid, gid = os.geteuid(), os.getegid()
    (etc / "fonts").mkdir(parents=True)
    (etc / "passwd").write_text("root:x:0:0:root:/root:/bin/sh\n"
                                f"cavetto:x:{uid}:{gid}:Cavetto:/tmp/user:/bin/sh\n")
    (etc / "group").write_text(f"root:x:0:\ncavetto:x:{gid}:cavetto\n")
    (etc / "nsswitch.conf").write_text("passwd: files\ngroup: files\nhosts: files\n")
    (etc / "hosts").write_text("127.0.0.1 localhost cavetto-test\n::1 localhost\n")
    (etc / "machine-id").write_text(secrets.token_hex(16) + "\n")
    (etc / "os-release").symlink_to("/usr/lib/os-release")
    aliases = ("45-generic", "45-latin", "49-sansserif", "60-generic", "60-latin", "65-nonlatin",
               "70-fonts-noto-cjk")
    rules = "".join(f'<include ignore_missing="yes">/usr/share/fontconfig/conf.avail/{name}.conf</include>'
                    for name in aliases)
    (etc / "fonts/fonts.conf").write_text(
        f"<fontconfig><dir>/usr/share/fonts</dir><cachedir>/tmp/fonts</cachedir>{rules}</fontconfig>\n")
    (etc / "alternatives").mkdir()
    for name in ("awk", "import", "which"):
        binary = Path("/usr/bin") / name
        if binary.is_symlink() and binary.readlink() == Path("/etc/alternatives") / name:
            target = binary.resolve(strict=True)
            require(target.is_relative_to("/usr/bin") and target.is_file(), "Non-system tool alternative")
            (etc / "alternatives" / name).symlink_to(target)


def extra_tools(driver, prefixes, wayland):
    """Only explicitly named test executables and their extra Debian runtime libraries."""
    programs = ["Xvfb", "xvfb-run", "xdotool"]
    libraries = ["libxdo.so.3"]
    if wayland:
        programs.extend(("sway", "swaymsg", "grim"))
        libraries.extend(("libGLESv2.so.2", "libliftoff.so.0", "libseat.so.1", "libwlroots-0.18.so",
                          "libxcb-errors.so.0", "libxcb-ewmh.so.2"))
    multiarch = f"lib/{platform.machine()}-linux-gnu"
    for prefix in prefixes:
        root = prefix.resolve(strict=True)
        selected = []
        for folder, names in (("bin", programs), (multiarch, libraries)):
            for name in names:
                source = root / folder / name
                if not os.path.lexists(source):
                    continue
                source = source.resolve(strict=True)
                # Debian library links may resolve to the same SONAME with
                # more version components. Never follow a link to another tool.
                versioned = folder == multiarch and re.fullmatch(re.escape(name) + r"(?:\.\d+)+", source.name)
                require(source.parent == root / folder and source.is_file() and (source.name == name or versioned),
                        f"Expected an installed tool under its prefix: {name}")
                require(folder != "bin" or os.access(source, os.X_OK), f"Non-executable display tool: {name}")
                dest = driver / ("bin" if folder == "bin" else "lib") / name
                require(not dest.exists(), f"Repeated tool: {name}")
                dest.parent.mkdir(exist_ok=True)
                shutil.copyfile(source, dest)
                dest.chmod(0o755 if folder == "bin" else 0o644)
                selected.append(name)
        require(selected, "No supported test tools under this prefix")


def stage(temp, prefixes, wayland):
    private_etc(temp / "etc")
    linux_packages.copy_dpkg_inventory(Path("/var/lib/dpkg"), temp / "dpkg")
    driver = temp / "driver"
    for name in DRIVER + (WAYLAND if wayland else ()):
        source = ROOT / name
        require(source.is_file() and source.resolve() == source, f"Invalid driver file: {name}")
        (driver / name).parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(source, driver / name)
    extra_tools(driver, prefixes, wayland)
    return {str(path.relative_to(driver)): sha256(path) for path in sorted(driver.rglob("*")) if path.is_file()}


def namespace(temp):
    command = [BWRAP, "--unshare-all", "--unshare-user", "--disable-userns", "--die-with-parent",
               "--new-session", "--hostname", "cavetto-test", "--clearenv", "--tmpfs", "/tmp",
               "--proc", "/proc", "--dev", "/dev", "--dir", "/run", "--dir", "/tmp/user",
               "--chdir", "/tmp/user", "--ro-bind", str(temp / "etc"), "/etc",
               "--ro-bind", str(temp / "dpkg"), "/var/lib/dpkg"]
    for name in ("bin", "sbin", "lib", "lib64", "share"):
        directory = "/usr/" + name
        if name == "lib64" and not Path(directory).exists():
            continue
        command.extend(("--ro-bind", directory, directory))
        if name != "share":
            command.extend(("--symlink", directory[1:], "/" + name))
    return command


def command(temp, packages, names, result, wayland):
    args = namespace(temp)
    driver = temp / "driver"
    args.extend(("--ro-bind", str(driver), "/driver", "--bind", str(result), "/result"))
    for name in (*names, linux_packages.desktop.installer.SUMS):
        args.extend(("--ro-bind", str(packages / name), "/artifacts/" + name))
    environment = dict(CLEAN, HOME="/tmp/user", USER="cavetto", PYTHONDONTWRITEBYTECODE="1")
    if (driver / "bin").is_dir():
        environment["PATH"] = "/driver/bin:" + CLEAN["PATH"]
    if (driver / "lib").is_dir():
        environment["LD_LIBRARY_PATH"] = "/driver/lib"
    for key, value in environment.items():
        args.extend(("--setenv", key, value))
    args.extend(("--remount-ro", "/", "--", "/usr/bin/python3", "-u",
                 "/driver/tools/e2e/run-linux-desktop.py", "--packages", "/artifacts", "--out", "/result"))
    if wayland:
        args.append("--wayland")
    return args


def namespace_checks(info):
    checks = {}
    for key in ("mnt", "pid", "net", "ipc", "uts"):
        observed = info.get(key + "-namespace")
        current = Path("/proc/self/ns", key).stat().st_ino
        checks[key] = type(observed) is int and observed > 0 and observed != current
    return checks


def execute(packages, out, wayland, prefixes):
    require(os.geteuid() != 0, "Use a non-root account")
    out.mkdir(mode=0o700, parents=True, exist_ok=False)
    result = out / "installed"
    result.mkdir(mode=0o700)
    report = {"status": "failed", "uid": os.geteuid(), "wayland": wayland}
    try:
        report["bwrap"] = subprocess.check_output([BWRAP, "--version"], text=True, env=CLEAN).strip()
        report["packages"] = files = linux_packages.checksums(packages)
        linux_packages.artifact_names(files)
        with tempfile.TemporaryDirectory(dir="/tmp", prefix="cavetto-isolated-") as directory:
            temp = Path(directory)
            report["driver"] = stage(temp, prefixes, wayland)
            report["dpkg_status_sha256"] = sha256(temp / "dpkg/status")
            args = command(temp, packages, files, result, wayland)
            with tempfile.TemporaryFile() as info, (out / "driver.log").open("xb") as log:
                args[1:1] = ["--info-fd", str(info.fileno())]
                run = subprocess.run(args, env=CLEAN, stdin=subprocess.DEVNULL, pass_fds=(info.fileno(),),
                                     stdout=log, stderr=subprocess.STDOUT)
                report["exit"] = run.returncode
                info.seek(0)
                report["isolated"] = namespace_checks(json.loads(info.read() or b"{}"))
                require(not run.returncode, f"Isolated installation failed. See {out / 'driver.log'}")
                require(all(report["isolated"].values()), "Missing or shared host namespace")
        receipt = result / "report.json"
        require(receipt.is_file() and not receipt.is_symlink(), "Missing installation evidence")
        installed = json.loads(receipt.read_bytes())
        require(installed["status"] == "passed" and installed["packages"] == files
                and ("wayland" in installed) == wayland, "Installation evidence mismatch")
        report["report_sha256"] = sha256(receipt)
        report["status"] = "passed"
    finally:
        (out / "isolation.json").write_text(json.dumps(report, indent=2) + "\n")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--packages", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True, help="New evidence directory")
    parser.add_argument("--wayland", action="store_true", help="Include the installed Sway client lifecycle")
    parser.add_argument("--tools-prefix", type=Path, action="append", default=[],
                        help="Additional trusted Debian /usr prefix for the display harness only")
    args = parser.parse_args()
    execute(args.packages.resolve(strict=True), args.out.absolute(), args.wayland, args.tools_prefix)
    print("Isolated desktop installation passed", args.out / "isolation.json")


if __name__ == "__main__":
    main()
