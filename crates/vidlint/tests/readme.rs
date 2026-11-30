//! The README must stay true: its examples are what the command prints, and
//! it names every rule, option, exit code and error kind.
//!
//! The examples made from the README's test clip depend on the encoder, so
//! they are compared only when the installed ffmpeg is the version the
//! README names. Everything else is checked on every machine.
#![cfg(feature = "cli")]

mod common;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use common::{note, scratch, tools_or_skip, Recipe};
use vidlint::rules::RULES;
use vidlint::tools::{self, Tool};
use vidlint::{Error, Profile};

/// The name of the test clip the README builds and checks.
const CLIP: &str = "faulty.mp4";

fn readme() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("README.md");
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn vidlint() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_vidlint"));
    command.stdin(Stdio::null());
    command
}

/// A fresh, empty directory for one test.
fn workdir(name: &str) -> PathBuf {
    let dir = scratch(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
    dir
}

/// The contents of every fenced block with the given language tag.
fn blocks(text: &str, language: &str) -> Vec<String> {
    let open = format!("```{language}");
    let mut out = Vec::new();
    let mut current: Option<String> = None;
    for line in text.lines() {
        match &mut current {
            None if line.trim() == open => current = Some(String::new()),
            None => {}
            Some(_) if line.trim() == "```" => out.extend(current.take()),
            Some(block) => {
                block.push_str(line);
                block.push('\n');
            }
        }
    }
    assert!(current.is_none(), "an unclosed ```{language} block");
    out
}

/// A shell line cut into words; single and double quotes group.
fn words(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut started = false;
    for c in line.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => current.push(c),
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                started = true;
            }
            None if c.is_whitespace() => {
                if started || !current.is_empty() {
                    out.push(std::mem::take(&mut current));
                    started = false;
                }
            }
            None => current.push(c),
        }
    }
    assert!(quote.is_none(), "an unclosed quote in {line:?}");
    if started || !current.is_empty() {
        out.push(current);
    }
    out
}

/// `head -N` and `head -n N` on text.
fn head(stage: &[String], text: &str) -> String {
    let count = match stage {
        [tool, n] if tool == "head" => n.strip_prefix('-'),
        [tool, flag, n] if tool == "head" && flag == "-n" => Some(n.as_str()),
        _ => None,
    };
    let count: usize = count
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| panic!("only `head -N` is understood after a pipe, not {stage:?}"));
    text.lines().take(count).map(|l| format!("{l}\n")).collect()
}

/// Runs one README command line in `dir` the way a shell would show it:
/// what a terminal displays, and the exit code.
fn shell(dir: &Path, line: &str) -> (String, i32) {
    let stages: Vec<Vec<String>> = line.split(" | ").map(words).collect();
    let mut first = stages[0].clone();
    assert_eq!(first.remove(0), "vidlint", "{line}");
    let mut command = vidlint();
    command.current_dir(dir).args(&first);
    if stages.len() == 1 {
        // Both streams into one file, so that their order is the order of
        // writing.
        let log_path = dir.join(".shell-output");
        let log = std::fs::File::create(&log_path).unwrap();
        let status = command
            .stdout(Stdio::from(log.try_clone().unwrap()))
            .stderr(Stdio::from(log))
            .status()
            .unwrap();
        let shown = std::fs::read_to_string(&log_path).unwrap();
        std::fs::remove_file(&log_path).unwrap();
        (shown, status.code().expect("vidlint exits with a code"))
    } else {
        // Only standard output goes down a pipe. An example that pipes
        // must print nothing else, or the README could not say where on
        // the terminal it would show up.
        let output = command.output().unwrap();
        assert!(
            output.stderr.is_empty(),
            "{line}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        let shown = stages[1..]
            .iter()
            .fold(text, |text, stage| head(stage, &text));
        (
            shown,
            output.status.code().expect("vidlint exits with a code"),
        )
    }
}

/// How closely an example is compared with what the command prints.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Compare {
    /// To the letter.
    Exact,
    /// With every number left out: the wording, the lines and their order.
    WithoutNumbers,
}

