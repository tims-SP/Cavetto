"""One user-requested Cast operation. Consume the URL privately on stdin."""
import json
import sys
import time
from uuid import UUID

try:
    import pychromecast as cast
except ImportError:
    sys.exit(12)


def control(action, device, url):
    items, browser = cast.discovery.discover_listed_chromecasts(uuids=[UUID(device)])
    receiver = None
    try:
        info = next(item for item in items if str(item.uuid) == device)
        receiver = cast.get_chromecast_from_cast_info(info, browser.zc, tries=1)
        receiver.wait(timeout=6)
        media = receiver.media_controller
        if action == "cast":
            media.play_media(url, "video/mp4", stream_type="BUFFERED")
        media.block_until_active(timeout=6)
        for _ in range(20):
            if media.status.content_id == url and media.status.player_state in ("PLAYING", "PAUSED"):
                break
            time.sleep(0.2)
        else:
            raise RuntimeError("No matching active session")
        if action == "stop":
            media.stop()
            return "Stop acknowledged"
        if action == "play":
            media.play()
        elif action == "pause":
            media.pause()
        elif action == "forward":
            media.seek(media.status.current_time + 10)
        time.sleep(0.3)
        if media.status.content_id != url:
            raise RuntimeError("The session changed")
        return f"{media.status.player_state} · {int(media.status.current_time or 0)}s"
    finally:
        if receiver:
            receiver.disconnect()
        browser.stop_discovery()


action, device, url = json.load(sys.stdin)
if action == "scan":
    items, browser = cast.discovery.discover_chromecasts(max_devices=32)
    try:
        print(json.dumps([[str(i.uuid), (i.friendly_name or "Cast")[:64]] for i in items]))
    finally:
        browser.stop_discovery()
else:
    print(json.dumps(control(action, device, url)))
