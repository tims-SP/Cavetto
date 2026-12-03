#!/usr/bin/env python3
"""Minimal Zed v1.30.2 gpui_macos patch for R07 virtual-display frame pacing.

Adds an opt-in GPUI_MACOS_DISABLE_METAL_DISPLAY_LINK environment guard in
crates/gpui_macos/src/window.rs so headless/virtualized macOS CI displays
can fall back to Zed's built-in FrameSource::DisplayLink (CVDisplayLink)
without altering default behavior on physical Macs.
"""
from pathlib import Path
import sys


def patch_gpui_macos_window(window_rs: Path) -> bool:
    src = window_rs.read_text(encoding="utf-8")
    old = "let metal_frames = MetalFrameSource::is_available().then(Rc::<MetalFrames>::default);"
    new = (
        "let metal_frames = (MetalFrameSource::is_available()\n"
        "                && std::env::var_os(\"GPUI_MACOS_DISABLE_METAL_DISPLAY_LINK\").is_none())\n"
        "            .then(Rc::<MetalFrames>::default);"
    )
    if new in src:
        return False
    if old not in src:
        raise ValueError(f"expected CAMetalDisplayLink init line not found in {window_rs}")
    window_rs.write_text(src.replace(old, new, 1), encoding="utf-8")
    return True


def main() -> None:
    target = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(".zed-source/crates/gpui_macos/src/window.rs")
    changed = patch_gpui_macos_window(target)
    print(f"GPUI_MACOS_PATCH_OK:changed={changed}:path={target}")


if __name__ == "__main__":
    main()
