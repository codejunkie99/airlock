//! Local calendar days without a timezone database.
//!
//! Usage reports bucket by the machine's civil day. Tests pass a fixed UTC
//! offset so midnight boundaries do not depend on where CI runs.

/// Days since the Unix epoch for a Gregorian date (Howard Hinnant).
pub fn days_from_civil(mut y: i32, m: i32, d: i32) -> i64 {
    y -= i32::from(m <= 2);
    let era = if y >= 0 { y } else { y - 399 }.div_euclid(400);
    let yoe = (y - era * 400) as u64;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = ((153 * mp + 2) / 5 + d - 1) as u64;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era as i64 * 146_097 + doe as i64 - 719_468
}

/// Gregorian year, month, day from days since the Unix epoch.
pub fn civil_from_days(days: i64) -> (i32, i32, i32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 }.div_euclid(146_097);
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i32 + era as i32 * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy as i32 - (153 * mp as i32 + 2) / 5 + 1;
    let m = mp as i32 + if mp < 10 { 3 } else { -9 };
    let y = y + if m <= 2 { 1 } else { 0 };
    (y, m, d)
}

pub fn civil_ymd(unix_secs: i64, offset_secs: i32) -> (i32, i32, i32) {
    let local = unix_secs.saturating_add(i64::from(offset_secs));
    civil_from_days(local.div_euclid(86_400))
}

pub fn civil_day(unix_secs: i64, offset_secs: i32) -> String {
    let (y, m, d) = civil_ymd(unix_secs, offset_secs);
    format!("{y:04}-{m:02}-{d:02}")
}

pub fn civil_hour(unix_secs: i64, offset_secs: i32) -> u8 {
    let local = unix_secs.saturating_add(i64::from(offset_secs));
    (local.rem_euclid(86_400) / 3600) as u8
}

/// `YYYY-MM-DDTHH` in the given offset. Hour is 00–23.
pub fn hour_key(unix_secs: i64, offset_secs: i32) -> String {
    format!(
        "{}T{:02}",
        civil_day(unix_secs, offset_secs),
        civil_hour(unix_secs, offset_secs)
    )
}

pub fn day_start_unix(day: &str, offset_secs: i32) -> Option<i64> {
    let y: i32 = day.get(0..4)?.parse().ok()?;
    let m: i32 = day.get(5..7)?.parse().ok()?;
    let d: i32 = day.get(8..10)?.parse().ok()?;
    if day.as_bytes().get(4) != Some(&b'-') || day.as_bytes().get(7) != Some(&b'-') {
        return None;
    }
    Some(days_from_civil(y, m, d) * 86_400 - i64::from(offset_secs))
}

/// Start of the local hour named by `YYYY-MM-DDTHH`.
pub fn hour_start_unix(key: &str, offset_secs: i32) -> Option<i64> {
    let day = key.get(0..10)?;
    let hour: i64 = key.get(11..13)?.parse().ok()?;
    if !(0..24).contains(&hour) || key.as_bytes().get(10) != Some(&b'T') {
        return None;
    }
    Some(day_start_unix(day, offset_secs)? + hour * 3600)
}

