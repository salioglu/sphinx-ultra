//! The size of an image: the readers of imagesize 2.0.1 that
//! `sphinx.util.images.get_image_size` reaches, for PNG, GIF, JPEG and SVG
//! files, and docutils' `image_size`, which makes the size attributes of an
//! element from an image's options. Both are pinned by the fixtures of
//! `tools/gen_imagesize_fixture.py`.

use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use crate::rst::digits::decimal_digit_value;
use crate::rst::roles::docutils::PyInt;

/// How much of a file its family is told from.
const HEAD: usize = 64;
/// How much of an SVG file is searched for its size.
const SVG_WINDOW: usize = 1024;
/// The brands of an ISO base media file that is a HEIF image.
const HEIF_BRANDS: [&[u8; 4]; 8] = [
    b"avif", b"avis", b"heic", b"heix", b"hevc", b"hevx", b"mif1", b"msf1",
];

/// The families of image files imagesize tells apart, in the order of its
/// tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Family {
    Gif,
    Png,
    Jpeg,
    Jpeg2000,
    IsoBmff,
    Tiff,
    Svg,
    Netpbm,
    WebP,
    Bmp,
}

impl Family {
    /// The name a NOTICE prints.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Family::Gif => "GIF",
            Family::Png => "PNG",
            Family::Jpeg => "JPEG",
            Family::Jpeg2000 => "JPEG 2000",
            Family::IsoBmff => "HEIF or AVIF",
            Family::Tiff => "TIFF",
            Family::Svg => "SVG",
            Family::Netpbm => "Netpbm",
            Family::WebP => "WebP",
            Family::Bmp => "BMP",
        }
    }
}

/// imagesize's `_detect_image_format`: the family of the file whose first 64
/// bytes, or all of a shorter one, are `head`.
pub(crate) fn detect(head: &[u8]) -> Option<Family> {
    let at_least = |length: usize| head.len() >= length;
    let is_gif = head.starts_with(b"GIF87a") || head.starts_with(b"GIF89a");
    let is_tiff = [b"MM\0*", b"II*\0", b"II+\0"]
        .iter()
        .any(|magic| head.starts_with(*magic));
    if at_least(10) && is_gif {
        Some(Family::Gif)
    } else if head.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(Family::Png)
    } else if head.starts_with(b"\xff\xd8") {
        Some(Family::Jpeg)
    } else if head.starts_with(b"\0\0\0\x0cjP  \r\n\x87\n") {
        Some(Family::Jpeg2000)
    } else if head.get(4..8) == Some(b"ftyp") {
        Some(Family::IsoBmff)
    } else if at_least(8) && is_tiff {
        Some(Family::Tiff)
    } else if at_least(5) && (head.starts_with(b"<?xml") || head.starts_with(b"<svg")) {
        Some(Family::Svg)
    // `head[1:2] in b'123456'` holds for the empty slice of a one-byte file.
    } else if head.first() == Some(&b'P') && head.get(1).is_none_or(|b| (b'1'..=b'6').contains(b)) {
        Some(Family::Netpbm)
    } else if at_least(16) && head.starts_with(b"RIFF") && &head[8..12] == b"WEBP" {
        Some(Family::WebP)
    } else if head.starts_with(b"BM") {
        Some(Family::Bmp)
    } else {
        None
    }
}

/// What `sphinx.util.images.get_image_size` answers for a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Measured {
    /// Width and height. Either may be negative (GIF) or longer than 64 bits
    /// (SVG).
    Size(PyInt, PyInt),
    /// Sphinx's `None`: the reader finds no size.
    NoSize,
    /// A file of a family Sphinx measures and this port does not.
    Unported(Family),
}

/// The answer for a file with this content.
#[cfg(test)]
pub(crate) fn measure(bytes: &[u8]) -> Measured {
    measure_from(&mut io::Cursor::new(bytes)).unwrap_or(Measured::NoSize)
}

/// The answer for the file at `path`; `NoSize` for one that cannot be opened
/// or read. A file that is not a regular one is not opened: that of a named
/// pipe waits for a writer, as Sphinx does.
pub(crate) fn measure_file(path: &Path) -> Measured {
    if !path.is_file() {
        return Measured::NoSize;
    }
    File::open(path)
        .and_then(|mut file| measure_from(&mut file))
        .unwrap_or(Measured::NoSize)
}

/// Measures the file `source` stands at the start of. It reads past the head
/// only where the family's reader does.
fn measure_from(source: &mut (impl Read + Seek)) -> io::Result<Measured> {
    let mut bytes = Vec::new();
    source.by_ref().take(HEAD as u64).read_to_end(&mut bytes)?;
    let size = match detect(&bytes) {
        None => None,
        Some(Family::Png) => png_size(&bytes),
        Some(Family::Gif) => gif_size(&bytes),
        Some(Family::Jpeg) => {
            source.read_to_end(&mut bytes)?;
            jpeg_size(&bytes)
        }
        Some(Family::Svg) => {
            let rest = SVG_WINDOW - bytes.len();
            source.by_ref().take(rest as u64).read_to_end(&mut bytes)?;
            svg_size(&bytes)
        }
        Some(Family::IsoBmff) if !names_heif_brand(&bytes, source)? => None,
        Some(family) => return Ok(Measured::Unported(family)),
    };
    Ok(match size {
        Some((width, height)) => Measured::Size(width, height),
        None => Measured::NoSize,
    })
}

