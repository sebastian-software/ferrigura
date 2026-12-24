//! The time formats of d3-time-format 4.1.0 in UTC with the default (en-US) locale: the directives
//! that `axisFormat` takes (`d3-time-format/src/locale.js`, `utcFormats`, `newFormat`).
//!
//! The reference formats in local time; in the port's UTC zone the local getters are the UTC
//! getters, so the UTC table gives the same text.

use std::fmt::Write as _;

use super::time::{Base, DAY, civil_from_days, ms_of_day, year_of};

const DAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];
const SHORT_DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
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
const SHORT_MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
/// The en-US `dateTime`, `date` and `time` specifiers.
const DATE_TIME: &str = "%x, %X";
const DATE: &str = "%-m/%-d/%Y";
const TIME: &str = "%-I:%M:%S %p";

/// `timeFormat(specifier)` in UTC: the text of a time in the specifier's directives.
pub(crate) fn utc_format(specifier: &str, time: f64) -> String {
    let mut out = String::with_capacity(specifier.len() + 8);
    write_format(&mut out, specifier, time, &Fields::of(time));
    out
}

fn write_format(out: &mut String, specifier: &str, time: f64, fields: &Fields) {
    let mut rest = specifier;
    while let Some(at) = rest.find('%') {
        out.push_str(&rest[..at]);
        let mut chars = rest[at + 1..].chars();
        // A lone `%` at the end: the reference writes nothing for it.
        let Some(first) = chars.next() else {
            return;
        };
        // The padding modifier: `-` pads with nothing, `_` with spaces, `0` with zeros.
        let fill = match first {
            '-' => Some(None),
            '_' => Some(Some(' ')),
            '0' => Some(Some('0')),
            _ => None,
        };
        let directive = if fill.is_some() {
            chars.next()
        } else {
            Some(first)
        };
        let Some(directive) = directive else {
            return;
        };
        // `e` pads with spaces by default, every other directive with zeros.
        let fill = fill.unwrap_or(Some(if directive == 'e' { ' ' } else { '0' }));
        write_directive(out, directive, time, fields, fill);
        rest = chars.as_str();
    }
    out.push_str(rest);
}

/// Appends the text of one directive. An unknown directive writes its letter: the `%` is dropped
/// (`newFormat`).
fn write_directive(out: &mut String, directive: char, time: f64, f: &Fields, fill: Option<char>) {
    match directive {
        'a' => out.push_str(SHORT_DAYS[f.weekday]),
        'A' => out.push_str(DAYS[f.weekday]),
        'b' => out.push_str(SHORT_MONTHS[f.month]),
        'B' => out.push_str(MONTHS[f.month]),
        'c' => write_format(out, DATE_TIME, time, f),
        'd' | 'e' => pad(out, f.day, fill, 2),
        'f' => {
            pad(out, f.millisecond, fill, 3);
            out.push_str("000");
        }
        'g' => pad(out, iso_year(time) % 100, fill, 2),
        'G' => pad(out, iso_year(time) % 10_000, fill, 4),
        'H' => pad(out, f.hour, fill, 2),
        'I' => {
            let hour12 = f.hour % 12;
            pad(out, if hour12 == 0 { 12 } else { hour12 }, fill, 2);
        }
        'j' => pad(
            out,
            1 + Base::Day.count(Base::Year.floor(time), time) as i64,
            fill,
            3,
        ),
        'L' => pad(out, f.millisecond, fill, 3),
        'm' => pad(out, f.month as i64 + 1, fill, 2),
        'M' => pad(out, f.minute, fill, 2),
        'p' => out.push_str(if f.hour >= 12 { "PM" } else { "AM" }),
        'q' => pad(out, 1 + f.month as i64 / 3, None, 0),
        'Q' => {
            let _ = write!(out, "{time}");
        }
        's' => {
            let _ = write!(out, "{}", (time / 1_000.0).floor());
        }
        'S' => pad(out, f.second, fill, 2),
        'u' => pad(
            out,
            if f.weekday == 0 { 7 } else { f.weekday as i64 },
            None,
            0,
        ),
        'U' => pad(
            out,
            Base::Week(0).count(Base::Year.floor(time) - 1.0, time) as i64,
            fill,
            2,
        ),
        'V' => pad(out, iso_week(time), fill, 2),
        'w' => pad(out, f.weekday as i64, None, 0),
        'W' => pad(
            out,
            Base::Week(1).count(Base::Year.floor(time) - 1.0, time) as i64,
            fill,
            2,
        ),
        'x' => write_format(out, DATE, time, f),
        'X' => write_format(out, TIME, time, f),
        'y' => pad(out, f.year % 100, fill, 2),
        'Y' => pad(out, f.year % 10_000, fill, 4),
        'Z' => out.push_str("+0000"),
        other => out.push(other),
    }
}

