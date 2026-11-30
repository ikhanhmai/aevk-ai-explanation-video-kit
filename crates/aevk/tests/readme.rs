//! The README must stay true: its examples are what the command prints, wherever that can be
//! checked without a full-size render, and it names every option and exit code.

mod common;

use std::path::PathBuf;

use aevk::demo::{lint_profile, prepare_bundled, sha256_hex, Event};
use aevk::Fps;
use common::*;
use flatshade::{render_frame, CheckOptions, RenderOptions};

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

/// Every command line the README shows, in order.
fn commands_shown() -> Vec<String> {
    blocks(&readme(), "text")
        .iter()
        .filter_map(|block| block.lines().next())
        .filter_map(|line| line.strip_prefix("$ "))
        .map(str::to_string)
        .collect()
}

#[test]
fn every_example_command_of_the_readme_is_checked_here() {
    // A new example needs a test below; this list is what the tests cover.
    assert_eq!(
        commands_shown(),
        [
            "aevk doctor",
            "aevk doctor",
            "aevk demo",
            "aevk demo --width 540 --out narrow.mp4",
            "aevk demo --width 271 --fps 29.97",
            "aevk demo my-scene.json",
            "aevk demo --out videos/demo.mp4",
            "aevk demo --json",
            "aevk demo --json --out videos/demo.mp4",
        ]
    );
}

#[cfg(target_os = "linux")]
#[test]
fn the_doctor_example_without_ffmpeg_is_what_the_command_prints() {
    // No ffmpeg is needed for this one, and everything in it is the same on every Linux machine:
    // the install command in the fix lines is the one for Linux.
    let dir = scratch("readme-doctor-none");
    let empty = dir.join("empty-path");
    let work = dir.join("work");
    std::fs::create_dir_all(&empty).unwrap();
    std::fs::create_dir_all(&work).unwrap();
    let output = run(aevk_without_tools(&empty).arg("doctor").current_dir(&work));
    assert_eq!(code(&output), 2);
    assert_eq!(stdout(&output), example("aevk doctor", "FAIL"));
    assert!(listing(&work).is_empty());
}

