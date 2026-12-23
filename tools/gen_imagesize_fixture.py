#!/usr/bin/env python3
"""Generate the two image size fixtures with imagesize 2.0.1, Sphinx 9.1.0 and docutils 0.22.4.

Regenerate with the locked core oracle profile (it holds no Pillow):

    PYTHONNOUSERSITE=1 uv run --locked --python 3.12 \
        --project tools/oracle_profiles/core \
        python tools/gen_imagesize_fixture.py

`--check` writes nothing and exits 1 naming each fixture that differs.
`--out-dir DIR` writes to, or checks, DIR instead of tests/fixtures.

- `imagesize_units.json`: image files with what `imagesize.get` and
  `sphinx.util.images.get_image_size` return for each (`cases`; `expect` is
  what the port in src/html/imagesize.rs answers), and SVG lengths with their
  pixel value (`svg_lengths`).
- `image_attrs.json`: image options with the size attributes that one Sphinx
  build and docutils' `image_size` give them (`rows`), the inputs that end a
  build and their neighbours (`crashes`), the number vectors of `round()` and
  `{:g}` (`vectors`), and the ints that become floats (`factors`).

Every image file is built here from struct and zlib; none is copied from
another project. Cases, rows and vectors are only appended, and none is
changed.
"""

import argparse
import json
import os
import random
import re
import struct
import subprocess
import sys
import tempfile
import zlib
from importlib.metadata import PackageNotFoundError, version
from pathlib import Path

VERSIONS = {"imagesize": "2.0.1", "sphinx": "9.1.0", "docutils": "0.22.4"}
for package, expected in VERSIONS.items():
    assert version(package) == expected, (package, version(package))
assert sys.version_info[:3] == (3, 12, 2), sys.version
# What a stored measure of thousands of digits becomes depends on it.
assert sys.get_int_max_str_digits() == 4300
try:
    version("pillow")
except PackageNotFoundError:
    pass
else:
    raise SystemExit("the profile must not hold Pillow")

import imagesize  # noqa: E402
from docutils import nodes  # noqa: E402
from docutils.frontend import get_default_settings  # noqa: E402
from docutils.parsers.rst import directives  # noqa: E402
from docutils.utils import new_document  # noqa: E402
from docutils.writers import html5_polyglot  # noqa: E402
from imagesize import imagesize as im  # noqa: E402
from sphinx.util.images import PILLOW_AVAILABLE, get_image_size  # noqa: E402

assert PILLOW_AVAILABLE is False

ROOT = Path(__file__).resolve().parent.parent
FIXTURE_DIR = ROOT / "tests" / "fixtures"
GENERATOR = "tools/gen_imagesize_fixture.py"
PORTED = ("png", "gif", "jpeg", "svg")

# ---------------------------------------------------------------- PNG
PNG_SIG = b'\x89PNG\r\n\x1a\n'


def chunk(ctype, data):
    return (struct.pack('>L', len(data)) + ctype + data
            + struct.pack('>L', zlib.crc32(ctype + data)))


def ihdr(w, h, depth=8, ctype=2):
    return chunk(b'IHDR', struct.pack('>LLBBBBB', w, h, depth, ctype, 0, 0, 0))


def png_valid(w, h):
    """A decodable 8-bit RGB PNG (all black)."""
    raw = b''.join(b'\x00' + b'\x00\x00\x00' * w for _ in range(h))
    return PNG_SIG + ihdr(w, h) + chunk(b'IDAT', zlib.compress(raw, 9)) + chunk(b'IEND', b'')


def png_header_only(w, h):
    return PNG_SIG + ihdr(w, h) + chunk(b'IEND', b'')


# ---------------------------------------------------------------- GIF
def gif(w, h, version=b'GIF89a', raw_dims=None):
    dims = raw_dims if raw_dims is not None else struct.pack('<HH', w, h)
    return (version + dims + b'\x80\x00\x00'
            + b'\x00\x00\x00\xff\xff\xff'
            + b',' + b'\x00\x00\x00\x00' + dims + b'\x00'
            + b'\x02\x02\x4c\x01\x00' + b';')


# ---------------------------------------------------------------- JPEG
SOI = b'\xff\xd8'
EOI = b'\xff\xd9'


def seg(marker, payload=b''):
    return b'\xff' + bytes([marker]) + struct.pack('>H', len(payload) + 2) + payload


APP0 = seg(0xe0, b'JFIF\x00\x01\x01\x00\x00\x01\x00\x01\x00\x00')
DQT = seg(0xdb, b'\x00' + bytes(range(1, 65)))
DHT = seg(0xc4, b'\x00' + bytes(16))
SOS = seg(0xda, b'\x01\x01\x00\x00\x3f\x00') + b'\x12\x34\x56'


def sof(w, h, marker=0xc0, comps=3):
    body = struct.pack('>BHHB', 8, h, w, comps)
    body += b''.join(bytes([i + 1, 0x11, 0]) for i in range(comps))
    return seg(marker, body)


def tiff_orient(orientation, endian='<', datatype=3, count=1, tag=0x0112, ifd_offset=8,
                header=None, entries_before=0):
    if endian == '<':
        head = (header or b'II*\x00') + struct.pack('<L', ifd_offset)
        pad = b'\x00' * (ifd_offset - 8)
        n = struct.pack('<H', 1 + entries_before)
        before = b''.join(struct.pack('<HHLL', 0x010f + i, 2, 1, 0x41) for i in range(entries_before))
        entry = struct.pack('<HHLL', tag, datatype, count, orientation)
        return head + pad + n + before + entry + struct.pack('<L', 0)
    head = (header or b'MM\x00*') + struct.pack('>L', ifd_offset)
    pad = b'\x00' * (ifd_offset - 8)
    n = struct.pack('>H', 1 + entries_before)
    before = b''.join(struct.pack('>HHLL', 0x010f + i, 2, 1, 0x41000000) for i in range(entries_before))
    entry = struct.pack('>HHL', tag, datatype, count) + struct.pack('>H', orientation) + b'\x00\x00'
    return head + pad + n + before + entry + struct.pack('>L', 0)


def exif(orientation, **kw):
    return seg(0xe1, b'Exif\x00\x00' + tiff_orient(orientation, **kw))


def jpeg(w, h, *, pre=b'', mid=b'', marker=0xc0, tail=True):
    """SOI APP0 <pre> DQT SOF <mid> DHT SOS EOI."""
    out = SOI + APP0 + pre + DQT + sof(w, h, marker) + mid + DHT
    if tail:
        out += SOS + EOI
    return out


# ---------------------------------------------------------------- SVG
def svg(attrs, pre='', body='<rect/>'):
    return (pre + '<svg xmlns="http://www.w3.org/2000/svg" ' + attrs + '>' + body + '</svg>\n').encode('utf-8')


XML_DECL = '<?xml version="1.0" encoding="UTF-8"?>\n'


# ---------------------------------------------------------------- others
def bmp(w, h):
    return (b'BM' + struct.pack('<LHHL', 54 + 4, 0, 0, 54)
            + struct.pack('<LllHHLLllLL', 40, w, h, 1, 24, 0, 4, 2835, 2835, 0, 0) + b'\x00' * 4)