/// The `PyInt` of an `i64`.
pub(crate) fn int_of(value: i64) -> PyInt {
    PyInt {
        negative: value < 0,
        digits: value.unsigned_abs().to_string(),
    }
}

/// The big-endian 16-bit value at `at`, where the bytes hold one.
fn be16(bytes: &[u8], at: usize) -> Option<u16> {
    let field = bytes.get(at..at.checked_add(2)?)?;
    Some(u16::from_be_bytes([field[0], field[1]]))
}

/// The big-endian 32-bit value at `at`, where the bytes hold one.
fn be32(bytes: &[u8], at: usize) -> Option<u32> {
    let field = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_be_bytes([field[0], field[1], field[2], field[3]]))
}

fn png_size(head: &[u8]) -> Option<(PyInt, PyInt)> {
    if head.len() < 26 || &head[12..16] != b"IHDR" {
        return None;
    }
    let (width, height) = (be32(head, 16)?, be32(head, 20)?);
    Some((int_of(width.into()), int_of(height.into())))
}

/// imagesize reads the two unsigned fields as signed ones, and Sphinx takes a
/// width of -1 for no size.
fn gif_size(head: &[u8]) -> Option<(PyInt, PyInt)> {
    let width = i16::from_le_bytes([head[6], head[7]]);
    let height = i16::from_le_bytes([head[8], head[9]]);
    (width != -1).then(|| (int_of(width.into()), int_of(height.into())))
}

/// The walk over a JPEG file's segments, up to the first point where both a
/// frame header and an Exif orientation are known. An orientation that turns
/// the image by a quarter swaps width and height.
fn jpeg_size(bytes: &[u8]) -> Option<(PyInt, PyInt)> {
    let mut at = 2;
    let mut size = None;
    let mut orientation = None;
    while size.is_none() || orientation.is_none() {
        // The next marker: an FF byte, any fill bytes, and its code.
        let rest = bytes.get(at..).unwrap_or_default();
        let Some(prefix) = rest.iter().position(|&b| b == 0xff) else {
            break;
        };
        let Some(fill) = rest[prefix..].iter().position(|&b| b != 0xff) else {
            break;
        };
        let marker = rest[prefix + fill];
        at += prefix + fill + 1;
        match marker {
            0xd9 | 0xda => break,
            0x01 | 0xd0..=0xd7 => continue,
            _ => {}
        }
        let payload_size = usize::from(be16(bytes, at)?).checked_sub(2)?;
        let start = at + 2;
        let end = bytes.len().min(start + payload_size);
        let payload = &bytes[start..end];
        match marker {
            0xe1 => {
                // An Exif segment without an orientation resets an earlier one.
                if let Some(exif) = payload.strip_prefix(b"Exif\0\0") {
                    orientation = exif_orientation(exif);
                }
            }
            0xc4 | 0xc8 | 0xcc => {}
            0xc0..=0xcf => {
                if payload.len() < 6 {
                    return None;
                }
                size = Some((be16(payload, 3)?, be16(payload, 1)?));
            }
            _ => {}
        }
        at = start + payload_size;
    }
    let (width, height) = size?;
    let (width, height) = match orientation {
        Some(5..=8) => (height, width),
        _ => (width, height),
    };
    Some((int_of(width.into()), int_of(height.into())))
}

