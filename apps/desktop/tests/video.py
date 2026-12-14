"""Exercise GPUI, real mpv output, queue advancement and process restart on Linux."""
import json
import os
from http.server import ThreadingHTTPServer
from pathlib import Path
import shlex
import shutil
import subprocess
import sys
import tempfile
import threading
import time

from files import Collection
from libraries import desktop_window, process, wait_for


class Subtitles(Collection):
    sample = b"WEBVTT\n\n00:00.000 --> 00:07.999\nCaptions over WebDAV\n"

    def do_PROPFIND(self):
        self.rfile.read(int(self.headers["Content-Length"]))
        self.reply(207, f"""<D:multistatus xmlns:D="DAV:"><D:response>
            <D:href>/dav/cue.vtt</D:href><D:propstat><D:prop>
            <D:resourcetype/><D:getcontentlength>{len(self.sample)}</D:getcontentlength>
            <D:getetag>"1"</D:getetag></D:prop><D:status>HTTP/1.1 200 OK</D:status>
            </D:propstat></D:response></D:multistatus>""".encode())

    def do_GET(self):
        if self.path != "/dav/cue.vtt" or self.headers.get("If-Match") != '"1"':
            self.reply(412)
            return
        self.reply(200, self.sample)
        self.server.captions.set()


def visible(title):
    return subprocess.run(
        ["xdotool", "search", "--onlyvisible", "--name", "^" + title + "$"],
        capture_output=True, text=True,
    ).stdout.strip()


def decoded_player(reason, previous_pid=None):
    """Start playback assertions only after mpv presents a decoded frame."""
    # At EOF the playlist can advance before the old mpv window disappears.
    # X11 can also reuse its window ID for the next process.
    def current_player():
        for window in visible("Cavetto Video").splitlines():
            result = subprocess.run(["xdotool", "getwindowpid", window],
                                    capture_output=True, text=True)
            pid = result.stdout.strip()
            if result.returncode == 0 and pid.isdigit() and pid != previous_pid:
                return window, pid

    player, pid = wait_for(current_player, reason, timeout=60)
    subprocess.run(["xdotool", "windowmove", player, "700", "330"], check=True)
    subprocess.run(["xdotool", "windowsize", player, "480", "270"], check=True)

    def color_frame():
        # Require visible multicolour testsrc2 pixels, not a title or a black window.
        pixels = subprocess.check_output([
            "import", "-window", player, "-resize", "64x36!", "-depth", "8", "rgb:-",
        ], timeout=5)
        return sum(max(rgb) - min(rgb) > 80 for rgb in
                   zip(pixels[::3], pixels[1::3], pixels[2::3])) > 500

    wait_for(color_frame, "no decoded frame in the player window", timeout=60)
    return player, pid


def configure_xvfb_player(root):
    # mpv may replace its initial X window while probing GPU outputs. Force
    # native X11 only for this private Xvfb session so the captured window
    # still belongs to the decoder when video and subtitle frames arrive.
    executable = shutil.which("mpv")
    if not executable:
        raise RuntimeError("video test requires mpv with X11 output")
    directory = root / "bin"
    directory.mkdir()
    wrapper = directory / "mpv"
    wrapper.write_text(f'#!/bin/sh\nexec {shlex.quote(str(Path(executable).resolve()))} --vo=x11 "$@"\n')
    wrapper.chmod(0o700)
    os.environ["PATH"] = os.pathsep.join((str(directory), os.environ["PATH"]))


