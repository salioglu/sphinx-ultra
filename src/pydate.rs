//! The dates Sphinx's own rules print: the local time, behind a clock a
//! test replaces, and the text `format_date` makes of a date.

use chrono::{DateTime, Datelike, FixedOffset, Local, NaiveDate, Timelike};

/// What tells the local time: Python's `datetime.now().astimezone()`.
pub(crate) trait Clock: Send + Sync {
    fn now(&self) -> DateTime<FixedOffset>;
}

/// The machine's clock and time zone. Nothing else in this crate reads the
/// local time.
pub(crate) struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> DateTime<FixedOffset> {
        Local::now().fixed_offset()
    }
}

/// A clock that stands still.
#[cfg(test)]
pub(crate) struct FixedClock(pub(crate) DateTime<FixedOffset>);

#[cfg(test)]
impl Clock for FixedClock {
    fn now(&self) -> DateTime<FixedOffset> {
        self.0
    }
}

/// babel rejecting a pattern `format_date` maps a strftime token to:
/// `ValueError: Invalid length for field: 'WW'` for `%U` and `%W`.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct BabelRejects;

/// Sphinx's `format_date(format, date=date, language='en')`
/// (`SP/sphinx/util/i18n.py:177-313`): `format` split on the strftime
/// tokens of `date_format_mappings`, in that table's order, each token
/// replaced by `date` formatted with the babel pattern it maps to, under
/// babel 2.18.0's `en` data, and every other piece kept as it is.
///
/// Only `en` is ported; another `language` formats as `en` (a documented
/// divergence, T19a). Two tokens map to the pattern `WW`, which babel
/// rejects, in every language: [`BabelRejects`] for the first of them.
pub(crate) fn format_date(
    format: &str,
    date: DateTime<FixedOffset>,
) -> Result<String, BabelRejects> {
    let mut formatted = String::new();
    let mut rest = format;
    while let Some(first) = rest.chars().next() {
        let token = DATE_TOKENS
            .iter()
            .find(|(token, _)| rest.starts_with(*token));
        match token {
            Some(&(token, field)) => {
                formatted.push_str(&babel_en(field, date).ok_or(BabelRejects)?);
                rest = &rest[token.len()..];
            }
            None => {
                formatted.push(first);
                rest = &rest[first.len_utf8()..];
            }
        }
    }
    Ok(formatted)
}

/// What one strftime token of `date_format_mappings` formats in `en`.
#[derive(Debug, Clone, Copy)]
enum DateField {
    WeekdayShort,
    WeekdayLong,
    MonthShort,
    MonthLong,
    /// babel's `medium` datetime, date and time.
    MediumDateTime,
    MediumDate,
    MediumTime,
    /// A number, zero-padded to the width.
    Day(usize),
    Hour24(usize),
    Hour12(usize),
    DayOfYear(usize),
    Month(usize),
    Minute(usize),
    Second(usize),
    Period,
    /// `e`, the local day of the week.
    LocalWeekday,
    /// `W`, the week of the month.
    WeekOfMonth,
    /// `WW`, which babel rejects.
    Rejected,
    /// `YY`, the week-based year's last two digits.
    WeekYear,
    Year,
    ZoneName,
    ZoneOffset,
    Percent,
}

