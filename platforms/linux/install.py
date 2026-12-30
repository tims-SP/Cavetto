#!/usr/bin/python3 -I
"""Install Cavetto for this Linux user. The user profile is never an install target."""

import argparse
import fcntl
import hashlib
import os
from pathlib import Path
import re
import shutil
import stat
import subprocess
import sys
import tempfile
import uuid


APP = "io.github.tims_sp.Cavetto"
PAYLOAD = ("cavetto", "install", "cavetto.svg", "cavetto.desktop.in", "README.txt")
SUMS = "SHA256SUMS"
ENTRY = APP + ".desktop"
MARKER = ".cavetto-desktop-v1"
DIGEST = re.compile("[0-9a-f]{64}")


def require(condition, message):
    if not condition:
        raise ValueError(message)


def hash_file(path):
    require(stat.S_ISREG(path.lstat().st_mode), f"Expected a regular file at {path}")
    sha = hashlib.sha256()
    with path.open("rb") as stream:
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            sha.update(block)
    return sha.hexdigest()


def verify(directory):
    manifest = directory / SUMS
    require(manifest.lstat().st_size <= 4096, "Invalid package file list")
    digest = hash_file(manifest)
    expected = {}
    for line in manifest.read_text("ascii").splitlines():
        checksum, sep, name = line.partition("  ")
        require(sep and DIGEST.fullmatch(checksum) and name in PAYLOAD and name not in expected,
                "Unexpected, duplicate or malformed package entry")
        expected[name] = checksum
    require(expected.keys() == set(PAYLOAD), "Incomplete package file list")
    for name, checksum in expected.items():
        require(hash_file(directory / name) == checksum, f"Checksum mismatch for {name}")
    return digest


def desktop(template, path):
    # Desktop Entry unescapes string escapes before parsing a quoted Exec argument.
    value = str(path)
    require(all(ord(c) >= 32 and c != "\x7f" for c in value),
            "A launcher path cannot contain control characters")
    escaped = "".join(("\\" + c if c in ('"', "\\", "$", chr(96)) else c) for c in value)
    argument = '"' + escaped.replace("\\", "\\\\").replace("%", "%%") + '"'
    require(template.count("@EXEC@") == 1, "Invalid desktop file template")
    # GLib probes the first token for executability before expanding %%.
    # An absolute env executable passes the escaped path as a literal argument
    # after field expansion, without evaluating a shell command.
    return template.replace("@EXEC@", "/usr/bin/env -- " + argument)


def directory_sync(directory):
    fd = os.open(directory, os.O_DIRECTORY | os.O_NOFOLLOW | os.O_RDONLY)
    try:
        os.fsync(fd)
    finally:
        os.close(fd)


def swap_link(link, target):
    if target is None:
        link.unlink(missing_ok=True)
    else:
        tmp = link.with_name(f".switch-{uuid.uuid4().hex}")
        tmp.symlink_to(target)
        try:
            tmp.replace(link)
        finally:
            tmp.unlink(missing_ok=True)
    directory_sync(link.parent)


