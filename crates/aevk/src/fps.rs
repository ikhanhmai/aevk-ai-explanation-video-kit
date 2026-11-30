//! Frame rates as exact fractions.

use std::fmt;

use flatshade::FrameRate;

/// A frame rate as an exact fraction in lowest terms, from 1 to 240 frames a second.
///
/// `30000/1001` stays what it is and is never rounded to `29.97`. Neither part of the fraction is
/// above [`Fps::MAX_TERM`], so that ffmpeg reads the rate as it is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fps {
    num: u32,
    den: u32,
}

fn gcd(mut a: u32, mut b: u32) -> u32 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

impl Fps {
    /// The highest rate accepted, in frames a second.
    pub const MAX: u32 = 240;

    /// The largest numerator or denominator accepted, in lowest terms.
    ///
    /// ffmpeg reads a frame rate into a fraction whose parts are at most this large and rounds
    /// anything finer, so a rate beyond it could not be encoded as it was asked for.
    pub const MAX_TERM: u32 = 1_001_000;

    /// Builds `num/den` in lowest terms. `None` when either part is zero, the rate is below 1 or
    /// above [`Fps::MAX`], or a part of the fraction in lowest terms is above
    /// [`Fps::MAX_TERM`].
    pub fn new(num: u32, den: u32) -> Option<Fps> {
        if num == 0 || den == 0 {
            return None;
        }
        let g = gcd(num, den);
        let (num, den) = (num / g, den / g);
        let in_range = num >= den && u64::from(num) <= u64::from(den) * u64::from(Fps::MAX);
        let exact_for_ffmpeg = num <= Fps::MAX_TERM && den <= Fps::MAX_TERM;
        (in_range && exact_for_ffmpeg).then_some(Fps { num, den })
    }

    /// Parses a whole number such as `30` or a fraction such as `30000/1001`. Decimal forms such
    /// as `29.97` are refused because they are not exact, and so is a fraction [`Fps::new`]
    /// refuses.
    pub fn parse(text: &str) -> Option<Fps> {
        let (num, den) = match text.split_once('/') {
            Some((num, den)) => (num, den),
            None => (text, "1"),
        };
        let digits =
            |s: &str| !s.is_empty() && s.len() <= 9 && s.bytes().all(|b| b.is_ascii_digit());
        if !digits(num) || !digits(den) {
            return None;
        }
        Fps::new(num.parse().ok()?, den.parse().ok()?)
    }

    /// The rate of a scene, when it is a whole number of frames a second.
    pub fn from_whole(fps: f64) -> Option<Fps> {
        let whole = fps.round();
        if fps.is_finite() && whole == fps && (1.0..=f64::from(Fps::MAX)).contains(&whole) {
            Fps::new(whole as u32, 1)
        } else {
            None
        }
    }

    /// The numerator, in lowest terms.
    pub fn num(self) -> u32 {
        self.num
    }

    /// The denominator, in lowest terms.
    pub fn den(self) -> u32 {
        self.den
    }

    /// The rate as a floating-point number.
    pub fn as_f64(self) -> f64 {
        f64::from(self.num) / f64::from(self.den)
    }

    /// The rate for the renderer: the same two numbers as a [`flatshade::FrameRate`], which
    /// says how many frames a scene has at this rate and which time each of them shows.
    ///
    /// The frame times come from the renderer in this way and from nowhere else, so that the
    /// same frame index gives the same pixels here and in the `flatshade` command.
    pub fn frame_rate(self) -> FrameRate {
        FrameRate::new(f64::from(self.num), f64::from(self.den))
            .expect("a rate from 1 to 240 with parts of at most 1001000 is one the renderer takes")
    }

    /// The rate as `num/den`, the form ffmpeg and vidlint read: `30/1`, `30000/1001`.
    pub fn as_fraction(self) -> String {
        format!("{}/{}", self.num, self.den)
    }
}

