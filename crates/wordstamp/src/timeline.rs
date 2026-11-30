//! The word timeline: sentences, their words and when each word is spoken.

use crate::diag::{self, Diagnostic, Sink};
use crate::json::{self, is_invisible, quote, Object};
use crate::time::{self, micros, plain_seconds, MAX_TIME_SECONDS};
use serde_json::Value;
use std::collections::BTreeMap;

/// The value of `format` in a timeline file this crate reads and writes.
pub const TIMELINE_FORMAT: &str = "wordstamp/timeline/0.0";

/// The longest sentence id, in characters.
const MAX_ID_LENGTH: usize = 64;

const SENTENCE_KEYS: &str = "an object with \"id\", \"words\" and optionally \"text\"";
const WORD_KEYS: &str = "an object with \"text\", \"start\" and \"end\"";
const TIME: &str = "a time from 0 to 86400 seconds";

/// One word: what a caption shows for it, and when it is spoken.
#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    /// The display text, exactly as a caption shows it: `push`, `lift.`, `45%`, `$5`, `-40`.
    pub text: String,
    /// When the word starts, in seconds.
    pub start: f64,
    /// When the word ends, in seconds.
    pub end: f64,
}

/// One sentence of the script and its words.
#[derive(Clone, Debug, PartialEq)]
pub struct Sentence {
    /// Identifier, unique in the timeline: 1 to 64 characters from `A-Z a-z 0-9 _ . -`.
    pub id: String,
    /// The sentence as written in the script. When present, the words must be this text split at
    /// white space.
    pub text: Option<String>,
    /// The words in the order they are spoken.
    pub words: Vec<Word>,
}

/// A validated word timeline.
///
/// A value of this type has passed every rule of the format, so the functions that take one cannot
/// fail on its content. Build one with [`Timeline::from_json`] or [`Timeline::new`]; both report
/// the problems they find together, not only the first.
///
/// Times are rounded to the nearest microsecond when a timeline is built.
#[derive(Clone, Debug, PartialEq)]
pub struct Timeline {
    sentences: Vec<Sentence>,
}

impl Timeline {
    /// Reads a timeline from JSON text, strictly: unknown and repeated keys are errors.
    ///
    /// On failure the problems found are returned together: repeated keys first, then the rest
    /// from the top of the document to the bottom. The list stops at 1000 problems; when there
    /// are more, the check ends there and the list is closed by one
    /// [`TOO_MANY`](crate::diag::TOO_MANY) diagnostic.
    ///
    /// ```
    /// let timeline = wordstamp::Timeline::from_json(
    ///     r#"{"format": "wordstamp/timeline/0.0", "sentences": [{"id": "s01", "text": "Push here.",
    ///         "words": [{"text": "Push", "start": 0.1, "end": 0.4},
    ///                   {"text": "here.", "start": 0.4, "end": 0.9}]}]}"#,
    /// )
    /// .unwrap();
    /// assert_eq!(timeline.word_count(), 2);
    /// ```
    pub fn from_json(text: &str) -> Result<Timeline, Vec<Diagnostic>> {
        // a byte order mark in front of the document is not part of it
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let mut checker = Checker::default();
        let sentences = read_document(text, &mut checker);
        match sentences {
            Some(sentences) if checker.diagnostics.is_empty() => Ok(Timeline { sentences }),
            _ => Err(checker.diagnostics.finish()),
        }
    }

    /// Reads a timeline from bytes. Bytes that are not UTF-8 are reported as a diagnostic.
    pub fn from_slice(bytes: &[u8]) -> Result<Timeline, Vec<Diagnostic>> {
        match std::str::from_utf8(bytes) {
            Ok(text) => Timeline::from_json(text),
            Err(e) => Err(vec![Diagnostic::error(
                diag::SYNTAX,
                "",
                format!("bytes that are not UTF-8 at offset {}", e.valid_up_to()),
                "a JSON document in UTF-8",
            )]),
        }
    }

