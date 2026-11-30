//! Subtitle files from caption chunks: SubRip (SRT), WebVTT and Advanced SubStation Alpha (ASS).
//!
//! One caption is written per chunk. For one caption per word, make the chunks with
//! [`MaxWords::One`](crate::MaxWords::One).

use crate::chunk::{end_micros, Chunk, Chunks};
use crate::diag::{self, Diagnostic, Sink};
use crate::json::quote;
use crate::time::{ass_stamp, micros_clamped, plain_seconds, round_to, srt_stamp, vtt_stamp};
use std::time::Duration;

/// A subtitle file, and what deserves a look in it.
#[derive(Clone, Debug, PartialEq)]
pub struct Export {
    /// The file contents: UTF-8, lines ended by a line feed, no byte order mark.
    pub text: String,
    /// The number of captions written.
    pub cues: usize,
    /// Captions whose times had to be moved because they are shorter than the format can time:
    /// the first 1000 of them, and one
    /// [`TOO_MANY_WARNINGS`](crate::diag::TOO_MANY_WARNINGS) notice at the end when there are
    /// more. The file is complete either way.
    pub warnings: Vec<Diagnostic>,
}

/// A chunk with its times in the steps of a format.
struct Cue<'a> {
    start: u64,
    end: u64,
    chunk: &'a Chunk,
}

const MILLISECOND: u64 = 1_000;
const CENTISECOND: u64 = 10_000;

/// Rounds every chunk to the steps of a format (`unit` microseconds).
///
/// Rounding can make a very short chunk empty, or make it run into the next one. Then its end is
/// moved to one step after its start, later chunks are pushed back as far as needed, and a warning
/// names each chunk that moved. Without such chunks every time is the nearest step to the exact
/// one.
fn cues<'a>(
    chunks: &'a Chunks,
    unit: u64,
    format: &str,
    step: &str,
    stamp: fn(u64) -> String,
    least_end: fn(&Chunk) -> u64,
) -> (Vec<Cue<'a>>, Vec<Diagnostic>) {
    let mut out = Vec::with_capacity(chunks.chunks().len());
    let mut warnings = Sink::default();
    let mut previous_end = 0;
    for chunk in chunks.chunks() {
        let exact_start = micros_clamped(chunk.start());
        let exact_end = end_micros(chunk);
        let nearest_start = round_to(exact_start, unit);
        let nearest_end = round_to(exact_end, unit);
        let start = nearest_start.max(previous_end);
        let end = nearest_end.max(start + 1).max(least_end(chunk));
        if start != nearest_start || end != nearest_end {
            warnings.push_with(|| {
                let pointer = chunk.words.first().map_or_else(String::new, |w| {
                    format!("/sentences/{}/words/{}", w.sentence, w.token)
                });
                Diagnostic::warning(
                    diag::CUE_MOVED,
                    pointer,
                    format!(
                        "the caption {} from {} s to {} s",
                        quote(&chunk.text()),
                        plain_seconds(exact_start),
                        plain_seconds(exact_end)
                    ),
                    format!("captions that fill at least one {step} step of {format} each"),
                )
                .with_hint(format!(
                    "it is written as {} to {}",
                    stamp(start),
                    stamp(end)
                ))
            });
        }
        previous_end = end;
        out.push(Cue { start, end, chunk });
    }
    (out, warnings.finish_warnings())
}

fn no_least_end(_: &Chunk) -> u64 {
    0
}

/// SubRip: numbered captions timed to the millisecond.
///
/// SRT has no escape syntax, so the text is written unchanged. Words cannot contain line breaks, so
/// a word can never end a caption or start another one; but a player that reads `<...>` or `{...}`
/// as styling will do so for a word that looks like it, and may hide it. Use WebVTT or ASS when
/// that matters.
///
/// All words of a chunk are shown from the start of the chunk: SRT cannot time a word inside a
/// caption.
pub fn srt(chunks: &Chunks) -> Export {
    let (cues, warnings) = cues(chunks, MILLISECOND, "SRT", "1 ms", srt_stamp, no_least_end);
    let mut text = String::new();
    for (n, cue) in cues.iter().enumerate() {
        if n > 0 {
            text.push('\n');
        }
        text.push_str(&format!(
            "{}\n{} --> {}\n{}\n",
            n + 1,
            srt_stamp(cue.start),
            srt_stamp(cue.end),
            cue.chunk.text()
        ));
    }
    Export {
        text,
        cues: cues.len(),
        warnings,
    }
}

