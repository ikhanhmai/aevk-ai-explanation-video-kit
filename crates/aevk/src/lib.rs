//! The command of the AI Explanation Video Kit, as a library.
//!
//! The kit turns a scene description and a word timeline into a narrated explainer video. This
//! version holds the two parts that need no model, no agent and no network:
//!
//! - [`doctor`]: a table of checks that says whether this machine can render;
//! - [`demo`]: a bundled scene and word timeline, rendered to an MP4 file.
//!
//! They are built from a small module per concern, which later stages will reuse:
//!
//! - [`mod@env`] finds `ffmpeg` and `ffprobe` and asks what they can do;
//! - [`render`] renders the frames of a scene on several threads, in order;
//! - [`encode`] pipes raw frames into `ffmpeg` and guards the output file.
//!
//! Rendering is done by the `flatshade` crate, captions come from `wordstamp`, and the finished
//! file is checked by `vidlint`. Nothing in this crate keeps global state: the process
//! environment is read once into [`env::EnvVars`] and passed down.
//!
//! ```no_run
//! use aevk::{demo, env::EnvVars};
//!
//! let options = demo::Options::default(); // writes demo.mp4
//! let result = demo::run(&options, &EnvVars::from_process(), &mut |event| {
//!     print!("{}", event.text());
//! });
//! if let Err(error) = result {
//!     eprintln!("aevk: {error}");
//!     std::process::exit(i32::from(error.exit_code()));
//! }
//! ```

#![warn(missing_docs)]

pub mod demo;
pub mod doctor;
pub mod encode;
pub mod env;
mod error;
mod fps;
mod process;
pub mod render;

pub use error::Error;
pub use fps::Fps;

/// Compiles the Rust example of the README as a documentation test.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeExamples;
