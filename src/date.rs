//! Calendar dates with the `datetime.date` behaviours the scripts use.

pub const MONTHS_MIXED: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Date {
    pub y: i32,
    pub m: u32,
    pub d: u32,
}

fn is_leap(y: i32) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

pub fn days_in_month(y: i32, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ => {
            if is_leap(y) {
                29
            } else {
                28
            }
        }
    }
}

impl Date {
    /// `datetime.date(y, m, d)`; `None` where Python raises ValueError.
    pub fn new(y: i32, m: u32, d: u32) -> Option<Date> {
        if !(1..=9999).contains(&y) || !(1..=12).contains(&m) || d < 1 || d > days_in_month(y, m) {
            return None;
        }
        Some(Date { y, m, d })
    }

    /// `date.fromisoformat(s)` for `YYYY-MM-DD`.
    pub fn from_iso(s: &str) -> Option<Date> {
        let b = s.as_bytes();
        if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
            return None;
        }
        let num = |a: usize, z: usize| -> Option<u32> {
            let t = &s[a..z];
            if t.bytes().all(|c| c.is_ascii_digit()) {
                t.parse().ok()
            } else {
                None
            }
        };
        Date::new(num(0, 4)? as i32, num(5, 7)?, num(8, 10)?)
    }

    /// Days since 0001-01-01 (ordinal - 1).
    pub fn ordinal(&self) -> i64 {
        let y = self.y as i64 - 1;
        let mut days = y * 365 + y / 4 - y / 100 + y / 400;
        for m in 1..self.m {
            days += days_in_month(self.y, m) as i64;
        }
        days + self.d as i64 - 1
    }

    pub fn from_ordinal(mut n: i64) -> Date {
        // civil-from-days over the proleptic Gregorian calendar
        n += 306; // shift to 0000-03-01 epoch: 0001-01-01 is 306 days after 0000-03-01
        let era = n.div_euclid(146097);
        let doe = n.rem_euclid(146097);
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
        let y = yoe + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
        let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
        let y = if m <= 2 { y + 1 } else { y } as i32;
        Date { y, m, d }
    }

    pub fn add_days(&self, n: i64) -> Date {
        Date::from_ordinal(self.ordinal() + n)
    }

    pub fn sub(&self, other: &Date) -> i64 {
        self.ordinal() - other.ordinal()
    }

    /// Monday = 0.
    pub fn weekday(&self) -> i64 {
        // 0001-01-01 is a Monday
        self.ordinal().rem_euclid(7)
    }

    pub fn with_day(&self, d: u32) -> Date {
        Date { d, ..*self }
    }

    /// `strftime("%b %Y")`.
    /// `date.isoformat()`.
    pub fn iso(&self) -> String {
        format!("{:04}-{:02}-{:02}", self.y, self.m, self.d)
    }

    pub fn b_y(&self) -> String {
        format!("{} {}", MONTHS_MIXED[(self.m - 1) as usize], self.y)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinals_roundtrip() {
        for (y, m, d) in [
            (1, 1, 1),
            (2000, 2, 29),
            (2026, 10, 9),
            (2024, 12, 31),
            (1999, 3, 1),
        ] {
            let dt = Date::new(y, m, d).unwrap();
            assert_eq!(Date::from_ordinal(dt.ordinal()), dt);
        }
        assert_eq!(Date::new(1, 1, 1).unwrap().ordinal(), 0);
        assert_eq!(Date::new(2026, 10, 9).unwrap().weekday(), 4); // a Friday
        assert_eq!(
            Date::new(2026, 3, 1).unwrap().add_days(-1),
            Date::new(2026, 2, 28).unwrap()
        );
    }

    #[test]
    fn iso() {
        assert!(Date::from_iso("2026-02-30").is_none());
        assert_eq!(Date::from_iso("2026-10-09"), Date::new(2026, 10, 9));
    }
}
