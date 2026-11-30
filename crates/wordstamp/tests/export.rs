//! Exports: stored files for each format, and reading the output back.

mod common;
use common::*;
use std::time::Duration;
use wordstamp::{ass, chunk, srt, webvtt, AssOptions, ChunkOptions, Chunks, MaxWords};

fn per_word() -> ChunkOptions {
    ChunkOptions {
        max_words: MaxWords::One,
        ..ChunkOptions::default()
    }
}

fn lift_chunks() -> Chunks {
    chunk(&lift(), &ChunkOptions::default())
}

fn tricky_chunks() -> Chunks {
    chunk(
        &load("tests/fixtures/valid/tricky-text.json"),
        &ChunkOptions::default(),
    )
}

#[test]
fn stored_srt() {
    let out = srt(&lift_chunks());
    assert!(out.warnings.is_empty());
    assert_eq!(out.cues, 17);
    assert_golden("tests/golden/lift.srt", &out.text);
    assert_golden(
        "tests/golden/lift.per-word.srt",
        &srt(&chunk(&lift(), &per_word())).text,
    );
    assert_golden("tests/golden/tricky.srt", &srt(&tricky_chunks()).text);
}

#[test]
fn stored_webvtt() {
    let out = webvtt(&lift_chunks());
    assert!(out.warnings.is_empty());
    assert_eq!(out.cues, 17);
    assert_golden("tests/golden/lift.vtt", &out.text);
    assert_golden(
        "tests/golden/lift.per-word.vtt",
        &webvtt(&chunk(&lift(), &per_word())).text,
    );
    assert_golden("tests/golden/tricky.vtt", &webvtt(&tricky_chunks()).text);
}

#[test]
fn stored_ass() {
    let out = ass(&lift_chunks(), &AssOptions::default()).unwrap();
    assert!(out.warnings.is_empty());
    assert_eq!(out.cues, 17);
    assert_golden("tests/golden/lift.ass", &out.text);
    let styled = AssOptions {
        play_res: (1920, 1080),
        font: "Poppins SemiBold".to_string(),
        font_size: 72,
        margin_v: Some(120),
        pop: Duration::from_millis(50),
    };
    assert_golden(
        "tests/golden/lift.styled.ass",
        &ass(&lift_chunks(), &styled).unwrap().text,
    );
    assert_golden(
        "tests/golden/tricky.ass",
        &ass(&tricky_chunks(), &AssOptions::default()).unwrap().text,
    );
}

#[test]
fn srt_reads_back_as_the_chunks() {
    for chunks in [lift_chunks(), tricky_chunks(), chunk(&lift(), &per_word())] {
        let cues = parse_srt(&srt(&chunks).text);
        assert_eq!(cues.len(), chunks.chunks().len());
        for (cue, c) in cues.iter().zip(chunks.chunks()) {
            // the sample times are whole milliseconds, so nothing is rounded
            assert_eq!(cue.start_ms as f64 / 1000.0, c.start());
            assert_eq!(cue.end_ms as f64 / 1000.0, c.end);
            assert_eq!(cue.text, c.text());
        }
    }
}

#[test]
fn webvtt_reads_back_as_the_chunks() {
    for chunks in [lift_chunks(), tricky_chunks(), chunk(&lift(), &per_word())] {
        let cues = parse_vtt(&webvtt(&chunks).text);
        assert_eq!(cues.len(), chunks.chunks().len());
        for (cue, c) in cues.iter().zip(chunks.chunks()) {
            assert_eq!(cue.start_ms as f64 / 1000.0, c.start());
            assert_eq!(cue.end_ms as f64 / 1000.0, c.end);
            assert_eq!(cue.text, c.text());
        }
    }
}

