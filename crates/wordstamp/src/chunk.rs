//! Caption chunks: the timeline cut into pieces of one or two words, the form used for short
//! vertical video, where the second word of a chunk appears when it is spoken.

use crate::diag::{self, Diagnostic, Sink};
use crate::json::{self, quote};
use crate::text::{ends_clause, strip_trailing_punctuation};
use crate::time::{duration_micros, json_seconds, micros_clamped, plain_seconds, seconds};
use crate::timeline::Timeline;
use std::time::Duration;

/// The most words a chunk may hold.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MaxWords {
    /// Every word is a chunk of its own.
    One,
    /// Two words where the rules allow it, otherwise one.
    #[default]
    Two,
}

/// How a timeline is cut into chunks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChunkOptions {
    /// The most words in a chunk. Default: two.
    pub max_words: MaxWords,
    /// Width guard: two words are joined only when their display texts and the space between them
    /// are at most this many characters. Characters are Unicode scalar values, not pixels.
    /// Default: 18.
    pub max_chars: usize,
    /// How long a chunk may stay after its last word has ended, when nothing follows at once. Two
    /// words with a longer pause between them are not joined. Default: 0.3 s.
    pub max_hold: Duration,
    /// The shortest time a chunk should be on screen. A chunk is extended to this length when the
    /// next chunk allows it; when the next chunk starts sooner the chunk still ends there, and a
    /// warning says so. Default: 0.1 s.
    pub min_display: Duration,
    /// Show every word in lower case. A style choice; off by default.
    pub lowercase: bool,
    /// Drop `. , ; : ! ?` and `…` from the end of each displayed word. Symbols and digits are kept:
    /// `45%.` becomes `45%`. Off by default.
    pub strip_punctuation: bool,
}

impl Default for ChunkOptions {
    fn default() -> Self {
        ChunkOptions {
            max_words: MaxWords::Two,
            max_chars: 18,
            max_hold: Duration::from_millis(300),
            min_display: Duration::from_millis(100),
            lowercase: false,
            strip_punctuation: false,
        }
    }
}

/// One word of a chunk.
#[derive(Clone, Debug, PartialEq)]
pub struct ChunkWord {
    /// The text to show.
    pub text: String,
    /// When the word appears, in seconds: the start of the word in the timeline.
    pub start: f64,
    /// The index of the word's sentence in the timeline.
    pub sentence: usize,
    /// The index of the word in its sentence.
    pub token: usize,
}

/// One caption chunk: its words, and when it leaves the screen.
#[derive(Clone, Debug, PartialEq)]
pub struct Chunk {
    /// One or two words. The chunk appears with its first word.
    pub words: Vec<ChunkWord>,
    /// When the chunk leaves the screen, in seconds.
    pub end: f64,
}

impl Chunk {
    /// When the chunk appears, in seconds: the start of its first word.
    pub fn start(&self) -> f64 {
        self.words.first().map_or(self.end, |w| w.start)
    }

    /// The display texts of the words, joined by one space.
    pub fn text(&self) -> String {
        let texts: Vec<&str> = self.words.iter().map(|w| w.text.as_str()).collect();
        texts.join(" ")
    }
}

/// The chunks of a timeline, as made by [`chunk`].
///
/// Every word of the timeline is in exactly one chunk, the chunks are in time order, and no chunk
/// is still on screen when the next one appears.
#[derive(Clone, Debug, PartialEq)]
pub struct Chunks {
    chunks: Vec<Chunk>,
    warnings: Vec<Diagnostic>,
}

impl Chunks {
    /// The chunks, in time order.
    pub fn chunks(&self) -> &[Chunk] {
        &self.chunks
    }

