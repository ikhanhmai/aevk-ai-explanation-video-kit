//! The README must stay true: its commands print what it shows, its timeline loads, and it lists
//! every diagnostic code and option.
#![cfg(feature = "cli")]

mod common;
use common::*;
use std::path::Path;
use std::process::Stdio;
use wordstamp::Timeline;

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

/// `head -n N` and `tail -n N` on text.
fn filter(stage: &[String], text: &str) -> String {
    let [tool, flag, n] = stage else {
        panic!("only `head -n N` and `tail -n N` are understood, not {stage:?}");
    };
    assert_eq!(flag, "-n", "{stage:?}");
    let n: usize = n.parse().unwrap();
    let lines: Vec<&str> = text.lines().collect();
    let kept = match tool.as_str() {
        "head" => &lines[..n.min(lines.len())],
        "tail" => &lines[lines.len().saturating_sub(n)..],
        other => panic!("the README pipes into {other}, which this test does not know"),
    };
    kept.iter().map(|l| format!("{l}\n")).collect()
}

/// Runs one README command line in `dir` the way a shell would show it: what a terminal displays,
/// and the exit code.
fn shell(dir: &Path, line: &str) -> (String, i32) {
    let stages: Vec<Vec<String>> = line.split(" | ").map(words).collect();
    let mut first = stages[0].clone();
    assert_eq!(first.remove(0), "wordstamp", "{line}");
    let mut command = wordstamp();
    command.current_dir(dir);
    // `< file` at the end feeds standard input
    if let Some(at) = first.iter().position(|w| w == "<") {
        let file = std::fs::File::open(dir.join(&first[at + 1])).unwrap();
        command.stdin(Stdio::from(file));
        first.truncate(at);
    }
    command.args(&first);
    if stages.len() == 1 {
        // both streams into one file, so that their order is the order of writing
        let log_path = dir.join(".shell-output");
        let log = std::fs::File::create(&log_path).unwrap();
        let status = command
            .stdout(Stdio::from(log.try_clone().unwrap()))
            .stderr(Stdio::from(log))
            .status()
            .unwrap();
        let shown = std::fs::read_to_string(&log_path).unwrap();
        std::fs::remove_file(&log_path).unwrap();
        (shown, status.code().unwrap())
    } else {
        // only standard output goes down a pipe; the examples that pipe must print nothing else,
        // or the README could not say where on the terminal it would show up
        let ran = ran(command.output().unwrap());
        assert_eq!(ran.stderr, "", "{line}");
        let shown = stages[1..]
            .iter()
            .fold(ran.stdout, |text, stage| filter(stage, &text));
        (shown, ran.code)
    }
}

#[test]
fn the_commands_print_what_the_readme_shows() {
    let dir = scratch("readme");
    // the examples name files relative to the crate directory; give them copies to work on, so
    // that an example with --out writes nothing into the source tree
    for sub in [
        "timelines",
        "tests/fixtures/valid",
        "tests/fixtures/invalid",
    ] {
        std::fs::create_dir_all(dir.join(sub)).unwrap();
        for entry in std::fs::read_dir(crate_dir().join(sub)).unwrap() {
            let path = entry.unwrap().path();
            if path.is_file() {
                std::fs::copy(&path, dir.join(sub).join(path.file_name().unwrap())).unwrap();
            }
        }
    }

    let mut commands = 0;
    let mut exit_codes = 0;
    for block in blocks(&readme(), "text") {
        if !block.lines().any(|l| l.starts_with("$ ")) {
            continue;
        }
        // a block is a sequence of `$ command` lines, each followed by what it prints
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
        let mut last_code = None;
        for (command, shown) in steps {
            if command == "echo $?" {
                let code: i32 = last_code.expect("echo $? after a command");
                assert_eq!(shown, format!("{code}\n"), "exit code in the README");
                exit_codes += 1;
                continue;
            }
            let (actual, code) = shell(&dir, &command);
            assert!(
                actual == shown,
                "the README shows something else for `{command}`.\n--- README\n{shown}\n--- now\n{actual}"
            );
            last_code = Some(code);
            commands += 1;
        }
    }
    assert_eq!(commands, 16, "every example was found and run");
    assert_eq!(exit_codes, 4);
    // the example with --out wrote its file beside the copies, not into the crate
    assert!(dir.join("words.json").is_file());
    assert!(!crate_dir().join("words.json").exists());
}

/// `jq`, when it is installed and can start.
fn jq() -> Option<std::process::Command> {
    let probe = std::process::Command::new("jq")
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    probe
        .is_ok_and(|status| status.success())
        .then(|| std::process::Command::new("jq"))
}