#[test]
fn ass_reads_back_as_the_chunks_with_each_word_at_its_time() {
    for chunks in [lift_chunks(), tricky_chunks(), chunk(&lift(), &per_word())] {
        let out = ass(&chunks, &AssOptions::default()).unwrap();
        let events = parse_ass(&out.text);
        assert_eq!(events.len(), chunks.chunks().len());
        for (event, c) in events.iter().zip(chunks.chunks()) {
            // the sample times are whole centiseconds
            assert_eq!(event.start_cs as f64 / 100.0, c.start());
            assert_eq!(event.end_cs as f64 / 100.0, c.end);
            assert_eq!(event.text(), c.text());
            assert_eq!(event.runs.len(), c.words.len());
            for (n, (run, word)) in event.runs.iter().zip(&c.words).enumerate() {
                // a space separates the words; it belongs to the run in front
                let shown = run.text.trim_end_matches(' ');
                assert_eq!(shown, word.text);
                let appears_ms = match ass_fade(&run.tags) {
                    None => 0,
                    Some((from, to)) => {
                        assert_eq!(from, to, "no fade was asked for");
                        from
                    }
                };
                assert_eq!(n == 0, run.tags.is_empty());
                let at = (event.start_cs * 10 + appears_ms) as f64 / 1000.0;
                assert_eq!(at, word.start, "{}", word.text);
            }
        }
    }
}

#[test]
fn a_word_with_braces_or_an_arrow_survives_every_format() {
    let t = timeline(&[&[
        ("{braces}", 0.0, 0.4),
        ("a-->b", 0.5, 0.9),
        ("-->", 1.0, 1.4),
        ("{\\an8}", 1.5, 1.9),
        ("<b>bold</b>", 2.0, 2.4),
        ("R&D", 2.5, 2.9),
        ("&lt;", 3.0, 3.4),
        ("C:\\N\\new\\h", 3.5, 3.9),
        ("back\\", 4.0, 4.4),
        ("}{", 4.5, 4.9),
        ("\\{", 5.0, 5.4),
        ("00:00:01,000-->00:00:02,000", 5.5, 5.9),
    ]]);
    let chunks = chunk(&t, &per_word());
    let wanted: Vec<String> = chunks.chunks().iter().map(|c| c.text()).collect();
    assert_eq!(wanted[0], "{braces}");

    let srt_text = srt(&chunks).text;
    let got: Vec<String> = parse_srt(&srt_text).into_iter().map(|c| c.text).collect();
    assert_eq!(got, wanted);

    let vtt_text = webvtt(&chunks).text;
    let got: Vec<String> = parse_vtt(&vtt_text).into_iter().map(|c| c.text).collect();
    assert_eq!(got, wanted);
    // only the timing lines hold an arrow
    assert_eq!(vtt_text.matches("-->").count(), wanted.len());
    assert!(vtt_text.contains("\na--&gt;b\n") && vtt_text.contains("\nR&amp;D\n"));

    let ass_text = ass(&chunks, &AssOptions::default()).unwrap().text;
    let events = parse_ass(&ass_text);
    let got: Vec<String> = events.iter().map(AssEvent::text).collect();
    assert_eq!(got, wanted);
    // one word per event and no word starts late, so no event holds an override block
    assert!(events
        .iter()
        .all(|e| e.runs.len() == 1 && e.runs[0].tags.is_empty()));
    assert!(ass_text.contains(",,\\{braces\\}\n"));
    assert!(ass_text.contains(",,C:\\\u{2060}N\\\u{2060}new\\\u{2060}h\n"));
}

