//! Timestamp parsing and formatting shared across the crate, on top of `jiff`.
//!
//! Fireup moved from `chrono` to `jiff` when chrono was declared unmaintained
//! (RUSTSEC-2026-0543). Three things here exist to keep that move invisible in
//! the data Fireup reads and writes:
//!
//! - Instants are worked out on a civil (UTC wall-clock) [`DateTime`], not a
//!   [`Timestamp`]. jiff keeps `Timestamp` far enough inside years ±9999 that
//!   every offset still lands on a valid civil date, so its maximum is
//!   `9999-12-30T22:00:00.999999999Z`. Firestore's own maximum is a day later,
//!   and `9999-12-31T23:59:59Z` is a common "never" sentinel in real exports;
//!   the civil type reaches it.
//! - [`parse_rfc3339`] accepts exactly RFC 3339's `date-time` production.
//!   jiff's own parser takes the wider Temporal/ISO 8601 grammar (basic
//!   format, minutes-only times, bracketed annotations), and the schema
//!   analyzer and type mapper classify a string column as `timestamp` only
//!   when every value is one, so widening the parse would widen that guess.
//! - [`format_rfc3339`] spells an instant the way the importer always has — a
//!   numeric `+00:00` offset and 0, 3, 6 or 9 fractional digits — so rows
//!   imported before and after the move compare equal.

use jiff::civil::DateTime;
use jiff::fmt::temporal::{DateTimePrinter, Pieces};
use jiff::tz::Offset;
use jiff::{SignedDuration, Timestamp};

const NANOS_PER_SECOND: i128 = 1_000_000_000;
const UNIX_EPOCH: DateTime = DateTime::constant(1970, 1, 1, 0, 0, 0, 0);

/// Parse an RFC 3339 `date-time` into its wall-clock reading and offset.
///
/// The grammar is RFC 3339 §5.6: `YYYY-MM-DD`, a `T`/`t`/space separator,
/// `HH:MM:SS`, an optional fraction of 1–9 digits, then `Z`/`z` or `±HH:MM`.
pub fn parse_rfc3339(text: &str) -> Option<(DateTime, Offset)> {
    if !is_rfc3339_shape(text.as_bytes()) {
        return None;
    }
    let pieces = Pieces::parse(text).ok()?;
    let offset = pieces.to_numeric_offset()?;
    Some((pieces.date().to_datetime(pieces.time()?), offset))
}

/// Whether `text` is an RFC 3339 `date-time`; see [`parse_rfc3339`].
pub fn is_rfc3339(text: &str) -> bool {
    parse_rfc3339(text).is_some()
}

/// An RFC 3339 `date-time` as a `google.protobuf.Timestamp`.
pub fn parse_rfc3339_proto(text: &str) -> Option<prost_types::Timestamp> {
    let (datetime, offset) = parse_rfc3339(text)?;
    let local = datetime.duration_since(UNIX_EPOCH).as_nanos();
    Some(proto_from_nanos(
        local - i128::from(offset.seconds()) * NANOS_PER_SECOND,
    ))
}

/// An RFC 3339 `date-time` as a [`Timestamp`], for the metadata fields typed
/// as one. `None` past [`Timestamp::MAX`] as well as for text that does not
/// parse.
pub fn parse_rfc3339_timestamp(text: &str) -> Option<Timestamp> {
    let (datetime, offset) = parse_rfc3339(text)?;
    offset.to_timestamp(datetime).ok()
}

/// RFC 3339 with as many fractional digits as the reading needs in steps of
/// three (none, milli, micro, nano) and a numeric offset even for UTC:
/// `2023-11-14T22:13:20+00:00`, `1969-12-31T23:59:58.500+00:00`.
pub fn format_rfc3339(datetime: DateTime, offset: Offset) -> String {
    let nanos = datetime.subsec_nanosecond();
    let precision = if nanos == 0 {
        0
    } else if nanos % 1_000_000 == 0 {
        3
    } else if nanos % 1_000 == 0 {
        6
    } else {
        9
    };
    let text = DateTimePrinter::new()
        .precision(Some(precision))
        .datetime_to_string(&datetime);
    // RFC 3339 offsets are whole minutes, and every offset here came from one.
    let sign = if offset.seconds() < 0 { '-' } else { '+' };
    let minutes = offset.seconds().unsigned_abs() / 60;
    format!("{text}{sign}{:02}:{:02}", minutes / 60, minutes % 60)
}

/// The UTC reading `seconds` and `nanos` after the Unix epoch, as
/// `google.protobuf.Timestamp` counts them: `nanos` is always forward in
/// time, so `-1.5s` is `seconds = -2, nanos = 500_000_000`.
///
/// `None` outside years -9999..=9999.
pub fn utc_from_unix(seconds: i64, nanos: u32) -> Option<DateTime> {
    let since_epoch = SignedDuration::new(seconds, 0)
        .checked_add(SignedDuration::from_nanos(i64::from(nanos)))?;
    UNIX_EPOCH.checked_add(since_epoch).ok()
}

/// [`format_rfc3339`] in UTC for an instant given as Unix `seconds` and
/// `nanos`; `None` when [`utc_from_unix`] is.
pub fn rfc3339_from_unix(seconds: i64, nanos: u32) -> Option<String> {
    utc_from_unix(seconds, nanos).map(|datetime| format_rfc3339(datetime, Offset::UTC))
}

/// `timestamp` as a `google.protobuf.Timestamp`, with the non-negative
/// `nanos` that type requires.
pub fn to_proto(timestamp: Timestamp) -> prost_types::Timestamp {
    proto_from_nanos(timestamp.as_nanosecond())
}