/// imagesize's `_read_orientation_from_exif_payload`: the orientation entry
/// of the first image file directory of a TIFF header, whose magic number is
/// not checked.
fn exif_orientation(exif: &[u8]) -> Option<u16> {
    let little = match exif.get(..2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let read16 = |at| be16(exif, at).map(|v| if little { v.swap_bytes() } else { v });
    let read32 = |at| be32(exif, at).map(|v| if little { v.swap_bytes() } else { v });
    let directory = usize::try_from(read32(4)?).ok()?;
    let entries = read16(directory)?;
    let mut at = directory + 2;
    for _ in 0..entries {
        let value = read32(at + 8)?;
        if (read16(at)?, read16(at + 2)?, read32(at + 4)?) == (0x0112, 3, 1) {
            // The low half of a little-endian field, the high half of a
            // big-endian one: the value's first two bytes either way.
            let half = if little { value & 0xffff } else { value >> 16 };
            return u16::try_from(half).ok();
        }
        at += 12;
    }
    None
}

/// Whether the first box of an ISO base media file names a HEIF brand. Where
/// none does, or where the box does not read, the answer is "no size" (an
/// MP4 video has the same box). That is imagesize's too, with one known
/// difference: a file whose second `ftyp` box names a HEIF brand and that has
/// a `meta` box, as `ftyp(mp42)` in front of an AVIF file, has a size there
/// and none here.
fn names_heif_brand(head: &[u8], source: &mut (impl Read + Seek)) -> io::Result<bool> {
    let file_size = source.seek(SeekFrom::End(0))?;
    let (box_size, header) = match be32(head, 0) {
        Some(0) => (file_size, 8),
        Some(1) => match (be32(head, 8), be32(head, 12)) {
            (Some(high), Some(low)) => (u64::from(high) << 32 | u64::from(low), 16),
            _ => return Ok(false),
        },
        Some(size) => (u64::from(size), 8),
        None => return Ok(false),
    };
    if box_size > file_size || box_size < header + 8 {
        return Ok(false);
    }
    source.seek(SeekFrom::Start(header))?;
    let mut payload = BufReader::new(source.take(box_size - header));
    let is_heif = |brand: &[u8; 4]| HEIF_BRANDS.contains(&brand);
    let mut brand = [0; 4];
    payload.read_exact(&mut brand)?;
    if is_heif(&brand) {
        return Ok(true);
    }
    let mut minor_version = [0; 4];
    payload.read_exact(&mut minor_version)?;
    for _ in 0..(box_size - header - 8) / 4 {
        payload.read_exact(&mut brand)?;
        if is_heif(&brand) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn svg_size(window: &[u8]) -> Option<(PyInt, PyInt)> {
    let text = std::str::from_utf8(window).ok()?;
    let width = svg_pixels(svg_attribute(text, "width=")?)?;
    let height = svg_pixels(svg_attribute(text, "height=")?)?;
    Some((width, height))
}

/// The value of the first match of `[^-]width=(["'])(.*?)\1`, with `name`
/// for `width=`: wherever it stands, in a comment, a child element or the
/// end of a longer name too.
fn svg_attribute<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    text.match_indices(name).find_map(|(at, _)| {
        let before = text[..at].chars().next_back()?;
        let quoted = &text[at + name.len()..];
        let quote = quoted.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        let value = &quoted[1..];
        let end = value.find([quote, '\n'])?;
        (before != '-' && value[end..].starts_with(quote)).then(|| &value[..end])
    })
}

/// imagesize's `_convertToPx` and Sphinx's truncation of its result: a
/// number (`\d+(?:\.\d+)?`, of any Unicode decimal digits) and a unit. `None`
/// for a length that does not read, and for one past the range of a float.
fn svg_pixels(length: &str) -> Option<PyInt> {
    let unit_at = length
        .find(|c: char| c.is_ascii_lowercase())
        .unwrap_or(length.len());
    let (number, unit) = length.split_at(unit_at);
    let (whole, fraction) = match number.split_once('.') {
        Some((whole, fraction)) => (decimal_digits(whole)?, decimal_digits(fraction)?),
        None => (decimal_digits(number)?, Vec::new()),
    };
    let number = Decimal {
        exponent: -i64::try_from(fraction.len()).ok()?,
        digits: [whole, fraction].concat(),
    };
    // 2.54 is 254 with the exponent -2, and 25.4 is 254 with -1.
    let pixels = match unit {
        "" | "px" => number,
        "in" => number.times_96(),
        "cm" => number.times_96().divided_by(254, -2),
        "mm" => number.times_96().divided_by(254, -1),
        "pc" => number.times_96().divided_by(6, 0),
        "pt" => number.times_96().divided_by(72, 0),
        _ => return None,
    };
    let pixels = pixels.to_f64();
    pixels.is_finite().then(|| PyInt {
        negative: false,
        digits: format!("{:.0}", pixels.trunc()),
    })
}

/// The values of one or more decimal digits.
fn decimal_digits(text: &str) -> Option<Vec<u8>> {
    let digits: Option<Vec<u8>> = text
        .chars()
        .map(|c| decimal_digit_value(c).and_then(|value| u8::try_from(value).ok()))
        .collect();
    digits.filter(|digits| !digits.is_empty())
}

/// The precision of Python's default decimal context.
const PRECISION: usize = 28;

/// A non-negative number of Python's `decimal`: `digits` as an integer,
/// times ten to the power `exponent`.
struct Decimal {
    digits: Vec<u8>,
    exponent: i64,
}

impl Decimal {
    /// `self * Decimal("96")` under the default context.
    fn times_96(mut self) -> Decimal {
        let mut carry = 0;
        for digit in self.digits.iter_mut().rev() {
            let value = u32::from(*digit) * 96 + carry;
            *digit = (value % 10) as u8;
            carry = value / 10;
        }
        // The carry is under 96: two digits at most.
        self.digits
            .splice(0..0, [(carry / 10) as u8, (carry % 10) as u8]);
        self.rounded(false)
    }

    /// `self` divided by `divisor` times ten to the power `exponent`, under
    /// the default context: a long division to one digit past the precision,
    /// then the rounding. `divisor` is under 1,000.
    fn divided_by(self, divisor: u32, exponent: i64) -> Decimal {
        let mut quotient = Vec::new();
        let mut remainder = 0;
        let mut taken = 0;
        while quotient.len() <= PRECISION && (taken < self.digits.len() || remainder != 0) {
            let next = self.digits.get(taken).copied().unwrap_or(0);
            let value = remainder * 10 + u32::from(next);
            let digit = (value / divisor) as u8;
            if digit != 0 || !quotient.is_empty() {
                quotient.push(digit);
            }
            remainder = value % divisor;
            taken += 1;
        }
        let left = self.digits.get(taken..).unwrap_or_default();
        let inexact = remainder != 0 || left.iter().any(|&digit| digit != 0);
        let shift = self.digits.len() as i64 - taken as i64;
        Decimal {
            digits: quotient,
            exponent: self.exponent - exponent + shift,
        }
        .rounded(inexact)
    }

    /// The number rounded half to even to the precision. `inexact` says that
    /// the exact value is a little more than the digits.
    fn rounded(mut self, inexact: bool) -> Decimal {
        let zeros = self.digits.iter().take_while(|&&digit| digit == 0).count();
        self.digits.drain(..zeros);
        if self.digits.len() <= PRECISION {
            return self;
        }
        let dropped = self.digits.split_off(PRECISION);
        self.exponent += dropped.len() as i64;
        let past_half = inexact || dropped[1..].iter().any(|&digit| digit != 0);
        let odd = self.digits[PRECISION - 1] % 2 == 1;
        if dropped[0] > 5 || (dropped[0] == 5 && (past_half || odd)) {
            let nines = self.digits.iter().rev().take_while(|&&d| d == 9).count();
            let kept = PRECISION - nines;
            self.digits[kept..].fill(0);
            match kept.checked_sub(1) {
                Some(last) => self.digits[last] += 1,
                None => self.digits.insert(0, 1),
            }
        }
        self
    }

    /// `float(self)`: the nearest `f64`, infinite past its range.
    fn to_f64(&self) -> f64 {
        let digits: String = self.digits.iter().map(|&d| char::from(b'0' + d)).collect();
        format!("0{digits}e{}", self.exponent)
            .parse()
            .expect("digits and an exponent read as a float")
    }
}

/// What docutils' `image_size` reads of an image node, after Sphinx's
/// `visit_image` has run.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SizeInput<'a> {
    /// `node['width']` as the read stored it.
    pub(crate) width: Option<&'a str>,
    /// `node['height']` as the read stored it.
    pub(crate) height: Option<&'a str>,
    /// `node['scale']`.
    pub(crate) scale: Option<&'a PyInt>,
    /// The file's width and height, when Sphinx asked for them and got them:
    /// each supplies the dimension the node lacks.
    pub(crate) measured: Option<(&'a PyInt, &'a PyInt)>,
}

/// The size attributes of the element: `width` and `height` for values
/// without a unit, `style` for the others.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct SizeAtts {
    pub(crate) width: Option<String>,
    pub(crate) height: Option<String>,
    pub(crate) style: Option<String>,
}