/// The fields of a time that the directives read.
struct Fields {
    year: i64,
    month: usize,
    day: i64,
    weekday: usize,
    hour: i64,
    minute: i64,
    second: i64,
    millisecond: i64,
}

impl Fields {
    fn of(time: f64) -> Self {
        let days = (time / DAY).floor() as i64;
        let (year, month, day) = civil_from_days(days);
        let ms = ms_of_day(time) as i64;
        Self {
            year,
            month: month as usize,
            day,
            weekday: (days + 4).rem_euclid(7) as usize,
            hour: ms / 3_600_000,
            minute: ms / 60_000 % 60,
            second: ms / 1_000 % 60,
            millisecond: ms % 1_000,
        }
    }
}

/// `pad(value, fill, width)` of d3-time-format: the number with its sign, filled to `width`
/// digits with `fill` (nothing for the `-` modifier).
fn pad(out: &mut String, value: i64, fill: Option<char>, width: usize) {
    if value < 0 {
        out.push('-');
    }
    let digits = value.unsigned_abs();
    if let Some(fill) = fill {
        let length = digits.checked_ilog10().unwrap_or(0) as usize + 1;
        out.extend(std::iter::repeat_n(fill, width.saturating_sub(length)));
    }
    let _ = write!(out, "{digits}");
}

/// `dISO(d)`: the Thursday of the ISO week of a time (the week's Thursday, or the next Thursday for a
/// week that starts after it).
fn iso_thursday(time: f64) -> f64 {
    let weekday = Fields::of(time).weekday;
    if weekday >= 4 || weekday == 0 {
        Base::Week(4).floor(time)
    } else {
        Base::Week(4).ceil(time)
    }
}

/// `formatUTCYearISO`'s and `formatUTCFullYearISO`'s year: the year of the ISO week's Thursday.
fn iso_year(time: f64) -> i64 {
    year_of(iso_thursday(time))
}

/// `formatUTCWeekNumberISO`: the ISO week number of a time.
fn iso_week(time: f64) -> i64 {
    let thursday = iso_thursday(time);
    let year_start = Base::Year.floor(thursday);
    let starts_on_thursday = i64::from(Fields::of(year_start).weekday == 4);
    Base::Week(4).count(year_start, thursday) as i64 + starts_on_thursday
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2014-01-06T14:05:09.007Z, a Monday: 2014-01-01 plus five days and 14:05:09.007.
    const SAMPLE: f64 = 1_389_017_109_007.0;

    #[test]
    fn the_axis_directives_of_the_fixtures_format_a_time() {
        assert_eq!(utc_format("%Y-%m-%d", SAMPLE), "2014-01-06");
        assert_eq!(utc_format("%d/%m", SAMPLE), "06/01");
        assert_eq!(utc_format("%-d/%-m", SAMPLE), "6/1");
        assert_eq!(utc_format("%H:%M:%S.%L", SAMPLE), "14:05:09.007");
        assert_eq!(utc_format("%I %p", SAMPLE), "02 PM");
        assert_eq!(utc_format("%s", SAMPLE), "1389017109");
        assert_eq!(utc_format("%Hh%M", SAMPLE), "14h05");
    }

    #[test]
    fn a_literal_space_and_an_unknown_directive_are_written_as_they_are() {
        assert_eq!(utc_format(" %d", SAMPLE), " 06");
        assert_eq!(utc_format("%k", SAMPLE), "k");
    }

    #[test]
    fn the_week_and_day_of_year_directives_count_from_the_year_start() {
        // 2014-01-06 is day 6 of 2014 and in ISO week 2 (week 1 starts on Monday 2013-12-30).
        assert_eq!(utc_format("%j", SAMPLE), "006");
        assert_eq!(utc_format("%V", SAMPLE), "02");
        assert_eq!(utc_format("%u %w", SAMPLE), "1 1");
    }

    #[test]
    fn a_year_is_padded_to_four_digits() {
        assert_eq!(utc_format("%Y", 0.0), "1970");
        assert_eq!(utc_format("%y", 0.0), "70");
    }
}