/// WebVTT: captions timed to the millisecond.
///
/// `&`, `<` and `>` are written as `&amp;`, `&lt;` and `&gt;`, so a word can contain `-->` or
/// something that looks like a tag and is shown as written.
///
/// All words of a chunk are shown from the start of the chunk.
pub fn webvtt(chunks: &Chunks) -> Export {
    let (cues, warnings) = cues(
        chunks,
        MILLISECOND,
        "WebVTT",
        "1 ms",
        vtt_stamp,
        no_least_end,
    );
    let mut text = String::from("WEBVTT\n");
    for cue in &cues {
        text.push_str(&format!(
            "\n{} --> {}\n{}\n",
            vtt_stamp(cue.start),
            vtt_stamp(cue.end),
            vtt_escape(&cue.chunk.text())
        ));
    }
    Export {
        text,
        cues: cues.len(),
        warnings,
    }
}

fn vtt_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            c => out.push(c),
        }
    }
    out
}

/// How an ASS file is laid out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssOptions {
    /// The frame the positions and sizes are measured in, width and height in pixels.
    /// Default: 1080 x 1920.
    pub play_res: (u32, u32),
    /// The font family named in the style. The renderer must have it; nothing is embedded.
    /// Default: `Arial`.
    pub font: String,
    /// Font size in the units of `play_res`. Default: 96.
    pub font_size: u32,
    /// Distance from the bottom of the frame to the text. Default: a quarter of the height.
    pub margin_v: Option<u32>,
    /// How long each word takes to fade in when it appears. Default: zero, the word appears at
    /// once.
    pub pop: Duration,
}

impl Default for AssOptions {
    fn default() -> Self {
        AssOptions {
            play_res: (1080, 1920),
            font: "Arial".to_string(),
            font_size: 96,
            margin_v: None,
            pop: Duration::ZERO,
        }
    }
}

/// The largest frame side, font size and margin an ASS file is written with.
const ASS_MAX_PIXELS: u32 = 16_384;
/// The longest fade-in, in milliseconds.
const ASS_MAX_POP_MS: u64 = 10_000;

impl AssOptions {
    fn check(&self) -> Result<(), Diagnostic> {
        let option = |found: String, expected: &str| {
            Err(Diagnostic::error(diag::ASS_OPTION, "", found, expected))
        };
        let (w, h) = self.play_res;
        if !(1..=ASS_MAX_PIXELS).contains(&w) || !(1..=ASS_MAX_PIXELS).contains(&h) {
            return option(
                format!("a frame of {w}x{h}"),
                "a width and a height from 1 to 16384",
            );
        }
        if !(1..=ASS_MAX_PIXELS).contains(&self.font_size) {
            return option(
                format!("a font size of {}", self.font_size),
                "a font size from 1 to 16384",
            );
        }
        if self.margin_v.is_some_and(|m| m > ASS_MAX_PIXELS) {
            return option(
                format!("a margin of {}", self.margin_v.unwrap_or(0)),
                "a margin from 0 to 16384",
            );
        }
        let font = &self.font;
        if font.is_empty()
            || font.trim() != font
            || font.chars().count() > 128
            || font.chars().any(|c| c == ',' || c.is_control())
        {
            return option(
                format!("the font name {}", quote(font)),
                "1 to 128 characters without commas, control characters or spaces at the ends",
            );
        }
        if self.pop.as_millis() > u128::from(ASS_MAX_POP_MS) {
            return option(
                format!("a fade-in of {} ms", self.pop.as_millis()),
                "a fade-in from 0 to 10000 ms",
            );
        }
        Ok(())
    }
}

/// When the last word of a chunk appears, as the first centisecond by which the event must still
/// be running for that word to be seen at all.
fn after_last_word(chunk: &Chunk) -> u64 {
    chunk.words.last().map_or(0, |w| {
        round_to(micros_clamped(w.start), MILLISECOND) / 10 + 1
    })
}