def tiff(w, h, endian='<', orientation=None, long_dims=False):
    e = endian
    dt = 4 if long_dims else 3
    entries = [(256, dt, 1, w), (257, dt, 1, h)]
    if orientation is not None:
        entries.append((274, 3, 1, orientation))
    out = (b'II*\x00' if e == '<' else b'MM\x00*') + struct.pack(e + 'L', 8)
    out += struct.pack(e + 'H', len(entries))
    for tag, d, c, v in entries:
        out += struct.pack(e + 'HHL', tag, d, c)
        out += (struct.pack(e + 'H', v) + b'\x00\x00') if d == 3 else struct.pack(e + 'L', v)
    return out + struct.pack(e + 'L', 0)


def webp_vp8(w, h):
    payload = b'\x00\x00\x00' + b'\x9d\x01\x2a' + struct.pack('<HH', w, h) + b'\x00' * 20
    body = b'WEBP' + b'VP8 ' + struct.pack('<L', len(payload)) + payload
    return b'RIFF' + struct.pack('<L', len(body)) + body


def webp_vp8x(w, h):
    payload = b'\x00\x00\x00\x00' + struct.pack('<L', w - 1)[:3] + struct.pack('<L', h - 1)[:3]
    body = b'WEBP' + b'VP8X' + struct.pack('<L', len(payload)) + payload + b'\x00' * 20
    return b'RIFF' + struct.pack('<L', len(body)) + body


def webp_vp8l(w, h):
    bits = (w - 1) | ((h - 1) << 14)
    payload = b'\x2f' + struct.pack('<L', bits) + b'\x00' * 20
    body = b'WEBP' + b'VP8L' + struct.pack('<L', len(payload)) + payload
    return b'RIFF' + struct.pack('<L', len(body)) + body


def box(btype, payload):
    return struct.pack('>L', len(payload) + 8) + btype + payload


def jp2(w, h):
    return (box(b'jP  ', b'\r\n\x87\n') + box(b'ftyp', b'jp2 \x00\x00\x00\x00jp2 ')
            + box(b'jp2h', box(b'ihdr', struct.pack('>LLHBBBB', h, w, 3, 7, 7, 0, 0))))


def avif(w, h, irot=None):
    props = box(b'ispe', b'\x00\x00\x00\x00' + struct.pack('>LL', w, h))
    if irot is not None:
        props += box(b'irot', bytes([irot]))
    iprp = box(b'iprp', box(b'ipco', props))
    meta = box(b'meta', b'\x00\x00\x00\x00' + iprp)
    return box(b'ftyp', b'avif\x00\x00\x00\x00avifmif1') + meta


def ico(w, h):
    return struct.pack('<HHH', 0, 1, 1) + struct.pack('<BBBBHHLL', w, h, 0, 0, 1, 32, 0, 22)