#[test]
fn the_doctor_example_with_ffmpeg_is_what_the_command_prints() {
    if tools_or_skip("the_doctor_example_with_ffmpeg_is_what_the_command_prints").is_none() {
        return;
    }
    let dir = scratch("readme-doctor");
    let output = run(aevk().arg("doctor").current_dir(&dir));
    assert_eq!(code(&output), 0);
    let printed = stdout(&output);
    let shown = example("aevk doctor", "All 7 checks passed");
    assert_eq!(printed.lines().count(), shown.lines().count());
    for (printed, shown) in printed.lines().zip(shown.lines()) {
        // versions and paths belong to the machine
        let of_the_machine = ["  ffmpeg ", "  ffprobe "]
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
fn the_usage_examples_are_what_the_command_prints() {
    let dir = scratch("readme-usage");
    for (command, marker) in [
        ("aevk demo --width 271 --fps 29.97", "2 problems"),
        ("aevk demo my-scene.json", "unexpected argument"),
    ] {
        let output = run(aevk().args(command.split(' ').skip(1)).current_dir(&dir));
        assert_eq!(code(&output), 2, "{command}");
        assert!(stdout(&output).is_empty(), "{command}");
        let shown = example(command, marker);
        assert_eq!(stderr(&output), shown, "{command}");
        // after a mistake on the command line, the last line says where the help is
        assert!(shown.ends_with("Try 'aevk demo --help'.\n"), "{command}");
    }
    assert!(listing(&dir).is_empty());
}

#[test]
fn the_examples_of_a_target_that_cannot_be_written_are_what_the_command_prints() {
    // No ffmpeg is needed, and none is offered: the target is tried before anything else.
    let dir = scratch("readme-target");
    let command = "aevk demo --out videos/demo.mp4";
    let output = run(aevk_without_tools(&dir)
        .args(command.split(' ').skip(1))
        .current_dir(&dir));
    assert_eq!(code(&output), 2);
    assert!(stdout(&output).is_empty());
    let shown = example(command, "cannot write");
    assert_eq!(stderr(&output), shown);
    assert!(!shown.contains("Try "), "not a mistake on the command line");

    // the same run with --json: the document on standard output, the message on standard error
    let command = "aevk demo --json --out videos/demo.mp4";
    let output = run(aevk_without_tools(&dir)
        .args(command.split(' ').skip(1))
        .current_dir(&dir));
    assert_eq!(code(&output), 2);
    assert_eq!(stdout(&output), example(command, "\"kind\": \"output\""));
    assert_eq!(stderr(&output), shown);
    assert!(listing(&dir).is_empty());
}

#[test]
fn the_example_of_a_refused_size_is_what_the_command_prints() {
    // Nothing is rendered in this example, so the real command can be run at the real size.
    let name = "the_example_of_a_refused_size_is_what_the_command_prints";
    if tools_or_skip(name).is_none() {
        return;
    }
    let dir = scratch("readme-narrow");
    let command = "aevk demo --width 540 --out narrow.mp4";
    let output = run(aevk().args(command.split(' ').skip(1)).current_dir(&dir));
    assert_eq!(code(&output), 1, "{}", stderr(&output));
    let shown = example(command, "so nothing was rendered");
    let printed = format!("{}{}", stdout(&output), stderr(&output));
    assert_eq!(printed.lines().count(), shown.lines().count(), "{printed}");
    for (printed, shown) in printed.lines().zip(shown.lines()) {
        // the first line has the versions and paths of the machine's programs
        if shown.starts_with("tools ") {
            assert!(printed.starts_with("tools     ffmpeg "), "{printed}");
        } else {
            assert_eq!(printed, shown);
        }
    }
    assert!(stderr(&output).starts_with("aevk: the layout check found 7 errors at 540x1920"));
    assert!(listing(&dir).is_empty());
}

#[cfg(target_os = "linux")]
#[test]
fn the_message_for_a_report_that_cannot_be_printed_is_what_the_command_prints() {
    let name = "the_message_for_a_report_that_cannot_be_printed_is_what_the_command_prints";
    if tools_or_skip(name).is_none() {
        return;
    }
    let Some(full) = full_device() else {
        return; // no /dev/full on this machine
    };
    let shown: Vec<String> = blocks(&readme(), "text")
        .into_iter()
        .filter(|block| block.starts_with("aevk: cannot write to standard output: "))
        .collect();
    assert_eq!(shown.len(), 1, "the one example of the message");
    // a small frame instead of the full size; the message is the same
    let dir = scratch("readme-full-stdout");
    let output = run(aevk()
        .args(["demo", "--width", "180", "--height", "320", "--fps", "5"])
        .current_dir(&dir)
        .stdout(full));
    assert_eq!(code(&output), 2);
    assert_eq!(stderr(&output), shown[0]);
    assert_eq!(listing(&dir), ["demo.mp4"]);
}

#[test]
fn the_demo_example_is_what_a_run_prints() {
    // A full-size run takes too long for a test in a debug build. The lines of the example that
    // do not depend on the machine are built here from the same parts the command uses, the
    // layout is checked at full size, and the two frames are rendered.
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
    let rate = fps.frame_rate();
    let frames = rate.frame_count(scene);
    has(&Event::Captions {
        words: prepared.words,
        chunks: prepared.chunks,
        warnings: prepared.warnings.clone(),
    }
    .text());
    let scene_step = Event::Scene {
        width: scene.width(),
        height: scene.height(),
        fps,
        frames,
        seconds: scene.duration(),
        objects: scene.object_ids().len(),
    };
    has(&scene_step.text());
    let layout = Event::Layout(flatshade::check(scene, &CheckOptions::default()));
    for line in layout.text().lines() {
        has(line);
    }
    let options = RenderOptions::default();
    let first = sha256_hex(&render_frame(scene, rate.time_of(0), &options).rgba);
    let last = sha256_hex(&render_frame(scene, rate.time_of(frames - 1), &options).rgba);
    let encoded = Event::Encoded {
        frames,
        // the time of the run the JSON excerpt is from
        seconds: 4.801,
        ffmpeg_version: "6.1.1-3ubuntu5".to_string(),
        first_frame_sha256: first.clone(),
        last_frame_sha256: last.clone(),
    };
    // every line of the step but the first, which carries the time and the ffmpeg version
    for line in encoded.text().lines().skip(1) {
        has(line);
    }
    let profile = lint_profile(scene.width(), scene.height(), fps).unwrap();
    has(&format!(
        "lint      passed: 0 errors, 0 warnings (vidlint, profile {}; {})",
        profile.name,
        profile.overrides.join(" ")
    ));
    // the steps are the eight of the table, in this order
    let labels: Vec<&str> = shown
        .lines()
        .filter(|line| !line.starts_with(' '))
        .map(|line| line.split_whitespace().next().unwrap())
        .collect();
    assert_eq!(
        labels,
        ["tools", "captions", "scene", "layout", "render", "encoded", "lint", "wrote"]
    );
    let text = readme();
    for label in labels {
        assert!(text.contains(&format!("| `{label}` | ")), "{label}");
    }

    // The JSON excerpt carries the same hashes and the same scene facts. A key of the document
    // is printed as `  "key": {`, its lines, and `  },` when another key follows.
    let excerpt = example("aevk demo --json", "\"encode\": {");
    for step in [&encoded, &scene_step] {
        let (key, value) = step.json().unwrap();
        let printed = format!("{:#}", serde_json::json!({ key: value }));
        let inner: Vec<&str> = printed.lines().collect();
        let inner = inner[1..inner.len() - 2].join("\n");
        assert!(
            excerpt.contains(&format!("{inner}\n  }},\n")),
            "the excerpt lacks:\n{inner}"
        );
    }
    assert!(excerpt.contains(&format!("\"first_frame_sha256\": \"{first}\"")));
    assert!(excerpt.contains(&format!("\"last_frame_sha256\": \"{last}\"")));

    // the hashes are the frames 000000 and 000179 of the renderer's own example, as the text says
    assert!(
        text.contains("frames\n000000 and 000179 of `flatshade hash scenes/hydraulic-press.json`")
    );
    assert_eq!(frames - 1, 179);
}

#[test]
fn the_sizes_and_names_quoted_in_the_text_are_those_of_the_examples() {
    let text = readme();
    // the file size of the demo example is the one the JSON excerpt and the prose repeat
    let shown = example("aevk demo", "wrote     demo.mp4");
    let wrote = shown.lines().last().unwrap();
    let bytes: u64 = wrote
        .strip_prefix("wrote     demo.mp4 (")
        .and_then(|rest| rest.strip_suffix(" bytes)"))
        .expect("the last line of the example")
        .parse()
        .unwrap();
    assert!(text.contains(&format!("\"bytes\": {bytes},")));
    // a name with a line break, as the text report shows it
    let odd = Event::Written {
        path: PathBuf::from("a\nb.mp4"),
        bytes,
    }
    .text();
    assert_eq!(odd.lines().count(), 1);
    assert!(
        text.contains(&format!("`{}`", odd.trim_end())),
        "the README does not show {odd:?}"
    );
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
            "--version",
            "--licences"
        ]
    );
    for option in options {
        assert!(
            text.contains(&format!("`{option}")),
            "{option} is not in the README"
        );
    }
    // the short form of --out
    assert!(help.contains("-o, --out <FILE>") && text.contains("`-o <FILE>`"));
    // the variables, in the order they are read
    for kind in [aevk::env::ToolKind::Ffmpeg, aevk::env::ToolKind::Ffprobe] {
        let [own, shared] = aevk::env::variables(kind);
        let line = help
            .lines()
            .position(|line| line.contains(&format!("${own},")))
            .unwrap_or_else(|| panic!("{own} is not in the help"));
        let said = help
            .lines()
            .skip(line)
            .take(2)
            .collect::<Vec<_>>()
            .join(" ");
        let own_at = said.find(&format!("${own}")).unwrap();
        let shared_at = said
            .find(&format!("${shared}"))
            .unwrap_or_else(|| panic!("{shared} is not in the help"));
        let path_at = said.find("then PATH").expect("PATH comes last");
        assert!(own_at < shared_at && shared_at < path_at, "{said}");
        for variable in [own, shared] {
            assert!(
                text.contains(&format!("`{variable}`")),
                "{variable} is not in the README"
            );
        }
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
    // the table has those rows and no other
    let rows = text
        .lines()
        .filter(|line| {
            line.starts_with("| `") && (line.contains("` | 2 | ") || line.contains("` | 3 | "))
        })
        .count();
    assert_eq!(rows, aevk::Error::KINDS.len());
    // the ids of the doctor's checks, as a run without any tools reports them
    let vars = aevk::env::EnvVars {
        work_dir: scratch("readme-check-ids"),
        ..aevk::env::EnvVars::default()
    };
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
        // and the table of checks has a row for its title
        assert!(
            text.lines()
                .any(|line| line.starts_with('|') && line.contains(check.title)),
            "the README has no row for the check {:?}",
            check.title
        );
    }
}

