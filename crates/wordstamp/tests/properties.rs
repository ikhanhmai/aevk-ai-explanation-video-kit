//! Randomised checks with a fixed seed: the same few hundred timelines on every run.

mod common;
use common::*;
use std::time::Duration;
use wordstamp::{
    ass, chunk, srt, webvtt, Anchor, AssOptions, ChunkOptions, Chunks, MaxWords, Sentence,
    Timeline, Word,
};

const CASES: u64 = 400;

/// Words that exercise punctuation, symbols, other scripts and every character an export format
/// treats specially.
const WORDS: &[&str] = &[
    "a",
    "I",
    "the",
    "push",
    "small",
    "pressure",
    "hydraulic",
    "electroencephalograph",
    "lift.",
    "squeezed,",
    "so;",
    "Note:",
    "why?",
    "No!",
    "wait\u{2026}",
    "end.\"",
    "(twice),",
    "push\u{2014}",
    "\u{2014}",
    "45%",
    "$5",
    "-40",
    "\u{2212}3.5\u{b0}C",
    "2,000",
    "3.5",
    "U.S.",
    "NASA",
    "na\u{ef}ve",
    "\u{65e5}\u{672c}\u{8a9e}",
    "{x}",
    "}{",
    "a-->b",
    "-->",
    "<i>",
    "&amp;",
    "R&D",
    "a\\Nb",
    "\\h",
    "back\\",
    "{\\an8}",
    "...",
];

fn random_timeline(rng: &mut Rng) -> Timeline {
    let mut sentences = Vec::new();
    // microseconds; kept as integers so that the expected values below are exact
    let mut clock: u64 = rng.below(2_000_000);
    for si in 0..rng.below(6) {
        let mut words = Vec::new();
        for _ in 0..1 + rng.below(9) {
            let gap = match rng.below(10) {
                0..=4 => 0,
                5 => 1,
                6 => rng.below(1_000),
                7 | 8 => rng.below(400_000),
                _ => rng.below(3_000_000),
            };
            let length = match rng.below(10) {
                0 => 1,
                1 => 1 + rng.below(2_000),
                2 => 1 + rng.below(20_000),
                _ => 40_000 + rng.below(700_000),
            };
            let start = clock + gap;
            let end = start + length;
            clock = end;
            words.push(Word {
                text: rng.pick(WORDS).to_string(),
                start: start as f64 / 1e6,
                end: end as f64 / 1e6,
            });
        }
        let text = rng.chance(50).then(|| {
            let separators = [" ", "  ", "\n", "\t", " \u{a0}"];
            let mut text = String::new();
            for w in &words {
                text.push_str(&w.text);
                let separator: &&str = rng.pick(&separators);
                text.push_str(separator);
            }
            text
        });
        sentences.push(Sentence {
            id: format!("s{si:02}"),
            text,
            words,
        });
        clock += rng.below(2) * rng.below(4_000_000);
    }
    Timeline::new(sentences)
        .unwrap_or_else(|d| panic!("the generator made an invalid timeline: {d:#?}"))
}

fn random_options(rng: &mut Rng) -> ChunkOptions {
    ChunkOptions {
        max_words: if rng.chance(25) {
            MaxWords::One
        } else {
            MaxWords::Two
        },
        max_chars: *rng.pick(&[1, 6, 10, 14, 18, 18, 18, 30, 1000]),
        max_hold: Duration::from_micros(*rng.pick(&[0, 1, 50_000, 300_000, 300_000, 2_000_000])),
        min_display: Duration::from_micros(*rng.pick(&[0, 1_000, 100_000, 100_000, 500_000])),
        lowercase: rng.chance(30),
        strip_punctuation: rng.chance(30),
    }
}

fn micros(seconds: f64) -> u64 {
    (seconds * 1e6).round() as u64
}

/// The timeline's words in order: sentence index, token index, the word.
fn flat(timeline: &Timeline) -> Vec<(usize, usize, &Word)> {
    timeline
        .sentences()
        .iter()
        .enumerate()
        .flat_map(|(si, s)| s.words.iter().enumerate().map(move |(wi, w)| (si, wi, w)))
        .collect()
}