# ---------------------------------------------------------------- the case list
def cases():
    """(name, bytes, note) of each file."""
    c = []
    A = c.append
    # --- PNG
    A(('png_1x1_valid.png', png_valid(1, 1), 'decodable'))
    A(('png_200x100_valid.png', png_valid(200, 100), 'decodable'))
    A(('png_3x5_valid.png', png_valid(3, 5), 'decodable'))
    A(('png_hdr_640x480.png', png_header_only(640, 480), 'IHDR+IEND only'))
    A(('png_first26.png', png_header_only(640, 480)[:26], 'cut after colour type byte: 26 bytes'))
    A(('png_first25.png', png_header_only(640, 480)[:25], '25 bytes'))
    A(('png_first24.png', png_header_only(640, 480)[:24], '24 bytes: width and height present'))
    A(('png_sig_only.png', PNG_SIG, '8 bytes'))
    A(('png_cgbi_first.png', PNG_SIG + chunk(b'CgBI', b'\x50\x00\x20\x02') + ihdr(57, 57) + chunk(b'IEND', b''),
       'Apple CgBI chunk before IHDR'))
    A(('png_old_no_ihdr.png', PNG_SIG + struct.pack('>LL', 30, 40) + b'\x00' * 20,
       'pre-IHDR layout that imagesize 1.x accepted'))
    A(('png_ihdr_len0.png', PNG_SIG + struct.pack('>L', 0) + b'IHDR' + struct.pack('>LLBBBBB', 7, 9, 8, 2, 0, 0, 0) + b'\x00' * 8,
       'IHDR length field 0 (not validated)'))
    A(('png_0x0.png', png_header_only(0, 0), 'zero dims'))
    A(('png_2e31.png', png_header_only(2 ** 31, 1), 'width 2**31'))
    A(('png_max.png', png_header_only(2 ** 32 - 1, 2 ** 32 - 1), 'width/height 0xFFFFFFFF'))
    A(('png_ctype_bad.png', PNG_SIG + ihdr(5, 6, 8, 9) + chunk(b'IEND', b''), 'invalid colour type 9'))
    # --- GIF
    A(('gif87a_1x1.gif', gif(1, 1, b'GIF87a'), ''))
    A(('gif89a_300x200.gif', gif(300, 200), ''))
    A(('gif_first10.gif', gif(300, 200)[:10], '10 bytes'))
    A(('gif_first9.gif', gif(300, 200)[:9], '9 bytes'))
    A(('gif_0x7.gif', gif(0, 7), 'width 0'))
    A(('gif_32767.gif', gif(32767, 32767), 'largest positive int16'))
    A(('gif_32768x1.gif', gif(32768, 1), 'width 0x8000'))
    A(('gif_40000x50000.gif', gif(40000, 50000), 'both above int16'))
    A(('gif_65535x10.gif', gif(65535, 10), 'width 0xFFFF reads as -1'))
    A(('gif_10x65535.gif', gif(10, 65535), 'height 0xFFFF reads as -1'))
    A(('gif88a.gif', gif(3, 4, b'GIF88a'), 'unknown version'))
    # --- JPEG: SOF kinds
    A(('jpg_base_320x240.jpg', jpeg(320, 240), 'SOF0'))
    for m in (0xc1, 0xc2, 0xc3, 0xc5, 0xc6, 0xc7, 0xc9, 0xca, 0xcb, 0xcd, 0xce, 0xcf):
        A(('jpg_sof%02x_33x44.jpg' % m, jpeg(33, 44, marker=m), 'SOF marker 0x%02x' % m))
    for m in (0xc4, 0xc8, 0xcc):
        A(('jpg_fake%02x_then_sof0.jpg' % m,
           SOI + APP0 + seg(m, struct.pack('>BHHB', 8, 999, 888, 3) + bytes(9)) + sof(21, 22) + SOS + EOI,
           'marker 0x%02x carrying SOF-like payload, then SOF0 21x22' % m))
        A(('jpg_only%02x.jpg' % m,
           SOI + APP0 + seg(m, struct.pack('>BHHB', 8, 999, 888, 3) + bytes(9)) + SOS + EOI,
           'marker 0x%02x only, no SOF' % m))
    A(('jpg_0x0.jpg', jpeg(0, 0), 'zero dims'))
    A(('jpg_w_x0.jpg', jpeg(77, 0), 'height 0 (DNL style)'))
    A(('jpg_65535.jpg', jpeg(65535, 65535), 'max dims'))
    A(('jpg_no_tail.jpg', jpeg(320, 240, tail=False), 'ends after DHT, no SOS/EOI'))
    # --- JPEG: EXIF orientation
    for o in range(0, 10):
        A(('jpg_exifLE_o%d_30x20.jpg' % o, jpeg(30, 20, pre=exif(o)), 'Exif II orientation %d before SOF' % o))
    for o in (1, 5, 6, 8):
        A(('jpg_exifBE_o%d_30x20.jpg' % o, jpeg(30, 20, pre=exif(o, endian='>')), 'Exif MM orientation %d' % o))
    A(('jpg_exifLE_o65535.jpg', jpeg(30, 20, pre=exif(65535)), 'orientation 0xFFFF'))
    A(('jpg_exifLE_value_0x10006.jpg', jpeg(30, 20, pre=exif(0x10006)), 'II value field 0x00010006: low 16 bits = 6'))
    A(('jpg_exif_after_sof_o6.jpg', jpeg(30, 20, mid=exif(6)), 'Exif APP1 after SOF, before SOS'))
    A(('jpg_exif_after_sos_o6.jpg', jpeg(30, 20)[:-2] + exif(6) + EOI, 'Exif APP1 after SOS'))
    A(('jpg_exif_dtype4_o6.jpg', jpeg(30, 20, pre=exif(6, datatype=4)), 'orientation entry typed LONG'))
    A(('jpg_exif_count2_o6.jpg', jpeg(30, 20, pre=exif(6, count=2)), 'orientation entry count 2'))
    A(('jpg_exif_badendian.jpg', jpeg(30, 20, pre=exif(6, header=b'XX*\x00')), 'TIFF header not II/MM'))
    A(('jpg_exif_no42.jpg', jpeg(30, 20, pre=exif(6, header=b'II\x00\x00')), 'II without the 42 magic (not checked)'))
    A(('jpg_exif_ifd_far.jpg', jpeg(30, 20, pre=seg(0xe1, b'Exif\x00\x00II*\x00' + struct.pack('<L', 5000))), 'IFD offset past payload'))
    A(('jpg_exif_ifd16_o6.jpg', jpeg(30, 20, pre=exif(6, ifd_offset=16)), 'IFD at offset 16'))
    A(('jpg_exif_3rd_entry_o6.jpg', jpeg(30, 20, pre=exif(6, entries_before=2)), 'orientation is the third IFD entry'))
    A(('jpg_exif_other_tag.jpg', jpeg(30, 20, pre=exif(6, tag=0x0100)), 'Exif without orientation tag'))
    A(('jpg_two_exif_none_then_o6.jpg', jpeg(30, 20, pre=exif(6, tag=0x0100) + exif(6)), 'first Exif lacks the tag, second has 6'))
    A(('jpg_two_exif_o1_then_o6.jpg', jpeg(30, 20, pre=exif(1) + exif(6)), 'first Exif orientation 1 wins'))
    A(('jpg_app1_xmp_then_exif_o8.jpg', jpeg(30, 20, pre=seg(0xe1, b'http://ns.adobe.com/xap/1.0/\x00<x/>') + exif(8)), 'XMP APP1 then Exif'))
    A(('jpg_exif_short.jpg', jpeg(30, 20, pre=seg(0xe1, b'Exif\x00\x00II*')), 'Exif payload shorter than 8 bytes'))
    thumb = jpeg(160, 120)
    A(('jpg_exif_thumb_o1.jpg', jpeg(30, 20, pre=seg(0xe1, b'Exif\x00\x00' + tiff_orient(1) + thumb)), 'Exif with embedded thumbnail JPEG 160x120'))
    # --- JPEG: two SOF segments
    A(('jpg_two_sof_noexif.jpg', SOI + APP0 + sof(11, 12) + sof(51, 52) + SOS + EOI, 'two SOF, no Exif: walk continues'))
    A(('jpg_two_sof_exif_first.jpg', SOI + APP0 + exif(1) + sof(11, 12) + sof(51, 52) + SOS + EOI, 'Exif then two SOF: walk stops at first'))
    A(('jpg_two_sof_exif_o6_between.jpg', SOI + APP0 + sof(11, 12) + exif(6) + sof(51, 52) + SOS + EOI, 'SOF, Exif 6, SOF'))
    # --- JPEG: marker-walk quirks
    A(('jpg_fill_ff.jpg', SOI + APP0 + b'\xff\xff\xff' + sof(13, 14)[0:] + SOS + EOI, 'fill bytes before SOF marker'))
    A(('jpg_garbage_between.jpg', SOI + APP0 + b'\x00\x11\x22\x33' + sof(13, 14) + SOS + EOI, 'non-FF garbage between segments'))
    A(('jpg_ff00_segment.jpg', SOI + b'\xff\x00' + struct.pack('>H', 6) + b'\xaa\xbb\xcc\xdd' + sof(13, 14) + SOS + EOI, 'FF 00 is read as a segment with a length'))
    A(('jpg_ff00_len0.jpg', SOI + b'\xff\x00\x00\x00' + sof(13, 14) + SOS + EOI, 'FF 00 followed by length 0'))
    A(('jpg_rst_tem.jpg', SOI + b'\xff\xd0\xff\x01\xff\xd7' + sof(13, 14) + SOS + EOI, 'RST0, TEM, RST7 (no length) before SOF'))
    A(('jpg_len1_before_sof.jpg', SOI + b'\xff\xe2\x00\x01' + sof(13, 14) + SOS + EOI, 'segment length 1 before SOF'))
    A(('jpg_len0_after_sof.jpg', SOI + APP0 + sof(13, 14) + b'\xff\xe2\x00\x00' + SOS + EOI, 'segment length 0 after SOF'))
    A(('jpg_len0_after_sof_exif_first.jpg', SOI + APP0 + exif(1) + sof(13, 14) + b'\xff\xe2\x00\x00' + SOS + EOI, 'Exif, SOF, then a length-0 segment (never read)'))
    A(('jpg_sof_len7.jpg', SOI + APP0 + seg(0xc0, struct.pack('>BHH', 8, 14, 13)) + SOS + EOI, 'SOF payload 5 bytes'))
    A(('jpg_sof_len8.jpg', SOI + APP0 + seg(0xc0, struct.pack('>BHHB', 8, 14, 13, 3)) + SOS + EOI, 'SOF payload exactly 6 bytes'))
    A(('jpg_sos_first.jpg', SOI + SOS + sof(13, 14) + EOI, 'SOS before SOF'))
    A(('jpg_eoi_first.jpg', SOI + EOI + sof(13, 14), 'EOI before SOF'))
    A(('jpg_soi_only.jpg', SOI, '2 bytes'))
    A(('jpg_soi_ff.jpg', SOI + b'\xff', 'SOI + lone FF'))
    A(('jpg_soi_ffff.jpg', SOI + b'\xff\xff\xff\xff', 'SOI + fill bytes to EOF'))
    A(('jpg_sof_then_eof_in_len.jpg', SOI + APP0 + sof(13, 14) + b'\xff\xe2\x00', 'after SOF: marker + one length byte, EOF'))
    A(('jpg_sof_then_eof_marker.jpg', SOI + APP0 + sof(13, 14) + b'\xff\xe2', 'after SOF: marker, EOF'))
    A(('jpg_sof_then_eof_ff.jpg', SOI + APP0 + sof(13, 14) + b'\xff', 'after SOF: lone FF, EOF'))
    A(('jpg_sof_then_long_seg.jpg', SOI + APP0 + sof(13, 14) + b'\xff\xe2\xff\xff' + b'ab', 'after SOF: segment claims 65533 bytes, EOF inside'))
    A(('jpg_big_com_before_sof.jpg', SOI + APP0 + seg(0xfe, b'c' * 65533) + sof(640, 480) + SOS + EOI, '64 KiB comment before SOF'))
    A(('jpg_no_app0.jpg', SOI + DQT + sof(13, 14) + DHT + SOS + EOI, 'no APPn at all'))
    # --- JPEG: the same quirks beyond the 64-byte detection buffer (stream phase)
    far = seg(0xfe, b'x' * 80)
    A(('jpg_far_garbage.jpg', SOI + far + b'\x00\x11\x22' + sof(13, 14) + SOS + EOI, 'garbage between segments after byte 64'))
    A(('jpg_far_rst_tem.jpg', SOI + far + b'\xff\xd0\xff\x01' + sof(13, 14) + SOS + EOI, 'RST0 and TEM after byte 64'))
    A(('jpg_far_len1.jpg', SOI + far + b'\xff\xe2\x00\x01' + sof(13, 14) + SOS + EOI, 'segment length 1 after byte 64'))
    A(('jpg_far_len0_after_sof.jpg', SOI + far + sof(13, 14) + b'\xff\xe2\x00\x00' + SOS + EOI, 'length-0 segment after SOF, after byte 64'))
    A(('jpg_far_sof_len7.jpg', SOI + far + seg(0xc0, struct.pack('>BHH', 8, 14, 13)), 'SOF payload 5 bytes then EOF, after byte 64'))
    A(('jpg_far_fill_ff.jpg', SOI + far + b'\xff\xff\xff' + sof(13, 14) + SOS + EOI, 'fill bytes after byte 64'))
    A(('jpg_far_ff00.jpg', SOI + far + b'\xff\x00\x00\x04\xaa\xbb' + sof(13, 14) + SOS + EOI, 'FF 00 segment after byte 64'))
    A(('jpg_head_no_ff.jpg', SOI + b'\x00' * 70 + sof(13, 14) + SOS + EOI, 'no FF byte in the first 64 bytes after SOI'))
    A(('jpg_head_garbage_only.jpg', SOI + b'\x00' * 30, 'SOI then zeros, shorter than 64 bytes'))
    A(('jpg_exif_count_overrun.jpg', jpeg(30, 20, pre=seg(0xe1, b'Exif\x00\x00II*\x00' + struct.pack('<LH', 8, 5) + struct.pack('<HHLL', 0x0100, 3, 1, 9))),
       'IFD claims 5 entries, payload holds 1'))
    A(('jpg_exif_o6_then_exif_notag.jpg', jpeg(30, 20, pre=exif(6) + exif(6, tag=0x0100)), 'Exif 6, then an Exif without the tag: the later one resets'))
    A(('jpg_exif_o6_then_exif_o1.jpg', jpeg(30, 20, pre=exif(6) + exif(1)), 'Exif 6 then Exif 1: the later one wins'))
    A(('jpg_exif_o6_then_app1_xmp.jpg', jpeg(30, 20, pre=exif(6) + seg(0xe1, b'http://ns.adobe.com/xap/1.0/\x00<x/>')), 'Exif 6 then a non-Exif APP1: orientation kept'))
    A(('jpg_exif_o6_sof_exif_o1.jpg', SOI + APP0 + exif(6) + sof(30, 20) + exif(1) + SOS + EOI, 'Exif 6, SOF, Exif 1: walk stopped at SOF'))
    A(('jpg_exifBE_value_low16.jpg', jpeg(30, 20, pre=seg(0xe1, b'Exif\x00\x00MM\x00*' + struct.pack('>LH', 8, 1) + struct.pack('>HHLL', 0x0112, 3, 1, 6) + bytes(4))),
       'MM Exif with the SHORT right-aligned in the value field (0x00000006): reads as 0'))
    # SOF sliding across the 64-byte detection buffer
    for n in range(0, 72):
        A(('jpg_slide_%02d.jpg' % n, SOI + seg(0xfe, b'x' * n) + sof(100 + n, 200 + n) + SOS + EOI,
           'COM payload %d bytes: SOF marker at offset %d' % (n, 6 + n)))
    for n in (30, 40, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 60):
        A(('jpg_slide_exif_%02d.jpg' % n, SOI + seg(0xfe, b'x' * n) + exif(6) + sof(100 + n, 200 + n) + SOS + EOI,
           'COM %d bytes then Exif 6 then SOF: Exif crosses byte 64' % n))
    # --- SVG
    S = lambda name, data, note='': A((name, data, note))
    S('svg_100x50.svg', svg('width="100" height="50"'))
    S('svg_xmldecl_100x50.svg', svg('width="100" height="50"', pre=XML_DECL))
    S('svg_single_quotes.svg', svg("width='100' height='50'"))
    S('svg_height_first.svg', svg('height="50" width="100"'))
    for u, v in (('px', '100'), ('pt', '72'), ('pc', '6'), ('in', '1'), ('cm', '2.54'), ('mm', '25.4'),
                 ('pt', '1'), ('pt', '0.75'), ('cm', '1'), ('mm', '1'), ('mm', '60'), ('pc', '1.5'),
                 ('in', '0.01'), ('pt', '845')):
        S('svg_%s%s.svg' % (v.replace('.', '_'), u), svg('width="%s%s" height="%s%s"' % (v, u, v, u)), 'unit ' + u)
    for u in ('em', 'ex', 'rem', '%', 'vw', 'Q', 'PX', 'Px'):
        S('svg_unit_%s.svg' % (u if u != '%' else 'percent'), svg('width="10%s" height="10%s"' % (u, u)), 'unit ' + u)
    for label, v in (('frac_100_7', '100.7'), ('frac_0_5', '0.5'), ('frac_99_999999', '99.999999'), ('zero', '0'),
                     ('lead0', '007'), ('big', '1000000000000000000000'), ('dot5', '.5'), ('5dot', '5.'),
                     ('exp', '1e2'), ('plus', '+5'), ('minus', '-5'), ('empty', ''), ('auto', 'auto'),
                     ('lead_space', ' 100'), ('trail_space', '100 '), ('inner_space', '100 px'),
                     ('comma', '1,5'), ('arabic_digits', '١٠٠'), ('fullwidth_digits', '１２'),
                     ('long_frac', '95.999999999999999999999999999999'), ('cm_1_27', '1.27cm'),
                     ('f64_trap_cm', '0.07cm'), ('pt_big', '123456789.123pt'), ('trailing_nl', '100\n')):
        S('svg_val_%s.svg' % label, svg('width="%s" height="%s"' % (v, v)), 'value %r' % v)
    S('svg_width_only.svg', svg('width="100"'))
    S('svg_height_only.svg', svg('height="50"'))
    S('svg_viewbox_only.svg', svg('viewBox="0 0 100 50"'))
    S('svg_stroke_width_first.svg', svg('stroke-width="3" line-height="4" width="100" height="50"'), 'hyphenated names are skipped')
    S('svg_stroke_width_only.svg', svg('stroke-width="3" line-height="4" viewBox="0 0 1 1"'))
    S('svg_xwidth.svg', svg('xwidth="7" maxheight="8" width="100" height="50"'), 'names that end in width/height but have no hyphen')
    S('svg_ns_width.svg', svg('sodipodi:docwidth="7" inkscape:window-height="8" width="100" height="50"'))
    S('svg_spaces_around_eq.svg', svg('width = "100" height = "50"'))
    S('svg_comment_first.svg', svg('width="100" height="50"', pre=XML_DECL + '<!-- sized width="999" height="888" -->\n'), 'comment before root holds width/height')
    S('svg_child_only.svg', svg('viewBox="0 0 9 9"', body='<rect width="12" height="34"/>'), 'only a child element has width/height')
    S('svg_mixed_quote.svg', svg('''width="10' height='20" x="1"'''), 'mismatched quotes')
    S('svg_newline_in_value.svg', svg('width="1\n0" height="20" data="x" width="30"'), 'newline inside first width value')
    S('svg_leading_nl.svg', b'\n' + svg('width="100" height="50"'), 'newline before <svg')
    S('svg_leading_space.svg', b' ' + svg('width="100" height="50"'), 'space before <svg')
    S('svg_bom.svg', b'\xef\xbb\xbf' + svg('width="100" height="50"', pre=XML_DECL), 'UTF-8 BOM')
    S('svg_upper.svg', svg('width="100" height="50"').replace(b'<svg', b'<SVG', 1), 'upper-case root')
    S('svg_doctype_first.svg', b'<!DOCTYPE svg>\n' + svg('width="100" height="50"'), 'DOCTYPE before <svg, no XML declaration')
    S('svg_comment_start.svg', b'<!-- c -->' + svg('width="100" height="50"'), 'comment at byte 0')
    S('svg_utf16.svg', svg('width="100" height="50"', pre=XML_DECL).decode().encode('utf-16'), 'UTF-16 with BOM')
    S('svg_latin1_byte.svg', svg('width="100" height="50"', body='<title>café</title>').decode().encode('latin-1'), 'a Latin-1 byte inside the first 1024')
    pad = '<!--' + 'p' * 990 + '-->'
    S('svg_size_after_1024.svg', (XML_DECL + pad + '<svg width="100" height="50"></svg>').encode(), 'width/height after byte 1024')
    S('svg_height_after_1024.svg', ('<svg width="100" ' + 'a="' + 'p' * 1010 + '" height="50"></svg>').encode(), 'height after byte 1024')
    for cut in (1022, 1023, 1024):
        head = '<svg width="100" height="50">'
        filler = 'p' * (cut - len(head))
        S('svg_multibyte_at_%d.svg' % cut, (head + filler + '€' + 'tail</svg>').encode('utf-8'),
          'a 3-byte character starts at byte %d' % cut)
    S('svg_exact_5.svg', b'<svg>', '5 bytes')
    S('svg_4bytes.svg', b'<svg', '4 bytes')
    S('svg_tiny_valid.svg', b'<svg width="1" height="2"/>', 'shorter than 64 bytes')
    S('xml_not_svg.xml', (XML_DECL + '<table width="640" height="480"/>').encode(), 'XML that is not SVG')
    S('svgz_gzip.svgz', b'\x1f\x8b\x08\x00' + b'\x00' * 20, 'gzip magic')
    # --- other formats (of families the port does not read)
    A(('bmp_17x9.bmp', bmp(17, 9), ''))
    A(('bmp_17x-9.bmp', bmp(17, -9), 'top-down: negative height'))
    A(('bmp_short.bmp', b'BM' + b'\x00' * 10, '12 bytes'))
    A(('tiff_le_17x9.tif', tiff(17, 9), ''))
    A(('tiff_be_17x9.tif', tiff(17, 9, '>'), ''))
    A(('tiff_le_17x9_o6.tif', tiff(17, 9, orientation=6), 'orientation 6'))
    A(('tiff_le_long_70000.tif', tiff(70000, 9, long_dims=True), 'LONG dims'))
    A(('webp_vp8_17x9.webp', webp_vp8(17, 9), ''))
    A(('webp_vp8x_17x9.webp', webp_vp8x(17, 9), ''))
    A(('webp_vp8l_17x9.webp', webp_vp8l(17, 9), ''))
    A(('jp2_17x9.jp2', jp2(17, 9), ''))
    A(('avif_17x9.avif', avif(17, 9), ''))
    A(('avif_17x9_irot1.avif', avif(17, 9, irot=1), 'irot 90 degrees'))
    A(('pbm_17x9.pbm', b'P1\n# c\n17 9\n' + b'0' * 153, ''))
    A(('ppm_17x9.ppm', b'P6 17 9 255\n' + b'\x00' * 459, ''))
    A(('ico_16x16.ico', ico(16, 16), 'ICO: no reader'))
    A(('pdf.pdf', b'%PDF-1.4\n', 'PDF: no reader'))
    A(('empty.png', b'', '0 bytes'))
    A(('one_byte.png', b'\x89', '1 byte'))
    A(('P_only.png', b'P', "lone 'P'"))
    A(('P7.pam', b'P7\nWIDTH 3\nHEIGHT 4\n', 'PAM is not in 1-6'))
    A(('text.png', b'not an image\n', 'text'))
    return c


