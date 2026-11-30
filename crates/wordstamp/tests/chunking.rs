//! Chunking, case by case.

mod common;
use common::*;
use std::time::Duration;
use wordstamp::diag;
use wordstamp::{chunk, ChunkOptions, Chunks, MaxWords};

/// Chunks as `text@start..end`, the words of a chunk joined by `+`.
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

fn texts(chunks: &Chunks) -> Vec<String> {
    chunks.chunks().iter().map(|c| c.text()).collect()
}

fn codes(chunks: &Chunks) -> Vec<(&'static str, &str)> {
    chunks
        .warnings()
        .iter()
        .map(|d| (d.code, d.pointer.as_str()))
        .collect()
}

fn defaults() -> ChunkOptions {
    ChunkOptions::default()
}

#[test]
fn the_defaults_are_the_documented_ones() {
    let d = defaults();
    assert_eq!(d.max_words, MaxWords::Two);
    assert_eq!(d.max_chars, 18);
    assert_eq!(d.max_hold, Duration::from_millis(300));
    assert_eq!(d.min_display, Duration::from_millis(100));
    assert!(!d.lowercase && !d.strip_punctuation);
}

#[test]
fn the_sample_timeline() {
    let chunks = chunk(&lift(), &defaults());
    assert_eq!(
        texts(&chunks),
        [
            "A small",
            "push lifts",
            "a heavy",
            "load.",
            "Oil cannot",
            "be squeezed,",
            "and the",
            "pressure spreads",
            "evenly.",
            "A piston",
            "with 20",
            "times the",
            "area pushes",
            "20 times",
            "harder,",
            "but moves",
            "95% less.",
        ]
    );
    assert!(chunks.warnings().is_empty());
    assert_golden("tests/golden/lift.chunks.json", &chunks.to_json());
}

#[test]
fn a_one_word_sentence_is_one_chunk() {
    let t = timeline(&[
        &[("Stop.", 0.5, 0.9)],
        &[("Now", 0.9, 1.1), ("go.", 1.1, 1.4)],
    ]);
    assert_eq!(
        shape(&chunk(&t, &defaults())),
        ["Stop.@0.5..0.9", "Now@0.9+go.@1.1..1.7"]
    );
    // even a word that does not end a clause is not joined across the sentence end
    let t = timeline(&[&[("Stop", 0.5, 0.9)], &[("now", 0.9, 1.1)]]);
    assert_eq!(
        shape(&chunk(&t, &defaults())),
        ["Stop@0.5..0.9", "now@0.9..1.4"]
    );
    // a timeline of a single word
    let t = timeline(&[&[("Go", 0.0, 0.2)]]);
    assert_eq!(shape(&chunk(&t, &defaults())), ["Go@0..0.5"]);
}

#[test]
fn words_are_never_joined_across_clause_punctuation() {
    for (first, joined) in [
        ("so", true),
        ("so,", false),
        ("so;", false),
        ("so:", false),
        ("so.", false),
        ("so!", false),
        ("so?", false),
        ("so\u{2026}", false),
        ("so\u{2014}", false),
        ("so\u{2013}", false),
        ("so--", false),
        ("so,\"", false),
        ("(so),", false),
        ("so.\u{201d}", false),
        // not clause ends: symbols, decimals, apostrophes, hyphens
        ("45%", true),
        ("$5", true),
        ("3.5", true),
        ("2,000", true),
        ("dogs'", true),
        ("well-", true),
        ("(so)", true),
    ] {
        let t = timeline(&[&[(first, 0.0, 0.3), ("it", 0.3, 0.5)]]);
        let n = chunk(&t, &defaults()).chunks().len();
        assert_eq!(n == 1, joined, "{first}");
    }
    // the punctuation of the second word does not matter
    let t = timeline(&[&[("so", 0.0, 0.3), ("it,", 0.3, 0.5), ("goes", 0.5, 0.8)]]);
    assert_eq!(texts(&chunk(&t, &defaults())), ["so it,", "goes"]);
}