    /// What deserves a look: chunks shorter than the minimum display time, and single words wider
    /// than the width guard. Pointers refer to the timeline.
    ///
    /// The list holds the first 1000 warnings. When there are more it ends with one
    /// [`TOO_MANY_WARNINGS`](crate::diag::TOO_MANY_WARNINGS) notice; the chunks are complete
    /// either way.
    pub fn warnings(&self) -> &[Diagnostic] {
        &self.warnings
    }

    /// The chunks as JSON text, one chunk per line:
    ///
    /// ```json
    /// {"chunks": [
    ///   {"words": [{"text": "small", "start": 0.2}, {"text": "push", "start": 0.45}], "end": 0.85}
    /// ]}
    /// ```
    pub fn to_json(&self) -> String {
        if self.chunks.is_empty() {
            return "{\"chunks\": []}\n".to_string();
        }
        let mut out = String::from("{\"chunks\": [\n");
        for (ci, chunk) in self.chunks.iter().enumerate() {
            out.push_str("  {\"words\": [");
            for (wi, word) in chunk.words.iter().enumerate() {
                if wi > 0 {
                    out.push_str(", ");
                }
                out.push_str("{\"text\": ");
                out.push_str(&json::literal(&word.text));
                out.push_str(", \"start\": ");
                out.push_str(&json_seconds(micros_clamped(word.start)));
                out.push('}');
            }
            out.push_str("], \"end\": ");
            out.push_str(&json_seconds(end_micros(chunk)));
            out.push('}');
            out.push_str(if ci + 1 < self.chunks.len() {
                ",\n"
            } else {
                "\n"
            });
        }
        out.push_str("]}\n");
        out
    }
}

/// A chunk's end in microseconds. Ends may lie a hold beyond the last time a timeline can carry.
pub(crate) fn end_micros(chunk: &Chunk) -> u64 {
    if chunk.end.is_finite() && chunk.end > 0.0 {
        (chunk.end * 1e6).round() as u64
    } else {
        0
    }
}

struct Flat<'a> {
    sentence: usize,
    token: usize,
    raw: &'a str,
    display: String,
    chars: usize,
    start: u64,
    end: u64,
}

