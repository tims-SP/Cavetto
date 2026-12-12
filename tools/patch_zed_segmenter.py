"""Give GPUI's ICU4X 2.4 line segmenter a separate Cargo source.

SpiderMonkey 153 pins ICU4X ~2.1. Cargo cannot resolve two disjoint,
semver-compatible requirements for the same registry package. The commit
below is the upstream revision in icu_segmenter 2.4.0's .cargo_vcs_info.json.
"""
from pathlib import Path
import sys

REV = "031d9e89f6a3fd26a14491e090729d46094328fd"
ORIGINAL = 'icu_segmenter = { version = "2.3.0",'
PINNED = f'icu_segmenter = {{ git = "https://github.com/unicode-org/icu4x", rev = "{REV}",'


def patch(path: Path) -> None:
    source = path.read_text(encoding="utf-8")
    if PINNED in source:
        return
    if source.count(ORIGINAL) != 1:
        raise RuntimeError(f"Unexpected GPUI segmenter dependency in {path}")
    path.write_text(source.replace(ORIGINAL, PINNED), encoding="utf-8")


if __name__ == "__main__":
    patch(Path(sys.argv[1]))