/// The rules for joining two words, written out again independently of the library.
fn may_join(
    first: &Word,
    second: &Word,
    same_sentence: bool,
    shown: (&str, &str),
    o: &ChunkOptions,
) -> bool {
    let tail = first
        .text
        .trim_end_matches(['"', '\'', '\u{201d}', '\u{2019}', ')', ']', '}', '\u{bb}']);
    let ends_clause = tail.ends_with([
        '.', ',', ';', ':', '!', '?', '\u{2026}', '\u{2014}', '\u{2013}',
    ]) || tail.ends_with("--");
    o.max_words == MaxWords::Two
        && same_sentence
        && !ends_clause
        && shown.0.chars().count() + 1 + shown.1.chars().count() <= o.max_chars
        && micros(second.start) - micros(first.end) <= o.max_hold.as_micros() as u64
}

fn check_chunks(timeline: &Timeline, options: &ChunkOptions, chunks: &Chunks, case: u64) {
    let words = flat(timeline);
    let list = chunks.chunks();

    // every word exactly once, in order
    let covered: Vec<(usize, usize)> = list
        .iter()
        .flat_map(|c| c.words.iter().map(|w| (w.sentence, w.token)))
        .collect();
    let all: Vec<(usize, usize)> = words.iter().map(|&(si, wi, _)| (si, wi)).collect();
    assert_eq!(covered, all, "case {case}: coverage");

    let mut at = 0;
    for (ci, c) in list.iter().enumerate() {
        let n = c.words.len();
        let limit = if options.max_words == MaxWords::One {
            1
        } else {
            2
        };
        assert!(
            (1..=limit).contains(&n),
            "case {case}: chunk {ci} has {n} words"
        );
        let source = &words[at..at + n];
        // one sentence per chunk
        assert!(
            source.iter().all(|w| w.0 == source[0].0),
            "case {case}: chunk {ci} crosses a sentence"
        );
        for (shown, &(_, _, word)) in c.words.iter().zip(source) {
            // a word appears exactly when it is spoken
            assert_eq!(shown.start, word.start, "case {case}");
            assert!(
                !shown.text.trim().is_empty(),
                "case {case}: empty display text"
            );
            if !options.lowercase && !options.strip_punctuation {
                assert_eq!(shown.text, word.text, "case {case}");
            }
            if !options.strip_punctuation {
                assert_eq!(
                    shown.text.to_lowercase(),
                    word.text.to_lowercase(),
                    "case {case}"
                );
            }
            // whatever the style, symbols and digits stay
            for symbol in [
                '%', '$', '-', '\u{2212}', '\u{b0}', '&', '<', '{', '}', '\\',
            ] {
                assert_eq!(
                    shown.text.matches(symbol).count(),
                    word.text.matches(symbol).count(),
                    "case {case}: {symbol:?} in {:?} shown as {:?}",
                    word.text,
                    shown.text
                );
            }
            let digits = |s: &str| s.chars().filter(char::is_ascii_digit).collect::<String>();
            assert_eq!(digits(&shown.text), digits(&word.text), "case {case}");
        }

        // joined only when the rules allow it, and always when they do
        if n == 2 {
            assert!(
                may_join(
                    source[0].2,
                    source[1].2,
                    true,
                    (&c.words[0].text, &c.words[1].text),
                    options
                ),
                "case {case}: chunk {ci} should not be joined"
            );
        } else if let Some(next) = list.get(ci + 1) {
            let follower = &words[at + 1];
            assert!(
                !may_join(
                    source[0].2,
                    follower.2,
                    follower.0 == source[0].0,
                    (&c.words[0].text, &next.words[0].text),
                    options
                ),
                "case {case}: chunk {ci} should be joined with the next word"
            );
        }

        // the end: the next chunk, or the hold and the minimum display time, whichever is first
        let first = source[0].2;
        let last = source[n - 1].2;
        let wanted = (micros(last.end) + options.max_hold.as_micros() as u64)
            .max(micros(first.start) + options.min_display.as_micros() as u64);
        let expected = match list.get(ci + 1) {
            Some(next) => wanted.min(micros(next.start())),
            None => wanted,
        };
        assert_eq!(micros(c.end), expected, "case {case}: end of chunk {ci}");
        assert_eq!(
            c.end,
            expected as f64 / 1e6,
            "case {case}: the end is a whole microsecond"
        );
        assert!(
            c.end > last.start,
            "case {case}: chunk {ci} ends before its last word appears"
        );
        assert!(
            c.end >= last.end,
            "case {case}: chunk {ci} ends while its last word is spoken"
        );
        if let Some(next) = list.get(ci + 1) {
            assert!(
                c.end <= next.start(),
                "case {case}: chunks {ci} and {} overlap",
                ci + 1
            );
        }
        at += n;
    }

    // a warning for every chunk shorter than the minimum, and for nothing else
    let short: Vec<String> = list
        .iter()
        .filter(|c| micros(c.end) - micros(c.start()) < options.min_display.as_micros() as u64)
        .map(|c| {
            format!(
                "/sentences/{}/words/{}",
                c.words[0].sentence, c.words[0].token
            )
        })
        .collect();
    let warned: Vec<String> = chunks
        .warnings()
        .iter()
        .filter(|d| d.code == "WS0301")
        .map(|d| d.pointer.clone())
        .collect();
    assert_eq!(warned, short, "case {case}: short chunk warnings");
    let wide = list
        .iter()
        .filter(|c| c.words.len() == 1 && c.words[0].text.chars().count() > options.max_chars)
        .count();
    let warned_wide = chunks
        .warnings()
        .iter()
        .filter(|d| d.code == "WS0302")
        .count();
    assert_eq!(warned_wide, wide, "case {case}: wide word warnings");
    assert_eq!(chunks.warnings().len(), short.len() + wide, "case {case}");
}

