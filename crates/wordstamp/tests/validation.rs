//! Every validation rule has a fixture that breaks it, and every fixture's diagnostics are pinned:
//! the codes and pointers here, the full wording in the `.expected` file beside the fixture.

mod common;
use common::*;
use wordstamp::diag::{self, CODES};
use wordstamp::{Severity, Timeline};

/// Fixture name, then the diagnostics it must produce, in order.
const INVALID: &[(&str, &[(&str, &str)])] = &[
    (
        "bad-id",
        &[
            (diag::BAD_ID, "/sentences/0/id"),
            (diag::BAD_ID, "/sentences/1/id"),
            (diag::BAD_ID, "/sentences/2/id"),
            (diag::BAD_ID, "/sentences/3/id"),
            (diag::BAD_ID, "/sentences/4/id"),
        ],
    ),
    (
        "duplicate-id",
        &[
            (diag::DUPLICATE_ID, "/sentences/2/id"),
            (diag::DUPLICATE_ID, "/sentences/3/id"),
        ],
    ),
    (
        "duplicate-key",
        &[
            (diag::DUPLICATE_KEY, "/sentences/0/id"),
            (diag::DUPLICATE_KEY, "/sentences/0/words/0/start"),
            (diag::DUPLICATE_KEY, "/sentences"),
        ],
    ),
    (
        "empty-word",
        &[
            (diag::EMPTY_WORD, "/sentences/0/words/0/text"),
            (diag::EMPTY_WORD, "/sentences/0/words/1/text"),
            (diag::EMPTY_WORD, "/sentences/0/words/2/text"),
            (diag::EMPTY_WORD, "/sentences/0/words/3/text"),
        ],
    ),
    ("format-other-name", &[(diag::FORMAT, "/format")]),
    ("format-other-version", &[(diag::FORMAT, "/format")]),
    (
        "many-problems",
        &[
            (diag::FORMAT, "/format"),
            (diag::WORD_ORDER, "/sentences/0/words/2/start"),
            (diag::UNKNOWN_KEY, "/sentences/0/words/3/score"),
            (diag::WORD_SPAN, "/sentences/0/words/4"),
            (diag::TEXT_MISMATCH, "/sentences/0/words"),
            (diag::DUPLICATE_ID, "/sentences/1/id"),
            (diag::EMPTY_WORD, "/sentences/1/words/0/text"),
            (diag::MISSING_KEY, "/sentences/1/words/1"),
            (diag::UNKNOWN_KEY, "/sentences/1/words/1/strat"),
            (diag::WORD_SPACE, "/sentences/1/words/1/text"),
            (diag::TIME_RANGE, "/sentences/1/words/1/end"),
        ],
    ),
    (
        "missing-key",
        &[
            (diag::MISSING_KEY, ""),
            (diag::MISSING_KEY, "/sentences/0"),
            (diag::MISSING_KEY, "/sentences/0/words/0"),
            (diag::MISSING_KEY, "/sentences/1"),
            (diag::MISSING_KEY, "/sentences/2/words/0"),
            (diag::MISSING_KEY, "/sentences/2/words/1"),
        ],
    ),
    ("missing-sentences", &[(diag::MISSING_KEY, "")]),
    (
        "one-wrong-end",
        &[(diag::WORD_ORDER, "/sentences/0/words/2/start")],
    ),
    (
        "sentence-without-words",
        &[
            (diag::NO_WORDS, "/sentences/0/words"),
            (diag::NO_WORDS, "/sentences/1/words"),
        ],
    ),
    (
        "sentences-overlap",
        &[(diag::WORD_ORDER, "/sentences/1/words/0/start")],
    ),
    ("syntax-empty-file", &[(diag::SYNTAX, "")]),
    ("syntax-number-too-large", &[(diag::SYNTAX, "")]),
    ("syntax-trailing-text", &[(diag::SYNTAX, "")]),
    ("syntax-unclosed", &[(diag::SYNTAX, "")]),
    (
        "text-case-and-punctuation",
        &[
            (diag::TEXT_MISMATCH, "/sentences/0/words/0/text"),
            (diag::TEXT_MISMATCH, "/sentences/1/words/1/text"),
            (diag::TEXT_MISMATCH, "/sentences/2/words/2/text"),
        ],
    ),
    (
        "text-word-added-at-end",
        &[
            (diag::TEXT_MISMATCH, "/sentences/0/words"),
            (diag::TEXT_MISMATCH, "/sentences/1/words"),
        ],
    ),
    (
        "text-word-changed",
        &[(diag::TEXT_MISMATCH, "/sentences/0/words/5/text")],
    ),
    (
        "text-word-inserted",
        &[(diag::TEXT_MISMATCH, "/sentences/0/words/1/text")],
    ),
    (
        "time-in-milliseconds",
        &[
            (diag::TIME_RANGE, "/sentences/0/words/1/start"),
            (diag::TIME_RANGE, "/sentences/0/words/1/end"),
        ],
    ),
    (
        "time-negative",
        &[
            (diag::TIME_RANGE, "/sentences/0/words/0/start"),
            (diag::TIME_RANGE, "/sentences/0/words/1/end"),
        ],
    ),
    (
        "unknown-key",
        &[
            (diag::UNKNOWN_KEY, "/audio"),
            (diag::UNKNOWN_KEY, "/sentences/0/speaker"),
            (diag::UNKNOWN_KEY, "/sentences/0/words/0/confidence"),
            (diag::UNKNOWN_KEY, "/sentences/1/word"),
            (diag::UNKNOWN_KEY, "/sentences/1/words/0/ends"),
        ],
    ),
    (
        "word-ends-before-it-starts",
        &[
            (diag::WORD_SPAN, "/sentences/0/words/0"),
            (diag::WORD_SPAN, "/sentences/0/words/1"),
            (diag::WORD_SPAN, "/sentences/0/words/2"),
        ],
    ),
    (
        "word-with-space",
        &[
            (diag::WORD_SPACE, "/sentences/0/words/0/text"),
            (diag::WORD_SPACE, "/sentences/0/words/1/text"),
            (diag::WORD_SPACE, "/sentences/0/words/2/text"),
            (diag::WORD_SPACE, "/sentences/0/words/3/text"),
            (diag::WORD_SPACE, "/sentences/0/words/4/text"),
        ],
    ),
    (
        "words-out-of-order",
        &[(diag::WORD_ORDER, "/sentences/0/words/1/start")],
    ),
    (
        "words-overlap",
        &[(diag::WORD_ORDER, "/sentences/0/words/1/start")],
    ),
    (
        "wrong-type",
        &[
            (diag::WRONG_TYPE, "/format"),
            (diag::WRONG_TYPE, "/sentences/0/id"),
            (diag::WRONG_TYPE, "/sentences/0/text"),
            (diag::WRONG_TYPE, "/sentences/0/words/0/start"),
            (diag::WRONG_TYPE, "/sentences/0/words/0/end"),
            (diag::WRONG_TYPE, "/sentences/0/words/1"),
            (diag::WRONG_TYPE, "/sentences/1/words"),
            (diag::WRONG_TYPE, "/sentences/2/text"),
            (diag::WRONG_TYPE, "/sentences/2/words/0/text"),
            (diag::WRONG_TYPE, "/sentences/2/words/0/start"),
            (diag::WRONG_TYPE, "/sentences/2/words/0/end"),
            (diag::WRONG_TYPE, "/sentences/3"),
        ],
    ),
    ("wrong-type-sentences", &[(diag::WRONG_TYPE, "/sentences")]),
    ("wrong-type-top-level", &[(diag::WRONG_TYPE, "")]),
];