/// The Python exception that ends docutils' arithmetic: its type and its
/// message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SizeCrash {
    pub(crate) exception: &'static str,
    pub(crate) message: String,
}

impl SizeCrash {
    fn value_error(message: impl Into<String>) -> SizeCrash {
        SizeCrash {
            exception: "ValueError",
            message: message.into(),
        }
    }

    fn overflow_error(message: impl Into<String>) -> SizeCrash {
        SizeCrash {
            exception: "OverflowError",
            message: message.into(),
        }
    }
}

/// docutils' `image_size` (`docutils/writers/_html_base.py`). It calls
/// `unmeasured` once where docutils tries to read the file itself, which
/// fails without Pillow: for a scale and fewer than two known dimensions,
/// once both measures are parsed and before the factor is computed.
pub(crate) fn image_size(
    input: &SizeInput<'_>,
    unmeasured: &mut dyn FnMut(),
) -> Result<SizeAtts, SizeCrash> {
    let (measured_width, measured_height) = input.measured.unzip();
    let width = Measure::of(input.width, measured_width)?;
    let height = Measure::of(input.height, measured_height)?;
    if input.scale.is_some() && (width.is_none() || height.is_none()) {
        unmeasured();
    }
    let factor = input.scale.map_or(Ok(1.0), hundredth)?;
    let mut atts = SizeAtts::default();
    let mut declarations = Vec::new();
    for (name, measure, att) in [
        ("width", width, &mut atts.width),
        ("height", height, &mut atts.height),
    ] {
        let Some(Measure { value, unit }) = measure else {
            continue;
        };
        let value = match value {
            Number::Int(value) => int_to_f64(&value)?,
            Number::Float(value) => value,
        } * factor;
        if unit.is_empty() {
            *att = Some(round_to_int(value)?);
        } else {
            declarations.push(format!("{name}: {}{unit};", format_g(value)));
        }
    }
    atts.style = (!declarations.is_empty()).then(|| declarations.join(" "));
    Ok(atts)
}

/// What Python makes of a measure's number.
enum Number {
    Int(PyInt),
    Float(f64),
}

/// A dimension: its number and its unit, which may be empty.
struct Measure<'a> {
    value: Number,
    unit: &'a str,
}

