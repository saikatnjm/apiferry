//! Local time for chat: the system's offset from UTC (read once, then cached for the session)
//! and the few formats chat shows ("2:05 PM", "Yesterday", "12 Dec 2026").
use std::sync::OnceLock;

/// Seconds east of UTC right now (Bangladesh: 21600).
pub fn offset() -> i64 {
    static OFF: OnceLock<i64> = OnceLock::new();
    *OFF.get_or_init(read_offset)
}

#[cfg(unix)]
fn read_offset() -> i64 {
    let now = crate::state::now_ms() as libc::time_t / 1000;
    // SAFETY: localtime_r only writes the tm we own; a zeroed tm is a valid value to overwrite.
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&now, &mut tm).is_null() {
            return 0;
        }
        tm.tm_gmtoff as i64
    }
}

#[cfg(windows)]
fn read_offset() -> i64 {
    use windows_sys::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};
    // SAFETY: the call fills the struct we own; zeroed is a valid starting value.
    unsafe {
        let mut tz: TIME_ZONE_INFORMATION = std::mem::zeroed();
        let kind = GetTimeZoneInformation(&mut tz);
        let extra = match kind {
            2 => tz.DaylightBias, // TIME_ZONE_ID_DAYLIGHT
            1 => tz.StandardBias,
            _ => 0,
        };
        -i64::from(tz.Bias + extra) * 60
    }
}

#[cfg(not(any(unix, windows)))]
fn read_offset() -> i64 {
    0
}

/// The local calendar day number of a unix time (for day separators).
pub fn day(at: i64) -> i64 {
    (at + offset()).div_euclid(86_400)
}

/// "2:05 PM".
pub fn clock(at: i64) -> String {
    let s = (at + offset()).rem_euclid(86_400);
    let (h, m) = (s / 3600, s / 60 % 60);
    let h12 = if h % 12 == 0 { 12 } else { h % 12 };
    format!("{h12}:{m:02} {}", if h < 12 { "AM" } else { "PM" })
}

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const WEEKDAYS: [&str; 7] = ["Thursday", "Friday", "Saturday", "Sunday", "Monday", "Tuesday", "Wednesday"];

/// (year, month 1-12, day) of a local day number.
fn civil(days: i64) -> (i64, usize, i64) {
    // Howard Hinnant's days-to-civil
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m as usize, d)
}

/// The day separator: "Today", "Yesterday", "Monday" (this week), else "12 Dec 2026".
pub fn day_name(at: i64, now: i64) -> String {
    let (d, today) = (day(at), day(now));
    match today - d {
        0 => "Today".into(),
        1 => "Yesterday".into(),
        2..=6 => WEEKDAYS[d.rem_euclid(7) as usize].into(),
        _ => {
            let (y, m, dd) = civil(d);
            format!("{dd} {} {y}", MONTHS[m - 1])
        }
    }
}

/// The chat list's time: "2:05 PM" today, "Yesterday", else "12/12/26".
pub fn short(at: i64, now: i64) -> String {
    let (d, today) = (day(at), day(now));
    match today - d {
        0 => clock(at),
        1 => "Yesterday".into(),
        _ => {
            let (y, m, dd) = civil(d);
            format!("{dd}/{m}/{:02}", y % 100)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats() {
        let off = offset();
        // 2026-12-13 05:05 UTC, shifted so it reads as 14:05 local whatever the zone
        let at = 1_797_138_300 - off + 9 * 3600;
        assert_eq!(clock(at), "2:05 PM");
        assert_eq!(clock(at - 14 * 3600), "12:05 AM");
        assert_eq!(day_name(at, at + 60), "Today");
        assert_eq!(day_name(at, at + 86_400), "Yesterday");
        assert_eq!(day_name(at, at + 30 * 86_400), "13 Dec 2026");
        assert_eq!(short(at, at + 30 * 86_400), "13/12/26");
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(WEEKDAYS[0], "Thursday", "1970-01-01 was a Thursday");
    }
}