    /// Builds a timeline from sentences, applying the same rules as [`Timeline::from_json`] and
    /// the same limit of 1000 listed problems.
    ///
    /// Pointers in the diagnostics refer to the JSON form of the timeline.
    pub fn new(sentences: Vec<Sentence>) -> Result<Timeline, Vec<Diagnostic>> {
        let mut checker = Checker::default();
        let mut checked = Vec::with_capacity(sentences.len());
        for (si, sentence) in sentences.into_iter().enumerate() {
            if checker.diagnostics.is_full() {
                break;
            }
            let pointer = json::item("/sentences", si);
            checker.id(&sentence.id, &json::child(&pointer, "id"));
            let words_pointer = json::child(&pointer, "words");
            if sentence.words.is_empty() {
                checker.no_words(&words_pointer);
            }
            let mut words: Vec<Option<Word>> = Vec::with_capacity(sentence.words.len());
            for (wi, w) in sentence.words.iter().enumerate() {
                if checker.diagnostics.is_full() {
                    // nothing more is listed, so nothing more is looked at
                    break;
                }
                words.push(checker.word(
                    &json::item(&words_pointer, wi),
                    Some(&w.text),
                    Some(w.start),
                    Some(w.end),
                ));
            }
            if let Some(text) = &sentence.text {
                let texts: Vec<Option<&str>> = sentence
                    .words
                    .iter()
                    .map(|w| Some(w.text.as_str()))
                    .collect();
                checker.sentence_text(text, &texts, &words_pointer);
            }
            checked.push(Sentence {
                id: sentence.id,
                text: sentence.text,
                words: words.into_iter().flatten().collect(),
            });
        }
        if checker.diagnostics.is_empty() {
            Ok(Timeline { sentences: checked })
        } else {
            Err(checker.diagnostics.finish())
        }
    }

    /// The sentences, in order.
    pub fn sentences(&self) -> &[Sentence] {
        &self.sentences
    }

    /// The number of words in all sentences.
    pub fn word_count(&self) -> usize {
        self.sentences.iter().map(|s| s.words.len()).sum()
    }

    /// When the last word ends, in seconds; 0 for a timeline without words.
    pub fn duration(&self) -> f64 {
        self.sentences
            .iter()
            .rev()
            .find_map(|s| s.words.last())
            .map_or(0.0, |w| w.end)
    }

    /// The timeline as JSON text, one word per line. Reading the result with
    /// [`Timeline::from_json`] gives an equal timeline.
    pub fn to_json(&self) -> String {
        let mut out = String::new();
        out.push_str("{\n  \"format\": ");
        out.push_str(&json::literal(TIMELINE_FORMAT));
        if self.sentences.is_empty() {
            out.push_str(",\n  \"sentences\": []\n}\n");
            return out;
        }
        out.push_str(",\n  \"sentences\": [\n");
        for (si, sentence) in self.sentences.iter().enumerate() {
            out.push_str("    {\n      \"id\": ");
            out.push_str(&json::literal(&sentence.id));
            if let Some(text) = &sentence.text {
                out.push_str(",\n      \"text\": ");
                out.push_str(&json::literal(text));
            }
            out.push_str(",\n      \"words\": [\n");
            for (wi, word) in sentence.words.iter().enumerate() {
                out.push_str("        {\"text\": ");
                out.push_str(&json::literal(&word.text));
                out.push_str(", \"start\": ");
                out.push_str(&time::json_seconds(time::micros_clamped(word.start)));
                out.push_str(", \"end\": ");
                out.push_str(&time::json_seconds(time::micros_clamped(word.end)));
                out.push('}');
                out.push_str(if wi + 1 < sentence.words.len() {
                    ",\n"
                } else {
                    "\n"
                });
            }
            out.push_str("      ]\n    }");
            out.push_str(if si + 1 < self.sentences.len() {
                ",\n"
            } else {
                "\n"
            });
        }
        out.push_str("  ]\n}\n");
        out
    }
}