#[test]
fn the_width_guard_forces_one_word_chunks() {
    // 9 + 1 + 9 = 19 characters: one more than the guard
    let t = timeline(&[&[
        ("hydraulic", 0.0, 0.5),
        ("cylinders", 0.5, 1.0),
        ("lift", 1.0, 1.2),
        ("it", 1.2, 1.3),
    ]]);
    let chunks = chunk(&t, &defaults());
    assert_eq!(texts(&chunks), ["hydraulic", "cylinders lift", "it"]);
    assert!(chunks.warnings().is_empty());

    // exactly at the guard the words are joined
    let wider = ChunkOptions {
        max_chars: 19,
        ..defaults()
    };
    assert_eq!(
        texts(&chunk(&t, &wider)),
        ["hydraulic cylinders", "lift it"]
    );

    // a guard smaller than any pair gives one word per chunk
    let narrow = ChunkOptions {
        max_chars: 6,
        ..defaults()
    };
    let chunks = chunk(&t, &narrow);
    assert_eq!(texts(&chunks), ["hydraulic", "cylinders", "lift", "it"]);
    assert_eq!(
        codes(&chunks),
        [
            (diag::WIDE_WORD, "/sentences/0/words/0/text"),
            (diag::WIDE_WORD, "/sentences/0/words/1/text"),
        ]
    );
}

#[test]
fn a_word_wider_than_the_guard_is_kept_whole_and_reported() {
    let t = timeline(&[&[
        ("The", 0.0, 0.2),
        ("electroencephalograph", 0.2, 1.4),
        ("hums.", 1.4, 1.8),
    ]]);
    let chunks = chunk(&t, &defaults());
    assert_eq!(texts(&chunks), ["The", "electroencephalograph", "hums."]);
    let warnings = chunks.warnings();
    assert_eq!(warnings.len(), 1);
    assert_eq!(warnings[0].code, diag::WIDE_WORD);
    assert_eq!(warnings[0].severity, wordstamp::Severity::Warning);
    assert_eq!(warnings[0].pointer, "/sentences/0/words/1/text");
    assert_eq!(
        warnings[0].found,
        "\"electroencephalograph\" of 21 characters"
    );
    assert_eq!(
        warnings[0].expected,
        "at most 18 characters, the width guard"
    );
}

#[test]
fn the_guard_counts_characters_not_bytes() {
    // 9 + 1 + 8 characters, 28 bytes
    let t = timeline(&[&[
        (
            "\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}",
            0.0,
            0.5,
        ),
        (
            "\u{65e5}\u{672c}\u{8a9e}\u{65e5}\u{672c}\u{8a9e}\u{65e5}\u{672c}",
            0.5,
            1.0,
        ),
    ]]);
    assert_eq!(chunk(&t, &defaults()).chunks().len(), 1);
}

#[test]
fn numbers_and_symbols_are_shown_exactly() {
    let t = timeline(&[&[
        ("Costs", 0.0, 0.3),
        ("$5,", 0.3, 0.6),
        ("or", 0.7, 0.8),
        ("45%", 0.8, 1.2),
        ("less:", 1.2, 1.5),
        ("-40", 1.6, 2.0),
        ("to", 2.0, 2.1),
        ("\u{2212}3.5\u{b0}C.", 2.1, 2.8),
        ("About", 3.0, 3.3),
        ("2,000", 3.3, 3.8),
        ("kg", 3.8, 4.0),
        ("(1/2", 4.0, 4.3),
        ("ton)!", 4.3, 4.6),
    ]]);
    assert_eq!(
        texts(&chunk(&t, &defaults())),
        [
            "Costs $5,",
            "or 45%",
            "less:",
            "-40 to",
            "\u{2212}3.5\u{b0}C.",
            "About 2,000",
            "kg (1/2",
            "ton)!",
        ]
    );
    let stripped = ChunkOptions {
        strip_punctuation: true,
        ..defaults()
    };
    // the grouping is the same; only what is shown changes
    assert_eq!(
        texts(&chunk(&t, &stripped)),
        [
            "Costs $5",
            "or 45%",
            "less",
            "-40 to",
            "\u{2212}3.5\u{b0}C",
            "About 2,000",
            "kg (1/2",
            "ton)",
        ]
    );
    let lower = ChunkOptions {
        lowercase: true,
        ..defaults()
    };
    assert_eq!(
        texts(&chunk(&t, &lower)),
        [
            "costs $5,",
            "or 45%",
            "less:",
            "-40 to",
            "\u{2212}3.5\u{b0}c.",
            "about 2,000",
            "kg (1/2",
            "ton)!",
        ]
    );
}

