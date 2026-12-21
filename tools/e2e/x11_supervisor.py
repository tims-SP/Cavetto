"""Manage one disposable Xvfb session on Linux, including detached descendants.

Only project_x11.desktop starts this helper. A dedicated process is important:
the test runner may have unrelated app or publisher children. Never wait for
those processes or change the signal handling of the general test runner.
"""

import ctypes
import os
import signal
import sys
import time


def configure():
    # PR_SET_CHILD_SUBREAPER adopts the children left by xvfb-run and D-Bus.
    # PR_SET_PDEATHSIG also covers a driver that died before its finally block.
    libc = ctypes.CDLL(None, use_errno=True)
    prctl = libc.prctl
    prctl.argtypes = [ctypes.c_int, ctypes.c_ulong, ctypes.c_ulong, ctypes.c_ulong, ctypes.c_ulong]
    prctl.restype = ctypes.c_int
    for option, value in ((36, 1), (1, signal.SIGTERM)):
        if prctl(option, value, 0, 0, 0):
            raise OSError(ctypes.get_errno(), "Cannot supervise this Linux X11 session")


def children():
    """Find only processes that this supervisor can still wait for."""
    try:
        with open(f"/proc/self/task/{os.getpid()}/children", encoding="ascii") as source:
            candidates = source.read().split()
    except FileNotFoundError:
        # Linux builds without CONFIG_PROC_CHILDREN still support waitpid.
        candidates = (name for name in os.listdir("/proc") if name.isdecimal())
    for name in candidates:
        pid = int(name)
        try:
            # The kernel checks parentage. In this single-threaded process
            # an exited child cannot have its PID reused before we wait.
            if pid > 0 and os.waitpid(pid, os.WNOHANG)[0] == 0:
                yield pid
        except ChildProcessError:
            pass


def drain():
    """Terminate the private group, then reap or stop any adopted helpers."""
    os.killpg(os.getpid(), signal.SIGTERM)
    start = time.monotonic()
    notified = set()
    while True:
        try:
            while os.waitpid(-1, os.WNOHANG)[0]:
                pass
        except ChildProcessError:
            return
        elapsed = time.monotonic() - start
        if elapsed >= 6:
            raise TimeoutError("X11 helper processes did not terminate")
        if elapsed >= 0.2:
            # A session bus helper can detach into another process group.
            force = elapsed >= 2
            for pid in children():
                if force or pid not in notified:
                    try:
                        os.kill(pid, signal.SIGKILL if force else signal.SIGTERM)
                        notified.add(pid)
                    except ProcessLookupError:
                        pass
        signal.sigtimedwait({signal.SIGCHLD}, 0.1)


def supervise(parent, command):
    if os.getsid(0) != os.getpid() or os.getpgrp() != os.getpid():
        raise RuntimeError("Expected an isolated X11 session")
    watched = {signal.SIGTERM, signal.SIGINT, signal.SIGHUP, signal.SIGCHLD}
    original = signal.pthread_sigmask(signal.SIG_BLOCK, watched)
    configure()
    # Check after installing the death signal to cover a parent exiting at
    # any point between fork, exec and prctl.
    if os.getppid() != parent:
        return 1
    try:
        leader = os.posix_spawnp(command[0], command, os.environ, setsigmask=original,
                                 setsigdef={signal.SIGPIPE})
        while signal.sigwait(watched) == signal.SIGCHLD:
            while True:
                pid, status = os.waitpid(-1, os.WNOHANG)
                if pid == leader:
                    code = os.waitstatus_to_exitcode(status)
                    return 128 - code if code < 0 else code
                if not pid:
                    break
        return 0
    finally:
        drain()


if __name__ == "__main__":
    if sys.platform != "linux" or len(sys.argv) < 3:
        sys.exit("Expected the private Linux X11 session driver")
    sys.exit(supervise(int(sys.argv[1]), sys.argv[2:]))
