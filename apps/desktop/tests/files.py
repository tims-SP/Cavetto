"""Linux GPUI transfer and share test. Uses only a temporary library and loopback."""
import json
import os
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import subprocess
import sys
import tempfile
import threading
import time

from libraries import desktop_window, process, wait_for


class Collection(BaseHTTPRequestHandler):
    sample = b"Contents of the remote file.\n"

    def reply(self, status, data=b""):
        self.send_response(status)
        self.send_header("Content-Length", str(len(data)))
        self.send_header("Allow", "OPTIONS, PROPFIND, GET, PUT")
        self.end_headers()
        self.wfile.write(data)

    def do_OPTIONS(self):
        self.reply(204)
        self.server.ready.set()

    def do_PROPFIND(self):
        self.rfile.read(int(self.headers["Content-Length"]))
        if self.path != "/dav/" or self.headers.get("Depth") != "1":
            self.reply(400)
            return
        self.reply(207, f"""<D:multistatus xmlns:D="DAV:"><D:response>
            <D:href>/dav/Remote.txt</D:href><D:propstat><D:prop>
            <D:resourcetype/><D:getcontentlength>{len(self.sample)}</D:getcontentlength>
            <D:getetag>"1"</D:getetag></D:prop><D:status>HTTP/1.1 200 OK</D:status>
            </D:propstat></D:response></D:multistatus>""".encode())

    def do_GET(self):
        if self.path != "/dav/Remote.txt" or self.headers.get("If-Match") != '"1"':
            self.reply(412)
            return
        self.reply(200, self.sample)
        if self.headers.get("Range"):
            self.server.preview.set()

    def do_PUT(self):
        if self.path != "/dav/Local.txt" or self.headers.get("If-None-Match") != "*":
            self.reply(412)
            return
        self.server.upload = self.rfile.read(int(self.headers["Content-Length"]))
        self.reply(201)


def drive(binary, root, server):
    state, library = root / "state", root / "library"
    library.mkdir()
    original = library / "Local.txt"
    original.write_bytes(b"Local text for the upload test.\n")
    remote = library / "Remote.txt"
    env = os.environ.copy()
    env.pop("CAVETTO_WEBDAV_USER", None)
    env.pop("CAVETTO_WEBDAV_PASSWORD", None)
    env["CAVETTO_WEBDAV_URL"] = f"http://127.0.0.1:{server.server_port}/dav/"
    with process([binary, state, library, "files"], env=env) as app:
        window = desktop_window(app)

        def click(x, y, count=1):
            subprocess.run([
                "xdotool", "mousemove", "--window", window, str(x), str(y),
                "click", "--repeat", str(count), "--delay", "100", "1",
            ], check=True)
            time.sleep(0.35)

        def staged():
            path = next(state.rglob("board.json"), None)
            if path:
                items = json.loads(path.read_bytes())["items"]
                return any(item["origin"] == "files" and
                           item["content"]["File"]["relative"] == original.name for item in items)
            return False

        def first_name():
            # The initial "No files to show" also overlaps the label. Require
            # the start of the TXT badge (left of the empty-state padding)
            # and the filename in the same frame before comparing names.
            pixels = subprocess.check_output([
                "import", "-window", window, "-crop", "240x28+220+212", "+repage",
                "-depth", "8", "gray:-",
            ], timeout=5)
            if len(pixels) != 240 * 28:
                return None
            rows = [pixels[i:i + 240] for i in range(0, len(pixels), 240)]
            badge = b"".join(row[:12] for row in rows)
            label = b"".join(row[60:] for row in rows)
            if max(badge) - min(badge) > 80 and max(label) - min(label) > 80:
                return label
            return None

        local_name = wait_for(first_name, "Local.txt was not painted")
        click(313, 140)  # Connect the configured collection.
        wait_for(server.ready.is_set, "no WebDAV capability check")
        wait_for(lambda: first_name() not in (None, local_name), "Remote.txt was not painted")
        click(325, 226, 2)
        wait_for(server.preview.is_set, "no conditional preview request")
        click(975, 306)  # Download to the current local folder.
        wait_for(remote.is_file, "no published download")
        assert remote.read_bytes() == Collection.sample
        click(235, 140)
        wait_for(lambda: first_name() == local_name, "local directory did not return")
        click(325, 226)
        click(979, 392)  # Send Local.txt to the Staging Board.
        wait_for(staged, "file did not reach Board")
        click(1086, 392)  # Upload requires a second click.
        assert server.upload is None
        click(915, 364)
        wait_for(lambda: server.upload is not None, "no upload after confirmation")
        assert server.upload == original.read_bytes()
        assert remote.read_bytes() == Collection.sample


if __name__ == "__main__":
    os.environ.pop("WAYLAND_DISPLAY", None)
    with tempfile.TemporaryDirectory() as work, process(
        ["Xvfb", "-noreset", "-displayfd", "1", "-nolisten", "tcp", "-screen", "0", "1280x900x24"],
        stdout=subprocess.PIPE, text=True,
    ) as xserver, ThreadingHTTPServer(("127.0.0.1", 0), Collection) as server:
        display = xserver.stdout.readline().strip()
        if not display.isdigit():
            raise RuntimeError("missing private X display")
        os.environ["DISPLAY"] = f":{display}"
        os.environ["XDG_RUNTIME_DIR"] = work
        server.ready = threading.Event()
        server.preview = threading.Event()
        server.upload = None
        thread = threading.Thread(target=server.serve_forever)
        thread.start()
        try:
            drive(Path(sys.argv[1]).resolve(), Path(work), server)
        finally:
            server.shutdown()
            thread.join()
    print("GPUI Files preview, download, Board sharing and confirmed upload passed")