#[test]
fn stripping_changes_the_width_that_is_guarded() {
    // 9 + 1 + 9 characters as written, 9 + 1 + 7 once the exclamation marks are dropped
    let t = timeline(&[&[("pressures", 0.0, 0.5), ("spreads!!", 0.5, 1.0)]]);
    assert_eq!(chunk(&t, &defaults()).chunks().len(), 2);
    let stripped = ChunkOptions {
        strip_punctuation: true,
        ..defaults()
    };
    assert_eq!(texts(&chunk(&t, &stripped)), ["pressures spreads"]);
}

#[test]
fn stripping_never_leaves_a_chunk_that_shows_nothing() {
    // a zero-width space in front of the full stop: with the stop removed nothing would be drawn
    let t = timeline(&[&[("\u{200b}.", 0.0, 0.4), ("So.", 1.0, 1.4)]]);
    let stripped = ChunkOptions {
        strip_punctuation: true,
        ..defaults()
    };
    assert_eq!(texts(&chunk(&t, &stripped)), ["\u{200b}.", "So"]);
}

#[test]
fn a_gap_between_sentences_leaves_the_screen_empty() {
    let t = timeline(&[
        &[("It", 0.0, 0.2), ("lifts.", 0.2, 0.7)],
        &[("Then", 3.0, 3.3), ("it", 3.3, 3.4), ("stops.", 3.4, 3.9)],
    ]);
    // the first chunk leaves 0.3 s after its last word, not when the next sentence starts
    assert_eq!(
        shape(&chunk(&t, &defaults())),
        [
            "It@0+lifts.@0.2..1",
            "Then@3+it@3.3..3.4",
            "stops.@3.4..4.2"
        ]
    );
    // with a shorter gap the next chunk cuts the hold
    let t = timeline(&[
        &[("It", 0.0, 0.2), ("lifts.", 0.2, 0.7)],
        &[("Then", 0.8, 1.1)],
    ]);
    assert_eq!(
        shape(&chunk(&t, &defaults())),
        ["It@0+lifts.@0.2..0.8", "Then@0.8..1.4"]
    );
    let no_hold = ChunkOptions {
        max_hold: Duration::ZERO,
        ..defaults()
    };
    assert_eq!(
        shape(&chunk(&t, &no_hold)),
        ["It@0+lifts.@0.2..0.7", "Then@0.8..1.1"]
    );
}

#[test]
fn a_pause_longer_than_the_hold_is_not_bridged() {
    // 0.3 s of silence is still joined, a microsecond more is not
    let t = timeline(&[&[("wait", 0.0, 0.4), ("here", 0.7, 1.0)]]);
    assert_eq!(shape(&chunk(&t, &defaults())), ["wait@0+here@0.7..1.3"]);
    let t = timeline(&[&[("wait", 0.0, 0.4), ("here", 0.700001, 1.0)]]);
    assert_eq!(
        shape(&chunk(&t, &defaults())),
        ["wait@0..0.7", "here@0.700001..1.3"]
    );
    // a longer hold bridges it
    let patient = ChunkOptions {
        max_hold: Duration::from_secs(2),
        ..defaults()
    };
    assert_eq!(shape(&chunk(&t, &patient)), ["wait@0+here@0.700001..3"]);
}

