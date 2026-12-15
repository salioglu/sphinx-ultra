//! The configuration-phase readings of `SOURCE_DATE_EPOCH` that crash
//! Sphinx 9.1.0 (decision 13), and the `time.gmtime` emulation they share
//! with the read's `|today|` date ([`crate::read`]).

use crate::pyformat;
use crate::rst::{LogLocation, SphinxCrash};

/// `SOURCE_DATE_EPOCH` as Sphinx 9.1.0 reads it first, while it sets its
/// application up, before it logs anything about the configuration:
/// importing `sphinx.builders.gettext` takes `time.gmtime(float(value))`
/// (`SP/sphinx/builders/gettext.py:200-206`), which raises, and crashes
/// Sphinx (decision 13), for what `float()` rejects ([`pyformat::float`]),
/// for NaN, for a time the platform's `time_t` does not hold, and for one
/// in a year `struct tm` does not hold, whose `OSError` names the
/// platform's `EOVERFLOW`. The crash `value` makes, if any.
///
/// Not modelled: Windows' `gmtime`, which also fails before 1970 and
/// after 3000.
pub fn source_date_epoch_import_crash(value: &str) -> Option<SphinxCrash> {
    let raise = |exception, message: &str| {
        Some(SphinxCrash::python(
            exception,
            message.to_string(),
            LogLocation::None,
        ))
    };
    let timestamp = match pyformat::float(value) {
        Ok(timestamp) => timestamp,
        Err(message) => return raise("ValueError", &message),
    };
    if timestamp.is_nan() {
        return raise("ValueError", "Invalid value NaN (not a number)");
    }
    if !holds_in_time_t(timestamp) {
        return raise(
            "OverflowError",
            "timestamp out of range for platform time_t",
        );
    }
    if !struct_tm_holds(civil_year(timestamp.floor() as i64)) {
        return raise("OSError", EOVERFLOW);
    }
    None
}

/// `SOURCE_DATE_EPOCH` as Sphinx 9.1.0 reads it next, at `config-inited`:
/// `correct_copyright_year` (`SP/sphinx/config.py:711-738`) takes
/// `int(value)`, which raises for what `int()` rejects in base 10, a
/// fraction or an exponent `float()` reads among them, and for more digits
/// than it reads ([`pyformat::int`]); and then `time.gmtime` of that exact
/// int, which raises `OSError` naming `EOVERFLOW` in a year `struct tm`
/// does not hold: the import's `gmtime(float(value))` accepts some of those
/// values, which `float()` rounds into a year it holds
/// (-67768040609740801 to -67768040609740804). Sphinx reports the
/// handler's exception as an `ExtensionError` naming the handler, and
/// crashes (decision 13). The crash `value` makes, if any.
pub fn source_date_epoch_config_crash(value: &str) -> Option<SphinxCrash> {
    let error = match pyformat::int(value) {
        Err(error) => error,
        Ok((negative, digits)) => {
            let seconds = format!("{}{digits}", if negative { "-" } else { "" });
            match seconds.parse::<i64>() {
                Ok(seconds) if struct_tm_holds(civil_year(seconds)) => return None,
                Ok(_) => EOVERFLOW.to_string(),
                // Past `time_t`, which the import rejects first.
                Err(_) => "timestamp out of range for platform time_t".to_string(),
            }
        }
    };
    Some(SphinxCrash::extension_error(
        "Extension error (sphinx.config)",
        "correct_copyright_year",
        "config-inited",
        &error,
    ))
}

/// Python's `str(OSError(EOVERFLOW))`, `[Errno N] strerror(N)`, on the
/// platforms the build is probed on: macOS's, and Linux's elsewhere.
const EOVERFLOW: &str = if cfg!(target_os = "macos") {
    "[Errno 84] Value too large to be stored in data type"
} else {
    "[Errno 75] Value too large for defined data type"
};