/// Parse an RFC3339 timestamp to Unix seconds. Naive values are UTC.
pub fn parse_rfc3339_secs(raw: &str) -> Option<u64> {
    let s = raw.trim();
    if s.len() < 19 {
        return None;
    }
    let y: i32 = s.get(0..4)?.parse().ok()?;
    let mo: i32 = s.get(5..7)?.parse().ok()?;
    let d: i32 = s.get(8..10)?.parse().ok()?;
    let h: i32 = s.get(11..13)?.parse().ok()?;
    let mi: i32 = s.get(14..16)?.parse().ok()?;
    let se: i32 = s.get(17..19)?.parse().ok()?;
    if s.as_bytes().get(4) != Some(&b'-')
        || s.as_bytes().get(7) != Some(&b'-')
        || s.as_bytes().get(10) != Some(&b'T')
        || s.as_bytes().get(13) != Some(&b':')
        || s.as_bytes().get(16) != Some(&b':')
    {
        return None;
    }
    let mut secs = days_from_civil(y, mo, d) * 86_400
        + i64::from(h) * 3600
        + i64::from(mi) * 60
        + i64::from(se);
    let rest = s.get(19..).unwrap_or("");
    let rest = rest.trim_start_matches(|c: char| c == '.' || c.is_ascii_digit());
    if let Some(stripped) = rest.strip_prefix('+').or_else(|| rest.strip_prefix('-')) {
        let sign: i64 = if rest.starts_with('-') { -1 } else { 1 };
        let hh: i64 = stripped.get(0..2)?.parse().ok()?;
        let mm: i64 = if stripped.as_bytes().get(2) == Some(&b':') {
            stripped.get(3..5)?.parse().ok()?
        } else {
            0
        };
        secs -= sign * (hh * 3600 + mm * 60);
    }
    u64::try_from(secs).ok()
}

pub fn timestamp_secs(value: &serde_json::Value) -> Option<u64> {
    if let Some(n) = value.as_u64() {
        return Some(if n > 10_000_000_000 { n / 1000 } else { n });
    }
    if let Some(n) = value.as_i64() {
        let n = u64::try_from(n).ok()?;
        return Some(if n > 10_000_000_000 { n / 1000 } else { n });
    }
    value.as_str().and_then(parse_rfc3339_secs)
}

/// UTC offset in seconds east of Greenwich at `unix_secs` (DST-aware on Unix).
pub fn local_offset_secs(unix_secs: i64) -> i32 {
    #[cfg(unix)]
    {
        let t = unix_secs as libc::time_t;
        let mut tm = unsafe { std::mem::zeroed::<libc::tm>() };
        if unsafe { libc::localtime_r(&t, &mut tm) }.is_null() {
            return 0;
        }
        tm.tm_gmtoff as i32
    }
    #[cfg(windows)]
    {
        let _ = unix_secs;
        use windows_sys::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};
        // windows-sys 0.61 keeps TIME_ZONE_ID_INVALID in this module and drops the
        // standard and daylight names. The values are the Win32 constants.
        const TIME_ZONE_ID_STANDARD: u32 = 1;
        const TIME_ZONE_ID_DAYLIGHT: u32 = 2;
        let mut info: TIME_ZONE_INFORMATION = unsafe { std::mem::zeroed() };
        let rc = unsafe { GetTimeZoneInformation(&mut info) };
        let mut bias = info.Bias;
        if rc == TIME_ZONE_ID_DAYLIGHT {
            bias = bias.saturating_add(info.DaylightBias);
        } else if rc == TIME_ZONE_ID_STANDARD {
            bias = bias.saturating_add(info.StandardBias);
        }
        -(bias.saturating_mul(60))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_roundtrip_and_unix_epoch() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        for days in [0, 1, 30, 365, 20_000, -1, -400] {
            let (y, m, d) = civil_from_days(days);
            assert_eq!(days_from_civil(y, m, d), days, "{y}-{m}-{d}");
        }
    }

    #[test]
    fn midnight_boundary_follows_the_offset_not_utc() {
        // 2026-12-18 07:30:00Z is still Dec 17 in UTC-8, and Dec 18 in UTC.
        let secs = parse_rfc3339_secs("2026-12-18T07:30:00Z").unwrap();
        assert_eq!(civil_day(secs as i64, 0), "2026-12-18");
        assert_eq!(civil_day(secs as i64, -8 * 3600), "2026-12-17");
        assert_eq!(civil_hour(secs as i64, -8 * 3600), 23);
        let next = parse_rfc3339_secs("2026-12-18T08:30:00.250Z").unwrap();
        assert_eq!(hour_key(next as i64, -8 * 3600), "2026-12-18T00");
        assert_eq!(
            hour_start_unix("2026-12-17T23", -8 * 3600),
            Some(secs as i64 - 30 * 60)
        );
    }
}
