"""Launch a Wayland client over a preconnected Unix socket, as a compositor can do."""

import os
from pathlib import Path
import socket
import sys


def launch(args):
    # Establish the connection in the exec'ing process. The compositor uses
    # the peer PID, which must still match the actual desktop application.
    name = os.environ.pop("WAYLAND_DISPLAY")
    endpoint = Path(os.environ["XDG_RUNTIME_DIR"]) / name
    if "DISPLAY" in os.environ or "WAYLAND_SOCKET" in os.environ:
        raise ValueError("Expected an isolated Wayland session")
    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as connection:
        connection.connect(str(endpoint))
        connection.set_inheritable(True)
        os.environ["WAYLAND_SOCKET"] = str(connection.fileno())
        os.execv(args[0], args)


if __name__ == "__main__":
    launch(sys.argv[1:])
