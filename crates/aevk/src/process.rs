//! Small pieces for the one program aevk feeds itself, `ffmpeg` while it encodes: a clock limit,
//! a reader for its error output, and that output cut down to a message.
//!
//! Programs that are only asked a question (`-version`, `-encoders`) are run by
//! `vidlint::tools`, which has the deadline and the clean-up for that.

use std::io::Read;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use crate::escape::on_one_line;

/// Bytes of a program's error output that are kept.
pub(crate) const STDERR_LIMIT: usize = 64 * 1024;
/// Limits longer than this (about a year) are treated as this, so that clock arithmetic cannot
/// overflow.
const LONGEST_LIMIT: Duration = Duration::from_secs(366 * 24 * 3600);
/// How long to wait for a program's error output after the program has exited. The stream closes
/// with the program unless something the program started still holds it.
pub(crate) const STDERR_GRACE: Duration = Duration::from_secs(2);
/// How often a running program is asked whether it has exited.
pub(crate) const POLL: Duration = Duration::from_millis(5);

/// The moment `limit` from now.
pub(crate) fn deadline_after(limit: Duration) -> Instant {
    Instant::now() + limit.min(LONGEST_LIMIT)
}

/// Reads a stream to its end on a thread of its own, keeps at most `limit` bytes of it and sends
/// them when the stream closes. Reading goes on past the limit so that the writer never blocks.
pub(crate) fn drain<R: Read + Send + 'static>(mut stream: R, limit: usize) -> Receiver<Vec<u8>> {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut kept = Vec::new();
        let mut buffer = [0u8; 8192];
        loop {
            match stream.read(&mut buffer) {
                Ok(0) => break,
                Ok(n) => {
                    let room = limit.saturating_sub(kept.len());
                    kept.extend_from_slice(&buffer[..n.min(room)]);
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
        let _ = sender.send(kept);
    });
    receiver
}

/// The last lines of a program's error output as one line of text: without control characters,
/// without the `[name @ 0x55d0c0ffee]` prefixes ffmpeg puts in front of messages, and with
/// invisible characters written as `\u{...}`.
pub(crate) fn last_lines(stderr: &str, lines: usize) -> String {
    let cleaned: Vec<String> = stderr
        .lines()
        .filter_map(|line| {
            let mut line = line.trim();
            if line.starts_with('[') {
                if let Some(end) = line.find("] ") {
                    if line[..end].contains(" @ 0x") {
                        line = line[end + 2..].trim();
                    }
                }
            }
            let line: String = line.chars().filter(|c| !c.is_control()).take(300).collect();
            (!line.is_empty()).then_some(line)
        })
        .collect();
    let from = cleaned.len().saturating_sub(lines);
    on_one_line(&cleaned[from..].join("; "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_output_is_reduced_to_its_last_lines() {
        let text = "first\n[libx264 @ 0x55d0c0ffee] width not divisible by 2 (271x480)\n\n\
                    Error while opening encoder\x07\n";
        assert_eq!(
            last_lines(text, 2),
            "width not divisible by 2 (271x480); Error while opening encoder"
        );
        assert_eq!(last_lines("", 3), "");
        assert_eq!(last_lines("[not a prefix] kept", 1), "[not a prefix] kept");
        // what could hide in a message is written out
        assert_eq!(
            last_lines("a\u{200b}b\u{2028}c\n", 1),
            "a\\u{200b}b\\u{2028}c"
        );
    }

    #[test]
    fn a_stream_is_read_to_its_end_and_cut_at_the_limit() {
        let kept = drain(std::io::Cursor::new(vec![7u8; 20_000]), 12_345)
            .recv_timeout(Duration::from_secs(20))
            .expect("the reader finishes");
        assert_eq!(kept, vec![7u8; 12_345]);
    }

    #[test]
    fn an_absurd_limit_does_not_overflow() {
        let _ = deadline_after(Duration::MAX);
    }
}
