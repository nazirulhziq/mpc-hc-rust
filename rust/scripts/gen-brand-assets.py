#!/usr/bin/env python3
"""Generate the MPC-HC Rust brand assets (icon + splash) reproducibly.

Refreshed take on the classic MPC-HC clapperboard icon: a crisp dark clapper
slab with a striped open arm and the classic orange/blue/green "321" board.
The splash pairs the same mark with the classic "MEDIA PLAYER CLASSIC /
HOME CINEMA" wordmark.

Outputs into rust/crates/mpc-app/assets/:
  mpc-hc.ico          16/24/32/48/64/128/256 px, 32-bit alpha (exe + installer)
  icon-256.png        256 px RGBA window icon / app mark
  splash.png          480x260 RGBA idle-screen splash
  mpc-hc-256.rgba     raw RGBA8 pixels of icon-256.png (window icon at runtime)
  mpc-hc-48.rgba      raw RGBA8 pixels of the 48 px mark (About panel)
  splash.rgba         raw RGBA8 pixels of splash.png (idle screen)

The .png/.ico files are the source of truth; the .rgba sidecars are what
mpc-app embeds with include_bytes! because it has no PNG decoder dependency.
Run from anywhere:  python3 rust/scripts/gen-brand-assets.py
Requires Pillow and a bold sans font (DejaVu Sans Bold, Liberation Sans Bold,
or Arial Bold on Windows).
"""

from pathlib import Path

from PIL import Image, ImageChops, ImageDraw, ImageFont

ROOT = Path(__file__).resolve().parents[2]
ASSETS = ROOT / "rust" / "crates" / "mpc-app" / "assets"

# Classic palette, slightly modernised.
INK = (17, 18, 22, 255)
WHITE = (247, 247, 245, 255)
STRIPE = (244, 245, 248, 255)
ORANGE = (242, 101, 34, 255)
BLUE = (30, 126, 230, 255)
GREEN = (38, 178, 68, 255)
TEXT = (242, 244, 248, 255)
TEXT_DIM = (109, 116, 128, 255)
ACCENT_BLUE = (111, 177, 255, 255)
CARD_BG = (19, 21, 25, 255)
CARD_BORDER = (40, 44, 52, 255)

ICON_SIZES = [16, 24, 32, 48, 64, 128, 256]

FONT_FILES = [
    "DejaVuSans-Bold.ttf",
    "LiberationSans-Bold.ttf",
    "NotoSans-Bold.ttf",
    "arialbd.ttf",
]
FONT_DIRS = [
    ROOT / "rust" / "scripts" / "fonts",
    Path("/usr/share/fonts/truetype/dejavu"),
    Path("/usr/share/fonts/truetype/liberation"),
    Path("/usr/share/fonts/truetype/noto"),
    Path("/usr/local/share/fonts"),
    Path("C:/Windows/Fonts"),
    Path("/Library/Fonts"),
    Path("/System/Library/Fonts/Supplemental"),
]


def find_font() -> Path:
    for name in FONT_FILES:
        for directory in FONT_DIRS:
            candidate = directory / name
            if candidate.is_file():
                return candidate
    raise SystemExit(
        "gen-brand-assets: no bold sans font found; install DejaVu Sans Bold "
        "(fonts-dejavu-core) or drop DejaVuSans-Bold.ttf into rust/scripts/fonts/"
    )


FONT_PATH = find_font()


def font(size_px: float) -> ImageFont.FreeTypeFont:
    return ImageFont.truetype(str(FONT_PATH), max(1, int(round(size_px))))


def rounded_mask(n: int, box, radius: float) -> Image.Image:
    mask = Image.new("L", (n, n), 0)
    ImageDraw.Draw(mask).rounded_rectangle(box, radius=radius, fill=255)
    return mask


def stripes_layer(n: int, box, radius: float, mask=None, slant: float = 16.0) -> Image.Image:
    """Dark slab with white diagonal clapper stripes clipped to `box`.

    `slant` is given in pixels and also sets the stripe pitch (roughly one
    stripe + gap per band height) so the pattern scales with the artwork.
    """
    layer = Image.new("RGBA", (n, n), INK)
    draw = ImageDraw.Draw(layer)
    x0, y0, x1, y1 = box
    stripe_w = slant * 1.05
    gap = slant * 0.95
    inset = slant * 0.55
    x = x0 + inset
    while x + stripe_w + slant <= x1 - inset:
        pts = [
            (x + slant, y0),
            (x + slant + stripe_w, y0),
            (x + stripe_w, y1),
            (x, y1),
        ]
        draw.polygon(pts, fill=STRIPE)
        x += stripe_w + gap
    clip = rounded_mask(n, box, radius)
    if mask is not None:
        clip = ImageChops.multiply(clip, mask)
    layer.putalpha(clip)
    return layer