# ---------------------------------------------------------------- imagesize_units.json
# imagesize.py:40-44
HEIF_BRANDS = (b"avif", b"avis", b"heic", b"heix", b"hevc", b"hevx", b"mif1", b"msf1")


def ftyp(major, compatible=()):
    return box(b"ftyp", major + bytes(4) + b"".join(compatible))


def iso_cases():
    """ISO BMFF files that are no HEIF image.

    imagesize answers from the brands of the first box alone
    (imagesize.py:647-671).
    """
    moov = box(b"moov", bytes(8))
    size1 = struct.pack(">L", 1) + b"ftyp" + struct.pack(">Q", 28) + b"mp42" + bytes(4) + b"isom"
    return [
        ("iso_mp42.mp4", ftyp(b"mp42", (b"mp42", b"isom")) + moov, "an MP4 video: no HEIF brand"),
        ("iso_qt.mov", ftyp(b"qt  ") + moov, "a QuickTime video: major brand only"),
        ("iso_isom_compat_avif.mp4", ftyp(b"isom", (b"isom", b"avif")) + moov,
         "a HEIF brand among the compatible brands, no meta box"),
        ("iso_heic_no_meta.heic", ftyp(b"heic") + moov, "a HEIF major brand, no meta box"),
        ("iso_ftyp_payload4.mp4", box(b"ftyp", b"mp42") + moov, "ftyp payload of 4 bytes"),
        ("iso_ftyp_size0.mp4", struct.pack(">L", 0) + b"ftyp" + b"mp42" + bytes(4) + b"isom",
         "box size 0: to the end of the file"),
        ("iso_ftyp_size1.mp4", size1 + moov, "64-bit box size"),
        ("iso_ftyp_overrun.mp4", struct.pack(">L", 4000) + b"ftyp" + b"mp42" + bytes(4),
         "the box runs past the end of the file"),
        ("iso_brand_past_64.mp4", ftyp(b"isom", (b"isom",) * 14 + (b"mif1",)) + moov,
         "a HEIF brand at byte 72 of the file, no meta box"),
        ("iso_two_ftyp.mp4", ftyp(b"mp42") + ftyp(b"heic") + moov,
         "a second ftyp box with a HEIF brand, no meta box"),
    ]


