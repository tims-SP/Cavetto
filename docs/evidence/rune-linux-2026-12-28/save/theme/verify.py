"""Check the archived dark-theme receipt pixels offline with Pillow."""
from collections import Counter
from hashlib import sha256
from io import BytesIO
import json
from pathlib import Path

from PIL import Image

HERE = Path(__file__).resolve().parent
SUMMARY = "216aeb862133d7b6594dfc0973aed5c5d238ebd7daa4507d2a68095d0021f6be"


def require(ok, message):
    if not ok:
        raise ValueError(message)


def checked(path, digest):
    data = path.read_bytes()
    require(sha256(data).hexdigest() == digest, f"{path.name} digest mismatch")
    return data


def luminance(rgb):
    def linear(channel):
        v = channel / 255
        return v / 12.92 if v <= 0.04045 else ((v + 0.055) / 1.055) ** 2.4

    r, g, b = map(linear, rgb)
    return 0.2126 * r + 0.7152 * g + 0.0722 * b


def measure(data, box):
    left, top, right, bottom = box
    with Image.open(BytesIO(data)) as image:
        require((image.format, image.mode, image.size) == ("PNG", "RGB", (960, 680)), "unexpected image")
        colors = Counter(image.getpixel((x, y)) for y in range(top, bottom) for x in range(left, right))
    low, high = min(colors, key=luminance), max(colors, key=luminance)
    ratio = (luminance(high) + 0.05) / (luminance(low) + 0.05)
    return low, high, round(ratio, 4), colors


def main():
    summary = json.loads(checked(HERE / "summary.json", SUMMARY))
    index = checked(HERE.parent / "SHA256SUMS", summary["previous_index_sha256"])
    hashes = {name: digest for digest, name in (line.split() for line in index.decode().splitlines())}
    previous = json.loads(checked(HERE.parent / "record.json", hashes["record.json"]))
    activity = json.loads(checked(HERE.parent / "activityb.json", hashes["activityb.json"]))
    require(previous["release"] == activity["release"] == summary["previous_release"], "wrong reference build")
    current = summary["receipt_contrast"]
    for ref, frame in zip(previous["receipt_contrast"], current["frames"], strict=True):
        name, box = frame["image"], frame["area_xyxy"]
        event = activity["events"][frame["event"] - 1]
        require(name == ref["image"] == event["image"] and box == ref["area_xyxy"]
                and event["sha256"] == hashes[name] and event["requires"][0] == "Status " + frame["status"],
                "wrong receipt or bounds")
        dark, base, before, old = measure(checked(HERE.parent / name, hashes[name]), box)
        bg, ink, after, new = measure(checked(HERE / name, frame["sha256"]), box)
        require(list(dark) == ref["minimum_rgb"] and list(base) == ref["maximum_rgb"]
                and before == ref["max_luminance_contrast"], "reference measurement changed")
        require(old.most_common(1)[0][0] == base == bg == new.most_common(1)[0][0]
                and bytes(bg).hex() == current["background"][1:].lower()
                and bytes(ink).hex() == current["ink"][1:].lower() and new[ink] == frame["ink_pixels"]
                and before < after == current["max_luminance_contrast"], "receipt measurement changed")
        print(f"{name}  {before:.4f} -> {after:.4f}")


if __name__ == "__main__":
    main()