#[test]
fn words_closer_than_the_minimum_display_time() {
    // "No," cannot be joined with what follows and the next word starts 0.06 s after it:
    // the chunk ends there, shorter than the minimum, and a warning says so
    let t = timeline(&[&[("No,", 1.0, 1.05), ("wait", 1.06, 1.4), ("here.", 1.4, 1.8)]]);
    let chunks = chunk(&t, &defaults());
    assert_eq!(shape(&chunks), ["No,@1..1.06", "wait@1.06+here.@1.4..2.1"]);
    let warnings = chunks.warnings();
    assert_eq!(
        codes(&chunks),
        [(diag::SHORT_CHUNK, "/sentences/0/words/0")]
    );
    assert_eq!(warnings[0].found, "the chunk \"No,\" on screen for 0.06 s");
    assert_eq!(
        warnings[0].expected,
        "at least 0.1 s, the minimum display time"
    );
    assert_eq!(
        warnings[0].hint.as_deref(),
        Some("the next chunk starts at 1.06 s and chunks never overlap")
    );

    // two short words that can be joined are one chunk, shown long enough: no warning
    let t = timeline(&[&[("a", 1.0, 1.04), ("b", 1.04, 1.08), ("sea", 1.4, 1.8)]]);
    let chunks = chunk(&t, &defaults());
    assert_eq!(shape(&chunks), ["a@1+b@1.04..1.38", "sea@1.4..2.1"]);
    assert!(chunks.warnings().is_empty());

    // a lowered minimum accepts the short chunk
    let t = timeline(&[&[("No,", 1.0, 1.05), ("wait", 1.06, 1.4)]]);
    let lenient = ChunkOptions {
        min_display: Duration::from_millis(60),
        ..defaults()
    };
    assert!(chunk(&t, &lenient).warnings().is_empty());
}

#[test]
fn the_minimum_display_time_extends_a_chunk_into_silence() {
    let no_hold = ChunkOptions {
        max_hold: Duration::ZERO,
        min_display: Duration::from_millis(500),
        ..defaults()
    };
    // alone: extended to the minimum
    let t = timeline(&[&[("Go.", 1.0, 1.2)]]);
    assert_eq!(shape(&chunk(&t, &no_hold)), ["Go.@1..1.5"]);
    // followed after the minimum: extended to the minimum, no warning
    let t = timeline(&[&[("Go.", 1.0, 1.2)], &[("Now.", 1.7, 2.6)]]);
    let chunks = chunk(&t, &no_hold);
    assert_eq!(shape(&chunks), ["Go.@1..1.5", "Now.@1.7..2.6"]);
    assert!(chunks.warnings().is_empty());
    // followed sooner: extended only up to the next chunk, with a warning
    let t = timeline(&[&[("Go.", 1.0, 1.2)], &[("Now.", 1.3, 2.6)]]);
    let chunks = chunk(&t, &no_hold);
    assert_eq!(shape(&chunks), ["Go.@1..1.3", "Now.@1.3..2.6"]);
    assert_eq!(
        codes(&chunks),
        [(diag::SHORT_CHUNK, "/sentences/0/words/0")]
    );
    // the minimum is measured from the first word of a chunk
    let t = timeline(&[&[("Go", 1.0, 1.1), ("on.", 1.1, 1.2)]]);
    assert_eq!(shape(&chunk(&t, &no_hold)), ["Go@1+on.@1.1..1.5"]);
}

#[test]
fn one_word_per_chunk_on_request() {
    let single = ChunkOptions {
        max_words: MaxWords::One,
        ..defaults()
    };
    let chunks = chunk(&lift(), &single);
    assert_eq!(chunks.chunks().len(), 31);
    assert!(chunks.chunks().iter().all(|c| c.words.len() == 1));
    // each word stays until the next one starts
    assert_eq!(
        shape(&chunks)[..4],
        [
            "A@0.1..0.2",
            "small@0.2..0.45",
            "push@0.45..0.85",
            "lifts@0.85..1.1"
        ]
    );
    assert_golden("tests/golden/lift.per-word.chunks.json", &chunks.to_json());
}

#[test]
fn lowercase_is_off_unless_asked_for() {
    let t = timeline(&[&[
        ("NASA", 0.0, 0.4),
        ("Says", 0.4, 0.7),
        ("\u{c9}T\u{c9}.", 0.7, 1.0),
    ]]);
    assert_eq!(
        texts(&chunk(&t, &defaults())),
        ["NASA Says", "\u{c9}T\u{c9}."]
    );
    let lower = ChunkOptions {
        lowercase: true,
        ..defaults()
    };
    assert_eq!(texts(&chunk(&t, &lower)), ["nasa says", "\u{e9}t\u{e9}."]);
}

#[test]
fn chunks_remember_where_their_words_came_from() {
    let chunks = chunk(&lift(), &defaults());
    let last = chunks.chunks().last().unwrap();
    let places: Vec<(usize, usize)> = last.words.iter().map(|w| (w.sentence, w.token)).collect();
    assert_eq!(places, [(2, 13), (2, 14)]);
    assert_eq!(last.start(), 9.96);
}