#[test]
fn times_beyond_an_hour_are_written_in_full() {
    let t = timeline(&[
        &[("late", 3599.9995, 3600.25)],
        &[("later", 36000.004, 36001.0)],
        &[("last", 86399.0, 86400.0)],
    ]);
    let chunks = chunk(&t, &ChunkOptions::default());
    assert_eq!(
        srt(&chunks).text,
        "1\n01:00:00,000 --> 01:00:00,550\nlate\n\n\
         2\n10:00:00,004 --> 10:00:01,300\nlater\n\n\
         3\n23:59:59,000 --> 24:00:00,300\nlast\n"
    );
    assert_eq!(
        webvtt(&chunks).text,
        "WEBVTT\n\n01:00:00.000 --> 01:00:00.550\nlate\n\n\
         10:00:00.004 --> 10:00:01.300\nlater\n\n\
         23:59:59.000 --> 24:00:00.300\nlast\n"
    );
    let events = parse_ass(&ass(&chunks, &AssOptions::default()).unwrap().text);
    let times: Vec<(u64, u64)> = events.iter().map(|e| (e.start_cs, e.end_cs)).collect();
    assert_eq!(
        times,
        [
            (360_000, 360_055),
            (3_600_000, 3_600_130),
            (8_639_900, 8_640_030)
        ]
    );
    let text = ass(&chunks, &AssOptions::default()).unwrap().text;
    assert!(text.contains("Dialogue: 0,1:00:00.00,1:00:00.55,Caption,,0,0,0,,late\n"));
    assert!(text.contains(
        "Dialogue: 0,10:00:00.00,10:00:01.30,Caption,,0,0,0,,{\\alpha&HFF&\\t(4,4,\\alpha&H00&)}later\n"
    ));
    assert!(text.contains("Dialogue: 0,23:59:59.00,24:00:00.30,Caption,,0,0,0,,last\n"));
}

#[test]
fn exports_are_the_same_bytes_every_time() {
    let options = AssOptions::default();
    for _ in 0..3 {
        assert_eq!(srt(&lift_chunks()), srt(&lift_chunks()));
        assert_eq!(webvtt(&lift_chunks()), webvtt(&lift_chunks()));
        assert_eq!(ass(&lift_chunks(), &options), ass(&lift_chunks(), &options));
    }
}

#[test]
fn files_are_plain_utf8_with_line_feeds() {
    let chunks = tricky_chunks();
    for text in [
        srt(&chunks).text,
        webvtt(&chunks).text,
        ass(&chunks, &AssOptions::default()).unwrap().text,
        chunks.to_json(),
    ] {
        assert!(!text.starts_with('\u{feff}'));
        assert!(!text.contains('\r'));
        assert!(text.ends_with('\n') && !text.ends_with("\n\n"));
    }
}

#[test]
fn warnings_about_moved_captions_are_listed_up_to_a_thousand() {
    use wordstamp::diag;
    // a word every 0.2 ms: no caption fills a step of any of the three formats
    let ticking = |n: u32| chunk(&ticking(n, "tick.", 0.0002), &ChunkOptions::default());
    let exports = |chunks: &Chunks| {
        [
            srt(chunks),
            webvtt(chunks),
            ass(chunks, &AssOptions::default()).unwrap(),
        ]
    };
    for out in exports(&ticking(1000)) {
        assert_eq!(out.cues, 1000);
        assert_eq!(out.warnings.len(), 1000);
        assert!(out.warnings.iter().all(|d| d.code == diag::CUE_MOVED));
    }
    for out in exports(&ticking(5000)) {
        // every caption is written
        assert_eq!(out.cues, 5000);
        assert_eq!(out.warnings.len(), 1001);
        assert!(out.warnings[..1000]
            .iter()
            .all(|d| d.code == diag::CUE_MOVED));
        assert_eq!(out.warnings[999].pointer, "/sentences/0/words/999");
        let last = &out.warnings[1000];
        assert_eq!(last.code, diag::TOO_MANY_WARNINGS);
        assert_eq!(last.severity, wordstamp::Severity::Warning);
        assert_eq!(last.pointer, "");
    }

    // the two lists of one run, joined: the warnings of chunking first, one notice at the end
    let chunks = ticking(5000);
    let out = srt(&chunks);
    let joined = diag::join_warnings(&[chunks.warnings(), &out.warnings]);
    assert_eq!(joined.len(), 1001);
    assert!(joined[..1000].iter().all(|d| d.code == diag::SHORT_CHUNK));
    assert_eq!(joined[1000].code, diag::TOO_MANY_WARNINGS);
    let chunks = ticking(600);
    let out = srt(&chunks);
    let joined = diag::join_warnings(&[chunks.warnings(), &out.warnings]);
    let count = |code: &str| joined.iter().filter(|d| d.code == code).count();
    assert_eq!(
        (
            count(diag::SHORT_CHUNK),
            count(diag::CUE_MOVED),
            count(diag::TOO_MANY_WARNINGS)
        ),
        (599, 401, 1)
    );
}