/// Current wall-clock time as a `google.protobuf.Timestamp`.
pub fn now_proto() -> prost_types::Timestamp {
    to_proto(Timestamp::now())
}

fn proto_from_nanos(nanos: i128) -> prost_types::Timestamp {
    prost_types::Timestamp {
        seconds: nanos.div_euclid(NANOS_PER_SECOND) as i64,
        nanos: nanos.rem_euclid(NANOS_PER_SECOND) as i32,
    }
}

fn is_rfc3339_shape(text: &[u8]) -> bool {
    const DATE_TIME: &[u8] = b"dddd-dd-ddTdd:dd:dd";
    if text.len() < DATE_TIME.len() {
        return false;
    }
    let (date_time, mut rest) = text.split_at(DATE_TIME.len());
    let fields_match = date_time
        .iter()
        .zip(DATE_TIME)
        .all(|(&byte, &expected)| match expected {
            b'd' => byte.is_ascii_digit(),
            b'T' => matches!(byte, b'T' | b't' | b' '),
            _ => byte == expected,
        });
    if !fields_match {
        return false;
    }

    if let Some(fraction) = rest.strip_prefix(b".") {
        let digits = fraction
            .iter()
            .take_while(|byte| byte.is_ascii_digit())
            .count();
        if !(1..=9).contains(&digits) {
            return false;
        }
        rest = &fraction[digits..];
    }

    match rest {
        [b'Z' | b'z'] => true,
        [b'+' | b'-', h1, h2, b':', m1, m2] => {
            [h1, h2, m1, m2].iter().all(|byte| byte.is_ascii_digit())
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proto(seconds: i64, nanos: i32) -> prost_types::Timestamp {
        prost_types::Timestamp { seconds, nanos }
    }

    #[test]
    fn rfc3339_is_accepted_with_any_offset_and_fraction() {
        for (text, expected) in [
            ("2023-11-14T22:13:20Z", proto(1_700_000_000, 0)),
            ("2023-11-14t22:13:20z", proto(1_700_000_000, 0)),
            ("2023-11-14 22:13:20+00:00", proto(1_700_000_000, 0)),
            (
                "2023-11-15T07:13:20.5+09:00",
                proto(1_700_000_000, 500_000_000),
            ),
            ("1969-12-31T23:59:58.500-00:00", proto(-2, 500_000_000)),
            (
                "2023-11-14T22:13:20.123456789Z",
                proto(1_700_000_000, 123_456_789),
            ),
        ] {
            assert_eq!(parse_rfc3339_proto(text), Some(expected), "{text}");
        }
    }

    #[test]
    fn firestores_whole_range_parses_and_formats_including_the_day_jiff_timestamp_lacks() {
        for (text, expected) in [
            ("0001-01-01T00:00:00Z", proto(-62_135_596_800, 0)),
            (
                "9999-12-31T23:59:59.999999999Z",
                proto(253_402_300_799, 999_999_999),
            ),
        ] {
            assert_eq!(parse_rfc3339_proto(text), Some(expected), "{text}");
            assert!(
                rfc3339_from_unix(expected.seconds, expected.nanos as u32).is_some(),
                "{text} formats"
            );
        }
        assert!(parse_rfc3339_timestamp("9999-12-31T23:59:59Z").is_none());
    }

    #[test]
    fn what_rfc_3339_does_not_allow_is_refused_even_where_jiff_would_parse_it() {
        for text in [
            "2023-11-14",
            "2023-11-14T22:13Z",
            "20231114T221320Z",
            "2023-11-14T22:13:20",
            "2023-11-14T22:13:20+09",
            "2023-11-14T22:13:20+0900",
            "2023-11-14T22:13:20Z[UTC]",
            "2023-11-14T22:13:20,5Z",
            "2023-11-14T22:13:20.Z",
            "2023-11-14T22:13:20.1234567890Z",
            "+002023-11-14T22:13:20Z",
            "2023-13-14T22:13:20Z",
            "2023-02-30T22:13:20Z",
            "",
        ] {
            assert!(!is_rfc3339(text), "{text:?} must not parse");
        }
    }

    #[test]
    fn formatting_keeps_the_numeric_offset_and_groups_fraction_digits_by_three() {
        for (seconds, nanos, expected) in [
            (1_700_000_000, 0, "2023-11-14T22:13:20+00:00"),
            (1_700_000_000, 500_000_000, "2023-11-14T22:13:20.500+00:00"),
            (
                1_700_000_000,
                589_793_000,
                "2023-11-14T22:13:20.589793+00:00",
            ),
            (1_700_000_000, 1, "2023-11-14T22:13:20.000000001+00:00"),
            (-2, 500_000_000, "1969-12-31T23:59:58.500+00:00"),
        ] {
            assert_eq!(rfc3339_from_unix(seconds, nanos).as_deref(), Some(expected));
        }

        let (datetime, offset) = parse_rfc3339("2023-11-15T07:13:20+09:00").expect("valid");
        assert_eq!(
            format_rfc3339(datetime, offset),
            "2023-11-15T07:13:20+09:00"
        );
    }

    #[test]
    fn proto_conversion_keeps_nanos_non_negative_before_the_epoch() {
        let timestamp = Timestamp::from_nanosecond(-1_500_000_000).expect("in range");
        assert_eq!(to_proto(timestamp), proto(-2, 500_000_000));
    }

    #[test]
    fn an_instant_past_year_9999_is_none_rather_than_clamped() {
        assert!(utc_from_unix(253_402_300_800, 0).is_none());
        assert!(rfc3339_from_unix(300_000_000_000, 0).is_none());
    }
}