def heif_brand(data):
    """Whether the first box reads and names a HEIF brand: the port's test."""
    if len(data) < 8:
        return False
    size = struct.unpack(">L", data[:4])[0]
    header = 8
    if size == 1:
        if len(data) < 16:
            return False
        size, header = struct.unpack(">Q", data[8:16])[0], 16
    elif size == 0:
        size = len(data)
    if size < header or size > len(data) or size - header < 8:
        return False
    payload = data[header:size]
    return any(payload[i : i + 4] in HEIF_BRANDS for i in [0, *range(8, len(payload) - 3, 4)])


def expected_answer(family, data, size):
    """What the port answers for a file Sphinx measures as `size`."""
    if family in PORTED:
        return "none" if size is None else "size"
    if family == "unknown" or (family == "iso" and not heif_brand(data)):
        assert size is None
        return "none"
    return "unported"


def unit_cases(work):
    rows = []
    for name, data, note in cases() + iso_cases():
        path = work / name
        path.write_bytes(data)
        got = imagesize.get(path)
        size = get_image_size(path)
        family = im._detect_image_format(data[:64])
        rows.append({
            "name": name,
            "note": note,
            "family": family,
            "expect": expected_answer(family, data, size),
            "hex": data.hex(),
            "imagesize": [repr(got[0]), repr(got[1])],
            # Texts: a size may be negative or longer than 64 bits.
            "sphinx": None if size is None else [str(size[0]), str(size[1])],
        })
    return rows


