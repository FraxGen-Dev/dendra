#[cfg(windows)]
pub fn local_today() -> Result<String, String> {
    use windows_sys::Win32::Foundation::SYSTEMTIME;
    use windows_sys::Win32::System::SystemInformation::GetLocalTime;

    let t = unsafe {
        let mut t: SYSTEMTIME = std::mem::zeroed();
        GetLocalTime(&mut t);
        t
    };
    Ok(format!("{:04}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay))
}

#[cfg(unix)]
pub fn local_today() -> Result<String, String> {
    let tm = unsafe {
        let t = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&t, &mut tm).is_null() {
            return Err(crate::t!(
                "지역 시각을 구하지 못했습니다: {v}",
                v = std::io::Error::last_os_error()
            ));
        }
        tm
    };
    Ok(format!(
        "{:04}-{:02}-{:02}",
        tm.tm_year + 1900,
        tm.tm_mon + 1,
        tm.tm_mday
    ))
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

fn fields(unix: i64) -> (i64, i64, i64, i64, i64, i64) {
    let (y, m, d) = civil_from_days(unix.div_euclid(86_400));
    let s = unix.rem_euclid(86_400);
    (y, m, d, s / 3600, s / 60 % 60, s % 60)
}

fn wall_secs(y: i64, m: i64, d: i64, h: i64, mi: i64, s: i64) -> i64 {
    days_from_civil(y, m, d) * 86_400 + h * 3600 + mi * 60 + s
}

pub fn parse_utc(t: &str) -> Option<i64> {
    let b = t.as_bytes();
    if b.len() < 20
        || b[4] != b'-'
        || b[7] != b'-'
        || b[10] != b'T'
        || b[13] != b':'
        || b[16] != b':'
    {
        return None;
    }
    let rest = t.get(19..)?.strip_suffix('Z')?;
    if !(rest.is_empty()
        || rest
            .strip_prefix('.')
            .is_some_and(|f| !f.is_empty() && f.bytes().all(|c| c.is_ascii_digit())))
    {
        return None;
    }
    let num = |a: usize, z: usize| -> Option<i64> {
        let s = t.get(a..z)?;
        s.bytes()
            .all(|c| c.is_ascii_digit())
            .then(|| s.parse().ok())?
    };
    let (y, m, d) = (num(0, 4)?, num(5, 7)?, num(8, 10)?);
    let (h, mi, s) = (num(11, 13)?, num(14, 16)?, num(17, 19)?);
    let last = days_from_civil(y, m + 1, 1) - days_from_civil(y, m, 1);
    if !(1..=12).contains(&m) || d < 1 || d > last || h > 23 || mi > 59 || s > 60 {
        return None;
    }
    Some(wall_secs(y, m, d, h, mi, s.min(59)))
}

#[cfg(windows)]
pub fn local_offset(unix: i64) -> Option<i64> {
    use windows_sys::Win32::Foundation::SYSTEMTIME;
    use windows_sys::Win32::System::Time::SystemTimeToTzSpecificLocalTime;

    let (y, m, d, h, mi, s) = fields(unix);
    if !(1601..=30_827).contains(&y) {
        return None;
    }
    let utc = SYSTEMTIME {
        wYear: y as u16,
        wMonth: m as u16,
        wDayOfWeek: 0,
        wDay: d as u16,
        wHour: h as u16,
        wMinute: mi as u16,
        wSecond: s as u16,
        wMilliseconds: 0,
    };
    let local = unsafe {
        let mut local: SYSTEMTIME = std::mem::zeroed();
        if SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut local) == 0 {
            return None;
        }
        local
    };
    let wall = wall_secs(
        i64::from(local.wYear),
        i64::from(local.wMonth),
        i64::from(local.wDay),
        i64::from(local.wHour),
        i64::from(local.wMinute),
        i64::from(local.wSecond),
    );
    Some(wall - unix)
}

#[cfg(unix)]
pub fn local_offset(unix: i64) -> Option<i64> {
    #[allow(clippy::useless_conversion)]
    let t = libc::time_t::try_from(unix).ok()?;
    let tm = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&t, &mut tm).is_null() {
            return None;
        }
        tm
    };
    let wall = wall_secs(
        i64::from(tm.tm_year) + 1900,
        i64::from(tm.tm_mon) + 1,
        i64::from(tm.tm_mday),
        i64::from(tm.tm_hour),
        i64::from(tm.tm_min),
        i64::from(tm.tm_sec),
    );
    Some(wall - unix)
}

