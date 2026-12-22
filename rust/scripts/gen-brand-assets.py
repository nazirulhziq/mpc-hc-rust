#!/usr/bin/env python3
"""Generate Rust assets from original MPC-HC resources (requires Pillow)."""
from pathlib import Path
from shutil import copyfile

from PIL import Image

ROOT = Path(__file__).resolve().parents[2]
CLASSIC = ROOT / "src/mpc-hc/res"
ASSETS = ROOT / "rust/crates/mpc-app/assets"


def main():
    # IDR_MAINFRAME, also used by the original Windows installer.
    source = CLASSIC / "icon.ico"
    copyfile(source, ASSETS / "mpc-hc.ico")
    with Image.open(source) as icon:
        for size in (48, 256):
            frame = icon.ico.getimage((size, size)).convert("RGBA")
            (ASSETS / f"mpc-hc-{size}.rgba").write_bytes(frame.tobytes())
            if size == 256:
                frame.save(ASSETS / "icon-256.png")
    # DEF_LOGO = IDF_LOGO3; use the original x64 resource.
    splash = CLASSIC / "logo.3_x64.png"
    copyfile(splash, ASSETS / "splash.png")
    with Image.open(splash) as image:
        (ASSETS / "splash.rgba").write_bytes(image.convert("RGBA").tobytes())


if __name__ == "__main__":
    main()
