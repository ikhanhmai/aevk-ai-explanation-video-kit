//! The README must stay true: its examples are what the command prints, wherever that can be
//! checked without a full-size render, and it names every option and exit code.

mod common;

use aevk::demo::{lint_profile, prepare_bundled, sha256_hex, Event};
use aevk::Fps;
use common::*;
use flatshade::{render_frame, RenderOptions};

fn readme() -> String {
    read("README.md")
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

/// The example block that starts with this command line and contains `marker`, without the
/// command line itself.
fn example(command: &str, marker: &str) -> String {
    let first = format!("$ {command}\n");
    let found: Vec<String> = blocks(&readme(), "text")
        .into_iter()
        .filter(|block| block.starts_with(&first) && block.contains(marker))
        .collect();
    assert_eq!(found.len(), 1, "one example of `{command}` with {marker:?}");
    found[0][first.len()..].to_string()
}

#[cfg(target_os = "linux")]
#[test]
fn the_doctor_example_without_ffmpeg_is_what_the_command_prints() {
    // No ffmpeg is needed for this one, and everything in it is the same on every Linux machine
    // where /tmp can be written.
    let empty = scratch("readme-doctor-none");
    let output = run(aevk_without_tools(&empty)
        .arg("doctor")
        .env("TMPDIR", "/tmp"));
    assert_eq!(code(&output), 2);
    assert_eq!(stdout(&output), example("aevk doctor", "FAIL"));
}

#[test]
fn the_doctor_example_with_ffmpeg_is_what_the_command_prints() {
    if tools_or_skip("the_doctor_example_with_ffmpeg_is_what_the_command_prints").is_none() {
        return;
    }
    let dir = scratch("readme-doctor");
    let output = run(aevk().arg("doctor").env("TMPDIR", &dir));
    assert_eq!(code(&output), 0);
    let printed = stdout(&output);
    let shown = example("aevk doctor", "All 7 checks passed");
    assert_eq!(printed.lines().count(), shown.lines().count());
    for (printed, shown) in printed.lines().zip(shown.lines()) {
        // versions, paths and the temporary directory belong to the machine
        let of_the_machine = ["  ffmpeg ", "  ffprobe ", "  temporary files "]
            .iter()
            .any(|start| shown.starts_with(start));
        if of_the_machine {
            assert_eq!(printed.split("  ").nth(1), shown.split("  ").nth(1));
            assert!(printed.contains("  ok  "), "{printed}");
        } else {
            assert_eq!(printed, shown);
        }
    }
}

#[test]
fn the_usage_example_is_what_the_command_prints() {
    let command = "aevk demo --width 271 --fps 29.97";
    let output = run(aevk().args(command.split(' ').skip(1)));
    assert_eq!(code(&output), 2);
    assert!(stdout(&output).is_empty());
    assert_eq!(stderr(&output), example(command, "2 problems"));
}

#[test]
fn the_demo_example_is_what_a_run_prints() {
    // A full-size run takes too long for a test in a debug build. The lines of the example that
    // do not depend on the machine are built here from the same parts the command uses, and the
    // two frames are rendered.
    let shown = example("aevk demo", "wrote     demo.mp4");
    let has = |line: &str| {
        assert!(
            shown.lines().any(|l| l == line.trim_end_matches('\n')),
            "the example lacks the line {line:?}"
        )
    };
    let prepared = prepare_bundled().unwrap();
    let scene = &prepared.scene;
    let fps = Fps::from_whole(scene.fps()).unwrap();
    let frames = scene.frame_count();
    has(&Event::Captions {
        words: prepared.words,
        chunks: prepared.chunks,
        warnings: Vec::new(),
    }
    .text());
    has(&Event::Scene {
        width: scene.width(),
        height: scene.height(),
        fps,
        frames,
        seconds: scene.duration(),
        objects: scene.object_ids().len(),
    }
    .text());
    let options = RenderOptions::default();
    let first = sha256_hex(&render_frame(scene, fps.time_of(0), &options).rgba);
    let last = sha256_hex(&render_frame(scene, fps.time_of(frames - 1), &options).rgba);
    let encoded = Event::Encoded {
        frames,
        seconds: 1.0,
        ffmpeg_version: String::new(),
        first_frame_sha256: first.clone(),
        last_frame_sha256: last.clone(),
    }
    .text();
    // every line of the step but the first, which carries the time and the ffmpeg version
    for line in encoded.lines().skip(1) {
        has(line);
    }
    let profile = lint_profile(scene.width(), scene.height(), fps).unwrap();
    has(&format!(
        "lint      passed: 0 errors, 0 warnings (vidlint, profile {}; {})",
        profile.name,
        profile.overrides.join(" ")
    ));
    // the JSON excerpt carries the same two hashes
    let text = readme();
    assert!(text.contains(&format!("\"first_frame_sha256\": \"{first}\"")));
    assert!(text.contains(&format!("\"last_frame_sha256\": \"{last}\"")));
}

#[test]
fn every_option_and_default_of_the_help_is_in_the_readme() {
    let help = stdout(&run(aevk().arg("--help")));
    let text = readme();
    let mut options = Vec::new();
    for word in help.split(|c: char| c.is_whitespace() || c == ',') {
        if word.starts_with("--") && word.len() > 2 && !options.contains(&word) {
            options.push(word);
        }
    }
    assert_eq!(
        options,
        [
            "--out",
            "--width",
            "--height",
            "--fps",
            "--threads",
            "--ffmpeg",
            "--ffprobe",
            "--timeout",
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
    for variable in [aevk::env::FFMPEG_VAR, aevk::env::FFPROBE_VAR] {
        assert!(
            help.contains(&format!("${variable}")),
            "{variable} is not in the help"
        );
        assert!(
            text.contains(&format!("`{variable}`")),
            "{variable} is not in the README"
        );
    }
    // the defaults the help names are those of the bundled scene
    let scene = prepare_bundled().unwrap().scene;
    assert!(help.contains(&format!("(default: {})", scene.width())));
    assert!(help.contains(&format!("(default: {})", scene.height())));
    assert!(help.contains(&format!("(default: {})", scene.fps())));
    assert!(text.contains(&format!(
        "Default {} and {}.",
        scene.width(),
        scene.height()
    )));
    assert!(text.contains(&format!("Default {}.", scene.fps())));
    assert!(help.contains("(default: demo.mp4)") && text.contains("Default `demo.mp4`."));
}

#[test]
fn every_exit_code_is_documented() {
    let text = readme();
    let help = stdout(&run(aevk().arg("--help")));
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
    assert!(text.contains("Status: pre-release; formats and flags will change."));
}

#[test]
fn every_error_kind_and_check_id_is_documented() {
    let text = readme();
    for (kind, code, meaning) in aevk::Error::KINDS {
        let mut sentence = meaning.to_string();
        sentence[..1].make_ascii_uppercase();
        let row = format!("| `{kind}` | {code} | {sentence}. |");
        assert!(text.contains(&row), "the README lacks the row {row}");
    }
    // the ids of the doctor's checks, as a run without any tools reports them
    let vars = aevk::env::EnvVars::default();
    let report = aevk::doctor::run(
        &aevk::env::ToolChoice::default(),
        &vars,
        std::time::Duration::from_secs(5),
    );
    assert_eq!(report.checks.len(), 7);
    for check in &report.checks {
        assert!(
            text.contains(&format!("`{}`", check.id)),
            "the README does not name the check {}",
            check.id
        );
    }
}

#[test]
fn the_sentences_of_the_demo_script_are_the_bundled_timeline() {
    // The README quotes the three sentences.
    let timeline = wordstamp::Timeline::from_json(aevk::demo::WORDS_JSON).unwrap();
    let sentences: Vec<&str> = timeline
        .sentences()
        .iter()
        .map(|s| s.text.as_deref().expect("every sentence has its text"))
        .collect();
    let quoted = format!("\"{}\"", sentences.join(" "));
    let flat = readme().replace('\n', " ");
    assert!(flat.contains(&quoted), "the README does not quote {quoted}");
}