/// Cuts a timeline into caption chunks.
///
/// Going through the words in order, a word is joined with the next one unless
///
/// - the options allow only one word per chunk,
/// - the next word belongs to another sentence,
/// - the word ends a clause: it ends with `. , ; : ! ?` or `…` (closing quotes or brackets may
///   follow), or with a dash,
/// - the two display texts and a space are more characters than the width guard, or
/// - the pause between the two words is longer than the maximum hold.
///
/// A chunk appears with its first word. It leaves when the next chunk appears, or after the
/// maximum hold past the end of its last word, whichever is first; it is kept for the minimum
/// display time when the next chunk allows that.
///
/// The result depends only on the timeline and the options.
///
/// ```
/// use wordstamp::{chunk, ChunkOptions, Timeline};
/// let timeline = Timeline::from_json(
///     r#"{"format": "wordstamp/timeline/0.0", "sentences": [{"id": "s01",
///         "words": [{"text": "Push", "start": 0.1, "end": 0.4},
///                   {"text": "here.", "start": 0.4, "end": 0.9}]}]}"#,
/// )
/// .unwrap();
/// let chunks = chunk(&timeline, &ChunkOptions::default());
/// assert_eq!(chunks.chunks()[0].text(), "Push here.");
/// assert_eq!(chunks.chunks()[0].end, 1.2);
/// ```
pub fn chunk(timeline: &Timeline, options: &ChunkOptions) -> Chunks {
    let hold = duration_micros(options.max_hold);
    let min_display = duration_micros(options.min_display);
    let flat: Vec<Flat> = timeline
        .sentences()
        .iter()
        .enumerate()
        .flat_map(|(si, sentence)| {
            sentence.words.iter().enumerate().map(move |(wi, word)| {
                let display = display_text(&word.text, options);
                Flat {
                    sentence: si,
                    token: wi,
                    raw: &word.text,
                    chars: display.chars().count(),
                    display,
                    start: micros_clamped(word.start),
                    end: micros_clamped(word.end),
                }
            })
        })
        .collect();

    // first the grouping, then the ends: an end depends on where the next chunk starts
    let mut groups: Vec<(usize, usize)> = Vec::new();
    let mut i = 0;
    while i < flat.len() {
        let joined = match (options.max_words, flat.get(i + 1)) {
            (MaxWords::Two, Some(next)) => {
                let word = &flat[i];
                next.sentence == word.sentence
                    && !ends_clause(word.raw)
                    && word.chars + 1 + next.chars <= options.max_chars
                    && next.start.saturating_sub(word.end) <= hold
            }
            _ => false,
        };
        let len = if joined { 2 } else { 1 };
        groups.push((i, len));
        i += len;
    }

    let mut chunks = Vec::with_capacity(groups.len());
    let mut warnings = Sink::default();
    for (gi, &(at, len)) in groups.iter().enumerate() {
        let first = &flat[at];
        let last = &flat[at + len - 1];
        let pointer = || format!("/sentences/{}/words/{}", first.sentence, first.token);
        if len == 1 && first.chars > options.max_chars {
            warnings.push_with(|| {
                Diagnostic::warning(
                    diag::WIDE_WORD,
                    format!("{}/text", pointer()),
                    format!("{} of {} characters", quote(&first.display), first.chars),
                    format!("at most {} characters, the width guard", options.max_chars),
                )
                .with_hint(
                    "it is a chunk of its own; check that it fits the frame, or raise the guard",
                )
            });
        }
        let wanted = (last.end + hold).max(first.start + min_display);
        let next_start = groups.get(gi + 1).map(|&(next, _)| flat[next].start);
        let end = next_start.map_or(wanted, |next| wanted.min(next));
        let shown = end - first.start;
        if shown < min_display {
            warnings.push_with(|| {
                let text: Vec<&str> = flat[at..at + len]
                    .iter()
                    .map(|w| w.display.as_str())
                    .collect();
                Diagnostic::warning(
                    diag::SHORT_CHUNK,
                    pointer(),
                    format!(
                        "the chunk {} on screen for {} s",
                        quote(&text.join(" ")),
                        plain_seconds(shown)
                    ),
                    format!(
                        "at least {} s, the minimum display time",
                        plain_seconds(min_display)
                    ),
                )
                .with_hint(format!(
                    "the next chunk starts at {} s and chunks never overlap",
                    plain_seconds(end)
                ))
            });
        }
        chunks.push(Chunk {
            words: flat[at..at + len]
                .iter()
                .map(|w| ChunkWord {
                    text: w.display.clone(),
                    start: seconds(w.start),
                    sentence: w.sentence,
                    token: w.token,
                })
                .collect(),
            end: seconds(end),
        });
    }
    Chunks {
        chunks,
        warnings: warnings.finish_warnings(),
    }
}