/// `date_format_mappings` (`SP/sphinx/util/i18n.py:177-219`), in its order,
/// which is the order the split's alternation tries them in.
const DATE_TOKENS: [(&str, DateField); 31] = [
    ("%a", DateField::WeekdayShort),
    ("%A", DateField::WeekdayLong),
    ("%b", DateField::MonthShort),
    ("%B", DateField::MonthLong),
    ("%c", DateField::MediumDateTime),
    ("%-d", DateField::Day(1)),
    ("%d", DateField::Day(2)),
    ("%-H", DateField::Hour24(1)),
    ("%H", DateField::Hour24(2)),
    ("%-I", DateField::Hour12(1)),
    ("%I", DateField::Hour12(2)),
    ("%-j", DateField::DayOfYear(1)),
    ("%j", DateField::DayOfYear(3)),
    ("%-m", DateField::Month(1)),
    ("%m", DateField::Month(2)),
    ("%-M", DateField::Minute(1)),
    ("%M", DateField::Minute(2)),
    ("%p", DateField::Period),
    ("%-S", DateField::Second(1)),
    ("%S", DateField::Second(2)),
    ("%U", DateField::Rejected),
    ("%w", DateField::LocalWeekday),
    ("%-W", DateField::WeekOfMonth),
    ("%W", DateField::Rejected),
    ("%x", DateField::MediumDate),
    ("%X", DateField::MediumTime),
    ("%y", DateField::WeekYear),
    ("%Y", DateField::Year),
    ("%Z", DateField::ZoneName),
    ("%z", DateField::ZoneOffset),
    ("%%", DateField::Percent),
];

/// babel's `en` weekday names, Monday first (`get_day_names`, format
/// context).
const WEEKDAYS: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];

/// babel's `en` month names (`get_month_names`, format context).
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// `field` of `date` as babel's `DateTimeFormat` formats it under `en`
/// (`SP/babel/dates.py`): names from `WEEKDAYS` and `MONTHS`, whose
/// abbreviations are their first three letters, numbers zero-padded to
/// the pattern's width (`'%0*d'`), the medium formats `MMM d, y`,
/// `h:mm:ss a` and `{1}, {0}` with a narrow no-break space before the
/// period. Every field is one of the date's own wall clock. A zone's name
/// is `UTC` without an offset and its offset otherwise: a date does not
/// hold the name. babel prints another text for a zero offset the host does
/// not name `UTC` (`GMT` for `GMT`, `+0000` for `WET` or `+00`) and the name
/// for `EST`, `MST` and `HST` (a documented divergence).
/// `None` for a pattern babel rejects.
fn babel_en(field: DateField, date: DateTime<FixedOffset>) -> Option<String> {
    let weekday = date.weekday().num_days_from_monday() as usize;
    let month = date.month0() as usize;
    let hour12 = match date.hour() % 12 {
        0 => 12,
        hour => hour,
    };
    let medium_date = format!("{} {}, {}", &MONTHS[month][..3], date.day(), date.year());
    let medium_time = format!(
        "{hour12}:{:02}:{:02}\u{202f}{}",
        date.minute(),
        date.second(),
        period(date)
    );
    Some(match field {
        DateField::WeekdayShort => WEEKDAYS[weekday][..3].to_string(),
        DateField::WeekdayLong => WEEKDAYS[weekday].to_string(),
        DateField::MonthShort => MONTHS[month][..3].to_string(),
        DateField::MonthLong => MONTHS[month].to_string(),
        DateField::MediumDateTime => format!("{medium_date}, {medium_time}"),
        DateField::MediumDate => medium_date,
        DateField::MediumTime => medium_time,
        DateField::Day(width) => format!("{:0width$}", date.day()),
        DateField::Hour24(width) => format!("{:0width$}", date.hour()),
        DateField::Hour12(width) => format!("{hour12:0width$}"),
        DateField::DayOfYear(width) => format!("{:0width$}", date.ordinal()),
        DateField::Month(width) => format!("{:0width$}", date.month()),
        DateField::Minute(width) => format!("{:0width$}", date.minute()),
        DateField::Second(width) => format!("{:0width$}", date.second()),
        DateField::Period => period(date).to_string(),
        // `value % 7 + 1` with `en`'s first week day, Monday.
        DateField::LocalWeekday => (weekday + 1).to_string(),
        DateField::WeekOfMonth => week_number(date.day(), weekday).to_string(),
        DateField::Rejected => return None,
        DateField::WeekYear => {
            let year = week_based_year(date);
            let digits = format!("{year:02}");
            digits[digits.len() - 2..].to_string()
        }
        DateField::Year => format!("{:04}", date.year()),
        DateField::ZoneName if date.offset().local_minus_utc() == 0 => "UTC".to_string(),
        DateField::ZoneName | DateField::ZoneOffset => gmt_offset(date),
        DateField::Percent => "%".to_string(),
    })
}