#[test]
fn chunks_cover_every_word_once_in_order_and_never_overlap() {
    let mut rng = Rng(0x5EED_0001);
    let mut words_seen = 0;
    let mut two_word_chunks = 0;
    for case in 0..CASES {
        let timeline = random_timeline(&mut rng);
        let options = random_options(&mut rng);
        let chunks = chunk(&timeline, &options);
        check_chunks(&timeline, &options, &chunks, case);
        // the same bytes on a second run
        assert_eq!(
            chunk(&timeline, &options).to_json(),
            chunks.to_json(),
            "case {case}"
        );
        words_seen += timeline.word_count();
        two_word_chunks += chunks
            .chunks()
            .iter()
            .filter(|c| c.words.len() == 2)
            .count();
    }
    // the generator must not have drifted into trivial cases
    assert!(words_seen > 3_000, "{words_seen} words");
    assert!(two_word_chunks > 300, "{two_word_chunks} two-word chunks");
}

#[test]
fn chunk_json_reads_back_with_the_same_words_and_times() {
    let mut rng = Rng(0x5EED_0002);
    for case in 0..CASES {
        let timeline = random_timeline(&mut rng);
        let chunks = chunk(&timeline, &random_options(&mut rng));
        let json: serde_json::Value =
            serde_json::from_str(&chunks.to_json()).unwrap_or_else(|e| panic!("case {case}: {e}"));
        let read = json["chunks"].as_array().unwrap();
        assert_eq!(read.len(), chunks.chunks().len(), "case {case}");
        let mut floor = 0.0;
        for (value, c) in read.iter().zip(chunks.chunks()) {
            assert_eq!(value.as_object().unwrap().len(), 2);
            assert_eq!(value["end"].as_f64().unwrap(), c.end, "case {case}");
            let words = value["words"].as_array().unwrap();
            assert_eq!(words.len(), c.words.len());
            for (w, word) in words.iter().zip(&c.words) {
                assert_eq!(w.as_object().unwrap().len(), 2);
                assert_eq!(w["text"].as_str().unwrap(), word.text, "case {case}");
                let start = w["start"].as_f64().unwrap();
                assert_eq!(start, word.start, "case {case}");
                // what a renderer needs: time order across words and chunks
                assert!(start >= floor, "case {case}");
                floor = start;
            }
            assert!(c.end > floor, "case {case}");
            floor = c.end;
        }
    }
}

