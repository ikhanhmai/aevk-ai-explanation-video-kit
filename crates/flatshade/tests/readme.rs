//! The README must stay true: its scene examples load, it lists every diagnostic code, and every
//! command it shows prints what it says.
#![cfg(all(feature = "text", feature = "bundled-fonts"))]

mod common;
use common::*;
use flatshade::{check, render_frame, CheckOptions, FontSet, RenderOptions, Rule, Scene};

fn readme() -> String {
    std::fs::read_to_string(crate_dir().join("README.md")).unwrap()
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
    out
}

#[test]
fn the_scene_example_loads_and_renders() {
    let json = blocks(&readme(), "json");
    assert_eq!(json.len(), 2, "one scene and one caption block");
    let scene =
        Scene::from_json(&json[0], &FontSet::bundled()).unwrap_or_else(|d| panic!("{d:#?}"));
    let opts = RenderOptions {
        size: Some((135, 240)),
        ..RenderOptions::default()
    };
    let frame = render_frame(&scene, 1.9, &opts);
    assert!(frame.pixels_of("block").unwrap() > 0 && frame.pixels_of("push").unwrap() > 0);
    let report = check(
        &scene,
        &CheckOptions {
            size: Some((135, 240)),
            ..CheckOptions::default()
        },
    );
    assert_eq!(report.errors(), 0, "{:#?}", report.findings);

    // the caption example is a valid `captions` block of that scene
    let with_captions = format!(
        "{}, \"captions\": {} }}",
        json[0].trim_end().trim_end_matches('}'),
        json[1]
    );
    let scene =
        Scene::from_json(&with_captions, &FontSet::bundled()).unwrap_or_else(|d| panic!("{d:#?}"));
    let frame = render_frame(&scene, 0.6, &opts);
    assert!(frame.pixels_of("captions").unwrap() > 0);
}

#[test]
fn every_code_is_documented() {
    let text = readme();
    for (code, _) in flatshade::diag::CODES {
        assert!(
            text.contains(&format!("| {code} |")),
            "{code} is missing from the README"
        );
    }
    for rule in [
        Rule::NeverVisible,
        Rule::Hidden,
        Rule::OffFrame,
        Rule::Margin,
        Rule::Overlap,
        Rule::SceneryHidden,
        Rule::TextOverArrow,
    ] {
        let row = format!(
            "| {} | {} | {} |",
            rule.code(),
            rule.name(),
            rule.severity().name()
        );
        assert!(text.contains(&row), "{row} is missing from the README");
    }
    // and the table of loading codes is complete and in order
    let codes: Vec<&str> = flatshade::diag::CODES.iter().map(|(c, _)| *c).collect();
    let mut sorted = codes.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(codes, sorted);
}

/// One `$ flatshade ...` example of the README: the command and what the README prints under it.
#[derive(Debug)]
struct Example {
    /// The arguments of `flatshade`, up to a pipe sign.
    args: Vec<String>,
    /// What the output is piped into, when the line has a pipe: the program and its arguments.
    #[cfg_attr(not(feature = "cli"), allow(dead_code))]
    pipe: Option<Vec<String>>,
    /// The lines below the command, as printed.
    printed: String,
}

/// Every block of the README that starts with `$ flatshade `. A command line continues on the
/// next line when it ends with a backslash.
fn examples(text: &str) -> Vec<Example> {
    let mut out = Vec::new();
    for block in blocks(text, "text") {
        let Some(rest) = block.strip_prefix("$ flatshade ") else {
            assert!(
                !block.contains("$ flatshade"),
                "a command that is not on the first line of its block:\n{block}"
            );
            continue;
        };
        let mut lines = rest.lines();
        let mut command = String::new();
        for line in lines.by_ref() {
            match line.trim_end().strip_suffix('\\') {
                Some(more) => command.push_str(more),
                None => {
                    command.push_str(line);
                    break;
                }
            }
        }
        assert!(
            !command.contains(['"', '\'', '$', '>', '<', ';', '&']),
            "the examples are kept to plain words: {command}"
        );
        let printed: String = lines.map(|l| format!("{l}\n")).collect();
        let words =
            |part: &str| -> Vec<String> { part.split_whitespace().map(str::to_string).collect() };
        let (args, pipe) = match command.split_once('|') {
            Some((left, right)) => (words(left), Some(words(right))),
            None => (words(&command), None),
        };
        out.push(Example {
            args,
            pipe,
            printed,
        });
    }
    out
}