/// ASS: one `Dialogue` event per chunk, timed to the centisecond, in which each word is hidden
/// until it is spoken.
///
/// The event holds all the words of the chunk, so the line is laid out once and the first word
/// does not move when the second appears. A word that starts after the event does is written as
/// `{\alpha&HFF&\t(350,350,\alpha&H00&)}push`: fully transparent, then opaque from 350 ms into the
/// event. These offsets are in milliseconds, so words inside a chunk appear to the millisecond even
/// though the event itself starts on a centisecond.
///
/// In the text, `{` and `}` are written as `\{` and `\}`, which libass shows as braces, and a
/// backslash is followed by a word joiner (U+2060, drawn as nothing) so that it cannot combine with
/// the next character into `\N`, `\n` or `\h`. Renderers other than libass may show `\{`
/// differently.
///
/// Fails when an option cannot be written into the file: a font name with a comma, a frame or
/// font size of zero.
pub fn ass(chunks: &Chunks, options: &AssOptions) -> Result<Export, Diagnostic> {
    options.check()?;
    let (cues, warnings) = cues(
        chunks,
        CENTISECOND,
        "ASS",
        "10 ms",
        ass_stamp,
        after_last_word,
    );
    let pop = u64::try_from(options.pop.as_millis()).unwrap_or(ASS_MAX_POP_MS);
    let (width, height) = options.play_res;
    let margin_v = options.margin_v.unwrap_or(height / 4);
    let margin_h = width / 20;
    let outline = options.font_size.div_ceil(18);
    let mut text = format!(
        "[Script Info]\n\
         ScriptType: v4.00+\n\
         PlayResX: {width}\n\
         PlayResY: {height}\n\
         WrapStyle: 2\n\
         ScaledBorderAndShadow: yes\n\
         \n\
         [V4+ Styles]\n\
         Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, \
         BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, \
         BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n\
         Style: Caption,{font},{size},&H00FFFFFF,&H00FFFFFF,&H00161616,&H00000000,0,0,0,0,100,\
         100,0,0,1,{outline},0,2,{margin_h},{margin_h},{margin_v},1\n\
         \n\
         [Events]\n\
         Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n",
        font = options.font,
        size = options.font_size,
    );
    for cue in &cues {
        let event_start_ms = cue.start * 10;
        let words: Vec<String> = cue
            .chunk
            .words
            .iter()
            .map(|word| {
                let appears = round_to(micros_clamped(word.start), MILLISECOND);
                let offset = appears.saturating_sub(event_start_ms);
                let mut out = String::new();
                if offset > 0 || pop > 0 {
                    out.push_str(&format!(
                        "{{\\alpha&HFF&\\t({offset},{},\\alpha&H00&)}}",
                        offset + pop
                    ));
                }
                out.push_str(&ass_escape(&word.text));
                out
            })
            .collect();
        text.push_str(&format!(
            "Dialogue: 0,{},{},Caption,,0,0,0,,{}\n",
            ass_stamp(cue.start),
            ass_stamp(cue.end),
            words.join(" ")
        ));
    }
    Ok(Export {
        text,
        cues: cues.len(),
        warnings,
    })
}

/// The character put after a backslash so that it stays a backslash. libass draws nothing for it.
const WORD_JOINER: char = '\u{2060}';