def svg_pixels(text):
    """Sphinx's size of `<svg width="text" height="text">`."""
    try:
        return str(int(im._convertToPx(text)))
    except Exception:
        return None


SVG_SPOT_LENGTHS = [
    "2.54cm", "1.27cm", "5.08cm", "25.4mm", "12.7mm", "0.75pt", "72pt", "1pt", "3pt", "1pc",
    "0.5pc", "1in", "0.0104166666666666666666666667in", "100", "100.999999999999999",
    "100.9999999999999999999", "99.99999999999999", "99.999999999999999",
    "0.99999999999999999px", "37.7952755905511811023622047cm", "9007199254740993",
    "9007199254740993px", "1" + "0" * 30, "1" + "0" * 400, "0.26458333333333333333333333333cm",
    "0.2645833333333333cm", "26.458333333333333mm", "9" * 28 + "in", "9" * 29 + "in",
    "9" * 27 + "85in", "0." + "0" * 340 + "1cm", "1" + "0" * 400 + "pt",
]


def svg_lengths():
    texts = []
    # Every two- and three-decimal value whose f64 product is not the
    # reference's integer.
    for unit, divisor in (("cm", 2.54), ("mm", 25.4)):
        for decimals, top in ((2, 200000), (3, 100000)):
            scale = 10**decimals
            for n in range(1, top + 1):
                number = f"{n // scale}.{n % scale:0{decimals}}"
                if int(float(number) * 96 / divisor) != int(im._convertToPx(number + unit)):
                    texts.append(number + unit)
    texts += SVG_SPOT_LENGTHS
    rng = random.Random(20261222)

    def digits():
        return "".join(rng.choice("0123456789") for _ in range(rng.randrange(1, 40)))

    for unit in ("", "px", "in", "cm", "mm", "pc", "pt"):
        for _ in range(40):
            number = digits()
            if rng.randrange(3):
                number += "." + digits()
            texts.append(number + unit)
    return [[text, svg_pixels(text)] for text in texts]


# ---------------------------------------------------------------- image_attrs.json
def attr_files():
    return {
        "ok.png": png_valid(200, 100),
        "odd.png": png_valid(3, 5),
        "one.png": png_valid(1, 1),
        "huge.png": png_header_only(2**32 - 1, 2**31),
        "mm.svg": svg('width="60mm" height="25.4mm"'),
        "neg.gif": gif(65533, 65531),
        "bad.png": b"not an image",
    }