/// Text with each number replaced by `#` and each run of spaces by one
/// space, so that two reports of different measurements compare equal when
/// they say the same things.
fn without_numbers(text: &str) -> String {
    let in_number = |c: char| c.is_ascii_digit() || matches!(c, '.' | '+' | '-');
    let mut out = String::new();
    let mut run = String::new();
    let flush = |run: &mut String, out: &mut String| {
        if run.chars().any(|c| c.is_ascii_digit()) {
            out.push('#');
        } else {
            out.push_str(run);
        }
        run.clear();
    };
    for c in text.chars() {
        if in_number(c) {
            run.push(c);
            continue;
        }
        flush(&mut run, &mut out);
        if !(c == ' ' && out.ends_with(' ')) {
            out.push(c);
        }
    }
    flush(&mut run, &mut out);
    out
}

/// Checks that `actual` is what the README shows. A line `...` in the
/// README stands for any text; the parts between such lines must appear in
/// order, the first at the start unless a `...` comes before it, and the
/// last at the end unless a `...` follows it.
fn assert_shown(command: &str, shown: &str, actual: &str, compare: Compare) {
    let (shown, actual) = match compare {
        Compare::Exact => (shown.to_string(), actual.to_string()),
        Compare::WithoutNumbers => (without_numbers(shown), without_numbers(actual)),
    };
    let complain = |what: &str| -> ! {
        panic!(
            "the README shows something else for `{command}` ({what}, compared {compare:?}).\n--- README\n{shown}\n--- now\n{actual}"
        )
    };
    let lines: Vec<&str> = shown.lines().collect();
    let parts: Vec<String> = lines
        .split(|line| *line == "...")
        .map(|part| part.iter().map(|l| format!("{l}\n")).collect())
        .collect();
    if parts.len() == 1 {
        if actual != shown {
            complain("the whole output");
        }
        return;
    }
    let last = parts.len() - 1;
    let mut from = 0;
    for (i, part) in parts.iter().enumerate() {
        if part.is_empty() {
            continue;
        }
        let rest = &actual[from..];
        let at = match rest.find(part.as_str()) {
            Some(at) => at,
            None => complain(&format!("part {} of the excerpt", i + 1)),
        };
        if i == 0 && at != 0 {
            complain("the start of the excerpt");
        }
        from += at + part.len();
        if i == last && from != actual.len() {
            complain("the end of the excerpt");
        }
    }
}

/// The examples of the README: every `text` block that has `$ ` command
/// lines, as the list of its commands with what each is shown to print.
fn examples() -> Vec<Vec<(String, String)>> {
    let mut out = Vec::new();
    for block in blocks(&readme(), "text") {
        if !block.lines().any(|l| l.starts_with("$ ")) {
            continue;
        }
        let mut steps: Vec<(String, String)> = Vec::new();
        for line in block.lines() {
            match line.strip_prefix("$ ") {
                Some(command) => steps.push((command.to_string(), String::new())),
                None => {
                    let (_, shown) = steps.last_mut().expect("output before any command");
                    shown.push_str(line);
                    shown.push('\n');
                }
            }
        }
        out.push(steps);
    }
    out
}

fn uses_the_clip(steps: &[(String, String)]) -> bool {
    steps.iter().any(|(command, _)| command.contains(CLIP))
}

/// Runs the examples in `dir` and compares each with the README. Returns
/// how many commands and how many `echo $?` lines were checked.
fn run_examples(
    dir: &Path,
    examples: &[Vec<(String, String)>],
    compare: Compare,
) -> (usize, usize) {
    let (mut commands, mut exit_codes) = (0, 0);
    for steps in examples {
        let mut last_code = None;
        for (command, shown) in steps {
            if command == "echo $?" {
                let code: i32 = last_code.expect("echo $? after a command");
                assert_eq!(shown, &format!("{code}\n"), "exit code in the README");
                exit_codes += 1;
                continue;
            }
            let (actual, code) = shell(dir, command);
            assert_shown(command, shown, &actual, compare);
            last_code = Some(code);
            commands += 1;
        }
    }
    (commands, exit_codes)
}