/// A fresh directory that holds what the examples name: `scenes` and `tests/fixtures`, as in the
/// crate directory the README says they are run from.
#[cfg(feature = "cli")]
fn workspace(name: &str) -> std::path::PathBuf {
    fn copy(from: &std::path::Path, to: &std::path::Path) {
        std::fs::create_dir_all(to).unwrap();
        for entry in std::fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            let target = to.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                copy(&entry.path(), &target);
            } else {
                std::fs::copy(entry.path(), target).unwrap();
            }
        }
    }
    let dir =
        std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("flatshade-readme-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    copy(&crate_dir().join("scenes"), &dir.join("scenes"));
    copy(
        &crate_dir().join("tests/fixtures"),
        &dir.join("tests/fixtures"),
    );
    dir
}

/// The exit code the printed output of an example stands for.
#[cfg(feature = "cli")]
fn exit_code_of(printed: &str) -> i32 {
    if let Ok(doc) = serde_json::from_str::<serde_json::Value>(printed) {
        return doc["exit_code"]
            .as_i64()
            .expect("an exit code in the document") as i32;
    }
    let last = printed.lines().last().unwrap_or("");
    let failed = last.starts_with("invalid scene: ")
        || (last.starts_with("check: ") && !last.starts_with("check: 0 errors"));
    i32::from(failed)
}

