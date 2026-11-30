//! Anchors: a position in the script that resolves to a time only while the script still says the
//! same word there.

use crate::diag::{self, Diagnostic};
use crate::json::quote;
use crate::text::strip_trailing_punctuation;
use crate::timeline::Timeline;

/// A word in the script, named by sentence, position and text.
///
/// The text is the safeguard. An index alone would silently point at a different word after a word
/// is inserted in front of it; with the text, [`Timeline::resolve`] fails instead.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Anchor {
    /// The id of the sentence.
    pub sentence: String,
    /// The position of the word in its sentence, counted from 0.
    pub token: usize,
    /// The word expected at that position. Trailing `. , ; : ! ?` and `…` are ignored on both
    /// sides, so `load` matches `load.`; everything else, including capitals, must be equal.
    pub text: String,
}

/// The word an anchor resolved to.
#[derive(Clone, Debug, PartialEq)]
pub struct Resolved {
    /// When the word starts, in seconds.
    pub start: f64,
    /// When the word ends, in seconds.
    pub end: f64,
    /// The index of the sentence in the timeline.
    pub sentence: usize,
    /// The index of the word in its sentence.
    pub token: usize,
    /// The word's text in the timeline.
    pub text: String,
}

impl Resolved {
    /// JSON pointer to the word in the timeline, for example `/sentences/0/words/2`.
    pub fn pointer(&self) -> String {
        format!("/sentences/{}/words/{}", self.sentence, self.token)
    }
}

/// The form in which an anchor text and a word are compared.
fn comparable(text: &str) -> String {
    strip_trailing_punctuation(text)
}

fn list(positions: &[usize]) -> String {
    let names: Vec<String> = positions.iter().map(usize::to_string).collect();
    match names.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => names.join(""),
    }
}