def exercise(binary, root, server):
    library = root / "library"
    state = root / "state"
    library.mkdir()
    subprocess.run([
        "ffmpeg", "-v", "error", "-f", "lavfi", "-i", "testsrc2=s=320x180:r=20",
        "-f", "lavfi", "-i", "sine=frequency=440", "-t", "8", "-c:v", "mpeg4",
        "-c:a", "aac", library / "first.mp4",
    ], check=True)
    (library / "second.mp4").write_bytes((library / "first.mp4").read_bytes())

    def playlist():
        path = next(state.rglob("playlist.json"), None)
        return json.loads(path.read_bytes()) if path else {}

    for launch in range(2):
        with process([binary, state, library, "video"]) as app:
            window = desktop_window(app)

            def click(x, y):
                subprocess.run([
                    "xdotool", "mousemove", "--window", window, str(x), str(y), "click", "1",
                ], check=True)
                time.sleep(0.25)

            if launch == 0:
                click(303, 387)
                click(303, 433)
                wait_for(lambda: playlist().get("queue") == ["first.mp4", "second.mp4"],
                         "queue missing selected files")
                click(235, 387)
                player, _ = decoded_player("mpv did not open")
                time.sleep(1)
                click(265, 198)  # Pause, seek halfway and keep the frame still.
                click(690, 168)
                subprocess.run(["xdotool", "windowmove", player, "700", "530"], check=True)
                click(90, 177)  # File manager.
                time.sleep(0.5)
                click(313, 140)
                wait_for(server.ready.is_set, "no WebDAV capability check")
                time.sleep(0.3)
                click(325, 226)

                def bottom():
                    return subprocess.check_output([
                        "import", "-window", player, "-crop", "480x48+0+222", "-depth", "8", "rgb:-",
                    ], timeout=5)

                before = bottom()
                time.sleep(0.25)
                assert before == bottom(), "Pause did not leave the frame stationary"
                click(969, 350)  # Explicitly send WebDAV subtitles to this session.
                wait_for(server.captions.is_set, "no conditional subtitle request")
                wait_for(lambda: bottom() != before, "no subtitles on the paused frame")
                assert not list(root.rglob("*.vtt")), "subtitles must not be stored on disk"
                click(87, 264)  # Back to Video, then stop.
                click(635, 198)
                wait_for(lambda: not visible("Cavetto Video"), "stop left a playback window")
                wait_for(lambda: 3.8 <= playlist().get("progress", {}).get("first.mp4", 0) <= 4.2,
                         "missing checkpoint at selected time")
            else:
                click(331, 478)  # The two entries and resume position come from the prior process.
                _, previous_pid = decoded_player("queue did not restart playback")
                # Software rendering in Xvfb can take longer than the clip duration.
                wait_for(lambda: playlist().get("queue") == ["second.mp4"],
                         "no advance at EOF", timeout=60)
                decoded_player("second clip did not open", previous_pid)
                wait_for(lambda: playlist().get("queue") == [],
                         "second clip never finished", timeout=60)
                if playlist()["progress"]:
                    raise RuntimeError("completion did not clear the resume marker")
            if app.poll() is not None:
                raise RuntimeError(f"desktop exited with {app.returncode}")


if __name__ == "__main__":
    os.environ.pop("WAYLAND_DISPLAY", None)
    os.environ["SDL_AUDIODRIVER"] = "dummy"
    with tempfile.TemporaryDirectory() as work, process(
        ["Xvfb", "-noreset", "-displayfd", "1", "-nolisten", "tcp", "-screen", "0", "1280x900x24"],
        stdout=subprocess.PIPE, text=True,
    ) as xserver, ThreadingHTTPServer(("127.0.0.1", 0), Subtitles) as server:
        display = xserver.stdout.readline().strip()
        if not display.isdigit():
            raise RuntimeError("missing private X display")
        os.environ["DISPLAY"] = f":{display}"
        os.environ["XDG_RUNTIME_DIR"] = work
        configure_xvfb_player(Path(work))
        os.environ.pop("CAVETTO_WEBDAV_USER", None)
        os.environ.pop("CAVETTO_WEBDAV_PASSWORD", None)
        os.environ["CAVETTO_WEBDAV_URL"] = f"http://127.0.0.1:{server.server_port}/dav/"
        server.ready = threading.Event()
        server.captions = threading.Event()
        thread = threading.Thread(target=server.serve_forever)
        thread.start()
        try:
            exercise(Path(sys.argv[1]).resolve(), Path(work), server)
        finally:
            server.shutdown()
            thread.join()
    print("GPUI video output, seek, WebDAV subtitles, stop, checkpoint, queue restart and completion passed")