def icon_master(size: int = 256, ss: int = 4) -> Image.Image:
    """Render the clapperboard mark at `size` * ss and return an RGBA image."""
    n = size * ss
    u = n / 256.0

    def U(v: float) -> float:
        return v * u

    img = Image.new("RGBA", (n, n), (0, 0, 0, 0))

    # 1. Open clapper arm: striped bar hinged at the left, tilted up to the right.
    arm_box = (U(22), U(56), U(236), U(86))
    arm = stripes_layer(n, arm_box, radius=U(9), slant=U(15))
    arm = arm.rotate(12.0, resample=Image.BICUBIC, center=(U(24), U(86)))
    img.alpha_composite(arm)

    # 2. Clapper slab: the striped top band is the frame's top edge; below it
    #    the dark body carries the white board.
    slab_box = (U(22), U(74), U(234), U(232))
    slab_radius = U(16)
    slab = Image.new("RGBA", (n, n), INK)
    slab.putalpha(rounded_mask(n, slab_box, slab_radius))
    img.alpha_composite(slab)

    band = Image.new("L", (n, n), 0)
    ImageDraw.Draw(band).rectangle([0, 0, n, U(106)], fill=255)
    slab_mask = ImageChops.multiply(rounded_mask(n, slab_box, slab_radius), band)
    img.alpha_composite(stripes_layer(n, slab_box, slab_radius, mask=slab_mask, slant=U(15)))

    # 3. White board.
    board_box = [U(40), U(112), U(216), U(218)]
    board = Image.new("RGBA", (n, n), (0, 0, 0, 0))
    ImageDraw.Draw(board).rounded_rectangle(board_box, radius=U(10), fill=WHITE)
    img.alpha_composite(board)

    # 4. Classic "321" numerals in orange / blue / green.
    draw = ImageDraw.Draw(img)
    digit_font = font(U(80))
    cy = U(165)
    for ch, color, cx in [("3", ORANGE, 80), ("2", BLUE, 128), ("1", GREEN, 176)]:
        draw.text((U(cx), cy), ch, font=digit_font, fill=color, anchor="mm")

    return img


def tracked_width(text: str, fnt: ImageFont.FreeTypeFont, tracking: float) -> float:
    return sum(fnt.getlength(ch) for ch in text) + tracking * max(0, len(text) - 1)


def fit_font(text: str, target_size: float, tracking: float, max_width: float):
    size = target_size
    while size > 8:
        fnt = font(size)
        if tracked_width(text, fnt, tracking) <= max_width:
            return fnt
        size -= 0.5
    return font(8)


def draw_tracked(draw, xy, text, fnt, tracking, fill) -> float:
    x, y = xy
    for ch in text:
        draw.text((x, y), ch, font=fnt, fill=fill)
        x += fnt.getlength(ch) + tracking
    return x - xy[0]


def splash_master(ss: int = 3) -> Image.Image:
    w, h = 480, 260
    iw, ih = w * ss, h * ss
    def U(v: float) -> float:
        return v * ss

    img = Image.new("RGBA", (iw, ih), (0, 0, 0, 0))
    draw = ImageDraw.Draw(img)
    draw.rounded_rectangle(
        [0, 0, iw - 1, ih - 1],
        radius=U(18),
        fill=CARD_BG,
        outline=CARD_BORDER,
        width=max(1, ss),
    )

    # Bar-style mark on the left.
    mark_px = 152
    mark = icon_master().resize((int(U(mark_px)), int(U(mark_px))), Image.LANCZOS)
    img.alpha_composite(mark, (int(U(28)), (ih - mark.height) // 2))

    # Wordmark block on the right.
    tx = U(200)
    max_w = U(452) - tx

    f1 = fit_font("MEDIA PLAYER", U(30), U(1.6), max_w)
    f2 = fit_font("CLASSIC", U(48), U(2.4), max_w)
    f3 = fit_font("HOME CINEMA", U(18), U(4.2), max_w)
    f4 = fit_font("MPC-HC RUST", U(11), U(3.0), max_w)

    # Measure the block to centre it vertically.
    h1 = f1.getbbox("MEDIA PLAYER")[3]
    h2 = f2.getbbox("CLASSIC")[3]
    h3 = f3.getbbox("HOME CINEMA")[3]
    h4 = f4.getbbox("MPC-HC RUST")[3]
    bar_h = U(4)
    gap1, gap_bar, gap3, gap4 = U(18), U(14), U(22), U(18)
    total = h1 + gap1 + h2 + gap_bar + bar_h + gap3 + h3 + gap4 + h4
    y = (ih - total) / 2

    draw_tracked(draw, (tx, y), "MEDIA PLAYER", f1, U(1.6), TEXT)
    y += h1 + gap1
    draw_tracked(draw, (tx, y), "CLASSIC", f2, U(2.4), WHITE)
    y += h2 + gap_bar

    # Tri-colour bar echoing the 321 numerals.
    seg_w, seg_gap = U(26), U(6)
    for i, color in enumerate((ORANGE, BLUE, GREEN)):
        sx = tx + i * (seg_w + seg_gap)
        draw.rounded_rectangle([sx, y, sx + seg_w, y + bar_h], radius=bar_h / 2, fill=color)
    y += bar_h + gap3

    draw_tracked(draw, (tx, y), "HOME CINEMA", f3, U(4.2), ACCENT_BLUE)
    y += h3 + gap4
    draw_tracked(draw, (tx, y), "MPC-HC RUST", f4, U(3.0), TEXT_DIM)

    return img


def write_rgba(img: Image.Image, path: Path) -> None:
    path.write_bytes(img.convert("RGBA").tobytes())


def main() -> None:
    ASSETS.mkdir(parents=True, exist_ok=True)
    master = icon_master()

    icon_256 = master.resize((256, 256), Image.LANCZOS)
    icon_256.save(ASSETS / "icon-256.png")
    icon_256.save(ASSETS / "mpc-hc.ico", format="ICO", sizes=[(s, s) for s in ICON_SIZES])
    write_rgba(icon_256, ASSETS / "mpc-hc-256.rgba")
    icon_48 = master.resize((48, 48), Image.LANCZOS)
    write_rgba(icon_48, ASSETS / "mpc-hc-48.rgba")

    splash = splash_master().resize((480, 260), Image.LANCZOS)
    splash.save(ASSETS / "splash.png")
    write_rgba(splash, ASSETS / "splash.rgba")

    print(f"font: {FONT_PATH}")
    for name in ["mpc-hc.ico", "icon-256.png", "splash.png"]:
        p = ASSETS / name
        print(f"wrote {p.relative_to(ROOT)} ({p.stat().st_size} bytes)")


if __name__ == "__main__":
    main()