#[test]
fn the_example_that_fills_a_scene_does_what_the_readme_says() {
    use serde_json::{json, Value};
    let text = readme();
    let example: Vec<String> = blocks(&text, "sh")
        .into_iter()
        .filter(|block| block.contains("jq "))
        .collect();
    assert_eq!(example.len(), 1, "one example with jq");
    let lines: Vec<&str> = example[0].lines().collect();
    assert_eq!(lines.len(), 2, "{lines:?}");

    let dir = scratch("readme-scene");
    std::fs::create_dir_all(dir.join("timelines")).unwrap();
    std::fs::copy(
        crate_dir().join("timelines/lift.json"),
        dir.join("timelines/lift.json"),
    )
    .unwrap();

    // the first line is wordstamp's: it writes the chunks to a file
    let (shown, code) = shell(&dir, lines[0]);
    assert_eq!(code, 0, "{shown}");
    assert_eq!(shown, "17 chunks from 31 words written to c.json\n");
    let chunks: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("c.json")).unwrap()).unwrap();
    assert_eq!(chunks["chunks"].as_array().unwrap().len(), 17);
    assert_eq!(chunks["chunks"][3]["words"][0]["text"], "load");

    // the second line is jq's: `jq <arguments> scene.json > with-captions.json`
    let mut arguments = words(lines[1]);
    assert_eq!(arguments.remove(0), "jq", "{}", lines[1]);
    assert_eq!(
        arguments[arguments.len() - 3..],
        ["scene.json", ">", "with-captions.json"],
        "{}",
        lines[1]
    );
    arguments.truncate(arguments.len() - 2);
    let Some(mut jq) = jq() else {
        eprintln!(
            "note: the_example_that_fills_a_scene_does_what_the_readme_says ran only its \
             wordstamp line: jq is not installed"
        );
        return;
    };
    // a stand-in for a scene: a captions block with a style and old chunks, and something else
    let scene = json!({
        "meta": {"duration": 12},
        "captions": {
            "style": {"y": 0.87},
            "chunks": [{"words": [{"text": "old", "start": 0.0}], "end": 1.0}],
        },
    });
    std::fs::write(dir.join("scene.json"), scene.to_string()).unwrap();
    let output = jq
        .current_dir(&dir)
        .args(&arguments)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "jq failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let filled: Value = serde_json::from_slice(&output.stdout).unwrap();
    // the chunks of the block are wordstamp's, and nothing else has changed
    assert_eq!(filled["captions"]["chunks"], chunks["chunks"]);
    let mut rest = filled.clone();
    rest["captions"]["chunks"] = scene["captions"]["chunks"].clone();
    assert_eq!(rest, scene);
}

#[test]
fn the_format_example_is_the_first_sentence_of_the_sample() {
    let json = blocks(&readme(), "json");
    assert_eq!(json.len(), 1);
    let example = Timeline::from_json(&json[0]).unwrap_or_else(|d| panic!("{d:#?}"));
    assert_eq!(example.sentences(), &lift().sentences()[..1]);
}

#[test]
fn every_code_is_listed_with_its_level_and_meaning() {
    let text = readme();
    for (code, severity, meaning) in wordstamp::diag::CODES {
        let row = text
            .lines()
            .find(|l| l.starts_with(&format!("| {code} |")))
            .unwrap_or_else(|| panic!("{code} is missing from the table in the README"));
        assert!(
            row.starts_with(&format!("| {code} | {} | ", severity.as_str())),
            "{row}"
        );
        // the table says the same as the library, apart from the backticks around literals
        let plain = |s: &str| {
            s.replace(['`', '"'], "")
                .to_lowercase()
                .trim_end_matches('.')
                .to_string()
        };
        let cell = row.split(" | ").nth(2).unwrap().trim_end_matches(" |");
        assert!(
            plain(cell).starts_with(&plain(meaning)),
            "{code}: README says {cell:?}, the library says {meaning:?}"
        );
    }
    // and no row for a code that does not exist
    let rows = text.lines().filter(|l| l.starts_with("| WS")).count();
    assert_eq!(rows, wordstamp::diag::CODES.len());
    // every rule in the list of rules names a code that exists
    for (code, _, _) in wordstamp::diag::CODES
        .iter()
        .filter(|(code, _, _)| code.starts_with("WS00") || code.starts_with("WS01"))
    {
        assert!(
            text.contains(&format!("({code})")),
            "{code} is not in the rules"
        );
    }
}

#[test]
fn every_option_in_the_help_is_in_the_readme_and_the_other_way_round() {
    let text = readme();
    let options = |s: &str| -> Vec<String> {
        let mut found: Vec<String> = s
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
            .filter(|w| w.starts_with("--") && w.len() > 2 && !w.ends_with('-'))
            .map(str::to_string)
            .collect();
        found.sort();
        found.dedup();
        found
    };
    let mut help = String::new();
    for command in ["validate", "chunk", "export", "resolve"] {
        help.push_str(&run(&[command, "--help"]).stdout);
    }
    help.push_str(&run(&["--help"]).stdout);
    let in_help = options(&help);
    assert!(in_help.len() >= 19, "{in_help:?}");
    // options of cargo in the install section, and of jq in the example that fills a scene, are
    // not options of wordstamp
    let of_other_tools = [
        "--locked",
        "--path",
        "--release",
        "--lib",
        "--no-default-features",
        "--target",
        "--slurpfile",
    ];
    let in_readme: Vec<String> = options(&text)
        .into_iter()
        .filter(|o| !of_other_tools.contains(&o.as_str()))
        .collect();
    assert_eq!(in_readme, in_help);
}

#[test]
fn the_defaults_in_the_readme_are_the_defaults() {
    let text = readme();
    let chunking = wordstamp::ChunkOptions::default();
    assert!(text.contains(&format!("(`--max-chars`, default {})", chunking.max_chars)));
    assert!(text.contains(&format!(
        "(`--max-hold`, default {} s)",
        chunking.max_hold.as_secs_f64()
    )));
    assert!(text.contains(&format!(
        "`--min-display` (default {} s)",
        chunking.min_display.as_secs_f64()
    )));
    let ass = wordstamp::AssOptions::default();
    assert!(text.contains(&format!(
        "`--play-res <WxH>` (default `{}x{}`)",
        ass.play_res.0, ass.play_res.1
    )));
    assert!(text.contains(&format!("`--font <NAME>` (default `{}`;", ass.font)));
    assert!(text.contains(&format!("`--font-size <N>` (default {})", ass.font_size)));
    assert!(text.contains(&format!("`--pop-ms <N>` (default {})", ass.pop.as_millis())));
    assert_eq!(ass.margin_v, None);
}
