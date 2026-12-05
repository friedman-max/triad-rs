//! Formatting for people: money, dates and times (UTC, the demo's only zone), counts.

pub use pawtrace::shared::money;

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// (year, month 1-12, day) for days since 1970-01-01.
fn civil(days: i64) -> (i64, usize, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, usize::try_from(m).unwrap_or(1), d)
}

/// "Dec 5".
#[must_use]
pub fn day(ms: i64) -> String {
    let (_, m, d) = civil(ms.div_euclid(86_400_000));
    format!("{} {d}", MONTHS[m - 1])
}

/// "Dec 5, 2026".
#[must_use]
pub fn date(ms: i64) -> String {
    let (y, m, d) = civil(ms.div_euclid(86_400_000));
    format!("{} {d}, {y}", MONTHS[m - 1])
}

/// "2026-12-05", as date inputs and follow-ups write days.
#[must_use]
pub fn iso_date(ms: i64) -> String {
    let (y, m, d) = civil(ms.div_euclid(86_400_000));
    format!("{y:04}-{m:02}-{d:02}")
}

/// "14:05".
#[must_use]
pub fn time(ms: i64) -> String {
    let secs = ms.div_euclid(1_000).rem_euclid(86_400);
    format!("{:02}:{:02}", secs / 3_600, (secs % 3_600) / 60)
}

/// "Dec 5, 14:05".
#[must_use]
pub fn date_time(ms: i64) -> String {
    format!("{}, {}", day(ms), time(ms))
}

/// "Dec 5, 2026" from `YYYY-MM-DD` (as follow-ups store it); the text itself if it does not parse.
#[must_use]
pub fn iso_day(text: &str) -> String {
    pawtrace::shared::parse_day(text)
        .map_or_else(|| text.to_owned(), |days| date(days * 86_400_000))
}

/// "1 item", "3 items".
#[must_use]
pub fn plural(n: u64, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {many}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_read_like_people_write_them() {
        // 2026-12-05 14:05 UTC.
        let ms = 1_796_479_500_000;
        assert_eq!(date(ms), "Dec 5, 2026");
        assert_eq!(date_time(ms), "Dec 5, 14:05");
        assert_eq!(iso_date(ms), "2026-12-05");
        assert_eq!(iso_day("2026-03-01"), "Mar 1, 2026");
        assert_eq!(plural(1, "item", "items"), "1 item");
    }
}