/// What a caption shows for a word.
fn display_text(text: &str, options: &ChunkOptions) -> String {
    let cased = if options.lowercase {
        text.to_lowercase()
    } else {
        text.to_string()
    };
    if options.strip_punctuation {
        strip_trailing_punctuation(&cased)
    } else {
        cased
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::{Sentence, Word};

    fn timeline(sentences: &[&[(&str, f64, f64)]]) -> Timeline {
        Timeline::new(
            sentences
                .iter()
                .enumerate()
                .map(|(si, words)| Sentence {
                    id: format!("s{si}"),
                    text: None,
                    words: words
                        .iter()
                        .map(|&(text, start, end)| Word {
                            text: text.to_string(),
                            start,
                            end,
                        })
                        .collect(),
                })
                .collect(),
        )
        .unwrap()
    }

    /// Chunks as `text@start..end`, words of a chunk joined by `+`.
    fn shape(chunks: &Chunks) -> Vec<String> {
        chunks
            .chunks()
            .iter()
            .map(|c| {
                let words: Vec<String> = c
                    .words
                    .iter()
                    .map(|w| format!("{}@{}", w.text, w.start))
                    .collect();
                format!("{}..{}", words.join("+"), c.end)
            })
            .collect()
    }

    #[test]
    fn display_text_keeps_symbols_and_digits() {
        let plain = ChunkOptions::default();
        let styled = ChunkOptions {
            lowercase: true,
            strip_punctuation: true,
            ..ChunkOptions::default()
        };
        for (word, kept, restyled) in [
            ("45%", "45%", "45%"),
            ("$5", "$5", "$5"),
            ("-40", "-40", "-40"),
            (
                "\u{2212}40\u{b0}C",
                "\u{2212}40\u{b0}C",
                "\u{2212}40\u{b0}c",
            ),
            ("3.5", "3.5", "3.5"),
            ("2,000", "2,000", "2,000"),
            ("45%.", "45%.", "45%"),
            ("$5,", "$5,", "$5"),
            ("MW!", "MW!", "mw"),
            ("Lift.", "Lift.", "lift"),
            ("...", "...", "..."),
            ("\u{2014}", "\u{2014}", "\u{2014}"),
            ("\u{130}", "\u{130}", "i\u{307}"),
        ] {
            assert_eq!(display_text(word, &plain), kept, "{word}");
            assert_eq!(display_text(word, &styled), restyled, "{word}");
        }
    }

    #[test]
    fn an_empty_timeline_gives_no_chunks() {
        let chunks = chunk(&timeline(&[]), &ChunkOptions::default());
        assert!(chunks.chunks().is_empty() && chunks.warnings().is_empty());
        assert_eq!(chunks.to_json(), "{\"chunks\": []}\n");
    }

    #[test]
    fn json_is_one_chunk_per_line_in_the_documented_key_order() {
        let t = timeline(&[&[
            ("small", 0.2, 0.45),
            ("push", 0.45, 0.55),
            ("\"q\"", 0.6, 1.0),
        ]]);
        let chunks = chunk(&t, &ChunkOptions::default());
        assert_eq!(
            chunks.to_json(),
            "{\"chunks\": [\n  \
             {\"words\": [{\"text\": \"small\", \"start\": 0.2}, {\"text\": \"push\", \"start\": 0.45}], \"end\": 0.6},\n  \
             {\"words\": [{\"text\": \"\\\"q\\\"\", \"start\": 0.6}], \"end\": 1.3}\n\
             ]}\n"
        );
        let parsed: serde_json::Value = serde_json::from_str(&chunks.to_json()).unwrap();
        assert_eq!(parsed["chunks"][1]["words"][0]["text"], "\"q\"");
        assert_eq!(parsed["chunks"][0]["end"], 0.6);
    }

    #[test]
    fn the_end_is_never_at_or_before_the_last_word_even_with_no_hold_and_no_minimum() {
        let options = ChunkOptions {
            max_hold: Duration::ZERO,
            min_display: Duration::ZERO,
            ..ChunkOptions::default()
        };
        let t = timeline(&[&[("a", 0.0, 0.000001), ("b", 0.000001, 0.000002)]]);
        assert_eq!(shape(&chunk(&t, &options)), ["a@0+b@0.000001..0.000002"]);
    }

    #[test]
    fn huge_durations_do_not_overflow() {
        let options = ChunkOptions {
            max_hold: Duration::MAX,
            min_display: Duration::MAX,
            max_chars: usize::MAX,
            ..ChunkOptions::default()
        };
        let t = timeline(&[&[("a", 86_399.0, 86_399.5), ("b", 86_399.5, 86_400.0)]]);
        let chunks = chunk(&t, &options);
        assert_eq!(shape(&chunks), ["a@86399+b@86399.5..172800"]);
        assert!(chunks.to_json().contains("\"end\": 172800.0"));
    }
}