/// Walks the JSON document. Returns the sentences that could be read; the caller accepts them only
/// when no diagnostic was produced.
fn read_document(text: &str, checker: &mut Checker) -> Option<Vec<Sentence>> {
    let document = json::parse(text, &mut checker.diagnostics)?;
    let sink = &mut checker.diagnostics;
    let mut top = Object::open(
        &document,
        "",
        "an object with \"format\" and \"sentences\"",
        sink,
    )?;
    if let Some((v, p)) = top.req("format", "with the format name", sink) {
        if let Some(name) = json::string(v, &p, "the string \"wordstamp/timeline/0.0\"", sink) {
            if name != TIMELINE_FORMAT {
                let mut d = Diagnostic::error(
                    diag::FORMAT,
                    p,
                    quote(name),
                    format!("\"{TIMELINE_FORMAT}\""),
                );
                if name.starts_with("wordstamp/timeline/") {
                    d = d.with_hint(format!(
                        "this version of wordstamp reads only {TIMELINE_FORMAT}"
                    ));
                }
                sink.push(d);
            }
        }
    }
    let list = top
        .req("sentences", "with an array of sentences", sink)
        .and_then(|(v, p)| json::array(v, &p, "an array of sentences", sink).map(|a| (a, p)));
    top.close(sink);
    let (items, list_pointer) = list?;
    let mut sentences = Vec::with_capacity(items.len());
    for (si, value) in items.iter().enumerate() {
        if checker.diagnostics.is_full() {
            // more problems than are listed: the rest of the file is not looked at
            break;
        }
        let pointer = json::item(&list_pointer, si);
        if let Some(sentence) = read_sentence(value, &pointer, checker) {
            sentences.push(sentence);
        }
    }
    Some(sentences)
}

fn read_sentence(value: &Value, pointer: &str, checker: &mut Checker) -> Option<Sentence> {
    let mut object = Object::open(value, pointer, SENTENCE_KEYS, &mut checker.diagnostics)?;
    let id = object
        .req("id", "with the sentence id", &mut checker.diagnostics)
        .and_then(|(v, p)| {
            let id = json::string(v, &p, "a sentence id as a string", &mut checker.diagnostics)?;
            checker.id(id, &p);
            Some(id.to_string())
        });
    // `text` may be left out; when it is there it must be a string
    let text = match object.opt("text") {
        None => Some(None),
        Some((v, p)) => json::string(
            v,
            &p,
            "the sentence as a string (or leave \"text\" out)",
            &mut checker.diagnostics,
        )
        .map(|s| Some(s.to_string())),
    };
    let words_key = object
        .req("words", "with an array of words", &mut checker.diagnostics)
        .and_then(|(v, p)| {
            json::array(v, &p, "an array of words", &mut checker.diagnostics).map(|a| (a, p))
        });
    object.close(&mut checker.diagnostics);
    let (items, words_pointer) = words_key?;
    if items.is_empty() {
        checker.no_words(&words_pointer);
    }
    let mut texts: Vec<Option<&str>> = Vec::with_capacity(items.len());
    let mut words: Vec<Option<Word>> = Vec::with_capacity(items.len());
    for (wi, value) in items.iter().enumerate() {
        if checker.diagnostics.is_full() {
            break;
        }
        let wp = json::item(&words_pointer, wi);
        let Some(mut w) = Object::open(value, &wp, WORD_KEYS, &mut checker.diagnostics) else {
            texts.push(None);
            words.push(None);
            continue;
        };
        let word_text = w
            .req("text", "with the display text", &mut checker.diagnostics)
            .and_then(|(v, p)| {
                json::string(
                    v,
                    &p,
                    "the display text as a string",
                    &mut checker.diagnostics,
                )
            });
        let start = w
            .req(
                "start",
                "with the start in seconds",
                &mut checker.diagnostics,
            )
            .and_then(|(v, p)| {
                json::number(v, &p, "a number of seconds", &mut checker.diagnostics)
            });
        let end = w
            .req("end", "with the end in seconds", &mut checker.diagnostics)
            .and_then(|(v, p)| {
                json::number(v, &p, "a number of seconds", &mut checker.diagnostics)
            });
        w.close(&mut checker.diagnostics);
        texts.push(word_text);
        words.push(checker.word(&wp, word_text, start, end));
    }
    if let Some(Some(text)) = &text {
        checker.sentence_text(text, &texts, &words_pointer);
    }
    Some(Sentence {
        id: id?,
        text: text?,
        words: words.into_iter().collect::<Option<Vec<Word>>>()?,
    })
}