/// Runs every example of the README whose command is `command`, from a directory laid out like
/// the crate's, and compares what it prints with the README, byte for byte.
#[cfg(feature = "cli")]
fn run_examples(command: &str) {
    use std::io::Read;
    use std::process::{Command, Stdio};
    let dir = workspace(command);
    let all = examples(&readme());
    let mine: Vec<&Example> = all.iter().filter(|e| e.args[0] == command).collect();
    assert!(!mine.is_empty(), "the README has no example of {command}");
    for example in mine {
        let what = format!("flatshade {}", example.args.join(" "));
        let mut child = Command::new(env!("CARGO_BIN_EXE_flatshade"))
            .args(&example.args)
            .current_dir(&dir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the binary runs");
        let mut stdout = child.stdout.take().unwrap();
        let mut stderr = child.stderr.take().unwrap();
        let pipe = example.pipe.as_deref().unwrap_or_default();
        let into_ffmpeg = pipe.first().is_some_and(|p| p == "ffmpeg");
        // Frames meant for an encoder are counted and dropped; no encoder is needed here.
        let (mut out, mut frame_bytes) = (Vec::new(), 0u64);
        if into_ffmpeg {
            let mut buffer = vec![0u8; 1 << 20];
            loop {
                let n = stdout.read(&mut buffer).unwrap();
                if n == 0 {
                    break;
                }
                frame_bytes += n as u64;
            }
        } else {
            stdout.read_to_end(&mut out).unwrap();
        }
        let mut err = String::new();
        stderr.read_to_string(&mut err).unwrap();
        let code = child.wait().unwrap().code().expect("an exit code");
        let out = String::from_utf8(out).expect("UTF-8 on standard output");
        // On Windows the paths a command prints have backslashes.
        let slashes = |text: String| {
            if example.printed.contains('\\') {
                text
            } else {
                text.replace('\\', "/")
            }
        };
        let got = match pipe {
            [] => slashes(out),
            [tail, n] if tail == "tail" && n.starts_with('-') => {
                let n: usize = n[1..].parse().expect("tail -N");
                let lines: Vec<&str> = out.lines().collect();
                let kept: String = lines[lines.len().saturating_sub(n)..]
                    .iter()
                    .map(|l| format!("{l}\n"))
                    .collect();
                kept
            }
            _ if into_ffmpeg => {
                // the summary goes to standard error, and says what the encoder is given
                let numbers: Vec<u64> = err
                    .split(|c: char| !c.is_ascii_digit())
                    .filter_map(|n| n.parse().ok())
                    .collect();
                let [frames, width, height, fps] = numbers[..] else {
                    panic!("{what}: {err}");
                };
                assert_eq!(frame_bytes, frames * width * height * 4, "{what}");
                let has = |flag: &str, value: &str| {
                    pipe.windows(2).any(|w| w[0] == flag && w[1] == value)
                };
                assert!(has("-s", &format!("{width}x{height}")), "{what}: {pipe:?}");
                assert!(has("-r", &fps.to_string()), "{what}: {pipe:?}");
                assert!(has("-f", "rawvideo") && has("-pix_fmt", "rgba") && has("-i", "-"));
                // the colours are converted and tagged as BT.709, and the index is in front
                assert!(has(
                    "-vf",
                    "scale=out_color_matrix=bt709:out_range=tv,format=yuv420p"
                ));
                for tag in ["-color_primaries", "-color_trc", "-colorspace"] {
                    assert!(has(tag, "bt709"), "{what}: {tag}");
                }
                assert!(has("-color_range", "tv") && has("-movflags", "+faststart"));
                std::mem::take(&mut err)
            }
            other => panic!("{what}: the test does not know the filter {other:?}"),
        };
        assert_eq!(got, example.printed, "{what}");
        let want = exit_code_of(&example.printed);
        assert_eq!(code, want, "{what}: {err}");
        match code {
            // a failure prints its reason on standard error as well as in the document
            2 => {
                let doc: serde_json::Value = serde_json::from_str(&got).unwrap();
                let message = doc["error"]["message"].as_str().unwrap();
                assert_eq!(
                    slashes(err.clone()).lines().next(),
                    Some(format!("flatshade: {message}").as_str()),
                    "{what}"
                );
            }
            _ => assert_eq!(err, "", "{what}"),
        }
    }
}

#[cfg(feature = "cli")]
#[test]
fn the_validate_examples_print_what_the_readme_says() {
    run_examples("validate");
}

#[cfg(feature = "cli")]
#[test]
fn the_still_examples_print_what_the_readme_says() {
    run_examples("still");
}

#[cfg(feature = "cli")]
#[test]
fn the_render_examples_print_what_the_readme_says() {
    run_examples("render");
}

#[cfg(feature = "cli")]
#[test]
fn the_check_examples_print_what_the_readme_says() {
    run_examples("check");
}

#[cfg(feature = "cli")]
#[test]
fn the_hash_examples_print_what_the_readme_says() {
    run_examples("hash");
}

#[test]
fn every_example_of_the_readme_is_one_the_tests_run() {
    let all = examples(&readme());
    // each of the five commands is shown, and no example is of anything else
    for command in ["validate", "still", "render", "check", "hash"] {
        assert!(
            all.iter().any(|e| e.args[0] == command),
            "no example of {command}"
        );
    }
    for example in &all {
        assert!(
            ["validate", "still", "render", "check", "hash"].contains(&example.args[0].as_str()),
            "{example:?}"
        );
        assert!(!example.printed.is_empty(), "{example:?}");
    }
    assert_eq!(all.len(), 10, "{all:#?}");
    // no block shows a prompt without being such an example
    let text = readme();
    assert_eq!(text.matches("\n$ ").count(), all.len());
    // the full output of the hash example is the committed golden file
    let golden =
        std::fs::read_to_string(crate_dir().join("tests/golden/hydraulic-press-135x240.txt"))
            .unwrap()
            .replace("\r\n", "\n");
    let hash = all.iter().find(|e| e.args[0] == "hash").unwrap();
    assert_eq!(
        hash.args,
        ["hash", "scenes/hydraulic-press.json", "--scale", "0.125"]
    );
    assert!(golden.ends_with(&hash.printed), "{}", hash.printed);
    // the caption finding quoted outside an example is the line a finding prints
    assert!(text.contains(
        "error   FS0503 off-frame       captions: \"pneumonoultramicroscopic\" at /captions/chunks/1 reaches 39 px beyond the frame edge (1.01 s to 1.09 s, 0 samples)"
    ));
}

#[test]
fn the_readme_says_where_the_crate_belongs_and_what_it_cannot_do() {
    let text = readme();
    let mut lines = text.lines();
    assert_eq!(lines.next(), Some("# flatshade"));
    assert_eq!(lines.next(), Some(""));
    assert_eq!(
        lines.next(),
        Some("Part of the [AI Explanation Video Kit](https://github.com/ikhanhmai/aevk-ai-explanation-video-kit).")
    );
    assert!(text.contains("`arbitrary_precision` feature of `serde_json`"));
    assert!(text.contains("`flatshade --licences`"));
}

#[test]
fn the_characters_the_readme_lists_as_missing_from_the_built_in_font_are_missing() {
    let text = readme();
    let start = text
        .find("It has\nno glyph for:")
        .expect("the font paragraph");
    let list = &text[start..start + text[start..].find("\n\nText is not composed").unwrap()];
    // every character the list shows as present or missing is what the fonts say
    let has_glyph = |c: char, weight: u16| {
        let scene = fixture_text("small.json")
            .replace(r#""text": "Ab""#, &format!(r#""text": "{c}""#))
            .replace(r#""weight": 800"#, &format!(r#""weight": {weight}"#));
        match Scene::from_json(&scene, &FontSet::bundled()) {
            Ok(_) => true,
            Err(diags) => {
                assert!(diags.iter().all(|d| d.code == "FS0302"), "{c}: {diags:#?}");
                false
            }
        }
    };
    let present = [
        '\u{3c0}', '\u{b5}', '\u{2126}', '\u{2206}', '\u{b9}', '\u{b2}', '\u{b3}',
    ];
    let missing = [
        '\u{3bc}', '\u{3a9}', '\u{394}', '\u{2192}', '\u{2082}', '\u{1b0}', '\u{1a1}', '\u{1ea3}',
        '\u{1ec7}',
    ];
    for c in present.iter().chain(&missing) {
        assert!(list.contains(*c), "the list does not show {c}");
    }
    for weight in [600, 800] {
        for c in present {
            assert!(has_glyph(c, weight), "{c} at {weight}");
        }
        for c in missing {
            assert!(!has_glyph(c, weight), "{c} at {weight}");
        }
        // one or two of each family the list names without showing a character
        for c in [
            '\u{3b1}',
            '\u{3a9}',
            '\u{394}',
            '\u{3bc}',
            '\u{2190}',
            '\u{2080}',
            '\u{2089}',
            '\u{2070}',
            '\u{2074}',
            '\u{416}',
            '\u{44f}',
            '\u{4e2d}',
            '\u{3042}',
            '\u{d55c}',
            '\u{1f600}',
        ] {
            assert!(!has_glyph(c, weight), "U+{:04X} at {weight}", c as u32);
        }
        // and accented letters of French, German, Spanish, Polish, Czech, Hungarian, Turkish, ...
        for c in "\u{e9}\u{e8}\u{fc}\u{f1}\u{e7}\u{df}\u{f8}\u{e5}\u{142}\u{15b}\u{17e}\u{159}\u{151}\u{131}\u{130}\u{11f}\u{15f}".chars() {
            assert!(has_glyph(c, weight), "U+{:04X} at {weight}", c as u32);
        }
    }
}