#[test]
fn timelines_survive_writing_and_reading() {
    let mut rng = Rng(0x5EED_0003);
    for case in 0..CASES {
        let timeline = random_timeline(&mut rng);
        let text = timeline.to_json();
        let again = Timeline::from_json(&text).unwrap_or_else(|d| panic!("case {case}: {d:#?}"));
        assert_eq!(again, timeline, "case {case}");
        assert_eq!(again.to_json(), text, "case {case}");
    }
}

#[test]
fn every_word_resolves_through_its_own_anchor_and_through_no_neighbouring_one() {
    let mut rng = Rng(0x5EED_0004);
    for case in 0..CASES / 4 {
        let timeline = random_timeline(&mut rng);
        for (si, sentence) in timeline.sentences().iter().enumerate() {
            for (wi, word) in sentence.words.iter().enumerate() {
                let anchor = Anchor {
                    sentence: sentence.id.clone(),
                    token: wi,
                    text: word.text.clone(),
                };
                let resolved = timeline
                    .resolve(&anchor)
                    .unwrap_or_else(|d| panic!("case {case}: {d}"));
                assert_eq!((resolved.start, resolved.end), (word.start, word.end));
                assert_eq!((resolved.sentence, resolved.token), (si, wi));
                // shifted by one, the anchor resolves only if the neighbour is the same word
                let shifted = Anchor {
                    token: wi + 1,
                    ..anchor.clone()
                };
                let strip = |s: &str| {
                    s.trim_end_matches(['.', ',', ';', ':', '!', '?', '\u{2026}'])
                        .to_string()
                };
                match (timeline.resolve(&shifted), sentence.words.get(wi + 1)) {
                    (Ok(r), Some(next)) => {
                        assert_eq!(r.start, next.start);
                        // same word apart from trailing punctuation; a word of punctuation only
                        // is compared whole
                        let same = strip(&next.text) == strip(&word.text) || next.text == word.text;
                        assert!(
                            same || strip(&next.text).is_empty() || strip(&word.text).is_empty(),
                            "case {case}: {:?} resolved at {:?}",
                            word.text,
                            next.text
                        );
                    }
                    (Ok(_), None) => panic!("case {case}: resolved beyond the sentence"),
                    (Err(d), Some(_)) => assert_eq!(d.code, "WS0203", "case {case}"),
                    (Err(d), None) => assert_eq!(d.code, "WS0202", "case {case}"),
                }
            }
        }
    }
}

/// Start and end of every caption in the steps of a format: in order, never empty, never
/// overlapping.
fn check_times(times: &[(u64, u64)], case: u64, format: &str) {
    let mut previous_end = 0;
    for (n, &(start, end)) in times.iter().enumerate() {
        assert!(start < end, "case {case}: {format} caption {n} is empty");
        assert!(
            start >= previous_end,
            "case {case}: {format} caption {n} overlaps the one before"
        );
        previous_end = end;
    }
}