/// The rules of the format beyond its JSON shape. Fed sentence by sentence and word by word, so
/// that the diagnostics come out in that order.
#[derive(Default)]
struct Checker {
    diagnostics: Sink,
    /// Sentence ids seen so far, with the pointer of the first use.
    ids: BTreeMap<String, String>,
    /// End and pointer of the latest word whose end could be read.
    previous: Option<(u64, String)>,
}

impl Checker {
    fn id(&mut self, id: &str, pointer: &str) {
        let length = id.chars().count();
        let well_formed = (1..=MAX_ID_LENGTH).contains(&length)
            && id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'));
        if !well_formed {
            self.diagnostics.push(Diagnostic::error(
                diag::BAD_ID,
                pointer,
                quote(id),
                "1 to 64 characters from A-Z a-z 0-9 _ . -",
            ));
            return;
        }
        match self.ids.get(id) {
            Some(first) => self.diagnostics.push(
                Diagnostic::error(
                    diag::DUPLICATE_ID,
                    pointer,
                    format!("the id {} a second time", quote(id)),
                    "an id no other sentence has",
                )
                .with_hint(format!("it is first used at {first}")),
            ),
            None => {
                self.ids.insert(id.to_string(), pointer.to_string());
            }
        }
    }

    fn no_words(&mut self, words_pointer: &str) {
        self.diagnostics.push(
            Diagnostic::error(
                diag::NO_WORDS,
                words_pointer,
                "a sentence without words",
                "at least one word",
            )
            .with_hint("remove the sentence, or give it its words"),
        );
    }

    /// Checks one word. Returns it, with its times rounded to the microsecond, when its text and
    /// both times are acceptable.
    fn word(
        &mut self,
        pointer: &str,
        text: Option<&str>,
        start: Option<f64>,
        end: Option<f64>,
    ) -> Option<Word> {
        let text = text.filter(|t| self.word_text(t, &json::child(pointer, "text")));
        let start_us = start.and_then(|t| self.time(t, &json::child(pointer, "start")));
        let end_us = end.and_then(|t| self.time(t, &json::child(pointer, "end")));
        let mut span_ok = false;
        if let (Some(s), Some(e)) = (start_us, end_us) {
            span_ok = s < e;
            if !span_ok {
                self.diagnostics.push(Diagnostic::error(
                    diag::WORD_SPAN,
                    pointer,
                    format!(
                        "a word that starts at {} s and ends at {} s",
                        plain_seconds(s),
                        plain_seconds(e)
                    ),
                    "a start before the end, by at least a microsecond",
                ));
            }
        }
        let mut order_ok = true;
        if let (Some(s), Some((previous_end, previous_pointer))) = (start_us, &self.previous) {
            if s < *previous_end {
                order_ok = false;
                self.diagnostics.push(
                    Diagnostic::error(
                        diag::WORD_ORDER,
                        json::child(pointer, "start"),
                        format!(
                            "a start at {} s while the word before it ends at {} s",
                            plain_seconds(s),
                            plain_seconds(*previous_end)
                        ),
                        format!(
                            "a start at {} s or later: words are in time order and do not overlap",
                            plain_seconds(*previous_end)
                        ),
                    )
                    .with_hint(format!("the word before it is {previous_pointer}")),
                );
            }
        }
        if let Some(e) = end_us {
            // compare the next word with this one, not with the latest end seen, so that one wrong
            // time is reported once and not again for every word after it
            self.previous = Some((e, pointer.to_string()));
        }
        match (text, start_us, end_us) {
            (Some(text), Some(s), Some(e)) if span_ok && order_ok => Some(Word {
                text: text.to_string(),
                start: time::seconds(s),
                end: time::seconds(e),
            }),
            _ => None,
        }
    }