/// babel's `get_timezone_gmt(date, 'short')` (`SP/babel/dates.py:418-473`):
/// `divmod` rounds the hours down, so half an hour west is `-0130`.
fn gmt_offset(date: DateTime<FixedOffset>) -> String {
    let seconds = date.offset().local_minus_utc();
    let (hours, rest) = (seconds.div_euclid(3600), seconds.rem_euclid(3600));
    format!("{hours:+03}{:02}", rest / 60)
}

/// babel's `a`: `en`'s `AM` or `PM`.
fn period(date: DateTime<FixedOffset>) -> &'static str {
    if date.hour() >= 12 {
        "PM"
    } else {
        "AM"
    }
}

/// babel's `DateTimeFormat.get_week_number(day_of_period, day_of_week)`
/// under `en`, whose weeks start on Monday (`first_week_day = 0`) and
/// whose first week needs one day (`min_week_days = 1`): the week of the
/// period, a month or a year, holding its day `day_of_period` (1-based),
/// a `day_of_week` (Monday 0).
fn week_number(day_of_period: u32, day_of_week: usize) -> i64 {
    let day_of_period = i64::from(day_of_period);
    let first_day = (day_of_week as i64 - day_of_period + 1).rem_euclid(7);
    // `7 - first_day >= min_week_days` always holds with one day.
    (day_of_period + first_day - 1).div_euclid(7) + 1
}