/// A whole rate prints as `30`, any other as `30000/1001`.
impl fmt::Display for Fps {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.den == 1 {
            write!(f, "{}", self.num)
        } else {
            write!(f, "{}/{}", self.num, self.den)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_numbers_and_fractions_are_read_exactly() {
        let thirty = Fps::parse("30").unwrap();
        assert_eq!((thirty.num(), thirty.den()), (30, 1));
        assert_eq!(Fps::parse("60/2"), Some(thirty));
        let ntsc = Fps::parse("30000/1001").unwrap();
        assert_eq!((ntsc.num(), ntsc.den()), (30000, 1001));
        assert_eq!(ntsc.to_string(), "30000/1001");
        assert_eq!(ntsc.as_fraction(), "30000/1001");
        assert_eq!(thirty.to_string(), "30");
        assert_eq!(thirty.as_fraction(), "30/1");
        assert_eq!(Fps::parse("240"), Fps::new(240, 1));
        assert_eq!(Fps::parse("1"), Fps::new(1, 1));
    }

    #[test]
    fn anything_else_is_refused() {
        for text in [
            "",
            "0",
            "241",
            "29.97",
            "-30",
            "+30",
            "30/",
            "/30",
            "30/0",
            "0/1",
            "1/2",
            "abc",
            "30 ",
            " 30",
            "30/1/1",
            "3e1",
            "9999999999",
            "30000/1001x",
        ] {
            assert_eq!(Fps::parse(text), None, "{text:?}");
        }
        assert_eq!(Fps::new(u32::MAX, 1), None);
        assert_eq!(Fps::new(u32::MAX, u32::MAX), Fps::new(1, 1));
    }

    #[test]
    fn a_fraction_finer_than_ffmpeg_reads_is_refused() {
        // Both are rates between 1 and 240, but ffmpeg would round them: to 2 and to 240.
        assert_eq!(Fps::parse("2000003/1000001"), None);
        assert_eq!(Fps::new(u32::MAX, 17_895_698), None);
        assert_eq!(Fps::parse("999999999/999999998"), None);
        // The limit is on the fraction in lowest terms, and it is inclusive.
        let largest = Fps::new(Fps::MAX_TERM, 4171).expect("239.99 frames a second");
        assert_eq!(largest.as_fraction(), "1001000/4171");
        assert_eq!(Fps::new(Fps::MAX_TERM + 1, 4171), None);
        assert!(Fps::new(1_000_999, Fps::MAX_TERM).is_none(), "below 1");
        assert!(Fps::new(Fps::MAX_TERM, 1_000_999).is_some());
        assert_eq!(Fps::new(1_001_003, 1_001_000), None);
        assert_eq!(Fps::parse("60000000/2002000"), Fps::new(30000, 1001));
    }

    #[test]
    fn a_scene_rate_must_be_whole() {
        assert_eq!(Fps::from_whole(30.0), Fps::new(30, 1));
        for bad in [29.97, 0.0, -30.0, 241.0, f64::NAN, f64::INFINITY] {
            assert_eq!(Fps::from_whole(bad), None, "{bad}");
        }
    }

    #[test]
    fn every_rate_is_one_the_renderer_takes_with_the_same_two_numbers() {
        let thirty = Fps::new(30, 1).unwrap().frame_rate();
        assert_eq!(thirty.fps(), 30.0);
        for index in [0usize, 1, 7, 179] {
            assert_eq!(thirty.time_of(index), index as f64 * 1.0 / 30.0);
        }
        let ntsc = Fps::new(30000, 1001).unwrap();
        assert_eq!(ntsc.frame_rate().time_of(30), 30.0 * 1001.0 / 30000.0);
        assert_eq!(ntsc.frame_rate().fps(), ntsc.as_f64());
        assert!((ntsc.as_f64() - 29.97002997).abs() < 1e-8);
        // the corners of what `Fps` accepts
        for (num, den) in [
            (1, 1),
            (240, 1),
            (Fps::MAX_TERM, 4171),
            (Fps::MAX_TERM, Fps::MAX_TERM - 1),
            (999, 998),
        ] {
            let fps = Fps::new(num, den).expect("an accepted rate");
            assert_eq!(fps.frame_rate().fps(), fps.as_f64(), "{num}/{den}");
        }
    }
}