    fn word_text(&mut self, text: &str, pointer: &str) -> bool {
        match classify(text) {
            TextKind::Plain => true,
            TextKind::Empty => {
                let found = if text.is_empty() {
                    "an empty string".to_string()
                } else {
                    format!("{}, which shows nothing", quote(text))
                };
                self.diagnostics.push(
                    Diagnostic::error(diag::EMPTY_WORD, pointer, found, "a word with visible text")
                        .with_hint("remove the word; a pause needs no entry"),
                );
                false
            }
            TextKind::Spaced(c) => {
                let what = if c.is_whitespace() {
                    "white space"
                } else {
                    "a control character"
                };
                self.diagnostics.push(
                    Diagnostic::error(
                        diag::WORD_SPACE,
                        pointer,
                        format!("{} with {what} (U+{:04X})", quote(text), c as u32),
                        "one word without white space or control characters",
                    )
                    .with_hint("give each word its own entry and times"),
                );
                false
            }
        }
    }

    fn time(&mut self, seconds: f64, pointer: &str) -> Option<u64> {
        let us = micros(seconds);
        if us.is_none() {
            let mut d = Diagnostic::error(diag::TIME_RANGE, pointer, show_number(seconds), TIME);
            if seconds.is_finite() && seconds > MAX_TIME_SECONDS {
                d = d.with_hint("times are in seconds, not milliseconds");
            }
            self.diagnostics.push(d);
        }
        us
    }

    /// Checks that the words are the sentence text split at white space. `texts` holds the word
    /// texts as given, `None` where one could not be read.
    fn sentence_text(&mut self, text: &str, texts: &[Option<&str>], words_pointer: &str) {
        // a word whose own text is missing or malformed already has a diagnostic; comparing the
        // sentence against it would only repeat it
        let plain: Option<Vec<&str>> = texts
            .iter()
            .map(|t| t.filter(|t| classify(t) == TextKind::Plain))
            .collect();
        let Some(words) = plain else { return };
        if words.is_empty() {
            return;
        }
        let tokens: Vec<&str> = text.split_whitespace().collect();
        let hint = "the words must be the text split at white space; time the sentence again after editing it";
        if let Some(at) = (0..tokens.len().min(words.len())).find(|&i| tokens[i] != words[i]) {
            self.diagnostics.push(
                Diagnostic::error(
                    diag::TEXT_MISMATCH,
                    json::child(&json::item(words_pointer, at), "text"),
                    quote(words[at]),
                    format!("{}, token {at} of the sentence text", quote(tokens[at])),
                )
                .with_hint(hint),
            );
        } else if tokens.len() != words.len() {
            let count = |n: usize| match n {
                1 => "1 word".to_string(),
                n => format!("{n} words"),
            };
            let goes_on = if tokens.len() > words.len() {
                format!("the text goes on with {}", quote(tokens[words.len()]))
            } else {
                format!("the words go on with {}", quote(words[tokens.len()]))
            };
            self.diagnostics.push(
                Diagnostic::error(
                    diag::TEXT_MISMATCH,
                    words_pointer,
                    count(words.len()),
                    format!(
                        "{}, one for each token of the sentence text ({goes_on})",
                        count(tokens.len())
                    ),
                )
                .with_hint(hint),
            );
        }
    }
}

/// What the text of a word is, by the rules of the format.
#[derive(Clone, Copy, PartialEq, Eq)]
enum TextKind {
    /// Shows something and holds together.
    Plain,
    /// Empty, or made only of characters that draw nothing.
    Empty,
    /// Contains this white space or control character.
    Spaced(char),
}