#[test]
fn the_examples_that_need_no_ffmpeg_print_what_the_readme_shows() {
    let dir = workdir("readme-plain");
    let plain: Vec<_> = examples()
        .into_iter()
        .filter(|steps| !uses_the_clip(steps))
        .collect();
    let (commands, exit_codes) = run_examples(&dir, &plain, Compare::Exact);
    // explain, profile, --version and the error document
    assert_eq!(commands, 4, "every example was found and run");
    assert_eq!(exit_codes, 1);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The ffmpeg vidlint would run, and the version it reports.
fn installed_ffmpeg() -> (PathBuf, String) {
    let found = tools::locate(Tool::Ffmpeg, None, &["VIDLINT_FFMPEG"], &|name| {
        std::env::var_os(name)
    })
    .unwrap_or_else(|e| panic!("{e}"));
    let version = tools::version(Tool::Ffmpeg, &found.path, Duration::from_secs(20))
        .unwrap_or_else(|e| panic!("{e}"));
    (found.path, version)
}

/// Whether a version is one of the 6.1 series, which the README's outputs
/// were made with.
fn is_6_1(version: &str) -> bool {
    version == "6.1" || version.starts_with("6.1.") || version.starts_with("6.1-")
}

/// The words of the README's command that builds the test clip.
fn clip_recipe() -> Vec<String> {
    let found: Vec<String> = blocks(&readme(), "sh")
        .into_iter()
        .filter(|block| block.starts_with("ffmpeg ") && block.contains(CLIP))
        .collect();
    assert_eq!(found.len(), 1, "one command that builds {CLIP}");
    let mut recipe = words(&found[0].replace("\\\n", " "));
    assert_eq!(recipe.remove(0), "ffmpeg");
    assert_eq!(recipe.last().map(String::as_str), Some(CLIP));
    recipe
}

/// The size the README shows for the test clip, from the `file` line of
/// its reports. Every report must show the same.
fn clip_size_in_the_readme() -> u64 {
    let text = readme();
    let mut sizes: Vec<u64> = text
        .lines()
        .filter_map(|line| line.strip_prefix("  file "))
        .filter_map(|rest| rest.trim().strip_suffix(" bytes"))
        .map(|n| n.parse().expect("a number of bytes"))
        .collect();
    assert_eq!(sizes.len(), 2, "the `file` lines of check and facts");
    sizes.dedup();
    assert_eq!(sizes.len(), 1, "one size for the one clip");
    sizes[0]
}

#[test]
fn the_examples_made_from_the_test_clip_print_what_the_readme_shows() {
    let name = "the_examples_made_from_the_test_clip_print_what_the_readme_shows";
    // What can be said without ffmpeg: the examples are there, and they
    // agree with each other about the clip.
    let from_the_clip: Vec<_> = examples()
        .into_iter()
        .filter(|s| uses_the_clip(s))
        .collect();
    let recipe = clip_recipe();
    let size_shown = clip_size_in_the_readme();
    assert!(readme().contains("made with ffmpeg 6.1.1 on a machine"));
    if !tools_or_skip(name) {
        return;
    }
    let (ffmpeg, version) = installed_ffmpeg();
    if !is_6_1(&version) {
        note(&format!(
            "{name} did not compare the examples made from {CLIP}: they are from ffmpeg \
             6.1.1 and this is ffmpeg {version}"
        ));
        return;
    }
    let dir = workdir("readme-clip");
    let built = Command::new(&ffmpeg)
        .current_dir(&dir)
        .args(["-hide_banner", "-nostdin", "-v", "error"])
        .args(&recipe)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "the README's ffmpeg command failed: {}",
        String::from_utf8_lossy(&built.stderr)
    );
    let size = std::fs::metadata(dir.join(CLIP)).unwrap().len();
    // The same ffmpeg version on another kind of machine encodes the clip
    // a little differently, and then the measured numbers differ too.
    let compare = if size == size_shown {
        Compare::Exact
    } else {
        note(&format!(
            "{name} compared the examples made from {CLIP} without their numbers: this \
             ffmpeg {version} made a file of {size} bytes, the README's has {size_shown}"
        ));
        Compare::WithoutNumbers
    };
    let (commands, exit_codes) = run_examples(&dir, &from_the_clip, compare);
    // check, check --json and facts
    assert_eq!(commands, 3, "every example was found and run");
    assert_eq!(exit_codes, 1);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The test above passes when it could not compare the examples, so the
/// note that says what it left out must show although the test passes. It
/// is run here as a program of its own, with an ffmpeg that reports another
/// version.
#[cfg(unix)]
#[test]
fn a_comparison_that_was_left_out_is_said_in_a_note() {
    let name = "a_comparison_that_was_left_out_is_said_in_a_note";
    if !tools_or_skip(name) || !Path::new("/bin/sh").is_file() {
        return;
    }
    let (ffmpeg, _) = installed_ffmpeg();
    let dir = workdir("readme-other-version");
    // The installed ffmpeg under another version number.
    let other = common::script(
        &dir,
        "ffmpeg",
        "#!/bin/sh\n\
         if [ \"$1\" = \"-version\" ]; then\n\
         echo \"ffmpeg version 5.0.9 Copyright\"\n\
         exit 0\n\
         fi\n\
         exec \"$VIDLINT_TEST_FFMPEG\" \"$@\"\n",
    );
    let compared = "the_examples_made_from_the_test_clip_print_what_the_readme_shows";
    let output = Command::new(std::env::current_exe().unwrap())
        .args([compared, "--exact", "--test-threads", "1"])
        .env("VIDLINT_FFMPEG", &other)
        .env("VIDLINT_TEST_FFMPEG", &ffmpeg)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&output.stderr);
    let result = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{result}{said}");
    assert!(result.contains("1 passed"), "{result}");
    assert_eq!(
        said.lines()
            .filter(|l| l.starts_with("note: "))
            .collect::<Vec<_>>(),
        [format!(
            "note: {compared} did not compare the examples made from {CLIP}: they are from \
             ffmpeg 6.1.1 and this is ffmpeg 5.0.9"
        )],
        "{said}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn comparing_without_numbers_keeps_the_words() {
    let shown = "  video       h264 (High), yuv420p, 1080x1920, 30/1 fps, 180 frames, 6.000 s\n";
    let other = "  video  h264 (High), yuv420p, 1080x1920, 30/1 fps, 181 frames, 6.033 s\n";
    assert_eq!(without_numbers(shown), without_numbers(other));
    assert_eq!(
        without_numbers(shown),
        " video h# (High), yuv#p, #x#, #/# fps, # frames, # s\n"
    );
    assert_eq!(
        without_numbers("VL0301  error  2.000-2.533 s  -21.76 LUFS  +0.000 s - x"),
        "VL# error # s # LUFS # s - x"
    );
    assert_ne!(
        without_numbers("the picture is black for 0.5 s"),
        without_numbers("the picture is frozen for 0.5 s")
    );
}

#[test]
fn an_excerpt_must_appear_in_order_and_reach_the_ends_it_shows() {
    let actual = "a\nb\nc\nd\ne\n";
    assert_shown("x", "a\nb\n...\nd\ne\n", actual, Compare::Exact);
    assert_shown("x", "...\nc\n...\ne\n", actual, Compare::Exact);
    assert_shown("x", "a\n...\n", actual, Compare::Exact);
    assert_shown("x", actual, actual, Compare::Exact);
    for wrong in [
        "b\n...\ne\n",      // does not start at the start
        "a\n...\nd\n",      // does not reach the end
        "a\n...\nd\nc\n",   // out of order
        "a\nb\nc\nd\n",     // not the whole output
        "...\nc\nx\n...\n", // a line that is not printed
    ] {
        let failed = std::panic::catch_unwind(|| {
            assert_shown("x", wrong, actual, Compare::Exact);
        });
        assert!(failed.is_err(), "{wrong:?} must not pass");
    }
}

/// The words in backticks in a piece of text.
fn in_backticks(text: &str) -> Vec<&str> {
    text.split('`').skip(1).step_by(2).collect()
}

/// The cells of every row of every Markdown table, header rows included.
fn table_rows(text: &str) -> Vec<Vec<String>> {
    text.lines()
        .filter(|line| line.starts_with("| ") && line.ends_with(" |"))
        .map(|line| {
            line[1..line.len() - 1]
                .split(" | ")
                .map(|cell| cell.trim().to_string())
                .collect()
        })
        .collect()
}

#[test]
fn the_table_of_checks_lists_every_rule() {
    let listed: Vec<(String, String)> = table_rows(&readme())
        .into_iter()
        .filter(|row| row.len() == 3 && row[0].starts_with("VL"))
        .map(|row| (row[0].clone(), row[1].clone()))
        .collect();
    let known: Vec<(String, String)> = RULES
        .iter()
        .map(|rule| (rule.code.to_string(), rule.name.to_string()))
        .collect();
    assert_eq!(listed, known);
    // The rules a profile cannot switch on by default are named as warnings.
    for rule in RULES {
        let row = readme()
            .lines()
            .find(|line| line.starts_with(&format!("| {} | ", rule.code)))
            .map(str::to_string)
            .unwrap();
        assert_eq!(
            row.contains("| Warning: "),
            rule.default_severity == vidlint::Severity::Warning,
            "{row}"
        );
    }
}

fn help() -> String {
    let output = vidlint().arg("--help").output().unwrap();
    assert!(output.status.success());
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn every_option_of_the_help_is_in_the_readme() {
    let help = help();
    let text = readme();
    let mut options = Vec::new();
    for word in help.split(|c: char| c.is_whitespace() || c == ',') {
        // An option at the end of a sentence has a full stop after it.
        let word = word.trim_end_matches('.');
        if word.starts_with("--") && word.len() > 2 && !options.contains(&word) {
            options.push(word);
        }
    }
    assert_eq!(
        options,
        [
            "--profile",
            "--set",
            "--no-audio",
            "--mask-band",
            "--ffmpeg",
            "--ffprobe",
            "--timeout",
            "--no-decode",
            "--json",
            "--help",
            "--version"
        ]
    );
    for option in options {
        assert!(
            text.contains(&format!("`{option}")),
            "{option} is not in the README"
        );
    }
    for short in ["-h", "-V"] {
        assert!(
            help.contains(&format!("  {short}, ")),
            "{short} in the help"
        );
        assert!(
            text.contains(&format!("`{short}`")),
            "{short} in the README"
        );
    }
    for variable in ["VIDLINT_FFMPEG", "VIDLINT_FFPROBE"] {
        assert!(
            help.contains(&format!("${variable}")),
            "{variable} in the help"
        );
        assert!(
            text.contains(&format!("`{variable}`")),
            "{variable} in the README"
        );
    }
    // The limits of --timeout are the same in both.
    assert!(help.contains("1 to 86400") && text.contains("from 1 to 86400; default 600"));
    assert!(help.contains("(default 600)"));
    // The README's example of overrides is a valid command line: it gets as
    // far as looking for the file.
    let example: Vec<String> = blocks(&text, "sh")
        .into_iter()
        .filter(|block| block.starts_with("vidlint check clip.mp4 --profile wide"))
        .collect();
    assert_eq!(example.len(), 1, "the example with --set");
    let dir = workdir("readme-overrides");
    let (shown, code) = shell(&dir, &example[0].replace("\\\n", " "));
    assert_eq!(
        (shown.as_str(), code),
        ("vidlint: cannot read clip.mp4: no such file\n", 2)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn every_exit_code_and_error_kind_is_documented() {
    let text = readme();
    let help = help();
    for code in 0..=3 {
        assert!(
            text.contains(&format!("| {code} | ")),
            "exit code {code} in the README"
        );
        assert!(
            help.contains(&format!("\n  {code}  ")),
            "exit code {code} in the help"
        );
    }
    let listed: Vec<Vec<String>> = table_rows(&text)
        .into_iter()
        .filter(|row| row.len() == 3 && in_backticks(&row[0]).len() == 1 && row[1].len() == 1)
        .collect();
    let known: Vec<Vec<String>> = Error::KINDS
        .iter()
        .map(|(kind, code, meaning)| {
            let mut sentence = meaning.to_string();
            sentence[..1].make_ascii_uppercase();
            vec![
                format!("`{kind}`"),
                code.to_string(),
                format!("{sentence}."),
            ]
        })
        .collect();
    assert_eq!(listed, known);
    assert!(text.contains("Status: pre-release; formats and flags will change."));
    assert!(text.contains(
        "Part of the [AI Explanation Video Kit](https://github.com/ikhanhmai/aevk-ai-explanation-video-kit)."
    ));
}

#[test]
fn the_list_of_keys_and_defaults_is_the_shorts_profile() {
    let text = readme();
    let listed: Vec<String> = blocks(&text, "text")
        .into_iter()
        .filter(|block| block.starts_with("width = "))
        .collect();
    assert_eq!(listed.len(), 1, "the list of keys and defaults");
    let printed: String = Profile::shorts()
        .to_toml()
        .lines()
        .filter(|line| {
            !line.is_empty()
                && !line.starts_with('#')
                && !line.starts_with("name = ")
                && *line != "[severity]"
        })
        .map(|line| format!("{line}\n"))
        .collect();
    assert_eq!(listed[0], printed);
    // The profile file the README shows is a valid one.
    let example: Vec<String> = blocks(&text, "toml");
    assert_eq!(example.len(), 1, "one example profile");
    let profile = Profile::from_toml_str(&example[0]).unwrap();
    assert_eq!((profile.name.as_str(), profile.width), ("talk", 1920));
    assert_eq!(profile.mask_band, Some([0.64, 0.76]));
}

/// The keys of the outermost object of a pretty-printed document, in the
/// order they are printed.
fn top_level_keys(json: &str) -> Vec<String> {
    json.lines()
        .filter_map(|line| line.strip_prefix("  \""))
        .filter_map(|rest| rest.split_once("\":").map(|(key, _)| key.to_string()))
        .collect()
}

/// The keys the README's table of JSON documents gives for a command:
/// those named before the first colon of its cell.
fn documented_keys(command: &str) -> Vec<String> {
    let rows: Vec<Vec<String>> = table_rows(&readme())
        .into_iter()
        .filter(|row| row.len() == 2 && row[0] == format!("`{command}`"))
        .collect();
    assert_eq!(rows.len(), 1, "one row for {command} in the table of keys");
    let cell = rows[0][1].split(':').next().unwrap_or_default();
    in_backticks(cell).into_iter().map(str::to_string).collect()
}

/// Checks a document against the README: the envelope around the keys the
/// table gives for the command.
fn assert_documented(command: &str, json: &str) {
    let mut expected = vec!["tool".to_string(), "version".into(), "command".into()];
    expected.extend(documented_keys(command));
    expected.extend(["ok".to_string(), "exit_code".into()]);
    assert_eq!(top_level_keys(json), expected, "{command}");
    let value: serde_json::Value = serde_json::from_str(json).unwrap();
    assert_eq!(value["tool"], "vidlint");
    assert_eq!(value["command"], command);
    assert_eq!(value["ok"], value["exit_code"] == 0);
}

fn stdout_of(args: &[&str]) -> String {
    let output = vidlint().args(args).output().unwrap();
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn the_json_documents_have_the_keys_the_readme_lists() {
    let name = "the_json_documents_have_the_keys_the_readme_lists";
    let text = readme();
    assert!(text.contains(
        "starts with `tool` (always `\"vidlint\"`), `version` and `command`, and\nends with `ok` and `exit_code`"
    ));
    assert_documented("profile", &stdout_of(&["profile", "--json"]));
    let rules = stdout_of(&["explain", "--json"]);
    assert_documented("explain", &rules);
    // The keys of a rule, as the table names them after the colon.
    let row: Vec<Vec<String>> = table_rows(&text)
        .into_iter()
        .filter(|row| row.len() == 2 && row[0] == "`explain`")
        .collect();
    let mut listed: Vec<&str> = in_backticks(row[0][1].split_once(':').unwrap().1);
    listed.sort_unstable();
    let value: serde_json::Value = serde_json::from_str(&rules).unwrap();
    let rule = value["rules"][0].as_object().unwrap();
    let mut printed: Vec<&str> = rule.keys().map(String::as_str).collect();
    printed.sort_unstable();
    assert_eq!(listed, printed);

    // The sentence under `check` names the keys of its document in order.
    let sentence = text
        .split_once("prints one JSON object with the keys")
        .and_then(|(_, rest)| rest.split_once("in that order"))
        .map(|(keys, _)| keys)
        .expect("the sentence that lists the keys of a check");
    let in_the_sentence: Vec<String> = in_backticks(sentence)
        .into_iter()
        .map(str::to_string)
        .collect();

    // The documents of check and facts need a file that ffmpeg can read.
    if !tools_or_skip(name) {
        return;
    }
    let clip = Recipe::brief().build("readme-keys");
    let path = clip.path().to_str().expect("test paths are UTF-8");
    let checked = stdout_of(&["check", path, "--json"]);
    assert_documented("check", &checked);
    assert_eq!(top_level_keys(&checked), in_the_sentence);
    assert_documented("facts", &stdout_of(&["facts", path, "--json"]));
}
