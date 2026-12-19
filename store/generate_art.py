#!/usr/bin/env python3
"""Generate store/icon.png (512x512 opaque full-bleed) and store/cover.png (1920x1080 16:9)
for Shelf Launcher using pure Python (no external dependencies) and the bundled pixel art.

SPDX-License-Identifier: GPL-3.0-only
"""

import struct
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
STORE = ROOT / "store"
ICONS = ROOT / "assets/system-icons"


def read_png_rgba(path: Path) -> tuple[int, int, bytearray]:
    data = path.read_bytes()
    assert data[:8] == b"\x89PNG\r\n\x1a\n"
    pos = 8
    w = h = bit_depth = color_type = 0
    idat = bytearray()
    plte = b""
    trns = b""
    while pos < len(data):
        ln, tp = struct.unpack(">I4s", data[pos : pos + 8])
        body = data[pos + 8 : pos + 8 + ln]
        pos += 12 + ln
        if tp == b"IHDR":
            w, h, bit_depth, color_type, comp, flt, interlace = struct.unpack(">IIBBBBB", body)
            assert bit_depth == 8 and comp == 0 and flt == 0 and interlace == 0
        elif tp == b"PLTE":
            plte = body
        elif tp == b"tRNS":
            trns = body
        elif tp == b"IDAT":
            idat.extend(body)
        elif tp == b"IEND":
            break

    raw = zlib.decompress(bytes(idat))
    bpp = {0: 1, 2: 3, 3: 1, 4: 2, 6: 4}[color_type]
    stride = w * bpp
    recon = bytearray(h * stride)

    def paeth(a: int, b: int, c: int) -> int:
        p = a + b - c
        pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
        if pa <= pb and pa <= pc:
            return a
        return b if pb <= pc else c

    i = 0
    for y in range(h):
        ftype = raw[i]
        i += 1
        row_off = y * stride
        prev_off = (y - 1) * stride
        for x in range(stride):
            v = raw[i]
            i += 1
            a = recon[row_off + x - bpp] if x >= bpp else 0
            b = recon[prev_off + x] if y > 0 else 0
            c = recon[prev_off + x - bpp] if (y > 0 and x >= bpp) else 0
            if ftype == 0:
                val = v
            elif ftype == 1:
                val = (v + a) & 0xFF
            elif ftype == 2:
                val = (v + b) & 0xFF
            elif ftype == 3:
                val = (v + ((a + b) >> 1)) & 0xFF
            elif ftype == 4:
                val = (v + paeth(a, b, c)) & 0xFF
            else:
                raise ValueError(f"unsupported filter {ftype}")
            recon[row_off + x] = val

    out = bytearray(w * h * 4)
    if color_type == 6:
        out[:] = recon
    elif color_type == 2:
        for p in range(w * h):
            out[p * 4 : p * 4 + 3] = recon[p * 3 : p * 3 + 3]
            out[p * 4 + 3] = 255
    elif color_type == 3:
        for p in range(w * h):
            idx = recon[p]
            out[p * 4 : p * 4 + 3] = plte[idx * 3 : idx * 3 + 3]
            out[p * 4 + 3] = trns[idx] if idx < len(trns) else 255
    else:
        raise ValueError(f"unsupported color_type {color_type}")
    return w, h, out


def write_png_rgb_opaque(path: Path, w: int, h: int, rgba: bytearray) -> None:
    def chunk(tag: bytes, data: bytes) -> bytes:
        crc = zlib.crc32(tag + data) & 0xFFFFFFFF
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", crc)

    raw = bytearray()
    for y in range(h):
        raw.append(0)
        base = y * w * 4
        for x in range(w):
            o = base + x * 4
            raw.extend((rgba[o], rgba[o + 1], rgba[o + 2]))
    ihdr = struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)
    png = (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", ihdr)
        + chunk(b"IDAT", zlib.compress(bytes(raw), 9))
        + chunk(b"IEND", b"")
    )
    path.write_bytes(png)