fn classify(text: &str) -> TextKind {
    let blank = |c: char| c.is_whitespace() || c.is_control();
    if !text.chars().any(|c| !blank(c) && !is_invisible(c)) {
        TextKind::Empty
    } else if let Some(c) = text.chars().find(|c| blank(*c)) {
        TextKind::Spaced(c)
    } else {
        TextKind::Plain
    }
}

/// A number for the `found` part of a diagnostic: whole numbers without a fraction, huge ones in
/// scientific notation.
fn show_number(n: f64) -> String {
    if n.is_finite() && n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{n:.0}")
    } else {
        format!("{n:?}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diag::Severity;

    fn word(text: &str, start: f64, end: f64) -> Word {
        Word {
            text: text.to_string(),
            start,
            end,
        }
    }

    fn sentence(id: &str, text: Option<&str>, words: Vec<Word>) -> Sentence {
        Sentence {
            id: id.to_string(),
            text: text.map(str::to_string),
            words,
        }
    }

    fn codes(result: Result<Timeline, Vec<Diagnostic>>) -> Vec<(&'static str, String)> {
        result
            .err()
            .unwrap_or_default()
            .into_iter()
            .map(|d| {
                assert_eq!(d.severity, Severity::Error);
                (d.code, d.pointer)
            })
            .collect()
    }

    #[test]
    fn a_built_timeline_reads_back_equal() {
        let timeline = Timeline::new(vec![
            sentence(
                "s01",
                Some("  Push   \"here\".\n"),
                vec![word("Push", 0.1, 0.4), word("\"here\".", 0.4, 0.9)],
            ),
            sentence("s02", None, vec![word("45%", 1.0, 1.0000014)]),
        ])
        .unwrap();
        assert_eq!(timeline.word_count(), 3);
        // rounded to the microsecond
        assert_eq!(timeline.duration(), 1.000001);
        let text = timeline.to_json();
        assert_eq!(Timeline::from_json(&text).unwrap(), timeline);
        assert!(text.contains("{\"text\": \"\\\"here\\\".\", \"start\": 0.4, \"end\": 0.9}"));
        assert!(text.ends_with("}\n"));
    }

    #[test]
    fn an_empty_timeline_is_valid() {
        let timeline = Timeline::new(Vec::new()).unwrap();
        assert_eq!(timeline.duration(), 0.0);
        assert_eq!(
            timeline.to_json(),
            "{\n  \"format\": \"wordstamp/timeline/0.0\",\n  \"sentences\": []\n}\n"
        );
        assert_eq!(Timeline::from_json(&timeline.to_json()).unwrap(), timeline);
    }

    #[test]
    fn times_that_are_not_finite_are_refused() {
        // JSON cannot carry these, so the rule is exercised through the constructor
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -0.5, 86_400.5] {
            let got = codes(Timeline::new(vec![sentence(
                "s01",
                None,
                vec![word("a", bad, 1.0)],
            )]));
            assert_eq!(
                got,
                [(diag::TIME_RANGE, "/sentences/0/words/0/start".to_string())],
                "{bad}"
            );
        }
        let got =
            Timeline::new(vec![sentence("s", None, vec![word("a", 0.0, f64::NAN)])]).unwrap_err();
        assert_eq!(got[0].found, "NaN");
        assert_eq!(got[0].pointer, "/sentences/0/words/0/end");
    }

    #[test]
    fn the_constructor_applies_every_rule() {
        let got = codes(Timeline::new(vec![
            sentence("", None, vec![]),
            sentence("s 1", None, vec![word("", 0.0, 0.1)]),
            sentence("a", None, vec![word("two words", 0.1, 0.2)]),
            sentence("a", None, vec![word("x", 0.3, 0.3)]),
            sentence("b", Some("one two"), vec![word("one", 0.2, 0.5)]),
        ]));
        assert_eq!(
            got,
            [
                (diag::BAD_ID, "/sentences/0/id".to_string()),
                (diag::NO_WORDS, "/sentences/0/words".to_string()),
                (diag::BAD_ID, "/sentences/1/id".to_string()),
                (diag::EMPTY_WORD, "/sentences/1/words/0/text".to_string()),
                (diag::WORD_SPACE, "/sentences/2/words/0/text".to_string()),
                (diag::DUPLICATE_ID, "/sentences/3/id".to_string()),
                (diag::WORD_SPAN, "/sentences/3/words/0".to_string()),
                (diag::WORD_ORDER, "/sentences/4/words/0/start".to_string()),
                (diag::TEXT_MISMATCH, "/sentences/4/words".to_string()),
            ]
        );
    }

    #[test]
    fn a_file_with_problems_without_end_is_listed_up_to_the_limit() {
        use crate::diag::MAX_PROBLEMS;
        let document = |sentences: &str| {
            format!("{{\"format\": \"{TIMELINE_FORMAT}\", \"sentences\": [{sentences}]}}")
        };
        // exactly as many problems as are listed: all of them, and no closing line
        let numbers = |n: usize| vec!["0"; n].join(",");
        let got = Timeline::from_json(&document(&numbers(MAX_PROBLEMS))).unwrap_err();
        assert_eq!(got.len(), MAX_PROBLEMS);
        assert!(got.iter().all(|d| d.code == diag::WRONG_TYPE));

        // one more, and many more: the first thousand, then the note that the check stopped
        for n in [MAX_PROBLEMS + 1, 50 * MAX_PROBLEMS] {
            let got = Timeline::from_json(&document(&numbers(n))).unwrap_err();
            assert_eq!(got.len(), MAX_PROBLEMS + 1, "{n}");
            assert_eq!(got[0].pointer, "/sentences/0");
            assert_eq!(got[MAX_PROBLEMS - 1].pointer, "/sentences/999");
            let last = &got[MAX_PROBLEMS];
            assert_eq!((last.code, last.pointer.as_str()), (diag::TOO_MANY, ""));
            assert_eq!(last.found, "more than 1000 problems");
        }

        // the same inside one sentence: every word has three problems
        let words = vec!["{\"text\": \"\", \"start\": -1, \"end\": 90000}"; 2000].join(",");
        let one_sentence = format!("{{\"id\": \"s\", \"words\": [{words}]}}");
        let got = Timeline::from_json(&document(&one_sentence)).unwrap_err();
        assert_eq!(got.len(), MAX_PROBLEMS + 1);
        assert_eq!(got[MAX_PROBLEMS - 1].pointer, "/sentences/0/words/333/text");
        assert_eq!(got[MAX_PROBLEMS].code, diag::TOO_MANY);

        // and through the constructor
        let many = (0..3 * MAX_PROBLEMS)
            .map(|_| sentence("", None, vec![word("a", 0.0, 1.0)]))
            .collect();
        let got = Timeline::new(many).unwrap_err();
        assert_eq!(got.len(), MAX_PROBLEMS + 1);
        assert_eq!(got[MAX_PROBLEMS].code, diag::TOO_MANY);
        let one = sentence(
            "s",
            None,
            (0..2 * MAX_PROBLEMS).map(|_| word("", 0.0, 1.0)).collect(),
        );
        let got = Timeline::new(vec![one]).unwrap_err();
        assert_eq!(got.len(), MAX_PROBLEMS + 1);
        assert_eq!(got[MAX_PROBLEMS].code, diag::TOO_MANY);
    }

    #[test]
    fn one_wrong_time_is_reported_once() {
        // the second word's end is a typing mistake; only the word after it is out of order
        let got = codes(Timeline::new(vec![sentence(
            "s",
            None,
            vec![
                word("a", 0.0, 0.2),
                word("b", 0.2, 40.0),
                word("c", 0.4, 0.6),
                word("d", 0.6, 0.8),
                word("e", 0.8, 1.0),
            ],
        )]));
        assert_eq!(
            got,
            [(diag::WORD_ORDER, "/sentences/0/words/2/start".to_string())]
        );
    }

    #[test]
    fn words_may_touch_but_not_overlap_by_a_microsecond() {
        assert!(Timeline::new(vec![sentence(
            "s",
            None,
            vec![word("a", 0.0, 0.3), word("b", 0.3, 0.6)]
        )])
        .is_ok());
        // binary noise below half a microsecond is not an overlap
        assert!(Timeline::new(vec![sentence(
            "s",
            None,
            vec![word("a", 0.0, 0.1 + 0.2), word("b", 0.3, 0.6)]
        )])
        .is_ok());
        let got = codes(Timeline::new(vec![sentence(
            "s",
            None,
            vec![word("a", 0.0, 0.300001), word("b", 0.3, 0.6)],
        )]));
        assert_eq!(
            got,
            [(diag::WORD_ORDER, "/sentences/0/words/1/start".to_string())]
        );
    }

    #[test]
    fn sentence_text_is_compared_token_by_token() {
        let words = || vec![word("A", 0.0, 0.1), word("push.", 0.1, 0.2)];
        for ok in ["A push.", " A\tpush. ", "A\u{a0}push.\n"] {
            assert!(
                Timeline::new(vec![sentence("s", Some(ok), words())]).is_ok(),
                "{ok:?}"
            );
        }
        for (bad, pointer) in [
            ("a push.", "/sentences/0/words/0/text"),
            ("A push", "/sentences/0/words/1/text"),
            ("A small push.", "/sentences/0/words/1/text"),
            ("A push. Twice.", "/sentences/0/words"),
            ("A", "/sentences/0/words"),
            ("", "/sentences/0/words"),
        ] {
            let got = codes(Timeline::new(vec![sentence("s", Some(bad), words())]));
            assert_eq!(got, [(diag::TEXT_MISMATCH, pointer.to_string())], "{bad:?}");
        }
    }

    #[test]
    fn invisible_words_are_empty_words() {
        for text in ["", " ", "\u{200b}", "\u{feff}\u{2060}", "\t\n"] {
            let got = codes(Timeline::new(vec![sentence(
                "s",
                None,
                vec![word(text, 0.0, 0.1)],
            )]));
            assert_eq!(
                got,
                [(diag::EMPTY_WORD, "/sentences/0/words/0/text".to_string())],
                "{text:?}"
            );
        }
        for text in ["a b", "a\u{a0}b", "a\nb", "a\u{0}", "a\u{2028}b", "\u{85}x"] {
            let got = codes(Timeline::new(vec![sentence(
                "s",
                None,
                vec![word(text, 0.0, 0.1)],
            )]));
            assert_eq!(
                got,
                [(diag::WORD_SPACE, "/sentences/0/words/0/text".to_string())],
                "{text:?}"
            );
        }
    }

    #[test]
    fn a_byte_order_mark_in_front_is_ignored() {
        let plain = Timeline::new(vec![sentence("s", None, vec![word("a", 0.0, 0.1)])]).unwrap();
        let marked = format!("\u{feff}{}", plain.to_json());
        assert_eq!(Timeline::from_json(&marked).unwrap(), plain);
        assert_eq!(Timeline::from_slice(marked.as_bytes()).unwrap(), plain);
        // only one, and only in front
        let twice = format!("\u{feff}{marked}");
        assert_eq!(
            Timeline::from_json(&twice).unwrap_err()[0].code,
            diag::SYNTAX
        );
    }

    #[test]
    fn bytes_that_are_not_utf8_are_a_diagnostic() {
        let got = Timeline::from_slice(b"{\"format\": \"\xff\"}").unwrap_err();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].code, diag::SYNTAX);
        assert!(got[0].found.contains("offset 12"), "{}", got[0].found);
    }
}
