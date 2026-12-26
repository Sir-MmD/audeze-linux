//! Just enough calendar for log lines and notification dates.

use std::time::{SystemTime, UNIX_EPOCH};

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// Year, month and day of a day counted from 1 January 1970.
fn civil(days: i64) -> (i64, u32, u32) {
    // Howard Hinnant's algorithm, which counts from 1 March of year 0.
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * shifted_month + 2) / 5 + 1) as u32;
    let month = (shifted_month as u32 + 2) % 12 + 1;
    let year = era * 400 + year_of_era + i64::from(month <= 2);
    (year, month, day)
}

fn seconds() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs() as i64)
}

/// Today in the notification feed's own format, which sorts by date.
pub fn today() -> String {
    let (year, month, day) = civil(seconds() / 86_400);
    format!("{year:04} {month:02} {day:02}")
}

pub fn timestamp() -> String {
    let now = seconds();
    let (year, month, day) = civil(now / 86_400);
    let time = now % 86_400;
    let (hour, minute, second) = (time / 3600, time / 60 % 60, time % 60);
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}Z")
}

/// "2026 12 01" as the app shows it, "01 Dec 2026".
pub fn pretty(date: &str) -> Option<String> {
    let mut parts = date.split(' ');
    let (year, month, day) = (parts.next()?, parts.next()?, parts.next()?);
    let month = MONTHS.get(month.parse::<usize>().ok()?.checked_sub(1)?)?;
    Some(format!("{day} {month} {year}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_become_dates() {
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(civil(11_016), (2000, 2, 29));
        assert_eq!(civil(20_813), (2026, 12, 26));
        assert_eq!(pretty("2026 12 01").as_deref(), Some("01 Dec 2026"));
        assert_eq!(pretty("2026 13 01"), None);
        assert_eq!(pretty("soon"), None);
    }
}