#[test]
fn every_invalid_fixture_reports_exactly_its_problems() {
    let on_disk: Vec<String> = fixtures("invalid").into_iter().map(|(n, _)| n).collect();
    let listed: Vec<&str> = INVALID.iter().map(|(n, _)| *n).collect();
    assert_eq!(on_disk, listed, "the table and the directory must agree");

    for (name, expected) in INVALID {
        let text = read(&format!("tests/fixtures/invalid/{name}.json"));
        let diagnostics = Timeline::from_json(&text).expect_err(name);
        let got: Vec<(&str, &str)> = diagnostics
            .iter()
            .map(|d| (d.code, d.pointer.as_str()))
            .collect();
        assert_eq!(&got, expected, "{name}");
        for d in &diagnostics {
            assert_eq!(d.severity, Severity::Error, "{name}: {d}");
            assert!(!d.found.is_empty() && !d.expected.is_empty(), "{name}: {d}");
            let (_, severity, _) = CODES
                .iter()
                .find(|(code, _, _)| *code == d.code)
                .unwrap_or_else(|| panic!("{} is not in CODES", d.code));
            assert_eq!(*severity, Severity::Error);
        }
        let lines: String = diagnostics.iter().map(|d| format!("{d}\n")).collect();
        assert_golden(&format!("tests/fixtures/invalid/{name}.expected"), &lines);
    }
}

#[test]
fn every_timeline_rule_has_a_fixture() {
    // the codes a timeline file can produce; anchors, chunking and export have their own tests
    let rules: Vec<&str> = CODES
        .iter()
        .map(|(code, _, _)| *code)
        .filter(|code| code.starts_with("WS00") || code.starts_with("WS01"))
        // not a rule but the end of a list that was cut; a fixture for it would be a thousand
        // lines, so its file is made in `more_problems_than_are_listed`
        .filter(|code| *code != diag::TOO_MANY)
        // the same for a list of warnings, which no timeline file is refused for
        .filter(|code| *code != diag::TOO_MANY_WARNINGS)
        .collect();
    assert_eq!(rules.len(), 15);
    for rule in rules {
        assert!(
            INVALID
                .iter()
                .any(|(_, expected)| expected.iter().any(|(code, _)| *code == rule)),
            "no fixture produces {rule}"
        );
    }
}

