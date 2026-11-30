//! Word timelines for narrated video, and captions made from them.
//!
//! A *word timeline* says when each word of a script is spoken. This crate defines the file format
//! for one, checks it strictly, and derives from it:
//!
//! - **anchors**: a `{sentence, token, text}` position that resolves to a time, and stops resolving
//!   when the script no longer has that word there ([`Timeline::resolve`]);
//! - **caption chunks** of one or two words ([`chunk()`]);
//! - **subtitle files** in SRT, WebVTT and ASS ([`srt`], [`webvtt`], [`ass`]).
//!
//! It does not listen to audio. Producing a timeline from a recording (forced alignment) is not
//! part of this version: the times have to come from somewhere else.
//!
//! ```
//! use wordstamp::{chunk, srt, Anchor, ChunkOptions, Timeline};
//!
//! let timeline = Timeline::from_json(
//!     r#"{
//!       "format": "wordstamp/timeline/0.0",
//!       "sentences": [
//!         {
//!           "id": "s01",
//!           "text": "A small push makes a big lift.",
//!           "words": [
//!             {"text": "A", "start": 0.10, "end": 0.18},
//!             {"text": "small", "start": 0.20, "end": 0.45},
//!             {"text": "push", "start": 0.45, "end": 0.80},
//!             {"text": "makes", "start": 0.85, "end": 1.10},
//!             {"text": "a", "start": 1.10, "end": 1.18},
//!             {"text": "big", "start": 1.20, "end": 1.50},
//!             {"text": "lift.", "start": 1.50, "end": 1.95}
//!           ]
//!         }
//!       ]
//!     }"#,
//! )
//! .expect("a valid timeline");
//!
//! // an animation cue tied to the word "push"
//! let cue = Anchor { sentence: "s01".into(), token: 2, text: "push".into() };
//! assert_eq!(timeline.resolve(&cue).unwrap().start, 0.45);
//!
//! // captions, two words at a time
//! let chunks = chunk(&timeline, &ChunkOptions::default());
//! let texts: Vec<String> = chunks.chunks().iter().map(|c| c.text()).collect();
//! assert_eq!(texts, ["A small", "push makes", "a big", "lift."]);
//! assert!(srt(&chunks).text.starts_with("1\n00:00:00,100 --> 00:00:00,450\nA small\n"));
//! ```
//!
//! # Errors
//!
//! Nothing here panics on input. A timeline that breaks a rule is refused with a list of
//! [`Diagnostic`]s, each with a stable code, a JSON pointer, what was found and what was expected.
//! The list holds the problems found, not only the first, up to 1000 of them: a file with more is
//! not checked further, and its list ends with [`diag::TOO_MANY`].
//!
//! # Features
//!
//! - `cli` (default): the `wordstamp` command. The library does not need it.

#![warn(missing_docs)]

mod anchor;
mod chunk;
pub mod diag;
mod export;
mod json;
mod text;
mod time;
mod timeline;

pub use anchor::{Anchor, Resolved};
pub use chunk::{chunk, Chunk, ChunkOptions, ChunkWord, Chunks, MaxWords};
pub use diag::{Diagnostic, Severity};
pub use export::{ass, srt, webvtt, AssOptions, Export};
pub use time::MAX_TIME_SECONDS;
pub use timeline::{Sentence, Timeline, Word, TIMELINE_FORMAT};

/// Runs the Rust examples of the README as tests.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeExamples;
