#!/usr/bin/env python3
"""Verify the bundled Cavetto Han files. Only rebuilding needs fontTools 4.57.0.

Reproduce from Debian fonts-noto-cjk 1:20240730+repack1-1 with
python3 tools/build_han.py /usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc
    /usr/share/doc/fonts-noto-cjk/copyright NEW_DIRECTORY
"""
import hashlib
import io
import sys
from pathlib import Path

TTC = "b76b0433203017ca80401b2ee0dd69350349871c4b19d504c34dbdd80541690a"
COPYRIGHT = "849f4ea9c214fa4ac3593b770c699f387534b11ce671264c1b10d85bdcb5997b"
OTF = "290f0b554559dbacc12f2bb0870dc859f387b38003c524245668b2c96363727b"
OFL = "b6537177df1ea4918d7d9e6824b26866bc0dc0dd009693da8f86738092fc3545"
FAMILY = "Cavetto Han"
PS_NAME = "CavettoHan-Regular"
FONT = PS_NAME + ".otf"
VERSION = "1.001"
# Include ideographic zero and fullwidth letters and digits used in mixed names.
# ASCII stays with the normal UI font.
RANGES = (
    (0x4E00, 0x9FEF), (0x3000, 0x3003), (0x3005, 0x3011), (0x3014, 0x301F),
    (0xFF01, 0xFF60), (0xFFE0, 0xFFE6),
)
CHARS = {cp for start, end in RANGES for cp in range(start, end + 1)}
CHARS.update(map(ord, "·–—―‘’“”‥…‰′″※〰〻〽"))


def asset(name):
    expected = {FONT: OTF, "OFL.txt": OFL}[name]
    path = Path(__file__).resolve().parents[1] / "assets/fonts" / name
    if (path.resolve() != path or not path.is_file()
            or hashlib.sha256(path.read_bytes()).hexdigest() != expected):
        raise ValueError(f"Missing or changed Cavetto Han asset {name}")
    return path


def checked(data, expected, label):
    if hashlib.sha256(data).hexdigest() != expected:
        raise SystemExit(f"Unexpected SHA-256 for {label}")
    return data


def license_text(font, copyright_text):
    # Recover the font license, excluding the separate Debian packaging license.
    body = copyright_text.split("\nLicense: SIL-1.1\n", 2)[2].split("\n\nLicense: GPL-3+", 1)[0]
    lines = ["" if line == " ." else line.removeprefix(" ") for line in body.splitlines()]
    name = font["name"].getDebugName
    return "\n".join([
        f"Cavetto Han Regular {VERSION}",
        "Original font Noto Sans CJK SC Regular 2.004. Original manufacturer Adobe.",
        "Source https://github.com/notofonts/noto-cjk",
        "Debian fonts-noto-cjk 1:20240730+repack1-1, NotoSansCJK-Regular.ttc, face index 2.",
        "Source SHA-256 " + TTC,
        "Renamed and subset for horizontal Simplified Chinese text, punctuation and fullwidth forms.",
        "Vertical and other regional variants have been removed.",
        "The modified font is licensed under the SIL Open Font License 1.1.",
        "", name(0), "Copyright: 2010-2012, Google Corporation", name(7), name(9), name(10),
        "", *lines, "",
    ]).encode("utf-8")


def rename(font):
    names = font["name"]
    # Source manufacturer details are in the accompanying notices.
    names.names = [r for r in names.names if r.nameID not in (8, 11)]
    changes = {1: FAMILY, 3: f"{VERSION};NONE;{PS_NAME}", 4: FAMILY + " Regular",
               5: f"Version {VERSION}", 6: PS_NAME,
               10: "Derived from Noto Sans CJK SC Regular 2.004. " + names.getDebugName(10)}
    for r in names.names:
        if r.nameID in changes:
            r.string = changes[r.nameID].encode(r.getEncoding())
    font["head"].fontRevision = float(VERSION)
    font["OS/2"].achVendID = "NONE"
    font["OS/2"].setCodePageRanges(set())  # No complete codepage, including CP1252.
    cff = font["CFF "].cff
    cff.fontNames = [PS_NAME]
    top = cff.topDictIndex[0]
    top.FamilyName, top.FullName, top.CIDFontVersion = FAMILY, FAMILY + " Regular", float(VERSION)
    for index, fd in enumerate(top.FDArray):
        fd.FontName = f"{PS_NAME}-FD{index}"


def build(ttc, copyright_text):
    from fontTools import subset
    from fontTools.ttLib import TTFont

    with TTFont(io.BytesIO(ttc), fontNumber=2, lazy=True, recalcTimestamp=False) as font:
        license_bytes = license_text(font, copyright_text)
        cmap = font["cmap"]
        cmap.tables = [table for table in cmap.tables if table.format == 4 and table.isUnicode()]
        # Preserve SC dashes and the default ellipsis in mixed-script text.
        opts = subset.Options(name_IDs=["*"], name_languages=["*"], name_legacy=True,
                              notdef_outline=True, ignore_missing_unicodes=False,
                              layout_features=["ccmp", "locl"],
                              layout_scripts=["DFLT.dflt", "hani.dflt", "hani.ZHS", "latn.dflt", "latn.ZHS"])
        opts.drop_tables.extend(["GDEF", "GPOS", "VORG", "vhea", "vmtx"])
        worker = subset.Subsetter(options=opts)
        worker.populate(unicodes=CHARS)
        worker.subset(font)
        rename(font)
        output = io.BytesIO()
        font.save(output)
        return output.getvalue(), license_bytes


if __name__ == "__main__":
    from fontTools import __version__

    if len(sys.argv) != 4 or __version__ != "4.57.0":
        raise SystemExit("Run build_han.py TTC COPYRIGHT NEW_DIRECTORY with fontTools 4.57.0")
    source, license_file, dest = map(Path, sys.argv[1:])
    if dest.exists():
        raise SystemExit("Choose a new output directory")
    data = checked(source.read_bytes(), TTC, source)
    text = checked(license_file.read_bytes(), COPYRIGHT, license_file).decode("utf-8")
    otf, notice = build(data, text)
    checked(otf, OTF, FONT)
    checked(notice, OFL, "OFL.txt")
    dest.mkdir()
    (dest / FONT).write_bytes(otf)
    (dest / "OFL.txt").write_bytes(notice)
