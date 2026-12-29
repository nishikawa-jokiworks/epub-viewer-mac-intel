#!/usr/bin/env python3
"""EPUBビューアー Mac版アイコン生成（生成りの紙＋墨の本＋朱の背表紙）。
PNG各サイズを描いて .icns にまとめる。外部ツール不要。"""
import io
import struct
from pathlib import Path

from PIL import Image, ImageDraw

PAPER = (247, 241, 225, 255)
INK = (46, 42, 36, 255)
ACCENT = (164, 74, 63, 255)
MUTED = (160, 150, 130, 255)


def draw_icon(size: int) -> Image.Image:
    s = size / 1024.0
    img = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)

    def r(x0, y0, x1, y1, radius, **kw):
        d.rounded_rectangle([x0 * s, y0 * s, x1 * s, y1 * s], radius=radius * s, **kw)

    # 生成りの台紙（角丸）
    r(64, 64, 960, 960, 200, fill=PAPER)
    # 本の表紙（墨）
    r(252, 196, 772, 828, 36, fill=INK)
    # 背表紙（朱）
    r(252, 196, 356, 828, 36, fill=ACCENT)
    d.rectangle([320 * s, 196 * s, 356 * s, 828 * s], fill=ACCENT)
    # ページ（生成り）
    r(404, 268, 700, 756, 20, fill=PAPER)
    # 本文の行（縦書き風に縦線）
    for i, x in enumerate((648, 588, 528)):
        top = 330
        bottom = 694 if i < 2 else 560
        d.line([x * s, top * s, x * s, bottom * s], fill=MUTED, width=max(2, int(16 * s)))
    # 朱の罫
    d.line([452 * s, 330 * s, 452 * s, 694 * s], fill=ACCENT, width=max(2, int(16 * s)))
    return img


def png_bytes(img: Image.Image) -> bytes:
    buf = io.BytesIO()
    img.save(buf, format="PNG")
    return buf.getvalue()


def main() -> None:
    build_dir = Path(__file__).resolve().parent.parent / "src-tauri" / "icons"
    build_dir.mkdir(parents=True, exist_ok=True)
    master = draw_icon(1024)
    master.save(build_dir / "icon.png")
    # icns の PNG 埋め込みタイプ
    entries = [
        (b"ic07", 128),
        (b"ic08", 256),
        (b"ic09", 512),
        (b"ic10", 1024),
        (b"ic11", 32),   # 16@2x
        (b"ic12", 64),   # 32@2x
        (b"ic13", 256),  # 128@2x
        (b"ic14", 512),  # 256@2x
    ]
    body = b""
    for tag, size in entries:
        data = png_bytes(master.resize((size, size), Image.LANCZOS))
        body += tag + struct.pack(">I", len(data) + 8) + data
    icns = b"icns" + struct.pack(">I", len(body) + 8) + body
    (build_dir / "icon.icns").write_bytes(icns)
    print("wrote", build_dir / "icon.icns", len(icns), "bytes")


if __name__ == "__main__":
    main()
