//! Exact frame rates.

use std::fmt;

use serde::{Serialize, Serializer};

/// A positive rational number in lowest terms, used for frame rates so that
/// `30000/1001` is never confused with `2997/100`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rational {
    num: u64,
    den: u64,
}

fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

impl Rational {
    /// Thirty frames a second, the rate used when a file states none.
    pub(crate) const THIRTY: Rational = Rational { num: 30, den: 1 };

    /// Builds `num/den` in lowest terms. Returns `None` when either part is
    /// zero, which is how ffprobe writes "unknown" (`0/0`).
    pub fn new(num: u64, den: u64) -> Option<Self> {
        if num == 0 || den == 0 {
            return None;
        }
        let g = gcd(num, den);
        Some(Self {
            num: num / g,
            den: den / g,
        })
    }

    /// Parses `"30"`, `"30/1"` or `"30000/1001"`. Decimal forms such as
    /// `"29.97"` are rejected because they are not exact.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let (num, den) = match text.split_once('/') {
            Some((num, den)) => (num.trim(), den.trim()),
            None => (text, "1"),
        };
        let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
        if !digits(num) || !digits(den) {
            return None;
        }
        Self::new(num.parse().ok()?, den.parse().ok()?)
    }

    /// The numerator, in lowest terms.
    pub fn num(&self) -> u64 {
        self.num
    }

    /// The denominator, in lowest terms.
    pub fn den(&self) -> u64 {
        self.den
    }

    /// The value as a floating-point number, for arithmetic on durations.
    pub fn as_f64(&self) -> f64 {
        self.num as f64 / self.den as f64
    }
}

impl fmt::Display for Rational {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.num, self.den)
    }
}

impl Serialize for Rational {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_reduces() {
        assert_eq!(Rational::parse("30").unwrap().to_string(), "30/1");
        assert_eq!(Rational::parse("60/2").unwrap().to_string(), "30/1");
        assert_eq!(
            Rational::parse(" 30000/1001 ").unwrap().to_string(),
            "30000/1001"
        );
        assert_eq!(Rational::parse("60/2"), Rational::parse("30/1"));
    }

    #[test]
    fn rejects_unknown_and_inexact_forms() {
        for bad in [
            "0/0", "30/0", "0/1", "29.97", "", "/", "a/b", "-30/1", "30/1/1", "+30",
        ] {
            assert!(Rational::parse(bad).is_none(), "{bad:?} should not parse");
        }
    }

    #[test]
    fn ntsc_rate_is_not_thirty() {
        let ntsc = Rational::parse("30000/1001").unwrap();
        assert_ne!(ntsc, Rational::parse("30").unwrap());
        assert!((ntsc.as_f64() - 29.97002997).abs() < 1e-6);
    }

    #[test]
    fn serialises_as_a_string() {
        let json = serde_json::to_string(&Rational::parse("60").unwrap()).unwrap();
        assert_eq!(json, "\"60/1\"");
    }

    #[test]
    fn huge_values_do_not_overflow() {
        let r = Rational::new(u64::MAX, u64::MAX).unwrap();
        assert_eq!(r.to_string(), "1/1");
        assert!(Rational::parse("99999999999999999999999/1").is_none());
    }
}