LENGTH_UNITS = (
    "em", "ex", "ch", "rem", "vw", "vh", "vmin", "vmax",
    "cm", "mm", "Q", "in", "pt", "pc", "px", "%",
)
# File, then its option lists; the options of one image are joined by "; ".
OPTION_ROWS = [
    ("ok.png", [
        ":width: 100", ":width: 100px", ":width: 50%", ":height: 50", ":height: 2em",
        ":width: 100; :height: 50", ":width: 10em; :height: 5em", ":width: 100; :height: 5em",
        ":width: 10em; :height: 50", ":height: 5em; :width: 10em",
        ":width: 0.5", ":width: 1.5", ":width: 2.5", ":width: 3.5", ":width: 2.5000001",
        ":width: 0", ":width: 0px", ":width: 1.50em", ":width: 0.1em", ":width: .5",
        ":width: .5px", ":width: 5.", ":width: 100.0", ":width: 007", ":width: 3 pt",
        ":width: -0", ":width: -0.0", ":width: -0.0px", ":width: 123456px", ":width: 1234567px",
        ":width: 999999.5pt", ":width: 99999.5pt", ":width: 0.0001em", ":width: 0.00012345678em",
        ":width: 1000000", ":width: 12345678901234567890", ":width: 12345678901234567890px",
        ":width: 9007199254740993", ":width: 0.30000000000000004em", ":width: 1234565px",
        ":width: 1234575px", ":width: 2.675em",
    ]),
    ("ok.png", [":width: 12.5" + unit for unit in LENGTH_UNITS]),
    ("bad.png", [
        ":scale: 50; :width: 100; :height: 50", ":scale: 50; :width: 5; :height: 5",
        ":scale: 50; :width: 3; :height: 7", ":scale: 50; :width: 1; :height: 1",
        ":scale: 150; :width: 3; :height: 5", ":scale: 33; :width: 100; :height: 10",
        ":scale: 0; :width: 100; :height: 50", ":scale: 100; :width: 100; :height: 50",
        ":scale: 200; :width: 10em; :height: 2.5ex", ":scale: 50; :width: 50%; :height: 3em",
        ":scale: 33; :width: 10px; :height: 10", ":scale: 1; :width: 1px; :height: 1",
        ":scale: 1; :width: 0.001px; :height: 1", ":scale: 7; :width: 3px; :height: 3",
        ":scale: 99999999999999999999; :width: 10; :height: 1px",
        ":scale: 50%; :width: 100; :height: 50", ":scale: 50 %; :width: 100; :height: 50",
        ":scale: \u0665\u0660; :width: 100; :height: 50", ":scale: 1_0; :width: 100; :height: 50",
        ":scale: 12345; :width: 1em; :height: 1", ":scale: 050; :width: 100; :height: 50",
        ":scale: +50; :width: 100; :height: 50",
    ]),
    ("ok.png", [
        ":scale: 50", ":scale: 33", ":scale: 1", ":scale: 0", ":scale: 100", ":scale: 150",
        ":scale: 101", ":scale: 50; :width: 40", ":scale: 50; :height: 30px",
        ":scale: 50; :width: 50%", ":scale: 50; :height: 30", ":scale: 50; :width: 10em",
        ":scale: 99999999999999999999",
    ]),
    ("odd.png", [
        ":scale: 50", ":scale: 10", ":scale: 30", ":scale: 250", ":scale: 150", ":scale: 90",
    ]),
    ("one.png", [":scale: 50", ":scale: 150", ":scale: 49", ":scale: 51"]),
    ("mm.svg", [":scale: 50", ":scale: 100", ":scale: 75"]),
    ("huge.png", [":scale: 100", ":scale: 33", ":scale: 99999999999999999999"]),
    ("neg.gif", [":scale: 50", ":scale: 100", ":scale: 150"]),
    ("bad.png", [":scale: 50", ":scale: 50; :width: 40", ":scale: 50; :height: 3em"]),
    ("ok.png", [
        ":scale: 50; :alt: Alt text; :align: right; :class: c1 c2; :name: img-name; :loading: lazy",
        ':width: 10em; :height: 20; :alt: A<b>&"q"; :align: center',
    ]),
]


def sphinx_tags(rows, files, top):
    """The element one Sphinx build writes for each row, and the build's stderr."""
    src, out = top / "src", top / "out"
    src.mkdir(parents=True)
    lines = ["Probe", "=====", ""]
    for n, (uri, options) in enumerate(rows):
        lines += [f"CASE{n}", "", ".. image:: " + uri]
        lines += ["   " + option for option in options.split("; ")] + [""]
    lines += ["CASEEND", ""]
    (src / "conf.py").write_text("project = 'probe'\nextensions = []\n", encoding="utf-8")
    (src / "index.rst").write_text("\n".join(lines), encoding="utf-8")
    for name, data in files.items():
        (src / name).write_bytes(data)
    env = dict(os.environ, PYTHONNOUSERSITE="1", SOURCE_DATE_EPOCH="1700000000", NO_COLOR="1")
    run = subprocess.run(
        [sys.executable, "-m", "sphinx", "-b", "html", "-q", "-E", str(src), str(out)],
        capture_output=True,
        text=True,
        env=env,
        cwd=src,
    )
    assert run.returncode == 0, run.stderr
    html = (out / "index.html").read_text(encoding="utf-8")
    parts = re.split(r"<p>CASE(?:\d+|END)</p>\n", html)[1:-1]
    assert len(parts) == len(rows)
    return [re.search(r"<(img|video|object)\b[^>]*>", part).group(0) for part in parts], run.stderr


def quiet_translator():
    settings = get_default_settings(html5_polyglot.Writer)
    settings.report_level = 5  # nothing is printed; the messages are still collected
    settings.file_insertion_enabled = True
    return html5_polyglot.HTMLTranslator(new_document("probe", settings))


OPTION_CONVERTERS = {
    "width": directives.length_or_percentage_or_unitless,
    "height": directives.length_or_unitless,
    "scale": directives.percentage,
}


def stored(options):
    """The size attributes the read leaves on the node."""
    return {
        name: OPTION_CONVERTERS[name](value)
        for name, value in options
        if name in OPTION_CONVERTERS
    }


def asks_for_size(attributes):
    """Whether Sphinx's `visit_image` measures the file."""
    return "scale" in attributes and not ("width" in attributes and "height" in attributes)


def size_row(translator, attributes, measured):
    """docutils' `image_size` over a node as Sphinx's `visit_image` leaves it."""
    node = nodes.image("", uri="x.png", **attributes)
    if measured is not None:
        node.setdefault("width", str(measured[0]))
        node.setdefault("height", str(measured[1]))
    row = {
        "width": attributes.get("width"),
        "height": attributes.get("height"),
        "scale": str(attributes["scale"]) if "scale" in attributes else None,
        "measured": None if measured is None else [str(measured[0]), str(measured[1])],
        "attrs": None,
        "crash": None,
        "w1": asks_for_size(attributes) and measured is None,
    }
    translator.messages.clear()
    try:
        row["attrs"] = translator.image_size(node)
    except (ValueError, OverflowError) as error:
        row["crash"] = f"{type(error).__name__}: {error}"
    row["w2"] = len(translator.messages) == 1
    return row


def attr_rows(translator, top):
    """The option rows, each from Sphinx's build and from docutils' functions."""
    files = attr_files()
    inputs = [(uri, options) for uri, group in OPTION_ROWS for options in group]
    tags, stream = sphinx_tags(inputs, files, top / "build")
    rows = []
    for n, ((uri, options), tag) in enumerate(zip(inputs, tags, strict=True), 1):
        attributes = stored(option[1:].split(": ", 1) for option in options.split("; "))
        path = top / "build" / "src" / uri
        measured = get_image_size(path) if asks_for_size(attributes) else None
        row = size_row(translator, attributes, measured)
        in_tag = dict(re.findall(r'\b(width|height|style)="([^"]*)"', tag))
        assert in_tag == row["attrs"], (n, tag, row)
        rows.append({**row, "n": n, "file": uri, "options": options, "tag": tag})
    assert stream.count("Could not obtain image size") == sum(row["w1"] for row in rows)
    assert stream.count("Cannot scale image!") == sum(row["w2"] for row in rows)
    return rows


