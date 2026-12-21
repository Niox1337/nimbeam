fn days_in_month(year: i64, month: i64) -> Option<i64> {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => Some(31),
        4 | 6 | 9 | 11 => Some(30),
        2 => Some(if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) {
            29
        } else {
            28
        }),
        _ => None,
    }
}

fn digits(text: &str) -> Option<i64> {
    if !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

pub(crate) fn parse_rfc3339(s: &str) -> Option<i64> {
    let year = digits(s.get(..4)?)?;
    let month = digits(s.get(5..7)?)?;
    let day = digits(s.get(8..10)?)?;
    let hour = digits(s.get(11..13)?)?;
    let minute = digits(s.get(14..16)?)?;
    let second = digits(s.get(17..19)?)?;
    if s.get(4..5) != Some("-")
        || s.get(7..8) != Some("-")
        || !matches!(s.get(10..11)?, "T" | "t")
        || s.get(13..14) != Some(":")
        || s.get(16..17) != Some(":")
    {
        return None;
    }
    let last = days_in_month(year, month)?;
    if day == 0 || day > last || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    let mut zone = s.get(19..)?;
    let mut nano = 0;
    if let Some(fraction) = zone.strip_prefix('.') {
        let n = fraction.bytes().take_while(u8::is_ascii_digit).count();
        let keep = n.min(9);
        nano = digits(fraction.get(..keep)?)? * 10i64.pow((9 - keep) as u32);
        zone = fraction.get(n..)?;
    }
    let offset = match zone {
        "z" | "Z" => 0,
        _ if zone.len() == 6 && zone.get(3..4) == Some(":") => {
            let h = digits(zone.get(1..3)?)?;
            let m = digits(zone.get(4..)?)?;
            if h > 23 || m > 59 {
                return None;
            }
            let sign = match zone.get(..1)? {
                "+" => 1,
                "-" => -1,
                _ => return None,
            };
            sign * (h * 3600 + m * 60)
        }
        _ => return None,
    };
    let base = hour * 3600 + minute * 60 - offset;
    if second == 60
        && (base.rem_euclid(86400) != 86340 || if base < 0 { day != 1 } else { day != last })
    {
        return None;
    }
    let y = year - 1;
    let mut days =
        365 * y + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400) - 719162 + day - 1;
    for m in 1..month {
        days += days_in_month(year, m)?
    }
    let seconds = days * 86400 + base + second;
    (i128::from(seconds) * 1_000_000_000 + i128::from(nano))
        .try_into()
        .ok()
}