pub fn utc_now() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let (y, m, d, h, mi, s) = fields(secs);
    format!("{y:04}-{m:02}-{d:02}T{h:02}:{mi:02}:{s:02}Z")
}

pub fn short_with(t: &str, offset: i64) -> String {
    let Some(u) = parse_utc(t) else {
        return t.to_string();
    };
    let (_, m, d, h, mi, _) = fields(u + offset);
    format!("{m:02}-{d:02} {h:02}:{mi:02}")
}

pub fn local_short(t: &str) -> String {
    match parse_utc(t).map(local_offset) {
        Some(Some(off)) => short_with(t, off),
        Some(None) => format!("{} UTC", short_with(t, 0)),
        None => t.to_string(),
    }
}

pub fn local_short_unix(unix: i64) -> String {
    let at = |u: i64| {
        let (_, m, d, h, mi, _) = fields(u);
        format!("{m:02}-{d:02} {h:02}:{mi:02}")
    };
    match local_offset(unix) {
        Some(off) => at(unix + off),
        None => format!("{} UTC", at(unix)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 지금_시각은_저장하는_꼴이다() {
        let t = utc_now();
        let u = parse_utc(&t).unwrap();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        assert!((now - u).abs() < 5, "{t}");
    }

    #[test]
    fn 지역_날짜는_sqlite의_localtime_날짜와_같다() {
        let st = crate::store::Store::open_in_memory().unwrap();
        for _ in 0..2 {
            let a = local_today().unwrap();
            let b = st.today().unwrap();
            let c = local_today().unwrap();
            if a == c {
                assert_eq!(a, b);
                let p: Vec<&str> = a.split('-').collect();
                assert_eq!(p.len(), 3);
                assert_eq!((p[0].len(), p[1].len(), p[2].len()), (4, 2, 2));
                return;
            }
        }
        panic!("날짜가 계속 바뀌었다");
    }

    #[test]
    fn 날_수와_연월일을_오간다() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        for (y, m, d) in [
            (2026, 12, 14),
            (2024, 2, 29),
            (2000, 2, 29),
            (1999, 12, 31),
            (1601, 1, 1),
            (2100, 3, 1),
        ] {
            assert_eq!(civil_from_days(days_from_civil(y, m, d)), (y, m, d));
        }
        assert_eq!(parse_utc("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_utc("2026-12-14T01:02:03.456Z"), Some(1_797_210_123));
        assert_eq!(parse_utc("2026-12-14T01:02:03Z"), Some(1_797_210_123));
        for bad in [
            "",
            "2026-12-14",
            "2026-12-14 01:02:03Z",
            "2026-12-14T01:02:03",
            "2026-12-14T01:02:03.Z",
            "2026-12-14T01:02:03+09:00",
            "2026-02-29T00:00:00Z",
            "2026-13-01T00:00:00Z",
            "2026-12-14T24:00:00Z",
            "2026-1x-14T01:02:03Z",
            "２026-12-14T01:02:03Z",
        ] {
            assert_eq!(parse_utc(bad), None, "{bad}");
        }
    }

    #[test]
    fn 시간대가_바뀌면_보이는_시각만_바뀐다() {
        let stored = String::from("2026-12-31T23:30:00.000Z");
        let keep = stored.clone();
        for (off, want) in [
            (0, "12-31 23:30"),
            (9 * 3600, "01-01 08:30"),
            (-5 * 3600, "12-31 18:30"),
            (5 * 3600 + 1800, "01-01 05:00"),
            (-12 * 3600, "12-31 11:30"),
            (14 * 3600, "01-01 13:30"),
        ] {
            assert_eq!(short_with(&stored, off), want, "{off}");
        }
        assert_eq!(stored, keep);
        assert_eq!(short_with("모름", 9 * 3600), "모름");
        assert_eq!(local_short("모름"), "모름");
    }

    #[test]
    fn 지역_시각은_이_pc의_시간대를_따른다() {
        let st = crate::store::Store::open_in_memory().unwrap();
        for _ in 0..2 {
            let a = local_today().unwrap();
            let now = st.now().unwrap();
            let shown = local_short(&now);
            let c = local_today().unwrap();
            if a == c {
                assert!(!shown.ends_with("UTC"), "{shown}");
                assert_eq!(&shown[..5], &a[5..], "{now} → {shown}");
                let off = local_offset(parse_utc(&now).unwrap()).unwrap();
                assert!(off.abs() <= 14 * 3600 && off % 900 == 0, "{off}");
                assert_eq!(shown, short_with(&now, off));
                return;
            }
        }
        panic!("날짜가 계속 바뀌었다");
    }
}
