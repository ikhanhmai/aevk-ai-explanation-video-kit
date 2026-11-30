//! Running a helper program directly, with an argument vector and under a time limit.
//!
//! Nothing here goes through a shell, and no path out of these functions leaves a process behind.

use std::ffi::OsStr;
use std::io::Read;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

/// Bytes of a program's standard output that are kept.
const STDOUT_LIMIT: usize = 4 * 1024 * 1024;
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

/// What a finished program printed.
#[derive(Debug)]
pub(crate) struct Captured {
    /// Whether it exited with status 0.
    pub success: bool,
    /// Its standard output, as text.
    pub stdout: String,
    /// Its error output, as text.
    pub stderr: String,
}

/// Why a program did not produce a result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RunError {
    /// It could not be started, or could not be waited for.
    Start(String),
    /// It ran past the time limit and was stopped.
    Timeout,
}

/// Kills and reaps the child when dropped.
pub(crate) struct KillOnDrop(pub Child);

impl Drop for KillOnDrop {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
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

/// The last lines of a program's error output as one line of text, without control characters
/// and without the `[name @ 0x55d0c0ffee]` prefixes ffmpeg puts in front of messages.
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
    cleaned[from..].join("; ")
}

/// Runs a program to its end and returns what it printed.
///
/// The program gets no standard input. It is killed when the time limit passes.
pub(crate) fn capture<S: AsRef<OsStr>>(
    program: &Path,
    args: &[S],
    limit: Duration,
) -> Result<Captured, RunError> {
    let child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| RunError::Start(e.to_string()))?;
    let mut guard = KillOnDrop(child);
    let (Some(stdout), Some(stderr)) = (guard.0.stdout.take(), guard.0.stderr.take()) else {
        return Err(RunError::Start("its output pipes were not created".into()));
    };
    let stdout = drain(stdout, STDOUT_LIMIT);
    let stderr = drain(stderr, STDERR_LIMIT);
    let deadline = deadline_after(limit);
    let left = || deadline.saturating_duration_since(Instant::now());

    // Standard output closes when the program has nothing more to say.
    let stdout = match stdout.recv_timeout(left()) {
        Ok(bytes) => bytes,
        Err(RecvTimeoutError::Timeout) => return Err(RunError::Timeout),
        Err(RecvTimeoutError::Disconnected) => Vec::new(),
    };
    let status = loop {
        match guard.0.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() >= deadline => return Err(RunError::Timeout),
            Ok(None) => thread::sleep(POLL),
            Err(e) => return Err(RunError::Start(format!("waiting for it failed: {e}"))),
        }
    };
    let stderr = stderr.recv_timeout(STDERR_GRACE).unwrap_or_default();
    Ok(Captured {
        success: status.success(),
        stdout: String::from_utf8_lossy(&stdout).into_owned(),
        stderr: String::from_utf8_lossy(&stderr).into_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn sh() -> Option<PathBuf> {
        let sh = PathBuf::from("/bin/sh");
        sh.is_file().then_some(sh)
    }

    #[test]
    fn a_program_that_cannot_be_started_is_reported() {
        let none: [&str; 0] = [];
        let err = capture(
            Path::new("/no/such/dir/tool"),
            &none,
            Duration::from_secs(1),
        )
        .unwrap_err();
        assert!(matches!(err, RunError::Start(_)), "{err:?}");
    }

    #[test]
    fn output_and_status_are_captured() {
        let Some(sh) = sh() else { return };
        let done = capture(
            &sh,
            &["-c", "echo out; echo err >&2; exit 3"],
            Duration::from_secs(20),
        )
        .unwrap();
        assert!(!done.success);
        assert_eq!(done.stdout, "out\n");
        assert_eq!(done.stderr, "err\n");
    }

    #[test]
    fn a_program_that_runs_too_long_is_stopped() {
        let Some(sh) = sh() else { return };
        let started = Instant::now();
        let err = capture(&sh, &["-c", "exec sleep 30"], Duration::from_millis(200)).unwrap_err();
        assert_eq!(err, RunError::Timeout);
        assert!(started.elapsed() < Duration::from_secs(10));
    }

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
    }

    #[test]
    fn an_absurd_limit_does_not_overflow() {
        let _ = deadline_after(Duration::MAX);
    }
}