#[test]
fn the_same_input_gives_the_same_bytes() {
    let styled = ChunkOptions {
        lowercase: true,
        strip_punctuation: true,
        max_chars: 12,
        ..defaults()
    };
    let first = chunk(&lift(), &styled);
    let second = chunk(&lift(), &styled);
    assert_eq!(first, second);
    assert_eq!(first.to_json(), second.to_json());
    assert_golden("tests/golden/lift.styled.chunks.json", &first.to_json());
}

#[test]
fn the_json_has_exactly_the_documented_shape() {
    let json: serde_json::Value =
        serde_json::from_str(&chunk(&lift(), &defaults()).to_json()).unwrap();
    let top = json.as_object().unwrap();
    assert_eq!(top.keys().collect::<Vec<_>>(), ["chunks"]);
    let chunks = top["chunks"].as_array().unwrap();
    assert_eq!(chunks.len(), 17);
    let mut previous_end = 0.0;
    for c in chunks {
        let c = c.as_object().unwrap();
        let mut keys: Vec<&String> = c.keys().collect();
        keys.sort();
        assert_eq!(keys, ["end", "words"]);
        let words = c["words"].as_array().unwrap();
        assert!((1..=2).contains(&words.len()));
        let mut last_start = previous_end;
        for w in words {
            let w = w.as_object().unwrap();
            let mut keys: Vec<&String> = w.keys().collect();
            keys.sort();
            assert_eq!(keys, ["start", "text"]);
            assert!(!w["text"].as_str().unwrap().trim().is_empty());
            let start = w["start"].as_f64().unwrap();
            // in time order, and not before the chunk in front has left
            assert!(start >= last_start);
            last_start = start;
        }
        let end = c["end"].as_f64().unwrap();
        assert!(end > last_start);
        previous_end = end;
    }
}

#[test]
fn warnings_are_listed_up_to_a_thousand_and_the_chunks_are_complete() {
    // every word ends a clause and is on screen for 0.02 s: a warning for each but the last
    let short = |n: u32| chunk(&ticking(n, "tick.", 0.02), &defaults());
    let chunks = short(1001);
    assert_eq!(chunks.chunks().len(), 1001);
    assert_eq!(chunks.warnings().len(), 1000);
    assert!(chunks
        .warnings()
        .iter()
        .all(|d| d.code == diag::SHORT_CHUNK));

    for n in [1002, 30_000] {
        let chunks = short(n);
        assert_eq!(chunks.chunks().len(), n as usize);
        let warnings = chunks.warnings();
        assert_eq!(warnings.len(), 1001, "{n}");
        assert_eq!(warnings[999].pointer, "/sentences/0/words/999");
        let last = &warnings[1000];
        assert_eq!(last.code, diag::TOO_MANY_WARNINGS);
        assert_eq!(last.severity, wordstamp::Severity::Warning);
        assert_eq!(last.pointer, "");
        assert_eq!(last.found, "more than 1000 warnings");
        assert_eq!(last.expected, "at most 1000, the most that are listed");
        assert_eq!(
            last.hint.as_deref(),
            Some("the output is complete; only the list of warnings was cut")
        );
        // the last chunk is as it would be in a short timeline
        let end = chunks.chunks().last().unwrap().end;
        assert!(
            (end - (f64::from(n - 1) * 0.02 + 0.31)).abs() < 1e-9,
            "{end}"
        );
    }

    // both kinds of warning share the one limit: a word wider than the guard, shown too briefly
    let both = chunk(&ticking(2000, "electroencephalograph.", 0.02), &defaults());
    let codes: Vec<&str> = both.warnings().iter().map(|d| d.code).collect();
    assert_eq!(codes.len(), 1001);
    assert_eq!(
        codes[..4],
        [
            diag::WIDE_WORD,
            diag::SHORT_CHUNK,
            diag::WIDE_WORD,
            diag::SHORT_CHUNK
        ]
    );
    assert_eq!(codes[1000], diag::TOO_MANY_WARNINGS);
    assert_eq!(
        codes
            .iter()
            .filter(|c| **c == diag::TOO_MANY_WARNINGS)
            .count(),
        1
    );
}