class CanvasBuf:
    def __init__(self, w: int, h: int, bg: tuple[int, int, int]):
        self.w = w
        self.h = h
        self.buf = bytearray(w * h * 4)
        r, g, b = bg
        row = bytes((r, g, b, 255)) * w
        for y in range(h):
            self.buf[y * w * 4 : (y + 1) * w * 4] = row

    def blend_px(self, x: int, y: int, r: int, g: int, b: int, a: int) -> None:
        if x < 0 or y < 0 or x >= self.w or y >= self.h or a == 0:
            return
        o = (y * self.w + x) * 4
        if a == 255:
            self.buf[o] = r
            self.buf[o + 1] = g
            self.buf[o + 2] = b
            self.buf[o + 3] = 255
        else:
            ia = 255 - a
            self.buf[o] = (r * a + self.buf[o] * ia) // 255
            self.buf[o + 1] = (g * a + self.buf[o + 1] * ia) // 255
            self.buf[o + 2] = (b * a + self.buf[o + 2] * ia) // 255
            self.buf[o + 3] = 255

    def fill_rect(self, x0: int, y0: int, w: int, h: int, col: tuple[int, int, int, int]) -> None:
        r, g, b, a = col
        xa = max(0, x0)
        xb = min(self.w, x0 + w)
        ya = max(0, y0)
        yb = min(self.h, y0 + h)
        if a == 255:
            row = bytes((r, g, b, 255)) * (xb - xa)
            for y in range(ya, yb):
                o = (y * self.w + xa) * 4
                self.buf[o : o + (xb - xa) * 4] = row
        else:
            for y in range(ya, yb):
                for x in range(xa, xb):
                    self.blend_px(x, y, r, g, b, a)

    def fill_rounded(self, x0: int, y0: int, w: int, h: int, rad: int, col: tuple[int, int, int, int]) -> None:
        r, g, b, a = col
        rad = min(rad, w // 2, h // 2)
        xa, xb = max(0, x0), min(self.w, x0 + w)
        ya, yb = max(0, y0), min(self.h, y0 + h)
        r2 = rad * rad
        for y in range(ya, yb):
            dy = 0
            if y < y0 + rad:
                dy = (y0 + rad) - y
            elif y >= y0 + h - rad:
                dy = y - (y0 + h - rad - 1)
            for x in range(xa, xb):
                dx = 0
                if x < x0 + rad:
                    dx = (x0 + rad) - x
                elif x >= x0 + w - rad:
                    dx = x - (x0 + w - rad - 1)
                if dx == 0 or dy == 0 or dx * dx + dy * dy <= r2:
                    self.blend_px(x, y, r, g, b, a)

    def fill_circle(self, cx: int, cy: int, rad: int, col: tuple[int, int, int, int]) -> None:
        r, g, b, a = col
        r2 = rad * rad
        for y in range(max(0, cy - rad), min(self.h, cy + rad + 1)):
            dy = y - cy
            for x in range(max(0, cx - rad), min(self.w, cx + rad + 1)):
                dx = x - cx
                if dx * dx + dy * dy <= r2:
                    self.blend_px(x, y, r, g, b, a)

    def blit_nearest(self, sw: int, sh: int, src: bytearray, dx: int, dy: int, dw: int, dh: int, alpha_mul: float = 1.0) -> None:
        for y in range(dh):
            sy = (y * sh) // dh
            py = dy + y
            if py < 0 or py >= self.h:
                continue
            for x in range(dw):
                px = dx + x
                if px < 0 or px >= self.w:
                    continue
                sx = (x * sw) // dw
                so = (sy * sw + sx) * 4
                sa = int(src[so + 3] * alpha_mul)
                if sa > 0:
                    self.blend_px(px, py, src[so], src[so + 1], src[so + 2], sa)


# Crisp 5x7 pixel bitmap font for clean bold cover title
FONT_5X7 = {
    "S": ["01111", "10000", "10000", "01110", "00001", "00001", "11110"],
    "H": ["10001", "10001", "10001", "11111", "10001", "10001", "10001"],
    "E": ["11111", "10000", "10000", "11110", "10000", "10000", "11111"],
    "L": ["10000", "10000", "10000", "10000", "10000", "10000", "11111"],
    "F": ["11111", "10000", "10000", "11110", "10000", "10000", "10000"],
    "A": ["01110", "10001", "10001", "11111", "10001", "10001", "10001"],
    "U": ["10001", "10001", "10001", "10001", "10001", "10001", "01110"],
    "N": ["10001", "11001", "10101", "10011", "10001", "10001", "10001"],
    "C": ["01111", "10000", "10000", "10000", "10000", "10000", "01111"],
    "R": ["11110", "10001", "10001", "11110", "10100", "10010", "10001"],
    " ": ["00000", "00000", "00000", "00000", "00000", "00000", "00000"],
}


def draw_pixel_text(cv: CanvasBuf, text: str, x: int, y: int, px: int, col: tuple[int, int, int, int]) -> None:
    cx = x
    for ch in text.upper():
        g = FONT_5X7.get(ch, FONT_5X7[" "])
        for ry, row in enumerate(g):
            for rx, bit in enumerate(row):
                if bit == "1":
                    cv.fill_rect(cx + rx * px, y + ry * px, px, px, col)
        cx += 6 * px


def generate_icon() -> None:
    """512x512 full-bleed opaque icon: warm cream + deep charcoal pocket shelf emblem with vibrant lime bar."""
    cv = CanvasBuf(512, 512, (23, 27, 22))  # deep organic charcoal

    # Subtle diagonal ambient accent glow in top-left and lime shelf stripe along bottom
    cv.fill_circle(110, 100, 260, (71, 107, 0, 75))
    cv.fill_circle(420, 420, 240, (190, 242, 60, 32))

    # Crisp warm-paper inner framed shelf card (kept clear of outer corners for rounded crop!)
    cv.fill_rounded(64, 68, 384, 344, 42, (230, 228, 218, 255))
    cv.fill_rounded(76, 80, 360, 320, 34, (245, 244, 238, 255))

    # Draw crisp NATIVE handheld pixel sprite centered in upper shelf
    sw, sh, native = read_png_rgba(ICONS / "NATIVE-still.png")
    cv.blit_nearest(sw, sh, native, 144, 100, 224, 224)

    # Signature ZyperOS-inspired bright Lime focus pill bar underneath!
    cv.fill_rounded(140, 348, 232, 26, 13, (71, 107, 0, 255))
    cv.fill_rounded(144, 352, 224, 18, 9, (190, 242, 60, 255))

    # Small colorful mini shelf dots below card (readable even at 64x64)
    dots = [(172, (78, 92, 196, 255)), (228, (200, 85, 61, 255)), (284, (190, 242, 60, 255)), (340, (63, 212, 192, 255))]
    for dx, dcol in dots:
        cv.fill_circle(dx, 444, 14, dcol)

    write_png_rgb_opaque(STORE / "icon.png", 512, 512, cv.buf)
    print("Wrote store/icon.png (512x512 opaque)")


def generate_cover() -> None:
    """1920x1080 full-bleed 16:9 key art showcasing Shelf Launcher's pixel console shelf & Light/Dark dual personality."""
    W, H = 1920, 1080
    cv = CanvasBuf(W, H, (230, 228, 218))  # ZyperOS Beard warm paper ground

    # Right half dark Salt & Pepper split panel for striking dual-theme visual identity!
    cv.fill_rect(1020, 0, 900, H, (17, 19, 16, 255))
    # Soft accent glow behind consoles on dark side
    cv.fill_circle(1470, 500, 420, (190, 242, 60, 28))
    cv.fill_circle(1620, 320, 260, (63, 212, 192, 22))

    # Vertical lime accent divider beam
    cv.fill_rect(1012, 0, 16, H, (190, 242, 60, 255))

    # Left side (Light Warm): Bold geometric brand mark + clean title
    cv.fill_rounded(110, 180, 136, 20, 10, (71, 107, 0, 255))
    draw_pixel_text(cv, "SHELF", 110, 246, 22, (26, 28, 26, 255))
    draw_pixel_text(cv, "LAUNCHER", 110, 446, 15, (61, 64, 62, 255))

    # Vibrant Lime pill accent bar under title
    cv.fill_rounded(110, 598, 420, 26, 13, (190, 242, 60, 255))
    cv.fill_rounded(110, 598, 120, 26, 13, (71, 107, 0, 255))

    # Collector dock of 4 crisp pixel sprites along lower-left shelf
    dock_keys = ["FAVORITES", "RECENTS", "PORTS", "APPS"]
    for idx, key in enumerate(dock_keys):
        sw, sh, data = read_png_rgba(ICONS / f"{key}-still.png")
        tx = 110 + idx * 212
        ty = 696
        cv.fill_rounded(tx, ty, 184, 184, 30, (245, 244, 238, 255))
        if idx == 2:
            # Focused tile accent underline
            cv.fill_rounded(tx + 46, ty + 198, 92, 12, 6, (71, 107, 0, 255))
        cv.blit_nearest(sw, sh, data, tx + 28, ty + 28, 128, 128)

    # Right side (Dark Salt & Pepper): Hero animated console showcase shelf
    hero_specs = [
        ("NATIVE", 1295, 162, 360, 255),
        ("GBA", 1100, 626, 260, 245),
        ("SNES", 1365, 656, 240, 245),
        ("PSP", 1605, 616, 250, 245),
    ]
    # Elevated hero shelf card behind NATIVE handheld
    cv.fill_rounded(1175, 130, 600, 466, 44, (29, 32, 30, 255))
    # Subtle accent bar under hero inside card
    cv.fill_rounded(1365, 550, 220, 14, 7, (190, 242, 60, 255))

    for key, hx, hy, hsz, alpha in hero_specs:
        sw, sh, data = read_png_rgba(ICONS / f"{key}-still.png")
        cv.blit_nearest(sw, sh, data, hx, hy, hsz, hsz, alpha / 255.0)

    # Subtle bottom console shelf bar on dark side
    cv.fill_rounded(1088, 916, 764, 16, 8, (48, 52, 51, 255))
    cv.fill_rounded(1355, 916, 230, 16, 8, (190, 242, 60, 255))

    write_png_rgb_opaque(STORE / "cover.png", W, H, cv.buf)
    print("Wrote store/cover.png (1920x1080 opaque)")


def main() -> None:
    STORE.mkdir(parents=True, exist_ok=True)
    generate_icon()
    generate_cover()


if __name__ == "__main__":
    main()