/// babel's `format_year` for `Y` (`SP/babel/dates.py:1517-1528`): the
/// calendar year, less one for a day of early January in the previous
/// year's last week, plus one for a day of late December in the next
/// year's first week (`get_week_of_year`).
fn week_based_year(date: DateTime<FixedOffset>) -> i32 {
    let weekday = date.weekday().num_days_from_monday() as usize;
    let year = date.year();
    // `get_week_of_year`.
    let mut week = week_number(date.ordinal(), weekday);
    if week == 0 {
        let last = NaiveDate::from_ymd_opt(year - 1, 12, 31);
        if let Some(last) = last {
            week = week_number(
                last.ordinal(),
                last.weekday().num_days_from_monday() as usize,
            );
        }
    } else if week > 52 {
        let next = NaiveDate::from_ymd_opt(year + 1, 1, 1);
        if let Some(next) = next {
            let next_weekday = next.weekday().num_days_from_monday() as i64;
            if week_number(1, next_weekday as usize) == 1
                && 32 - next_weekday.rem_euclid(7) <= i64::from(date.day())
            {
                week = 1;
            }
        }
    }
    if date.month() == 1 && date.day() < 7 && week >= 52 {
        year - 1
    } else if date.month() == 12 && date.day() > 25 && week <= 2 {
        year + 1
    } else {
        year
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_clock_returns_its_date() {
        let date = DateTime::parse_from_rfc3339("2030-06-15T12:00:00+02:00").unwrap();
        let now = FixedClock(date).now();
        assert_eq!(now, date);
        assert_eq!(now.offset(), date.offset());
    }

    /// The wiring alone: the clock has the machine's time zone.
    #[test]
    fn system_clock_is_local_time() {
        assert_eq!(SystemClock.now().offset(), Local::now().offset());
    }

    /// The `en` port of Sphinx's `format_date` (`SP/sphinx/util/i18n.py:177-313`):
    /// each strftime token maps to a babel pattern, formatted with babel's
    /// `en` data (weeks start on Monday, the first week has one day), and
    /// everything else stays as it is.
    //
    // oracle (Sphinx 9.1.0, babel 2.18.0):
    //   `format_date(fmt, date=d, language='en')` for each `d` and `fmt`.
    #[test]
    fn format_date_ports_babel_en() {
        let at = |y, m, d, h, min, s| {
            NaiveDate::from_ymd_opt(y, m, d)
                .and_then(|date| date.and_hms_opt(h, min, s))
                .expect("a valid date")
                .and_utc()
                .fixed_offset()
        };
        let sunday = at(2026, 1, 4, 15, 7, 9);
        // `%U` and `%W` map to `WW`, which babel rejects, wherever they
        // stand in the format.
        for format in ["%U", "%W", "%Y week %W", "%W %U"] {
            assert_eq!(
                super::format_date(format, sunday),
                Err(BabelRejects),
                "{format:?}"
            );
        }
        let format_date = |format: &str, date| {
            super::format_date(format, date).expect("babel formats every other token")
        };
        for (format, formatted) in [
            ("%a", "Sun"),
            ("%A", "Sunday"),
            ("%b", "Jan"),
            ("%B", "January"),
            ("%c", "Jan 4, 2026, 3:07:09\u{202f}PM"),
            ("%-d", "4"),
            ("%d", "04"),
            ("%-H", "15"),
            ("%H", "15"),
            ("%-I", "3"),
            ("%I", "03"),
            ("%-j", "4"),
            ("%j", "004"),
            ("%-m", "1"),
            ("%m", "01"),
            ("%-M", "7"),
            ("%M", "07"),
            ("%p", "PM"),
            ("%-S", "9"),
            ("%S", "09"),
            ("%w", "7"),
            ("%-W", "1"),
            ("%x", "Jan 4, 2026"),
            ("%X", "3:07:09\u{202f}PM"),
            ("%y", "26"),
            ("%Y", "2026"),
            ("%Z", "UTC"),
            ("%z", "+0000"),
            ("%%", "%"),
            ("%e", "%e"),
            ("%b %d, %Y", "Jan 04, 2026"),
            ("%%a", "%a"),
            ("%-", "%-"),
            ("%", "%"),
            ("x%", "x%"),
            ("%B %-d, %Y", "January 4, 2026"),
            ("Built %A", "Built Sunday"),
        ] {
            assert_eq!(format_date(format, sunday), formatted, "{format:?}");
        }
        // `%w`: Monday 1 to Sunday 7, across a week.
        let weekdays: Vec<String> = (4..=11)
            .map(|day| format_date("%a %w", at(2026, 1, day, 0, 0, 0)))
            .collect();
        assert_eq!(
            weekdays,
            ["Sun 7", "Mon 1", "Tue 2", "Wed 3", "Thu 4", "Fri 5", "Sat 6", "Sun 7"]
        );
        // `%-W`, the week of the month, weeks starting on Monday.
        let weeks: Vec<String> = (1..=31)
            .map(|day| format_date("%-W", at(2026, 3, day, 0, 0, 0)))
            .collect();
        let expected = "1 2 2 2 2 2 2 2 3 3 3 3 3 3 3 4 4 4 4 4 4 4 5 5 5 5 5 5 5 6 6";
        assert_eq!(weeks.join(" "), expected);
        // `%y` is the week-based year's last two digits; `%-j`, `%j` the
        // day of the year.
        for ((y, m, d), formatted) in [
            ((2020, 12, 26), "20 2020 361 361 Sat"),
            ((2020, 12, 31), "21 2020 366 366 Thu"),
            ((2021, 1, 1), "21 2021 1 001 Fri"),
            ((2021, 1, 4), "21 2021 4 004 Mon"),
            ((2024, 12, 30), "25 2024 365 365 Mon"),
            ((2016, 1, 1), "16 2016 1 001 Fri"),
            ((2026, 12, 31), "27 2026 365 365 Thu"),
            ((2032, 12, 26), "32 2032 361 361 Sun"),
            ((2032, 12, 31), "33 2032 366 366 Fri"),
            ((2033, 1, 1), "33 2033 1 001 Sat"),
        ] {
            assert_eq!(
                format_date("%y %Y %-j %j %a", at(y, m, d, 0, 0, 0)),
                formatted,
                "{y}-{m}-{d}"
            );
        }
        // The 12-hour clock and the period, around midnight and noon.
        for (hour, formatted) in [
            (
                0,
                "Nov 23, 2026, 12:05:06\u{202f}AM|Nov 23, 2026|12:05:06\u{202f}AM|AM|12|12|00|0",
            ),
            (
                1,
                "Nov 23, 2026, 1:05:06\u{202f}AM|Nov 23, 2026|1:05:06\u{202f}AM|AM|01|1|01|1",
            ),
            (
                12,
                "Nov 23, 2026, 12:05:06\u{202f}PM|Nov 23, 2026|12:05:06\u{202f}PM|PM|12|12|12|12",
            ),
            (
                13,
                "Nov 23, 2026, 1:05:06\u{202f}PM|Nov 23, 2026|1:05:06\u{202f}PM|PM|01|1|13|13",
            ),
            (
                23,
                "Nov 23, 2026, 11:05:06\u{202f}PM|Nov 23, 2026|11:05:06\u{202f}PM|PM|11|11|23|23",
            ),
        ] {
            assert_eq!(
                format_date("%c|%x|%X|%p|%I|%-I|%H|%-H", at(2026, 11, 23, hour, 5, 6)),
                formatted,
                "{hour}h"
            );
        }
        let months: Vec<String> = (1..=12)
            .map(|month| format_date("%b %B", at(2026, month, 1, 0, 0, 0)))
            .collect();
        assert_eq!(
            months,
            [
                "Jan January",
                "Feb February",
                "Mar March",
                "Apr April",
                "May May",
                "Jun June",
                "Jul July",
                "Aug August",
                "Sep September",
                "Oct October",
                "Nov November",
                "Dec December"
            ]
        );
        // Year 5: `%Y` pads to four digits, the medium formats' `y` does not.
        assert_eq!(
            format_date("%Y-%m-%d|%c", at(5, 1, 1, 0, 0, 0)),
            "0005-01-01|Jan 1, 5, 12:00:00\u{202f}AM"
        );
    }

    /// Every field reads the date's own wall clock; an offset prints as
    /// babel's short GMT form does, its hours rounded down.
    //
    // oracle (Sphinx 9.1.0, babel 2.18.0): the instant 1700000000 in zones
    // of a fixed offset, `S5b/plan5b1/probes/ws_localtime_probe{,2}.out`.
    #[test]
    fn format_date_takes_a_local_date() {
        let at = |offset: i32| {
            DateTime::from_timestamp(1_700_000_000, 0)
                .unwrap()
                .with_timezone(&FixedOffset::east_opt(offset).unwrap())
        };
        for (offset, format, expected) in [
            (0, "%Y-%m-%d %H:%M %Z %z", "2023-11-14 22:13 UTC +0000"),
            (
                9 * 3600,
                "%Y-%m-%d %H:%M %Z %z",
                "2023-11-15 07:13 +0900 +0900",
            ),
            (
                9 * 3600,
                "%c|%x|%X|%p|%a|%j",
                "Nov 15, 2023, 7:13:20\u{202f}AM|Nov 15, 2023|7:13:20\u{202f}AM|AM|Wed|319",
            ),
            (-5 * 3600, "%H:%M %Z %z", "17:13 -0500 -0500"),
            (5 * 3600 + 45 * 60, "%H:%M %z", "03:58 +0545"),
            (-(3 * 3600 + 30 * 60), "%H:%M %Z %z", "18:43 -0430 -0430"),
            (53 * 60 + 28, "%z", "+0053"),
            (14 * 3600, "%Z", "+1400"),
        ] {
            assert_eq!(
                format_date(format, at(offset)),
                Ok(expected.to_string()),
                "{offset} {format}"
            );
        }
    }
}
