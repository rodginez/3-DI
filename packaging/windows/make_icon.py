"""Gera icon.ico (cubo isométrico com camadas de impressão) sem dependências externas.

Uso: python3 make_icon.py [saida.ico]
"""
import struct
import sys
import zlib


UR, LR = (0.898, 0.27), (0.898, 0.73)
UL, LL = (0.102, 0.27), (0.102, 0.73)
T, B, C = (0.5, 0.04), (0.5, 0.96), (0.5, 0.5)
FACES = [  # (polígono, cor RGB, lado para listras)
    ([T, UR, C, UL], (0xF5, 0x9A, 0x62), None),
    ([UL, C, B, LL], (0xE0, 0x66, 0x2A), "left"),
    ([C, UR, LR, B], (0xB2, 0x4A, 0x17), "right"),
]
EDGE = (0x5A, 0x22, 0x08)


def inside(poly, x, y):
    n, hit = len(poly), False
    for i in range(n):
        (x1, y1), (x2, y2) = poly[i], poly[(i + 1) % n]
        if (y1 > y) != (y2 > y) and x < (x2 - x1) * (y - y1) / (y2 - y1) + x1:
            hit = not hit
    return hit


def seg_dist(px, py, a, b):
    (ax, ay), (bx, by) = a, b
    dx, dy = bx - ax, by - ay
    t = max(0.0, min(1.0, ((px - ax) * dx + (py - ay) * dy) / (dx * dx + dy * dy)))
    qx, qy = ax + t * dx - px, ay + t * dy - py
    return (qx * qx + qy * qy) ** 0.5


EDGES = [(T, UR), (UR, LR), (LR, B), (B, LL), (LL, UL), (UL, T), (C, UL), (C, UR), (C, B)]


def sample(x, y, size):
    edge_w = max(0.6, size / 64) / size
    for poly, color, side in FACES:
        if inside(poly, x, y):
            if any(seg_dist(x, y, a, b) < edge_w for a, b in EDGES):
                return EDGE + (255,)
            if side and size >= 48:
                # listras de camada nas faces laterais
                if side == "left":
                    ytop = UL[1] + (C[1] - UL[1]) * (x - UL[0]) / (C[0] - UL[0])
                else:
                    ytop = C[1] + (UR[1] - C[1]) * (x - C[0]) / (UR[0] - C[0])
                t = (y - ytop) / 0.46 * 5
                if 0.2 < t < 4.8 and (t % 1.0) < 0.12:
                    return tuple(int(c * 0.82) for c in color) + (255,)
            return color + (255,)
    return (0, 0, 0, 0)


def render(size, ss=4):
    rows = []
    for py in range(size):
        row = bytearray(b"\x00")  # filtro PNG "None"
        for px in range(size):
            acc = [0, 0, 0, 0]
            for sy in range(ss):
                for sx in range(ss):
                    r, g, b, a = sample((px + (sx + 0.5) / ss) / size, (py + (sy + 0.5) / ss) / size, size)
                    acc[0] += r * a
                    acc[1] += g * a
                    acc[2] += b * a
                    acc[3] += a
            n = ss * ss
            alpha = acc[3] / n
            if acc[3]:
                row += bytes((acc[0] // acc[3], acc[1] // acc[3], acc[2] // acc[3], int(alpha)))
            else:
                row += b"\x00\x00\x00\x00"
        rows.append(bytes(row))
    raw = b"".join(rows)

    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF)

    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0))
        + chunk(b"IDAT", zlib.compress(raw, 9))
        + chunk(b"IEND", b"")
    )


def main():
    out = sys.argv[1] if len(sys.argv) > 1 else "icon.ico"
    sizes = [16, 24, 32, 48, 64, 128, 256]
    images = [render(s) for s in sizes]
    header = struct.pack("<HHH", 0, 1, len(sizes))
    offset = 6 + 16 * len(sizes)
    entries = b""
    for s, png in zip(sizes, images):
        entries += struct.pack("<BBBBHHII", s % 256, s % 256, 0, 0, 1, 32, len(png), offset)
        offset += len(png)
    with open(out, "wb") as f:
        f.write(header + entries + b"".join(images))
    with open(out.replace(".ico", "-256.png"), "wb") as f:
        f.write(images[-1])
    print(f"{out}: {len(sizes)} tamanhos")


if __name__ == "__main__":
    main()