#[test]
fn more_problems_than_are_listed() {
    // every word of this file has the same mistake: its times are in milliseconds
    let words: Vec<String> = (0..700)
        .map(|n| {
            format!(
                "{{\"text\": \"w\", \"start\": {}, \"end\": {}}}",
                90_000 + n * 400,
                90_300 + n * 400
            )
        })
        .collect();
    let text = format!(
        "{{\"format\": \"wordstamp/timeline/0.0\", \"sentences\": [{{\"id\": \"s01\", \"words\": [{}]}}]}}",
        words.join(", ")
    );
    let diagnostics = Timeline::from_json(&text).expect_err("1400 problems");
    // two per word: the first 500 words are listed, then the list says that it stops
    assert_eq!(diagnostics.len(), 1001);
    for (n, d) in diagnostics[..1000].iter().enumerate() {
        let key = if n % 2 == 0 { "start" } else { "end" };
        assert_eq!(d.code, diag::TIME_RANGE);
        assert_eq!(d.pointer, format!("/sentences/0/words/{}/{key}", n / 2));
    }
    let last = &diagnostics[1000];
    assert_eq!(last.code, diag::TOO_MANY);
    assert_eq!(last.severity, Severity::Error);
    assert_eq!(last.pointer, "");
    assert!(CODES.iter().any(|(code, _, _)| *code == diag::TOO_MANY));

    // with 500 such words every problem is listed and nothing is added
    let text = format!(
        "{{\"format\": \"wordstamp/timeline/0.0\", \"sentences\": [{{\"id\": \"s01\", \"words\": [{}]}}]}}",
        words[..500].join(", ")
    );
    let diagnostics = Timeline::from_json(&text).expect_err("1000 problems");
    assert_eq!(diagnostics.len(), 1000);
    assert!(diagnostics.iter().all(|d| d.code == diag::TIME_RANGE));
}

#[test]
fn every_valid_fixture_loads_and_writes_back_the_same_timeline() {
    let mut seen = 0;
    for (name, path) in fixtures("valid") {
        let text = std::fs::read_to_string(&path).unwrap();
        let timeline = Timeline::from_json(&text).unwrap_or_else(|d| panic!("{name}: {d:#?}"));
        let written = timeline.to_json();
        let again = Timeline::from_json(&written).unwrap_or_else(|d| panic!("{name}: {d:#?}"));
        assert_eq!(again, timeline, "{name}");
        assert_eq!(again.to_json(), written, "{name}");
        seen += 1;
    }
    assert_eq!(seen, 7);
    assert_eq!(lift().word_count(), 31);
}

#[test]
fn number_forms_and_key_order_do_not_matter() {
    let timeline = load("tests/fixtures/valid/key-order-and-number-forms.json");
    let sentence = &timeline.sentences()[0];
    assert_eq!(sentence.id, "s.01_a-b");
    let times: Vec<(f64, f64)> = sentence.words.iter().map(|w| (w.start, w.end)).collect();
    assert_eq!(times, [(0.0, 0.5), (0.5, 1.0)]);
    assert_eq!(timeline.duration(), 1.0);
}

#[test]
fn a_timeline_without_sentences_is_valid_and_empty() {
    let timeline = load("tests/fixtures/valid/no-sentences.json");
    assert!(timeline.sentences().is_empty());
    assert_eq!((timeline.word_count(), timeline.duration()), (0, 0.0));
}

#[test]
fn symbols_and_scripts_are_kept_exactly() {
    let timeline = load("tests/fixtures/valid/unicode-and-symbols.json");
    let words: Vec<&str> = timeline
        .sentences()
        .iter()
        .flat_map(|s| s.words.iter().map(|w| w.text.as_str()))
        .collect();
    assert_eq!(
        words,
        [
            "Na\u{ef}ve",
            "caf\u{e9}:",
            "45%",
            "of",
            "$5",
            "is",
            "\u{2212}40\u{b0}C,",
            "or",
            "3.5\u{d7}",
            "2,000",
            "kg.",
            "\u{65e5}\u{672c}\u{8a9e}",
            "\u{2014}",
            "\u{bf}qu\u{e9}?",
            "\u{201c}Yes.\u{201d}",
        ]
    );
}

#[test]
fn loading_never_panics_on_damaged_input() {
    // every prefix and a few thousand single-byte changes of a valid file
    let good = read("timelines/lift.json");
    let bytes = good.as_bytes();
    for cut in 0..bytes.len() {
        let _ = Timeline::from_slice(&bytes[..cut]);
    }
    let mut rng = Rng(7);
    for _ in 0..4000 {
        let mut damaged = bytes.to_vec();
        for _ in 0..=rng.below(3) {
            let at = rng.below(damaged.len() as u64) as usize;
            damaged[at] = match rng.below(6) {
                0 => b'"',
                1 => b'{',
                2 => b'-',
                3 => b'9',
                4 => 0xff,
                _ => rng.below(256) as u8,
            };
        }
        if let Err(diagnostics) = Timeline::from_slice(&damaged) {
            assert!(!diagnostics.is_empty());
        }
    }
}