/// Whether CPython's `time_t` conversion takes `timestamp`, whose floor
/// must lie in `[-2**63, 2**63)` (`_PyTime_ObjectToTime_t`): an infinity
/// does not.
pub(crate) fn holds_in_time_t(timestamp: f64) -> bool {
    const BOUND: f64 = 9_223_372_036_854_775_808.0;
    (-BOUND..BOUND).contains(&timestamp.floor())
}

/// Whether `gmtime` gives `year`: `struct tm` holds the year less 1900 in
/// an `int`, and `EOVERFLOW` is its answer past that.
pub(crate) fn struct_tm_holds(year: i64) -> bool {
    (i64::from(i32::MIN) + 1900..=i64::from(i32::MAX) + 1900).contains(&year)
}

/// The proleptic Gregorian year of the POSIX time `seconds` in UTC, as
/// `gmtime` counts it (year 0 before year 1), whatever its range (Howard
/// Hinnant's `civil_from_days`).
pub(crate) fn civil_year(seconds: i64) -> i64 {
    let days = seconds.div_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let month_index = (5 * doy + 2) / 153;
    yoe + era * 400 + i64::from(month_index >= 10)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The two readings of `SOURCE_DATE_EPOCH` that crash Sphinx 9.1.0
    /// before its read (decision 13): `time.gmtime(float(value))` when
    /// `sphinx.builders.gettext` is imported, and `int(value)` in
    /// `correct_copyright_year` at `config-inited`, which Sphinx reports
    /// as an `ExtensionError` naming the handler.
    //
    // oracle (CPython 3.12): `time.gmtime(float(v))` and `int(v)` for each
    //   value below (on macOS; Linux's `EOVERFLOW` is errno 75).
    #[test]
    fn source_date_epoch_crashes_as_sphinx_does() {
        let import =
            |epoch: &str| source_date_epoch_import_crash(epoch).map(|crash| crash.to_string());
        let float = |epoch: &str| {
            Some(format!(
                "ValueError: could not convert string to float: {}",
                crate::utils::py_repr_str(epoch)
            ))
        };
        let overflow =
            Some("OverflowError: timestamp out of range for platform time_t".to_string());
        for (epoch, crash) in [
            ("soon", float("soon")),
            ("", float("")),
            ("1__0", float("1__0")),
            ("1_.5", float("1_.5")),
            (
                "nan",
                Some("ValueError: Invalid value NaN (not a number)".to_string()),
            ),
            (
                "+nan",
                Some("ValueError: Invalid value NaN (not a number)".to_string()),
            ),
            ("inf", overflow.clone()),
            ("-Infinity", overflow.clone()),
            ("9.3e18", overflow.clone()),
            ("1e300", overflow),
            ("1e17", Some(format!("OSError: {EOVERFLOW}"))),
            ("-1e17", Some(format!("OSError: {EOVERFLOW}"))),
            // What `float()` does not make a digit or strip: the C0
            // separators, SUPERSCRIPT TWO, ARABIC DECIMAL SEPARATOR.
            ("\x1c1700000000", float("\x1c1700000000")),
            ("1700000000\x1f", float("1700000000\x1f")),
            ("\u{b2}", float("\u{b2}")),
            ("\u{661}\u{66b}\u{665}", float("\u{661}\u{66b}\u{665}")),
        ] {
            assert_eq!(import(epoch), crash, "{epoch:?}");
        }
        for readable in [
            "0",
            " 12 ",
            "1_000",
            "1.5",
            "1e3",
            "-1",
            "300000000000",
            "-6.77680406097408e+16",
            // A decimal digit of any script, and whitespace past ASCII.
            "\u{661}\u{667}\u{660}\u{660}\u{660}\u{660}\u{660}\u{660}\u{660}\u{660}",
            "\u{ff11}\u{ff12}",
            "\u{661}.\u{665}",
            "\u{a0}12\u{3000}",
            "\x0b12\x0c",
        ] {
            assert_eq!(import(readable), None, "{readable:?}");
        }
        // `float()` reads any number of digits, past `int()`'s limit.
        assert_eq!(import(&format!("{}1", "0".repeat(4300))), None);

        let config =
            |epoch: &str| source_date_epoch_config_crash(epoch).map(|crash| crash.report());
        let raised = |exception: &str| {
            Some(format!(
                "\nExtension error (sphinx.config)!\n\n    sphinx.errors.ExtensionError: Handler \
                 <function correct_copyright_year at 0x...> for event 'config-inited' threw an \
                 exception (exception: {exception})\n\n\
                 Sphinx 9.1.0 crashes on this input; sphinx-ultra stops the build as it does.\n"
            ))
        };
        let int = |literal: &str| {
            raised(&format!(
                "invalid literal for int() with base 10: {literal}"
            ))
        };
        assert_eq!(config("1.5"), int("'1.5'"));
        assert_eq!(config("1e3"), int("'1e3'"));
        assert_eq!(config(" 1.5\n"), int("' 1.5\\n'"));
        // `int()` makes the text ASCII as `float()` does, and names the
        // text it was given.
        assert_eq!(config("\u{661}.\u{665}"), int("'\u{661}.\u{665}'"));
        assert_eq!(config("\u{661}e\u{663}"), int("'\u{661}e\u{663}'"));
        assert_eq!(config("\x1c12"), int("'\\x1c12'"));
        // ... cut to the first 200 characters of its `repr()` (`%.200R`).
        let long_fraction = format!("1.{}", "5".repeat(300));
        assert_eq!(
            config(&long_fraction),
            int(&format!("'1.{}", "5".repeat(197)))
        );
        let zeros = |count: usize| "0".repeat(count);
        assert_eq!(
            config(&format!("{}x", zeros(4301))),
            int(&format!("'{}", zeros(199)))
        );
        // `int()` reads no more than 4,300 digits
        // (`sys.get_int_max_str_digits()`), leading zeros and digits of any
        // script among them, the sign, underscores and whitespace not; it
        // checks the text first.
        let limit = |digits: usize| {
            raised(&format!(
                "Exceeds the limit (4300 digits) for integer string conversion: value has \
                 {digits} digits; use sys.set_int_max_str_digits() to increase the limit"
            ))
        };
        for (label, epoch, digits) in [
            ("zeros then 1", format!("{}1", zeros(4300)), 4301),
            ("zeros", zeros(4301), 4301),
            ("ARABIC-INDIC zeros", "\u{660}".repeat(4301), 4301),
            ("signed", format!("+{}", zeros(4301)), 4301),
            ("spaced", format!(" {}\n", zeros(4301)), 4301),
            ("grouped", format!("{}1", "0_".repeat(4300)), 4301),
            ("ones", "1".repeat(5000), 5000),
        ] {
            assert_eq!(config(&epoch), limit(digits), "{label}");
        }
        assert_eq!(config(&format!("{}1", zeros(4299))), None);
        for readable in [
            "0",
            " 12 ",
            "1_000",
            "-1",
            "+5",
            "007",
            "\u{661}\u{662}",
            "+\u{ff11}\u{ff12}",
            "\u{661}_\u{660}\u{660}\u{660}",
            "1_\u{660}",
            "\u{a0}12\u{3000}",
            "\x0b12\x0c",
        ] {
            assert_eq!(config(readable), None, "{readable:?}");
        }
        // `gmtime(int(value))` takes the exact int, whose year `struct tm`
        // may not hold where the import's `gmtime(float(value))` accepted
        // the value `float()` rounded: -67768040609740801 to
        // -67768040609740804 pass the import and raise here; the next value
        // past them crashes the import already (oracle: CPython 3.12.2,
        // S/t19b8a/gmtime_probe.{py,out}).
        assert_eq!(config("-67768040609740800"), None);
        for epoch in [
            "-67768040609740801",
            "-67768040609740804",
            "-67768040609740805",
        ] {
            assert_eq!(config(epoch), raised(EOVERFLOW), "{epoch}");
        }
        for epoch in ["-67768040609740801", "-67768040609740804"] {
            assert_eq!(import(epoch), None, "{epoch}");
        }
    }
}