impl Timeline {
    /// Resolves an anchor to the time of its word.
    ///
    /// Fails with one diagnostic when the sentence id is unknown, the position is beyond the
    /// sentence, or the word at that position is not the anchor's text. When the text is found
    /// elsewhere in the sentence the hint says where.
    ///
    /// ```
    /// use wordstamp::{Anchor, Timeline};
    /// let timeline = Timeline::from_json(
    ///     r#"{"format": "wordstamp/timeline/0.0", "sentences": [{"id": "s01",
    ///         "words": [{"text": "Push", "start": 0.1, "end": 0.4},
    ///                   {"text": "here.", "start": 0.4, "end": 0.9}]}]}"#,
    /// )
    /// .unwrap();
    /// let anchor = |token, text: &str| Anchor { sentence: "s01".into(), token, text: text.into() };
    /// assert_eq!(timeline.resolve(&anchor(1, "here")).unwrap().start, 0.4);
    /// assert_eq!(timeline.resolve(&anchor(0, "here")).unwrap_err().code, "WS0203");
    /// ```
    pub fn resolve(&self, anchor: &Anchor) -> Result<Resolved, Diagnostic> {
        let sentences = self.sentences();
        let Some(si) = sentences.iter().position(|s| s.id == anchor.sentence) else {
            let ids: Vec<&str> = sentences.iter().map(|s| s.id.as_str()).collect();
            let expected = match ids.len() {
                0 => "nothing: the timeline has no sentences".to_string(),
                1..=8 => format!("one of: {}", ids.join(", ")),
                n => format!("one of {n} ids: {}, ...", ids[..8].join(", ")),
            };
            return Err(Diagnostic::error(
                diag::ANCHOR_SENTENCE,
                "/sentences",
                format!("no sentence with the id {}", quote(&anchor.sentence)),
                expected,
            ));
        };
        let sentence = &sentences[si];
        let wanted = comparable(&anchor.text);
        let elsewhere: Vec<usize> = sentence
            .words
            .iter()
            .enumerate()
            .filter(|(wi, w)| *wi != anchor.token && comparable(&w.text) == wanted)
            .map(|(wi, _)| wi)
            .collect();
        let moved = |d: Diagnostic| match elsewhere.len() {
            0 => d.with_hint(format!(
                "sentence {} no longer has that word; point the anchor at a word it has",
                quote(&sentence.id)
            )),
            1 => d.with_hint(format!(
                "{} is token {} of the sentence now",
                quote(&anchor.text),
                elsewhere[0]
            )),
            _ => d.with_hint(format!(
                "{} is at tokens {} of the sentence",
                quote(&anchor.text),
                list(&elsewhere)
            )),
        };
        let words_pointer = format!("/sentences/{si}/words");
        let Some(word) = sentence.words.get(anchor.token) else {
            let count = sentence.words.len();
            return Err(moved(Diagnostic::error(
                diag::ANCHOR_TOKEN,
                words_pointer,
                format!(
                    "token {} asked of a sentence of {count} words",
                    anchor.token
                ),
                format!("a token from 0 to {}", count.saturating_sub(1)),
            )));
        };
        if comparable(&word.text) != wanted {
            return Err(moved(Diagnostic::error(
                diag::ANCHOR_TEXT,
                format!("{words_pointer}/{}/text", anchor.token),
                quote(&word.text),
                format!("{}, the text of the anchor", quote(&anchor.text)),
            )));
        }
        Ok(Resolved {
            start: word.start,
            end: word.end,
            sentence: si,
            token: anchor.token,
            text: word.text.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::{Sentence, Word};

    fn timeline() -> Timeline {
        let word = |text: &str, start: f64, end: f64| Word {
            text: text.to_string(),
            start,
            end,
        };
        Timeline::new(vec![
            Sentence {
                id: "s01".to_string(),
                text: Some("A small push lifts a heavy load.".to_string()),
                words: vec![
                    word("A", 0.1, 0.18),
                    word("small", 0.2, 0.45),
                    word("push", 0.45, 0.8),
                    word("lifts", 0.85, 1.1),
                    word("a", 1.1, 1.18),
                    word("heavy", 1.2, 1.5),
                    word("load.", 1.5, 1.95),
                ],
            },
            Sentence {
                id: "s02".to_string(),
                text: None,
                words: vec![
                    word("push,", 2.4, 2.7),
                    word("then", 2.7, 2.9),
                    word("push", 2.9, 3.2),
                    word("-40%", 3.2, 3.6),
                ],
            },
        ])
        .unwrap()
    }

    fn anchor(sentence: &str, token: usize, text: &str) -> Anchor {
        Anchor {
            sentence: sentence.to_string(),
            token,
            text: text.to_string(),
        }
    }

    #[test]
    fn resolves_to_the_word_at_the_position() {
        let t = timeline();
        let r = t.resolve(&anchor("s01", 2, "push")).unwrap();
        assert_eq!((r.start, r.end), (0.45, 0.8));
        assert_eq!(r.pointer(), "/sentences/0/words/2");
        assert_eq!(r.text, "push");
        let r = t.resolve(&anchor("s02", 2, "push")).unwrap();
        assert_eq!((r.start, r.sentence, r.token), (2.9, 1, 2));
    }

    #[test]
    fn trailing_punctuation_is_ignored_on_both_sides() {
        let t = timeline();
        assert_eq!(t.resolve(&anchor("s01", 6, "load")).unwrap().start, 1.5);
        assert_eq!(t.resolve(&anchor("s01", 6, "load.")).unwrap().start, 1.5);
        assert_eq!(t.resolve(&anchor("s01", 6, "load!")).unwrap().start, 1.5);
        assert_eq!(t.resolve(&anchor("s01", 2, "push,")).unwrap().start, 0.45);
        assert_eq!(t.resolve(&anchor("s02", 0, "push")).unwrap().start, 2.4);
    }

    #[test]
    fn capitals_and_symbols_are_not_ignored() {
        let t = timeline();
        for (token, text) in [(0, "a"), (2, "Push"), (6, "Load")] {
            let d = t.resolve(&anchor("s01", token, text)).unwrap_err();
            assert_eq!(d.code, diag::ANCHOR_TEXT, "{text}");
        }
        for text in ["40%", "-40", "40", "\u{2212}40%"] {
            let d = t.resolve(&anchor("s02", 3, text)).unwrap_err();
            assert_eq!(d.code, diag::ANCHOR_TEXT, "{text}");
        }
        assert!(t.resolve(&anchor("s02", 3, "-40%")).is_ok());
    }

    #[test]
    fn a_shifted_word_fails_and_the_hint_says_where_it_went() {
        let t = timeline();
        let d = t.resolve(&anchor("s01", 1, "push")).unwrap_err();
        assert_eq!(d.code, diag::ANCHOR_TEXT);
        assert_eq!(d.pointer, "/sentences/0/words/1/text");
        assert_eq!(d.found, "\"small\"");
        assert_eq!(d.expected, "\"push\", the text of the anchor");
        assert_eq!(
            d.hint.as_deref(),
            Some("\"push\" is token 2 of the sentence now")
        );

        let d = t.resolve(&anchor("s01", 3, "pull")).unwrap_err();
        assert!(d.hint.unwrap().contains("no longer has that word"));

        let d = t.resolve(&anchor("s02", 1, "push")).unwrap_err();
        assert_eq!(
            d.hint.as_deref(),
            Some("\"push\" is at tokens 0 and 2 of the sentence")
        );
    }

    #[test]
    fn a_position_beyond_the_sentence_fails() {
        let t = timeline();
        let d = t.resolve(&anchor("s01", 7, "load")).unwrap_err();
        assert_eq!(d.code, diag::ANCHOR_TOKEN);
        assert_eq!(d.pointer, "/sentences/0/words");
        assert_eq!(d.found, "token 7 asked of a sentence of 7 words");
        assert_eq!(d.expected, "a token from 0 to 6");
        assert_eq!(
            d.hint.as_deref(),
            Some("\"load\" is token 6 of the sentence now")
        );
        let d = t.resolve(&anchor("s01", usize::MAX, "x")).unwrap_err();
        assert_eq!(d.code, diag::ANCHOR_TOKEN);
    }

    #[test]
    fn an_unknown_sentence_fails_and_names_the_ids() {
        let t = timeline();
        let d = t.resolve(&anchor("s1", 0, "A")).unwrap_err();
        assert_eq!(d.code, diag::ANCHOR_SENTENCE);
        assert_eq!(d.pointer, "/sentences");
        assert_eq!(d.expected, "one of: s01, s02");
        assert_eq!(d.hint, None);
        let empty = Timeline::new(Vec::new()).unwrap();
        let d = empty.resolve(&anchor("s01", 0, "A")).unwrap_err();
        assert_eq!(d.expected, "nothing: the timeline has no sentences");
    }

    #[test]
    fn an_empty_anchor_text_matches_nothing() {
        let t = timeline();
        let d = t.resolve(&anchor("s01", 0, "")).unwrap_err();
        assert_eq!(d.code, diag::ANCHOR_TEXT);
        assert_eq!(d.expected, "\"\", the text of the anchor");
    }
}