#[test]
fn every_value_of_command_in_a_document_is_named() {
    // The same mistake after each command word: the document names the command it was given to.
    let flat = readme().replace('\n', " ");
    for command in ["doctor", "demo", "help"] {
        let output = run(aevk().args([command, "--bogus", "--json"]));
        assert_eq!(code(&output), 2, "{command}");
        assert_eq!(json(&output)["command"], command);
        assert!(
            flat.contains(&format!("`\"{command}\"`")),
            "the README does not name the value \"{command}\" of `command`"
        );
    }
    // and none where no command was recognised
    for args in [vec!["--json"], vec!["render", "--json"]] {
        assert!(
            json(&run(aevk().args(&args)))["command"].is_null(),
            "{args:?}"
        );
    }
    assert!(flat.contains("`null` when no command was recognised"));
    // the help command is in the text beside the option
    assert!(flat.contains("`aevk help` prints the same text"));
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

#[test]
fn the_readme_says_where_the_crate_belongs_and_links_its_siblings() {
    let text = readme();
    let repository = env!("CARGO_PKG_REPOSITORY");
    assert!(repository.starts_with("https://"), "{repository}");
    // under the title
    let mut lines = text.lines().filter(|line| !line.is_empty());
    assert_eq!(lines.next(), Some("# aevk"));
    assert_eq!(
        lines.next().map(str::to_string),
        Some(format!(
            "Part of the [AI Explanation Video Kit]({repository})."
        ))
    );
    // each sibling by an absolute address to its directory, which works from any page
    for sibling in ["flatshade", "wordstamp", "vidlint"] {
        let link = format!("[`{sibling}`]({repository}/tree/main/crates/{sibling})");
        assert!(text.contains(&link), "the README lacks {link}");
    }
    // and no link of the page is relative
    for (at, _) in text.match_indices("](") {
        let target = &text[at + 2..];
        assert!(
            target.starts_with("https://"),
            "a relative link: {}",
            &target[..target.len().min(60)]
        );
    }
}
