//! A small decimal number (java.math.BigDecimal as the number rules use it): `m` / 10^`s`.
//! As in Java, 2 and 2.0 are different by `==` and equal by `cmp`.
use std::cmp::Ordering;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Num {
    pub m: i128,
    pub s: u32,
}

impl Num {
    pub const fn int(n: i64) -> Num {
        Num { m: n as i128, s: 0 }
    }

    /// Digits with at most one point.
    pub fn parse(t: &str) -> Option<Num> {
        let s = t.split_once('.').map_or(0, |(_, f)| f.len() as u32);
        Some(Num {
            m: t.replace('.', "").parse().ok()?,
            s,
        })
    }

    fn at(self, s: u32) -> i128 {
        self.m * 10i128.pow(s - self.s)
    }

    pub fn add(self, o: Num) -> Num {
        let s = self.s.max(o.s);
        Num {
            m: self.at(s) + o.at(s),
            s,
        }
    }

    pub fn mul(self, o: Num) -> Num {
        Num {
            m: self.m * o.m,
            s: self.s + o.s,
        }
    }

    pub fn cmp(self, o: Num) -> Ordering {
        let s = self.s.max(o.s);
        self.at(s).cmp(&o.at(s))
    }

    pub fn lt(self, n: i64) -> bool {
        self.cmp(Num::int(n)) == Ordering::Less
    }

    pub fn gt(self, n: i64) -> bool {
        self.cmp(Num::int(n)) == Ordering::Greater
    }

    /// stripTrailingZeros
    pub fn strip(mut self) -> Num {
        while self.s > 0 && self.m % 10 == 0 {
            self.m /= 10;
            self.s -= 1;
        }
        self
    }

    /// toPlainString (never negative here)
    pub fn plain(self) -> String {
        let d = self.m.to_string();
        if self.s == 0 {
            return d;
        }
        let d = format!("{d:0>w$}", w = self.s as usize + 1);
        let (a, b) = d.split_at(d.len() - self.s as usize);
        format!("{a}.{b}")
    }

    /// A whole number as digits, None when it has a fraction.
    pub fn whole(self) -> Option<String> {
        let v = self.strip();
        (v.s == 0).then(|| v.plain())
    }

    /// intValue
    pub fn int_value(self) -> i32 {
        (self.m / 10i128.pow(self.s)) as i32
    }
}