#[test]
fn exports_read_back_in_order_without_overlap_and_with_the_same_text() {
    let mut rng = Rng(0x5EED_0005);
    let mut moved = 0;
    for case in 0..CASES {
        let timeline = random_timeline(&mut rng);
        let options = random_options(&mut rng);
        let chunks = chunk(&timeline, &options);
        let texts: Vec<String> = chunks.chunks().iter().map(|c| c.text()).collect();

        let out = srt(&chunks);
        let cues = parse_srt(&out.text);
        assert_eq!(out.cues, cues.len());
        assert_eq!(
            cues.iter().map(|c| c.text.clone()).collect::<Vec<_>>(),
            texts,
            "case {case}: srt"
        );
        check_times(
            &cues
                .iter()
                .map(|c| (c.start_ms, c.end_ms))
                .collect::<Vec<_>>(),
            case,
            "srt",
        );
        for (cue, c) in cues.iter().zip(chunks.chunks()) {
            // exact to the millisecond unless a warning names the caption
            let named = out.warnings.iter().any(|d| {
                d.pointer
                    == format!(
                        "/sentences/{}/words/{}",
                        c.words[0].sentence, c.words[0].token
                    )
            });
            let nearest = |s: f64| (micros(s) + 500) / 1000;
            if !named {
                assert_eq!(
                    (cue.start_ms, cue.end_ms),
                    (nearest(c.start()), nearest(c.end)),
                    "case {case}"
                );
            } else {
                assert!(
                    cue.start_ms >= nearest(c.start()) && cue.end_ms >= nearest(c.end),
                    "case {case}"
                );
            }
        }
        assert!(out.warnings.iter().all(|d| d.code == "WS0401"));
        moved += out.warnings.len();
        assert_eq!(srt(&chunks), out, "case {case}");

        let out_vtt = webvtt(&chunks);
        let vtt = parse_vtt(&out_vtt.text);
        assert_eq!(
            vtt.iter().map(|c| c.text.clone()).collect::<Vec<_>>(),
            texts,
            "case {case}: vtt"
        );
        // the same times as SRT
        assert_eq!(
            vtt.iter()
                .map(|c| (c.start_ms, c.end_ms))
                .collect::<Vec<_>>(),
            cues.iter()
                .map(|c| (c.start_ms, c.end_ms))
                .collect::<Vec<_>>(),
            "case {case}"
        );
        assert_eq!(out_vtt.warnings.len(), out.warnings.len(), "case {case}");

        let pop = *rng.pick(&[0u64, 0, 50]);
        let ass_options = AssOptions {
            pop: Duration::from_millis(pop),
            ..AssOptions::default()
        };
        let out_ass = ass(&chunks, &ass_options).unwrap();
        let events = parse_ass(&out_ass.text);
        assert_eq!(
            events.iter().map(AssEvent::text).collect::<Vec<_>>(),
            texts,
            "case {case}: ass"
        );
        check_times(
            &events
                .iter()
                .map(|e| (e.start_cs, e.end_cs))
                .collect::<Vec<_>>(),
            case,
            "ass",
        );
        for (event, c) in events.iter().zip(chunks.chunks()) {
            // words that appear together share one run of text; a word that appears later, or
            // fades in, has an override block of its own in front of it
            let shown: Vec<(&str, &str)> = event
                .runs
                .iter()
                .flat_map(|run| {
                    run.text
                        .split(' ')
                        .filter(|token| !token.is_empty())
                        .map(|token| (token, run.tags.as_str()))
                })
                .collect();
            assert_eq!(shown.len(), c.words.len(), "case {case}");
            let length_ms = (event.end_cs - event.start_cs) * 10;
            let mut previous = 0;
            for (&(text, tags), word) in shown.iter().zip(&c.words) {
                assert_eq!(text, word.text, "case {case}");
                let (from, to) = ass_fade(tags).unwrap_or((0, 0));
                assert_eq!(to, from + pop, "case {case}");
                assert_eq!(tags.is_empty(), from == 0 && pop == 0, "case {case}");
                // every word starts to appear while the event is on screen, in order
                assert!(
                    from < length_ms,
                    "case {case}: {:?} never appears",
                    word.text
                );
                assert!(from >= previous, "case {case}");
                previous = from;
                // and at its own millisecond, unless the event had to be moved
                let exact = (micros(word.start) + 500) / 1000;
                let written = event.start_cs * 10 + from;
                if out_ass.warnings.is_empty() {
                    assert!(
                        written.abs_diff(exact) <= 5,
                        "case {case}: {written} for {exact}"
                    );
                    if from > 0 {
                        assert_eq!(written, exact, "case {case}");
                    }
                }
            }
        }
        assert_eq!(ass(&chunks, &ass_options).unwrap(), out_ass, "case {case}");
    }
    // some of the generated captions are shorter than a millisecond; they must have been seen
    assert!(moved > 20, "{moved} moved captions");
}
