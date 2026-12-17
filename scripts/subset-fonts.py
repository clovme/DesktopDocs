# 把下载的完整字库裁成「常用中文 + 拉丁 + 标点」的子集，输出 woff2 到 src-tauri/resources/fonts
import os
from fontTools import subset

SRC = r"D:\develop\DesktopDocs\_fonts_tmp"
OUT = r"D:\develop\DesktopDocs\src-tauri\resources\fonts"

RANGES = [
    (0x0020, 0x007E),
    (0x00A0, 0x00FF),
    (0x0100, 0x017F),
    (0x2000, 0x206F),
    (0x20A0, 0x20BF),
    (0x2100, 0x214F),
    (0x2190, 0x21FF),
    (0x2200, 0x22FF),
    (0x2500, 0x257F),
    (0x25A0, 0x25FF),
    (0x3000, 0x303F),
    (0xFE10, 0xFE1F),
    (0xFF00, 0xFFEF),
]


def chars():
    s = set()
    for a, b in RANGES:
        s.update(range(a, b + 1))
    # GBK 全部汉字与符号
    for lead in range(0x81, 0xFF):
        for trail in list(range(0x40, 0x7F)) + list(range(0x80, 0xFF)):
            try:
                ch = bytes([lead, trail]).decode("gbk")
            except Exception:
                continue
            s.add(ord(ch))
    return ",".join("U+%04X" % c for c in sorted(s))


FILES = [
    ("NotoSansSC-400.ttf", "notosanssc-400.woff2"),
    ("NotoSansSC-700.ttf", "notosanssc-700.woff2"),
    ("NotoSerifSC-400.ttf", "notoserifsc-400.woff2"),
    ("NotoSerifSC-700.ttf", "notoserifsc-700.woff2"),
    ("LXGWWenKai-Regular.ttf", "lxgwwenkai-regular.woff2"),
    ("JetBrainsMono-400.ttf", "jetbrainsmono-400.woff2"),
    ("JetBrainsMono-700.ttf", "jetbrainsmono-700.woff2"),
]

os.makedirs(OUT, exist_ok=True)
unicodes = chars()
print("unicodes:", len(unicodes.split(",")))

for src, dst in FILES:
    args = [
        os.path.join(SRC, src),
        "--output-file=" + os.path.join(OUT, dst),
        "--flavor=woff2",
        "--unicodes=" + unicodes,
        "--layout-features=*",
        "--name-IDs=*",
        "--drop-tables+=DSIG",
        "--no-hinting" if src.startswith(("Noto", "LXGW")) else "--hinting",
    ]
    subset.main(args)
    size = os.path.getsize(os.path.join(OUT, dst))
    print("%-28s %6.2f MB" % (dst, size / 1024 / 1024))