E306, E309, E400 = "1" + "0" * 306, "1" + "0" * 309, "1" + "0" * 400
# Label, width, height, scale, measured size.
CRASH_INPUTS = [
    ("a float below 1e-4, with a unit", "0.00001em", None, None, None),
    ("a float below 1e-4", "0.00001", None, None, None),
    ("0.00009999", "0.00009999", None, None, None),
    ("0.0001em builds", "0.0001em", None, None, None),
    ("a float of 1e16, with a unit", "10000000000000000.0px", None, None, None),
    ("a float of 1e16", "10000000000000000.0", None, None, None),
    ("9999999999999998.0px builds", "9999999999999998.0px", None, None, None),
    ("the integer 1e16 with a unit builds", "10000000000000000px", None, None, None),
    ("400 nines and .0px: infpx", "9" * 400 + ".0px", None, None, None),
    ("400 nines and .0: inf", "9" * 400 + ".0", None, None, None),
    ("4301 digits and px: infpx", "9" * 4301 + "px", None, None, None),
    ("4301 digits: inf", "9" * 4301, None, None, None),
    ("309 digits build", "1" + "0" * 308, None, None, None),
    ("310 digits", E309, None, None, None),
    ("310 digits and px", E309 + "px", None, None, None),
    ("4300 digits and px", "9" * 4300 + "px", None, None, None),
    ("height, a float below 1e-4", None, "0.00001em", None, None),
    ("scale of 401 digits", "10", "10", E400, None),
    ("scale of 307 digits builds", "10", "10", E306, None),
    ("a product that is infinite, no unit", "100000", "1", E306, None),
    ("the same with units builds: infpx", "100000px", "1px", E306, None),
    ("0 times a scale of 307 digits builds", "0", "0px", E306, None),
    ("a measured size, scale of 307 digits builds", None, None, E306, (200, 100)),
    ("a measured size, scale of 401 digits", None, None, E400, (200, 100)),
    ("a bad width and an overflowing scale: the measure first", "0.00001em", "5", E400, None),
    ("a width too large and a bad height: the measure first", E309, "0.00001em", None, None),
    ("no size, scale of 401 digits: W2 first", None, None, E400, None),
    ("no size, a width too large: W2 first", E309, None, "50", None),
    ("no size, a bad width: no W2", "0.00001em", None, "50", None),
]


def crash_rows(translator):
    rows = []
    for label, width, height, scale, measured in CRASH_INPUTS:
        options = {"width": width, "height": height, "scale": scale}
        attributes = stored((k, v) for k, v in options.items() if v is not None)
        rows.append({**size_row(translator, attributes, measured), "label": label})
    return rows


NAMED_FLOATS = [
    0.0, -0.0, 0.5, 1.5, 2.5, 3.5, -0.5, -1.5, -2.5, 0.49999999999999994, 0.5000000000000001,
    2.5000001, 1e-05, 0.0001, 0.00012345678, 0.000123455, 0.1, 0.1 + 0.2, 0.21000000000000002,
    3.3000000000000003, 1 / 3, 2 / 3, 2.675, 12.5, 99999.5, 100000.0, 123456.0, 123456.5,
    999999.0, 999999.4, 999999.5, 1000000.0, 1234565.0, 1234575.0, 1234567.0, 1.5e10,
    9007199254740992.0, 9007199254740993.0, 1e16, 1e21, 1e22, 1.2345678901234567e19,
    4.294967295e27, 1e100, 1.7976931348623157e308, 5e-324, 123.45, 1e-4 * 0.99, 0.01, 1e18,
    66.0, 33.0, 4.5, 5.5, 6.5, 7.5, 0.3, 0.9, 12.5 * 0.5, 100.5, 101.5, 1e15 + 0.5,
    4503599627370496.5, 4503599627370497.5, float("inf"), float("-inf"), float("nan"),
]


def float_bits(value):
    return struct.pack(">d", value).hex()


def attempt(function, *arguments):
    """The call's result, or the text of the exception it raises."""
    try:
        return function(*arguments)
    except (OverflowError, ValueError) as error:
        return f"{type(error).__name__}: {error}"


def vectors():
    values = list(NAMED_FLOATS)
    rng = random.Random(20261222)
    for exponent in range(-9, 21):  # ties of the sixth digit, and both neighbours
        for _ in range(5):
            tie = float(f"{rng.randrange(100000, 1000000)}5e{exponent - 6}")
            values += [tie, tie * (1 + 2**-52), tie * (1 - 2**-53)]
    for _ in range(75):  # halves, and values with decimals
        whole = rng.randrange(0, 10 ** rng.randrange(1, 16))
        values += [whole + 0.5, rng.randrange(0, 10**9) / 10 ** rng.randrange(0, 8)]
    return [
        {
            "bits": float_bits(value),
            "repr": repr(value),
            "g": f"{value:g}",
            "round": str(attempt(round, value)),
        }
        for value in values
    ]


FACTOR_INTS = [
    0, 1, 3, 7, 33, 50, 100, 101, 150, 12345, 2**53 + 1, 99999999999999999999,
    12345678901234567890123, 10**306, 10**400, 17976931348623157 * 10**292 + 10**300,
    2**1024 - 2**970, 2**1024 - 2**970 - 1,
]


def factors():
    """`scale / 100` and `float(int)`: where an int of any size becomes a float."""
    return [
        {
            "int": str(value),
            "div100": attempt(lambda: float_bits(value / 100)),
            "float": attempt(lambda: float_bits(float(value))),
        }
        for value in FACTOR_INTS
    ]


# ---------------------------------------------------------------- the two files
def dump(document):
    """The JSON text, with one line per object of the lists of cases."""
    lists = [key for key, value in document.items() if isinstance(value, list) and key != "ported"]
    head = {key: value for key, value in document.items() if key not in lists}
    text = json.dumps(head, sort_keys=True, indent=1)[:-2]
    for key in lists:
        rows = ",\n".join(
            "  " + json.dumps(row, sort_keys=True, separators=(",", ":")) for row in document[key]
        )
        text += f',\n "{key}": [\n{rows}\n ]'
    return text + "\n}\n"


def render_fixtures():
    with tempfile.TemporaryDirectory(prefix="imagesize-fixture-") as directory:
        top = Path(directory)
        work = top / "files"
        work.mkdir()
        translator = quiet_translator()
        header = {"generator": GENERATOR, "versions": VERSIONS}
        units = {
            **header,
            "ported": PORTED,
            "cases": unit_cases(work),
            "svg_lengths": svg_lengths(),
        }
        attributes = {
            **header,
            "rows": attr_rows(translator, top),
            "crashes": crash_rows(translator),
            "vectors": vectors(),
            "factors": factors(),
        }
    return {"imagesize_units.json": dump(units), "image_attrs.json": dump(attributes)}


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--check", action="store_true", help="compare, and write nothing")
    parser.add_argument("--out-dir", type=Path, default=FIXTURE_DIR, help="the fixtures' directory")
    arguments = parser.parse_args()

    fixtures = {name: text.encode("utf-8") for name, text in render_fixtures().items()}
    if arguments.check:
        stale = [
            name
            for name, data in fixtures.items()
            if not (arguments.out_dir / name).is_file()
            or (arguments.out_dir / name).read_bytes() != data
        ]
        if stale:
            print("differs from a new run:", ", ".join(stale), file=sys.stderr)
            return 1
        print("check: both fixtures are current")
        return 0
    arguments.out_dir.mkdir(parents=True, exist_ok=True)
    for name, data in fixtures.items():
        (arguments.out_dir / name).write_bytes(data)
        print(f"wrote {arguments.out_dir / name}: {len(data)} bytes")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