impl<'a> Measure<'a> {
    /// The stored measure, or else the measured one.
    fn of(
        stored: Option<&'a str>,
        measured: Option<&PyInt>,
    ) -> Result<Option<Measure<'a>>, SizeCrash> {
        match stored {
            Some(text) => Measure::parse(text)
                .map(Some)
                .ok_or_else(|| SizeCrash::value_error(format!("\"{text}\" is no valid measure."))),
            None => Ok(measured.map(|value| Measure {
                value: Number::Int(value.clone()),
                unit: "",
            })),
        }
    }

    /// docutils' `parse_measure`: `(-?[0-9.]+) *([a-zA-Zµ]*|%?)` over the
    /// whole text, its number read by `int()` or else by `float()`.
    fn parse(text: &'a str) -> Option<Measure<'a>> {
        let unsigned = text.strip_prefix('-').unwrap_or(text);
        let rest = unsigned.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.');
        let number = &text[..text.len() - rest.len()];
        let unit = rest.trim_start_matches(' ');
        let is_letter = |c: char| c.is_ascii_alphabetic() || c == '\u{b5}';
        if unit != "%" && !unit.chars().all(is_letter) {
            return None;
        }
        let value = match PyInt::parse(number) {
            Some(value) => Number::Int(value),
            None => Number::Float(crate::pyformat::float(number).ok()?),
        };
        Some(Measure { value, unit })
    }
}

/// Python's `scale / 100` for an int of any size.
fn hundredth(scale: &PyInt) -> Result<f64, SizeCrash> {
    nearest_f64(&format!("{}e-2", scale.display()))
        .ok_or_else(|| SizeCrash::overflow_error("integer division result too large for a float"))
}

/// Python's conversion of an int of any size to a float.
fn int_to_f64(value: &PyInt) -> Result<f64, SizeCrash> {
    nearest_f64(&value.display())
        .ok_or_else(|| SizeCrash::overflow_error("int too large to convert to float"))
}

/// The nearest `f64` to a decimal literal, unless it is past the range.
fn nearest_f64(literal: &str) -> Option<f64> {
    literal.parse().ok().filter(|value: &f64| value.is_finite())
}

/// Python's `str(round(x))`: half to even, then every digit of the integer.
fn round_to_int(value: f64) -> Result<String, SizeCrash> {
    if value.is_nan() {
        return Err(SizeCrash::value_error(
            "cannot convert float NaN to integer",
        ));
    }
    if value.is_infinite() {
        return Err(SizeCrash::overflow_error(
            "cannot convert float infinity to integer",
        ));
    }
    let rounded = value.round_ties_even();
    // An int has no negative zero.
    Ok(if rounded == 0.0 {
        "0".to_string()
    } else {
        format!("{rounded:.0}")
    })
}