class Installation:
    def __init__(self):
        home = Path.home()
        require(home.is_absolute() and home != Path("/"), "Set HOME to your own home directory")
        local = home / ".local"
        data = Path(os.environ.get("XDG_DATA_HOME") or local / "share")
        require(data.is_absolute(), "XDG_DATA_HOME must be absolute")
        self.base = local / "lib" / "cavetto-desktop"
        self.command = local / "bin" / "cavetto"
        self.current = self.base / "current"
        self.previous = self.base / "previous"
        self.marker = self.base / MARKER
        self.journal = self.base / ".activation-v1"
        self.preparing = self.base / ".preparing-v1"
        self.links = {
            self.command: self.current / "cavetto",
            local / "bin" / "cavetto-manage": self.current / "install",
            data / "applications" / ENTRY: self.current / ENTRY,
            data / "icons/hicolor/scalable/apps" / (APP + ".svg"): self.current / "cavetto.svg",
        }
        self.identity = f"Cavetto Desktop v1\n{data}\n"

    def check_links(self):
        for link, target in self.links.items():
            if os.path.lexists(link):
                require(link.is_symlink() and os.readlink(link) == str(target),
                        f"Another file owns {link}. It has been left untouched.")

    def entry(self, directory):
        return desktop((directory / "cavetto.desktop.in").read_text("utf-8"), self.command)

    def validate_release(self, name, *, missing=None):
        require(DIGEST.fullmatch(name), "Invalid installed version pointer")
        directory = self.base / name
        require(stat.S_ISDIR(directory.lstat().st_mode), f"Not a version directory: {directory}")
        require(verify(directory) == name, "Installed files do not match this version")
        names = {p.name for p in directory.iterdir()}
        entry = directory / ENTRY
        if ENTRY not in names:
            require(names == set(PAYLOAD) | {SUMS}, f"Unrecognized files in {directory}")
            require(missing is not None, "Missing desktop entry. Run cavetto-manage --repair or ./install --repair.")
            missing.append(directory)
        else:
            require(stat.S_ISREG(entry.lstat().st_mode) and entry.read_text("utf-8") == self.entry(directory),
                    f"Unexpected desktop entry in {directory}")
            require(names == set(PAYLOAD) | {SUMS, ENTRY}, f"Unrecognized files in {directory}")
        return directory

    def selected(self, link, *, missing=None):
        if not os.path.lexists(link):
            return None
        require(link.is_symlink(), f"Refusing to replace {link}")
        name = os.readlink(link)
        self.validate_release(name, missing=missing)
        return name

    def restore_entry(self, directory):
        # Link only into a vacant slot. Never overwrite a replacement, even
        # when another process created it after validation.
        with tempfile.NamedTemporaryFile(dir=self.base, prefix=".entry-") as tmp:
            tmp.write(self.entry(directory).encode("utf-8"))
            tmp.flush()
            os.fsync(tmp.fileno())
            os.link(tmp.name, directory / ENTRY)
            directory_sync(directory)

    def discard_stage(self):
        """Recover a killed copy, without treating arbitrary .stage-* files as ours."""
        if not os.path.lexists(self.preparing):
            return
        message = "Conflicting Cavetto staging record. Staged files were left untouched."
        require(self.preparing.is_symlink(), message)
        name = os.readlink(self.preparing)
        require(re.fullmatch(r"\.stage-[0-9a-f]{32}", name), message)
        directory = self.base / name
        if os.path.lexists(directory):
            info = directory.lstat()
            require(stat.S_ISDIR(info.st_mode) and info.st_uid == os.getuid() and not info.st_mode & 0o077,
                    message)
            # The pointer is not proof of ownership. The staging folder
            # must also hold a hard link to this installation's marker.
            owner = directory / MARKER
            contents = directory / "payload"
            entries = set(directory.iterdir())
            require(owner in entries and entries <= {owner, contents}
                    and stat.S_ISREG(owner.lstat().st_mode) and owner.samefile(self.marker), message)
            files = []
            if contents in entries:
                info = contents.lstat()
                require(stat.S_ISDIR(info.st_mode) and info.st_uid == os.getuid() and not info.st_mode & 0o077,
                        message)
                files = list(contents.iterdir())
            for path in files:
                info = path.lstat()
                require(path.name in (*PAYLOAD, SUMS, ENTRY) and stat.S_ISREG(info.st_mode)
                        and info.st_nlink == 1 and info.st_uid == os.getuid() and not info.st_mode & 0o077,
                        message)
            for path in files:
                path.unlink()
            if contents in entries:
                contents.rmdir()
            # Keep proof of ownership until all partial data is gone and
            # recovery is no longer necessary. Never remove an unmarked
            # directory, even if it happens to be empty.
            self.preparing.unlink()
            directory_sync(self.base)
            owner.unlink()
            directory.rmdir()
        else:
            self.preparing.unlink()
        directory_sync(self.base)

    def stage(self, source, digest):
        destination = self.base / digest
        if os.path.lexists(destination):
            self.validate_release(digest)
            return digest, False
        staging = self.base / f".stage-{uuid.uuid4().hex}"
        staging.mkdir(mode=0o700)
        os.link(self.marker, staging / MARKER, follow_symlinks=False)
        directory_sync(staging)
        self.preparing.symlink_to(staging.name)
        try:
            directory_sync(self.base)
            directory = staging / "payload"
            directory.mkdir(mode=0o700)
            for name in (*PAYLOAD, SUMS):
                path = directory / name
                shutil.copyfile(source / name, path, follow_symlinks=False)
                require(stat.S_ISREG(path.lstat().st_mode), f"Invalid file: {name}")
                path.chmod(0o700 if name in ("cavetto", "install") else 0o600)
            require(verify(directory) == digest, "Package changed while staging")
            (directory / ENTRY).write_text(self.entry(directory), encoding="utf-8")
            for path in directory.iterdir():
                with path.open("rb") as stream:
                    os.fsync(stream.fileno())
            directory_sync(directory)
            directory.rename(destination)
            directory_sync(self.base)
        finally:
            self.discard_stage()
        return digest, True

    def remove_release(self, name):
        directory = self.validate_release(name)
        for file in (*PAYLOAD, SUMS, ENTRY):
            (directory / file).unlink()
        directory.rmdir()

    def record_switch(self, old, previous, digest, created):
        # A kill between replacing "previous" and "current" must not discard
        # the pre-existing rollback choice. The current pointer commits the
        # switch. Publish a whole, synced intent before replacing either link.
        with tempfile.NamedTemporaryFile(dir=self.base, prefix=".intent-") as tmp:
            tmp.write(f"Cavetto v1 {old} {previous or '-'} {digest} {int(created)}\n".encode("ascii"))
            tmp.flush()
            os.fsync(tmp.fileno())
            os.link(tmp.name, self.journal)
        directory_sync(self.base)

    def finish_switch(self):
        self.journal.unlink()
        directory_sync(self.base)

    def recover_switch(self, current, previous):
        if not os.path.lexists(self.journal):
            return previous
        message = "Invalid or conflicting Cavetto update record. No versions were removed."
        info = self.journal.lstat()
        require(stat.S_ISREG(info.st_mode) and info.st_size <= 256, message)
        fd = os.open(self.journal, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
        with os.fdopen(fd, "rb") as stream:
            intent = re.fullmatch(rb"Cavetto v1 ([a-f0-9]{64}) (-|[a-f0-9]{64}) "
                                  rb"([a-f0-9]{64}) ([01])\n", stream.read(257))
        require(intent, message)
        old, prior, target, created = [value.decode("ascii") for value in intent.groups()]
        prior = None if prior == "-" else prior
        require(old != target and prior != old and not (created == "1" and target == prior), message)
        if current == old:
            require(previous in (prior, old), message)
            restore = prior
            obsolete = target if created == "1" else None
        else:
            require(current == target and previous == old, message)
            restore = old
            obsolete = prior if prior != target else None
        # Validate every pointer before changing any file. A rollback already
        # has "target" installed, so never clean that release on interruption.
        for name in {old, prior, target} - {None, current, previous}:
            self.validate_release(name)
        if restore != previous:
            swap_link(self.previous, restore)
        self.finish_switch()
        if obsolete:
            self.remove_release(obsolete)
            directory_sync(self.base)
        return restore

    def activate(self, digest, old, previous, *, staged=False):
        binary = self.validate_release(digest) / "cavetto"
        subprocess.run([binary, "--check"], check=True, cwd=self.base, timeout=30)
        created = []
        switching = False
        try:
            for link, target in self.links.items():
                link.parent.mkdir(parents=True, exist_ok=True)
                if not os.path.lexists(link):
                    link.symlink_to(target)
                    created.append(link)
                    directory_sync(link.parent)
            self.check_links()
            if old != digest:
                if old is not None:
                    self.record_switch(old, previous, digest, staged)
                    switching = True
                    swap_link(self.previous, old)
                swap_link(self.current, digest)
        except (OSError, ValueError):
            if self.current.is_symlink() and os.readlink(self.current) == digest and old != digest:
                swap_link(self.current, old)
            if switching:
                swap_link(self.previous, previous)
                self.finish_switch()
            for link in created:
                if link.is_symlink() and os.readlink(link) == str(self.links[link]):
                    link.unlink()
            raise
        if switching:
            self.finish_switch()
            if previous and previous != digest:
                self.remove_release(previous)
                directory_sync(self.base)
        print(f"Installed {self.command}\nOpen Cavetto in your applications menu.")

    def uninstall(self):
        # Validate owned files first. Never recursively delete a user-selected path.
        versions = [v.name for v in self.base.iterdir() if DIGEST.fullmatch(v.name)]
        for name in versions:
            self.validate_release(name)
        self.check_links()
        for link in self.links:
            if link.is_symlink():
                link.unlink()
        self.current.unlink(missing_ok=True)
        self.previous.unlink(missing_ok=True)
        for name in versions:
            self.remove_release(name)
        # Older interrupted installers could leave unjournalled temporary
        # files. Preserve those, and the directory identity needed to install
        # again. Never adopt or recursively delete an unmarked directory.
        if set(self.base.iterdir()) == {self.marker}:
            self.marker.unlink()
            self.base.rmdir()
        else:
            print(f"Other files remain in {self.base}. They were kept along with the installation marker.")
        print("Cavetto has been uninstalled. Your applications, settings and files were kept.")

    def run(self, action, source):
        if action == "install":
            digest = verify(source)
            self.check_links()
            self.base.mkdir(parents=True, mode=0o700, exist_ok=True)
        require(self.base.exists(), "Cavetto is not installed for this user")
        fd = os.open(self.base, os.O_DIRECTORY | os.O_NOFOLLOW | os.O_RDONLY)
        try:
            fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
            info = os.fstat(fd)
            require(info.st_uid == os.getuid() and info.st_mode & 0o077 == 0,
                    "The installation directory must be owned by you and private to your account")
            if not os.path.lexists(self.marker):
                require(action == "install" and not any(self.base.iterdir()),
                        f"Refusing to take over {self.base}")
                with self.marker.open("x", encoding="utf-8") as stream:
                    stream.write(self.identity)
                    stream.flush()
                    os.fsync(stream.fileno())
                directory_sync(self.base)
            require(stat.S_ISREG(self.marker.lstat().st_mode)
                    and self.marker.read_text("utf-8") == self.identity,
                    "Use the same HOME and XDG_DATA_HOME as when you installed Cavetto")
            self.check_links()
            missing = [] if action in ("install", "repair") else None
            old = self.selected(self.current, missing=missing)
            previous = self.recover_switch(old, self.selected(self.previous, missing=missing))
            require(previous is None or (old is not None and previous != old),
                    "Conflicting installed version pointers")
            self.discard_stage()
            # Check before restoring shortcuts, without blocking rollback or removal.
            if old is not None and action in ("status", "repair"):
                manager = self.current / "install"
                require(os.access(manager, os.X_OK),
                        f"cavetto-manage is not executable. Check permissions on {manager}.")
            for directory in missing or ():
                if directory.name in (old, previous) and not os.path.lexists(directory / ENTRY):
                    self.restore_entry(directory)
            if action == "uninstall":
                self.uninstall()
            elif action == "status":
                require(old is None or all(link.is_symlink() for link in self.links),
                        "Missing launcher or icon. Run cavetto-manage --repair or ./install --repair.")
                print(f"Current: {old or 'none'}\nPrevious: {previous or 'none'}")
            elif action == "repair":
                require(old, "No active desktop to repair. Run ./install from a verified download.")
                self.activate(old, old, previous)
            elif action == "rollback":
                require(previous and previous != old, "No previous version to restore")
                self.activate(previous, old, previous)
            else:
                digest, created = self.stage(source, digest)
                try:
                    self.activate(digest, old, previous, staged=created)
                except (OSError, ValueError, subprocess.SubprocessError):
                    # Keep both working versions. A failed probe must not fill
                    # the profile with a new orphan on every upgrade attempt.
                    referenced = any(link.is_symlink() and os.readlink(link) == digest
                                     for link in (self.current, self.previous))
                    if created and not referenced and not os.path.lexists(self.journal):
                        self.remove_release(digest)
                        directory_sync(self.base)
                    raise
        finally:
            os.close(fd)


def main():
    parser = argparse.ArgumentParser(description="Install Cavetto locally without administrator access.")
    actions = parser.add_mutually_exclusive_group()
    for name in ("status", "repair", "rollback", "uninstall"):
        actions.add_argument("--" + name, dest="action", action="store_const", const=name)
    action = parser.parse_args().action
    os.umask(0o077)
    try:
        if os.geteuid() == 0:
            raise ValueError("Run this installer as your desktop user, without sudo")
        if not action and Path(sys.argv[0]).name == "cavetto-manage":
            action = "status"
        Installation().run(action or "install", Path(__file__).resolve().parent)
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        sys.exit(f"Cavetto: {error}")


if __name__ == "__main__":
    main()