fn ass_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '{' => out.push_str("\\{"),
            '}' => out.push_str("\\}"),
            '\\' => {
                out.push('\\');
                out.push(WORD_JOINER);
            }
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chunk::{chunk, ChunkOptions, MaxWords};
    use crate::timeline::{Sentence, Timeline, Word};

    fn chunks_of(words: &[(&str, f64, f64)], options: &ChunkOptions) -> Chunks {
        let timeline = Timeline::new(vec![Sentence {
            id: "s".to_string(),
            text: None,
            words: words
                .iter()
                .map(|&(text, start, end)| Word {
                    text: text.to_string(),
                    start,
                    end,
                })
                .collect(),
        }])
        .unwrap();
        chunk(&timeline, options)
    }

    fn one_per_word() -> ChunkOptions {
        ChunkOptions {
            max_words: MaxWords::One,
            ..ChunkOptions::default()
        }
    }

    #[test]
    fn empty_input_gives_the_smallest_valid_files() {
        let empty = chunk(
            &Timeline::new(Vec::new()).unwrap(),
            &ChunkOptions::default(),
        );
        assert_eq!(srt(&empty).text, "");
        assert_eq!(webvtt(&empty).text, "WEBVTT\n");
        let a = ass(&empty, &AssOptions::default()).unwrap();
        assert!(a.text.ends_with("Effect, Text\n"));
        assert_eq!(a.cues, 0);
    }

    #[test]
    fn escaping_per_format() {
        assert_eq!(vtt_escape("a-->b"), "a--&gt;b");
        assert_eq!(vtt_escape("<b>&amp;"), "&lt;b&gt;&amp;amp;");
        assert_eq!(vtt_escape("{x}"), "{x}");
        assert_eq!(ass_escape("{x}"), "\\{x\\}");
        assert_eq!(ass_escape("a\\Nb"), "a\\\u{2060}Nb");
        assert_eq!(ass_escape("\\{"), "\\\u{2060}\\{");
        assert_eq!(ass_escape("end\\"), "end\\\u{2060}");
        assert_eq!(ass_escape("-->"), "-->");
    }

    #[test]
    fn times_are_the_nearest_step() {
        let c = chunks_of(
            &[
                ("a", 0.1004, 0.2),
                ("b", 0.2005, 0.4),
                ("c", 1.0, 3723.0049),
            ],
            &ChunkOptions {
                max_hold: Duration::ZERO,
                ..one_per_word()
            },
        );
        let out = srt(&c);
        assert!(out.warnings.is_empty());
        assert_eq!(
            out.text,
            "1\n00:00:00,100 --> 00:00:00,200\na\n\n\
             2\n00:00:00,201 --> 00:00:00,400\nb\n\n\
             3\n00:00:01,000 --> 01:02:03,005\nc\n"
        );
        let out = webvtt(&c);
        assert_eq!(
            out.text,
            "WEBVTT\n\n00:00:00.100 --> 00:00:00.200\na\n\n\
             00:00:00.201 --> 00:00:00.400\nb\n\n\
             00:00:01.000 --> 01:02:03.005\nc\n"
        );
        let out = ass(&c, &AssOptions::default()).unwrap();
        assert_eq!(
            ass_events(&out),
            [
                "Dialogue: 0,0:00:00.10,0:00:00.20,Caption,,0,0,0,,a",
                // the event starts on the centisecond; the word appears 1 ms into it
                "Dialogue: 0,0:00:00.20,0:00:00.40,Caption,,0,0,0,,{\\alpha&HFF&\\t(1,1,\\alpha&H00&)}b",
                "Dialogue: 0,0:00:01.00,1:02:03.00,Caption,,0,0,0,,c",
            ]
        );
    }

    #[test]
    fn a_caption_shorter_than_a_step_is_moved_and_reported() {
        // three words inside one millisecond, then a normal one right after
        let c = chunks_of(
            &[
                ("a", 0.1, 0.1002),
                ("b", 0.1002, 0.1003),
                ("c", 0.1003, 0.1004),
                ("d", 0.1004, 0.5),
            ],
            &ChunkOptions {
                max_hold: Duration::ZERO,
                min_display: Duration::ZERO,
                ..one_per_word()
            },
        );
        let out = srt(&c);
        assert_eq!(
            out.text,
            "1\n00:00:00,100 --> 00:00:00,101\na\n\n\
             2\n00:00:00,101 --> 00:00:00,102\nb\n\n\
             3\n00:00:00,102 --> 00:00:00,103\nc\n\n\
             4\n00:00:00,103 --> 00:00:00,500\nd\n"
        );
        let moved: Vec<&str> = out.warnings.iter().map(|d| d.pointer.as_str()).collect();
        assert_eq!(
            moved,
            [
                "/sentences/0/words/0",
                "/sentences/0/words/1",
                "/sentences/0/words/2",
                "/sentences/0/words/3"
            ]
        );
        assert!(out.warnings.iter().all(|d| d.code == diag::CUE_MOVED));
        assert_eq!(
            out.warnings[0].hint.as_deref(),
            Some("it is written as 00:00:00,100 to 00:00:00,101")
        );
    }

    fn ass_events(out: &Export) -> Vec<&str> {
        out.text
            .lines()
            .filter(|l| l.starts_with("Dialogue:"))
            .collect()
    }

    #[test]
    fn an_ass_event_outlasts_the_appearance_of_its_last_word() {
        let tight = ChunkOptions {
            max_hold: Duration::ZERO,
            min_display: Duration::ZERO,
            max_chars: 3,
            ..ChunkOptions::default()
        };
        // the second word appears 6 ms into the event, which runs for one centisecond
        let c = chunks_of(
            &[("a", 0.1, 0.106), ("b", 0.106, 0.107), ("c", 0.108, 0.5)],
            &tight,
        );
        let out = ass(&c, &AssOptions::default()).unwrap();
        assert_eq!(
            ass_events(&out),
            [
                "Dialogue: 0,0:00:00.10,0:00:00.11,Caption,,0,0,0,,a {\\alpha&HFF&\\t(6,6,\\alpha&H00&)}b",
                "Dialogue: 0,0:00:00.11,0:00:00.50,Caption,,0,0,0,,c",
            ]
        );
        assert!(out.warnings.is_empty());

        // here the second word appears 14 ms in, after the nearest centisecond to the chunk's end:
        // the event is kept one step longer so that the word is shown, and the next one waits
        let c = chunks_of(
            &[("a", 0.1, 0.114), ("b", 0.114, 0.1142), ("c", 0.1142, 0.5)],
            &tight,
        );
        let out = ass(&c, &AssOptions::default()).unwrap();
        assert_eq!(
            ass_events(&out),
            [
                "Dialogue: 0,0:00:00.10,0:00:00.12,Caption,,0,0,0,,a {\\alpha&HFF&\\t(14,14,\\alpha&H00&)}b",
                "Dialogue: 0,0:00:00.12,0:00:00.50,Caption,,0,0,0,,c",
            ]
        );
        let moved: Vec<&str> = out.warnings.iter().map(|d| d.pointer.as_str()).collect();
        assert_eq!(moved, ["/sentences/0/words/0", "/sentences/0/words/2"]);
    }

    #[test]
    fn pop_fades_every_word_in() {
        let c = chunks_of(
            &[("small", 0.2, 0.45), ("push", 0.55, 0.8)],
            &ChunkOptions::default(),
        );
        let out = ass(
            &c,
            &AssOptions {
                pop: Duration::from_millis(50),
                ..AssOptions::default()
            },
        )
        .unwrap();
        assert!(out.text.ends_with(
            "Dialogue: 0,0:00:00.20,0:00:01.10,Caption,,0,0,0,,\
             {\\alpha&HFF&\\t(0,50,\\alpha&H00&)}small \
             {\\alpha&HFF&\\t(350,400,\\alpha&H00&)}push\n"
        ));
    }

    #[test]
    fn ass_options_that_cannot_be_written_are_refused() {
        let c = chunks_of(&[("a", 0.0, 1.0)], &ChunkOptions::default());
        let bad = [
            AssOptions {
                play_res: (0, 1920),
                ..AssOptions::default()
            },
            AssOptions {
                play_res: (1080, 20_000),
                ..AssOptions::default()
            },
            AssOptions {
                font_size: 0,
                ..AssOptions::default()
            },
            AssOptions {
                margin_v: Some(100_000),
                ..AssOptions::default()
            },
            AssOptions {
                font: "Arial,Bold".to_string(),
                ..AssOptions::default()
            },
            AssOptions {
                font: "Arial\nStyle: x".to_string(),
                ..AssOptions::default()
            },
            AssOptions {
                font: " Arial".to_string(),
                ..AssOptions::default()
            },
            AssOptions {
                font: String::new(),
                ..AssOptions::default()
            },
            AssOptions {
                pop: Duration::from_secs(11),
                ..AssOptions::default()
            },
        ];
        for options in bad {
            let d = ass(&c, &options).unwrap_err();
            assert_eq!(d.code, diag::ASS_OPTION, "{options:?}");
        }
        let fine = AssOptions {
            play_res: (1920, 1080),
            font: "Poppins SemiBold".to_string(),
            font_size: 72,
            margin_v: Some(0),
            pop: Duration::from_millis(10_000),
        };
        let text = ass(&c, &fine).unwrap().text;
        assert!(text.contains("PlayResX: 1920\nPlayResY: 1080\n"));
        assert!(text.contains(
            "Style: Caption,Poppins SemiBold,72,&H00FFFFFF,&H00FFFFFF,&H00161616,&H00000000,\
             0,0,0,0,100,100,0,0,1,4,0,2,96,96,0,1\n"
        ));
    }
}