/// Python's `format(x, 'g')`: six significant digits without the trailing
/// zeros, in fixed notation for a decimal exponent from -4 to 5.
fn format_g(value: f64) -> String {
    if value.is_nan() {
        return "nan".to_string();
    }
    let sign = if value.is_sign_negative() { "-" } else { "" };
    if value.is_infinite() {
        return format!("{sign}inf");
    }
    let scientific = format!("{:.5e}", value.abs());
    let (mantissa, exponent) = scientific
        .split_once('e')
        .expect("scientific notation has an exponent");
    let exponent: i32 = exponent.parse().expect("the exponent is an integer");
    let digits = mantissa.replace('.', "");
    let number = match exponent {
        0..=5 => {
            let (whole, fraction) = digits.split_at(exponent as usize + 1);
            format!("{whole}.{fraction}")
        }
        -4..=-1 => format!("0.{}{digits}", "0".repeat(-exponent as usize - 1)),
        _ => mantissa.to_string(),
    };
    let number = number.trim_end_matches('0').trim_end_matches('.');
    if (-4..=5).contains(&exponent) {
        format!("{sign}{number}")
    } else {
        format!("{sign}{number}e{exponent:+03}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    const UNITS: &str = include_str!("../../tests/fixtures/imagesize_units.json");
    const ATTRS: &str = include_str!("../../tests/fixtures/image_attrs.json");

    /// One file of `imagesize_units.json`.
    struct Case {
        name: String,
        family: String,
        expect: String,
        bytes: Vec<u8>,
        sphinx: Option<[String; 2]>,
    }

    fn text(value: &Value) -> String {
        value.as_str().expect("a string").to_string()
    }

    fn from_hex(hex: &str) -> Vec<u8> {
        (0..hex.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).expect("hexadecimal digits"))
            .collect()
    }

    fn units() -> Value {
        serde_json::from_str(UNITS).expect("the fixture reads")
    }

    fn cases() -> Vec<Case> {
        units()["cases"]
            .as_array()
            .expect("a list of cases")
            .iter()
            .map(|case| Case {
                name: text(&case["name"]),
                family: text(&case["family"]),
                expect: text(&case["expect"]),
                bytes: from_hex(case["hex"].as_str().expect("a string")),
                sphinx: case["sphinx"]
                    .as_array()
                    .map(|size| [text(&size[0]), text(&size[1])]),
            })
            .collect()
    }

    /// imagesize's name of a family.
    fn reference_name(family: Option<Family>) -> &'static str {
        match family {
            Some(Family::Gif) => "gif",
            Some(Family::Png) => "png",
            Some(Family::Jpeg) => "jpeg",
            Some(Family::Jpeg2000) => "jp2",
            Some(Family::IsoBmff) => "iso",
            Some(Family::Tiff) => "tiff",
            Some(Family::Svg) => "svg",
            Some(Family::Netpbm) => "netpbm",
            Some(Family::WebP) => "webp",
            Some(Family::Bmp) => "bmp",
            None => "unknown",
        }
    }

    /// A size as `width x height`, or the other answers by name.
    fn shown(measured: &Measured) -> String {
        match measured {
            Measured::Size(width, height) => format!("{} x {}", width.display(), height.display()),
            Measured::NoSize => "no size".to_string(),
            Measured::Unported(family) => format!("unported {}", reference_name(Some(*family))),
        }
    }

    #[test]
    fn detect_follows_imagesize_order() {
        let cases = cases();
        assert_eq!(cases.len(), 321);
        for case in &cases {
            let head = &case.bytes[..case.bytes.len().min(64)];
            assert_eq!(reference_name(detect(head)), case.family, "{}", case.name);
        }
        for (head, family) in [
            (&b"P"[..], Some(Family::Netpbm)),
            (b"P7", None),
            (b"GIF89a\x01\x00\x01", None),
            (b"BM", Some(Family::Bmp)),
            (b"<svg", None),
            (b"<svg>", Some(Family::Svg)),
        ] {
            assert_eq!(detect(head), family, "{head:?}");
        }
    }

    #[test]
    fn fixture_files_measure_as_sphinx() {
        let (mut sized, mut without, mut unported) = (0, 0, 0);
        for case in cases() {
            let expected = match case.expect.as_str() {
                "size" => {
                    sized += 1;
                    let [width, height] = case.sphinx.expect("a size");
                    format!("{width} x {height}")
                }
                "none" => {
                    without += 1;
                    "no size".to_string()
                }
                "unported" => {
                    unported += 1;
                    format!("unported {}", case.family)
                }
                other => panic!("{}: no such answer: {other}", case.name),
            };
            assert_eq!(shown(&measure(&case.bytes)), expected, "{}", case.name);
        }
        assert_eq!((sized, without, unported), (222, 80, 19));
    }

    #[test]
    fn named_reader_rows() {
        let cases = cases();
        for (name, expected) in [
            ("png_first26.png", "640 x 480"),
            ("png_first25.png", "no size"),
            ("png_cgbi_first.png", "no size"),
            ("gif_40000x50000.gif", "-25536 x -15536"),
            ("gif_65535x10.gif", "no size"),
            ("gif_10x65535.gif", "10 x -1"),
            ("jpg_exifLE_o6_30x20.jpg", "20 x 30"),
            ("jpg_exifBE_o6_30x20.jpg", "20 x 30"),
            ("jpg_exif_after_sos_o6.jpg", "30 x 20"),
            ("jpg_two_sof_noexif.jpg", "51 x 52"),
            ("jpg_two_sof_exif_first.jpg", "11 x 12"),
            ("jpg_len0_after_sof.jpg", "no size"),
            ("jpg_sof_then_eof_in_len.jpg", "no size"),
            (
                "svg_val_big.svg",
                "1000000000000000000000 x 1000000000000000000000",
            ),
            ("svg_multibyte_at_1023.svg", "no size"),
            ("svg_multibyte_at_1024.svg", "100 x 50"),
            ("svg_comment_first.svg", "999 x 888"),
            ("svg_val_arabic_digits.svg", "100 x 100"),
            ("svg_val_f64_trap_cm.svg", "2 x 2"),
            ("xml_not_svg.xml", "640 x 480"),
            ("svg_bom.svg", "no size"),
            ("text.png", "no size"),
            ("empty.png", "no size"),
            ("bmp_17x9.bmp", "unported bmp"),
            ("P_only.png", "unported netpbm"),
            ("avif_17x9.avif", "unported iso"),
            ("iso_heic_no_meta.heic", "unported iso"),
            ("iso_brand_past_64.mp4", "unported iso"),
            ("iso_mp42.mp4", "no size"),
            ("iso_qt.mov", "no size"),
            ("iso_ftyp_size0.mp4", "no size"),
            ("iso_ftyp_overrun.mp4", "no size"),
        ] {
            let case = cases.iter().find(|case| case.name == name).expect(name);
            assert_eq!(shown(&measure(&case.bytes)), expected, "{name}");
        }
    }

    #[test]
    fn svg_lengths_convert_as_decimal() {
        let pixels = |length: &str| {
            let svg = format!("<svg width=\"{length}\" height=\"{length}\">");
            shown(&measure(svg.as_bytes()))
        };
        let square = |side: Option<&str>| match side {
            Some(side) => format!("{side} x {side}"),
            None => "no size".to_string(),
        };
        let units = units();
        let lengths = units["svg_lengths"].as_array().expect("a list of lengths");
        assert_eq!(lengths.len(), 701);
        for row in lengths {
            let length = row[0].as_str().expect("a string");
            assert_eq!(pixels(length), square(row[1].as_str()), "{length}");
        }
        let too_large = format!("1{}", "0".repeat(400));
        for (length, side) in [
            ("6.35cm", Some("240")),
            ("0.2645833333333333cm", Some("9")),
            ("0.26458333333333333333333333333cm", Some("10")),
            ("99.999999999999999", Some("100")),
            (too_large.as_str(), None),
        ] {
            assert_eq!(pixels(length), square(side), "{length}");
        }
    }

    #[test]
    fn measure_file_answers_no_size_for_what_it_cannot_open() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        assert_eq!(
            measure_file(&directory.path().join("missing.png")),
            Measured::NoSize
        );
        assert_eq!(measure_file(directory.path()), Measured::NoSize);
        let cases = cases();
        let case = cases
            .iter()
            .find(|case| case.name == "png_200x100_valid.png")
            .expect("the fixture holds the file");
        let path = directory.path().join("valid.png");
        std::fs::write(&path, &case.bytes).expect("the file is written");
        assert_eq!(
            measure_file(&path),
            Measured::Size(int_of(200), int_of(100))
        );
    }

    /// The rows of one list of `image_attrs.json`.
    fn attr_rows(list: &str) -> Vec<Value> {
        let fixture: Value = serde_json::from_str(ATTRS).expect("the fixture reads");
        fixture[list].as_array().expect("a list of rows").clone()
    }

    fn int(value: &Value) -> PyInt {
        PyInt::parse(value.as_str().expect("a string")).expect("an int")
    }

    fn crash_text(crash: &SizeCrash) -> String {
        format!("{}: {}", crash.exception, crash.message)
    }

    /// `image_size` for a row of the fixture, and how often it called
    /// `unmeasured`.
    fn size_of(row: &Value) -> (Result<SizeAtts, String>, usize) {
        let scale = row["scale"].is_string().then(|| int(&row["scale"]));
        let measured = row["measured"]
            .as_array()
            .map(|size| (int(&size[0]), int(&size[1])));
        let input = SizeInput {
            width: row["width"].as_str(),
            height: row["height"].as_str(),
            scale: scale.as_ref(),
            measured: measured.as_ref().map(|(width, height)| (width, height)),
        };
        let mut calls = 0;
        let result = image_size(&input, &mut || calls += 1);
        (result.map_err(|crash| crash_text(&crash)), calls)
    }

    /// `image_size` without a scale or a measured size.
    fn unscaled(width: &str) -> Result<SizeAtts, String> {
        let input = SizeInput {
            width: Some(width),
            height: None,
            scale: None,
            measured: None,
        };
        image_size(&input, &mut || panic!("nothing is scaled")).map_err(|crash| crash_text(&crash))
    }

    fn atts(width: Option<&str>, height: Option<&str>, style: Option<&str>) -> SizeAtts {
        SizeAtts {
            width: width.map(str::to_string),
            height: height.map(str::to_string),
            style: style.map(str::to_string),
        }
    }

    /// What the row says docutils gives: the attributes or the crash.
    fn expected_size(row: &Value) -> Result<SizeAtts, String> {
        match row["crash"].as_str() {
            Some(crash) => Err(crash.to_string()),
            None => {
                let attrs = &row["attrs"];
                Ok(atts(
                    attrs["width"].as_str(),
                    attrs["height"].as_str(),
                    attrs["style"].as_str(),
                ))
            }
        }
    }

    #[test]
    fn number_vectors_format_as_python() {
        let vectors = attr_rows("vectors");
        assert_eq!(vectors.len(), 667);
        let reprs: Vec<&str> = vectors[..67]
            .iter()
            .map(|vector| vector["repr"].as_str().expect("a string"))
            .collect();
        assert_eq!(reprs[..3], ["0.0", "-0.0", "0.5"]);
        assert_eq!(reprs[64..], ["inf", "-inf", "nan"]);
        for vector in &vectors {
            let bits = vector["bits"].as_str().expect("a string");
            let value = f64::from_bits(u64::from_str_radix(bits, 16).expect("hexadecimal digits"));
            assert_eq!(format_g(value), text(&vector["g"]), "g of {bits}");
            let rounded = round_to_int(value).unwrap_or_else(|crash| crash_text(&crash));
            assert_eq!(rounded, text(&vector["round"]), "round of {bits}");
        }
    }

    #[test]
    fn int_conversions_round_as_python() {
        let shown = |result: Result<f64, SizeCrash>| match result {
            Ok(value) => format!("{:016x}", value.to_bits()),
            Err(crash) => crash_text(&crash),
        };
        let rows = attr_rows("factors");
        assert_eq!(rows.len(), 18);
        for row in &rows {
            let value = int(&row["int"]);
            let name = value.display();
            assert_eq!(shown(hundredth(&value)), text(&row["div100"]), "{name}");
            assert_eq!(shown(int_to_f64(&value)), text(&row["float"]), "{name}");
        }
        assert_eq!(
            shown(hundredth(&int_of(9_007_199_254_740_993))),
            "42d47ae147ae147c"
        );
        // 2**1024 - 2**970, the least int that rounds past the largest float.
        let past = int(&rows[16]["int"]);
        assert!(past.digits.starts_with("17976931348623158079"));
        assert_eq!(
            shown(int_to_f64(&past)),
            "OverflowError: int too large to convert to float"
        );
        assert_eq!(shown(hundredth(&past)), "7f847ae147ae147b");
        assert_eq!(
            shown(int_to_f64(&int(&rows[17]["int"]))),
            "7fefffffffffffff"
        );
    }

    #[test]
    fn image_attrs_rows_give_docutils_sizes() {
        let rows = attr_rows("rows");
        assert_eq!(rows.len(), 117);
        for row in &rows {
            let (result, calls) = size_of(row);
            assert_eq!(result, expected_size(row), "{row}");
            assert_eq!(calls, usize::from(row["w2"] == true), "{row}");
        }
        for (n, expected, calls) in [
            (10, atts(None, None, Some("width: 10em; height: 5em;")), 0),
            (36, atts(Some("12345678901234567168"), None, None), 0),
            (69, atts(None, Some("3"), Some("width: 3.3px;")), 0),
            (
                73,
                atts(Some("10000000000000000000"), None, Some("height: 1e+18px;")),
                0,
            ),
            (
                109,
                atts(
                    Some("4294967295000000221851680768"),
                    Some("2147483648000000000000000000"),
                    None,
                ),
                0,
            ),
            (110, atts(Some("-2"), Some("-2"), None), 0),
            (113, atts(None, None, None), 1),
            (114, atts(Some("20"), None, None), 1),
        ] {
            assert_eq!(rows[n - 1]["n"], n);
            assert_eq!(size_of(&rows[n - 1]), (Ok(expected), calls), "row {n}");
        }
    }

    #[test]
    fn image_size_crashes_in_docutils_order() {
        let rows = attr_rows("crashes");
        assert_eq!(rows.len(), 29);
        for row in &rows {
            let (result, calls) = size_of(row);
            assert_eq!(result, expected_size(row), "{}", row["label"]);
            assert_eq!(calls, usize::from(row["w2"] == true), "{}", row["label"]);
        }
        let labelled = |label: &str| {
            let row = rows.iter().find(|row| row["label"] == label);
            size_of(row.expect(label))
        };
        let bad_width = Err("ValueError: \"1e-05em\" is no valid measure.".to_string());
        assert_eq!(
            labelled("a bad width and an overflowing scale: the measure first"),
            (bad_width.clone(), 0)
        );
        assert_eq!(
            labelled("no size, scale of 401 digits: W2 first"),
            (
                Err("OverflowError: integer division result too large for a float".to_string()),
                1
            )
        );
        assert_eq!(labelled("no size, a bad width: no W2"), (bad_width, 0));
        assert_eq!(
            labelled("the same with units builds: infpx"),
            (
                Ok(atts(None, None, Some("width: infpx; height: 1e+304px;"))),
                0
            )
        );
    }

    /// Texts the read never stores: each value is what docutils 0.22.4 gives.
    #[test]
    fn measures_no_read_stores_still_follow_docutils() {
        for (width, expected) in [
            ("1.", atts(Some("1"), None, None)),
            ("1  px", atts(None, None, Some("width: 1px;"))),
            ("1 %", atts(None, None, Some("width: 1%;"))),
            ("1\u{b5}m", atts(None, None, Some("width: 1\u{b5}m;"))),
            ("-0px", atts(None, None, Some("width: 0px;"))),
            ("-0.0px", atts(None, None, Some("width: -0px;"))),
        ] {
            assert_eq!(unscaled(width), Ok(expected), "{width}");
        }
        for width in [
            "",
            "-",
            ".",
            "-.",
            "1.2.3",
            "--1",
            "+1",
            "1%%",
            "1p%",
            "1\u{3bc}m",
            "1px ",
            " 1",
            "1\n",
            "1\tpx",
            "1e5",
            "1_0",
            "\u{661}",
            "1\u{a0}px",
        ] {
            let message = format!("ValueError: \"{width}\" is no valid measure.");
            assert_eq!(unscaled(width), Err(message));
        }
        // An infinite measure times 0 is no number.
        let infinite = format!("{}.0", "9".repeat(400));
        let by_zero = |width: &str| {
            let zero = int_of(0);
            let input = SizeInput {
                width: Some(width),
                height: None,
                scale: Some(&zero),
                measured: None,
            };
            image_size(&input, &mut || ()).map_err(|crash| crash_text(&crash))
        };
        assert_eq!(
            by_zero(&infinite),
            Err("ValueError: cannot convert float NaN to integer".to_string())
        );
        assert_eq!(
            by_zero(&format!("{infinite}px")),
            Ok(atts(None, None, Some("width: nanpx;")))
        );
    }
}
