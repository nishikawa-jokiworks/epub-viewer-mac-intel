#!/usr/bin/env python3
"""EPUBビューアー Mac版アイコン生成（生成りの紙＋墨の本＋朱の背表紙）。
外部ライブラリなし（標準ライブラリのみ）で PNG と .icns を作る。
CIのmacOSランナーでもそのまま動くようにするため。"""
import binascii
import struct
import zlib
from pathlib import Path

PAPER = (247, 241, 225, 255)
INK = (46, 42, 36, 255)
ACCENT = (164, 74, 63, 255)
MUTED = (160, 150, 130, 255)
SIZE = 1024


class Canvas:
    def __init__(self, size):
        self.size = size
        self.pixels = bytearray(size * size * 4)

    def set_pixel(self, x, y, color):
        if 0 <= x < self.size and 0 <= y < self.size:
            pos = (y * self.size + x) * 4
            self.pixels[pos:pos + 4] = bytes(color)

    def rounded_rect(self, x0, y0, x1, y1, radius, color):
        for y in range(y0, y1):
            for x in range(x0, x1):
                cx = min(max(x, x0 + radius), x1 - radius - 1)
                cy = min(max(y, y0 + radius), y1 - radius - 1)
                if (x - cx) ** 2 + (y - cy) ** 2 <= radius ** 2:
                    self.set_pixel(x, y, color)

    def rect(self, x0, y0, x1, y1, color):
        for y in range(y0, y1):
            for x in range(x0, x1):
                self.set_pixel(x, y, color)

    def vertical_line(self, x, y0, y1, width, color):
        self.rect(x - width // 2, y0, x - width // 2 + width, y1, color)

    def downscale(self, size):
        factor = self.size // size
        out = Canvas(size)
        for y in range(size):
            for x in range(size):
                totals = [0, 0, 0, 0]
                for dy in range(factor):
                    for dx in range(factor):
                        pos = ((y * factor + dy) * self.size + x * factor + dx) * 4
                        for channel in range(4):
                            totals[channel] += self.pixels[pos + channel]
                count = factor * factor
                out.set_pixel(x, y, tuple(total // count for total in totals))
        return out

    def png_bytes(self):
        raw = bytearray()
        stride = self.size * 4
        for y in range(self.size):
            raw.append(0)
            raw.extend(self.pixels[y * stride:(y + 1) * stride])

        def chunk(tag, data):
            return (struct.pack(">I", len(data)) + tag + data
                    + struct.pack(">I", binascii.crc32(tag + data) & 0xffffffff))

        ihdr = struct.pack(">IIBBBBB", self.size, self.size, 8, 6, 0, 0, 0)
        return (b"\x89PNG\r\n\x1a\n"
                + chunk(b"IHDR", ihdr)
                + chunk(b"IDAT", zlib.compress(bytes(raw), 9))
                + chunk(b"IEND", b""))


def draw_icon() -> Canvas:
    img = Canvas(SIZE)
    img.rounded_rect(64, 64, 960, 960, 200, PAPER)
    img.rounded_rect(252, 196, 772, 828, 36, INK)
    img.rounded_rect(252, 196, 356, 828, 36, ACCENT)
    img.rect(320, 196, 356, 828, ACCENT)
    img.rounded_rect(404, 268, 700, 756, 20, PAPER)
    for i, x in enumerate((648, 588, 528)):
        bottom = 694 if i < 2 else 560
        img.vertical_line(x, 330, bottom, 16, MUTED)
    img.vertical_line(452, 330, 694, 16, ACCENT)
    return img


def main() -> None:
    icons_dir = Path(__file__).resolve().parent.parent / "src-tauri" / "icons"
    icons_dir.mkdir(parents=True, exist_ok=True)
    master = draw_icon()
    (icons_dir / "icon.png").write_bytes(master.png_bytes())
    entries = [
        (b"ic07", 128),
        (b"ic08", 256),
        (b"ic09", 512),
        (b"ic10", 1024),
        (b"ic11", 32),
        (b"ic12", 64),
        (b"ic13", 256),
        (b"ic14", 512),
    ]
    body = b""
    for tag, size in entries:
        scaled = master if size == SIZE else master.downscale(size)
        data = scaled.png_bytes()
        body += tag + struct.pack(">I", len(data) + 8) + data
    icns = b"icns" + struct.pack(">I", len(body) + 8) + body
    (icons_dir / "icon.icns").write_bytes(icns)
    print("wrote", icons_dir / "icon.icns", len(icns), "bytes")


if __name__ == "__main__":
    main()
