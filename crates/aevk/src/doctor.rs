//! The doctor: a table of checks that says whether this machine can render the demo.
//!
//! It runs `ffmpeg` and `ffprobe` to ask what they are, creates one empty file in the directory
//! the demo would write to and removes it again, and loads what is built into the binary. It
//! downloads nothing and changes nothing.

use std::path::Path;
use std::time::Duration;

use flatshade::{render_frame, FontSet, RenderOptions, Scene};
use serde_json::{json, Value};

use crate::demo;
use crate::encode::{self, AUDIO_ENCODER, VIDEO_ENCODER};
use crate::env::{self, EnvVars, Tool, ToolChoice, ToolKind};
use crate::escape::{on_one_line, shown};

/// How one check ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// The piece is there and works.
    Ok,
    /// The piece is missing or broken.
    Fail,
    /// The check could not run because a check it builds on failed.
    Skipped,
}

impl Status {
    /// `ok`, `fail` or `skipped`, as written in JSON output.
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Ok => "ok",
            Status::Fail => "fail",
            Status::Skipped => "skipped",
        }
    }

    fn column(self) -> &'static str {
        match self {
            Status::Ok => "ok",
            Status::Fail => "FAIL",
            Status::Skipped => "skipped",
        }
    }
}

/// What a check looks at, which decides the exit code when it fails.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Something on this machine: a failure is an environment problem.
    Environment,
    /// Something built into the binary: a failure is a fault in aevk.
    Bundled,
}

/// One row of the table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    /// Stable identifier, for example `ffmpeg` or `encoder-h264`.
    pub id: &'static str,
    /// The name shown in the table.
    pub title: &'static str,
    /// What the check looks at.
    pub kind: Kind,
    /// How it ended.
    pub status: Status,
    /// What was found, in one line. A path or a version in it has control characters, line
    /// breaks and invisible characters written as `\u{...}`.
    pub detail: String,
    /// What to do about a failure, in one line.
    pub fix: Option<String>,
    /// The program a tool check found.
    pub tool: Option<Tool>,
}

impl Check {
    fn ok(id: &'static str, title: &'static str, kind: Kind, detail: String) -> Check {
        Check {
            id,
            title,
            kind,
            status: Status::Ok,
            detail,
            fix: None,
            tool: None,
        }
    }

    fn fail(
        id: &'static str,
        title: &'static str,
        kind: Kind,
        detail: String,
        fix: String,
    ) -> Check {
        Check {
            status: Status::Fail,
            fix: Some(fix),
            ..Check::ok(id, title, kind, detail)
        }
    }

    fn skipped(id: &'static str, title: &'static str, kind: Kind, detail: String) -> Check {
        Check {
            status: Status::Skipped,
            ..Check::ok(id, title, kind, detail)
        }
    }
}

/// The result of `aevk doctor`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// The checks, in the order they ran.
    pub checks: Vec<Check>,
    /// Whether `--ffmpeg` or `--ffprobe` was given, so that the closing line can say that the
    /// demo needs the same options.
    pub tools_named: bool,
}

const BUG_FIX: &str = "this is a fault in aevk, not in your machine; please report it";

fn tool_check(kind: ToolKind, choice: &ToolChoice, vars: &EnvVars, limit: Duration) -> Check {
    let (id, title) = match kind {
        ToolKind::Ffmpeg => ("ffmpeg", "ffmpeg"),
        ToolKind::Ffprobe => ("ffprobe", "ffprobe"),
    };
    match env::probe(kind, choice, vars, limit) {
        Ok(tool) => Check {
            tool: Some(tool.clone()),
            ..Check::ok(
                id,
                title,
                Kind::Environment,
                format!(
                    "{} at {} (from {})",
                    on_one_line(&tool.version),
                    shown(&tool.path),
                    tool.source.describe(kind)
                ),
            )
        },
        Err(reason) => Check::fail(
            id,
            title,
            Kind::Environment,
            reason,
            env::fix_for_tool(kind),
        ),
    }
}

fn encoder_checks(ffmpeg: Option<&Tool>, limit: Duration) -> [Check; 2] {
    let rows = [
        ("encoder-h264", "H.264 encoder", VIDEO_ENCODER),
        ("encoder-aac", "AAC encoder", AUDIO_ENCODER),
    ];
    let Some(ffmpeg) = ffmpeg else {
        return rows.map(|(id, title, _)| {
            Check::skipped(id, title, Kind::Environment, "needs ffmpeg".to_string())
        });
    };
    match env::encoders(&ffmpeg.path, limit) {
        Ok(present) => rows.map(|(id, title, encoder)| {
            if present.contains(encoder) {
                Check::ok(id, title, Kind::Environment, encoder.to_string())
            } else {
                Check::fail(
                    id,
                    title,
                    Kind::Environment,
                    format!("{} has no {encoder} encoder", shown(&ffmpeg.path)),
                    env::fix_for_encoder(encoder),
                )
            }
        }),
        Err(reason) => rows.map(|(id, title, _)| {
            Check::fail(
                id,
                title,
                Kind::Environment,
                reason.clone(),
                env::fix_for_tool(ToolKind::Ffmpeg),
            )
        }),
    }
}

/// How the table names a directory: an empty path and `.` are the directory aevk was started in.
fn place_name(dir: &Path) -> String {
    if dir.as_os_str().is_empty() || dir == Path::new(".") {
        "the current directory".to_string()
    } else {
        shown(dir)
    }
}

/// Finds out whether `aevk demo` could write its file into `dir`, in the way the demo itself
/// finds out before it starts: the temporary file for `demo.mp4` is created there and removed
/// again.
fn output_check(dir: &Path) -> Check {
    let (id, title) = ("output-dir", "output directory");
    let place = place_name(dir);
    match encode::check_target(&dir.join(demo::DEFAULT_OUT)) {
        Ok(()) => Check::ok(
            id,
            title,
            Kind::Environment,
            format!(
                "{place} can be written to; aevk demo writes {} there",
                demo::DEFAULT_OUT
            ),
        ),
        Err(error) => Check::fail(
            id,
            title,
            Kind::Environment,
            error.message().to_string(),
            "run aevk in a directory you can write to, or give `aevk demo` another place with --out <FILE>"
                .to_string(),
        ),
    }
}

/// Draws a line of text with every built-in font and looks for its pixels.
fn fonts_check() -> Check {
    let (id, title) = ("fonts", "fonts");
    let fail = |detail: String| Check::fail(id, title, Kind::Bundled, detail, BUG_FIX.to_string());
    let fonts = FontSet::bundled();
    let list = fonts.list();
    if list.is_empty() {
        return fail("no font is built in".to_string());
    }
    let rows = list.len();
    let labels: Vec<Value> = list
        .iter()
        .enumerate()
        .map(|(row, (family, weight))| {
            json!({
                "id": format!("font{row}"),
                "type": "label",
                "text": "Aa0",
                "pos": [0.5, (row as f64 + 0.5) / rows as f64],
                "font": { "family": family, "weight": weight, "size": 28 },
                "fill": "#ffffff",
                "stroke": "#111111",
                "strokePx": 2,
            })
        })
        .collect();
    let scene = json!({
        "format": flatshade::FORMAT,
        "meta": { "width": 160, "height": 48 * rows, "duration": 1, "fps": 1 },
        "style": { "background": "#336699", "outline": { "color": "#111111", "px": 2 } },
        "camera": { "fov": 30, "position": [0, 0, 10], "target": [0, 0, 0] },
        "objects": labels,
    });
    let scene = match Scene::from_json(&scene.to_string(), &fonts) {
        Ok(scene) => scene,
        Err(diagnostics) => {
            let first = diagnostics.first().map(|d| d.to_string());
            return fail(format!(
                "a built-in font does not load: {}",
                first.unwrap_or_default()
            ));
        }
    };
    let frame = render_frame(&scene, 0.0, &RenderOptions::default());
    let names: Vec<String> = list
        .iter()
        .map(|(family, weight)| format!("{family} {weight}"))
        .collect();
    for (row, name) in names.iter().enumerate() {
        if frame.pixels_of(&format!("font{row}")).unwrap_or(0) == 0 {
            return fail(format!("{name} is built in but draws nothing"));
        }
    }
    Check::ok(
        id,
        title,
        Kind::Bundled,
        format!("{} (built in, each draws text)", names.join(", ")),
    )
}

/// Loads the bundled demo the way `aevk demo` does, up to the point where rendering would start.
fn demo_scene_check() -> Check {
    let (id, title) = ("demo-scene", "demo scene");
    match demo::prepare_bundled() {
        Ok(prepared) => {
            let scene = &prepared.scene;
            // the facts as `aevk demo` prints them, and what the captions were made from
            let facts = demo::scene_facts(
                scene.width(),
                scene.height(),
                scene.duration(),
                &scene.fps(),
                scene.frame_count(),
                scene.object_ids().len(),
            );
            Check::ok(
                id,
                title,
                Kind::Bundled,
                format!(
                    "{facts}, {} caption words in {} chunks",
                    prepared.words, prepared.chunks
                ),
            )
        }
        Err(error) => {
            let message = error
                .message()
                .lines()
                .next()
                .unwrap_or_default()
                .to_string();
            Check::fail(id, title, Kind::Bundled, message, BUG_FIX.to_string())
        }
    }
}

/// Runs every check.
///
/// `limit` is the time each run of `ffmpeg` or `ffprobe` may take.
pub fn run(choice: &ToolChoice, vars: &EnvVars, limit: Duration) -> Report {
    let ffmpeg = tool_check(ToolKind::Ffmpeg, choice, vars, limit);
    let ffprobe = tool_check(ToolKind::Ffprobe, choice, vars, limit);
    let [h264, aac] = encoder_checks(ffmpeg.tool.as_ref(), limit);
    Report {
        checks: vec![
            ffmpeg,
            ffprobe,
            h264,
            aac,
            output_check(&vars.work_dir),
            fonts_check(),
            demo_scene_check(),
        ],
        tools_named: !choice.is_empty(),
    }
}

impl Report {
    fn count(&self, status: Status) -> usize {
        self.checks.iter().filter(|c| c.status == status).count()
    }

    /// Number of checks that passed.
    pub fn passed(&self) -> usize {
        self.count(Status::Ok)
    }

    /// Number of checks that failed.
    pub fn failed(&self) -> usize {
        self.count(Status::Fail)
    }

    /// Number of checks that could not run.
    pub fn skipped(&self) -> usize {
        self.count(Status::Skipped)
    }

    /// The process exit code: 0 when every check passed, 2 when something on the machine is
    /// missing, 3 when only built-in pieces failed.
    pub fn exit_code(&self) -> u8 {
        let failed = |kind: Kind| {
            self.checks
                .iter()
                .any(|c| c.status == Status::Fail && c.kind == kind)
        };
        if failed(Kind::Environment) {
            2
        } else if failed(Kind::Bundled) {
            3
        } else {
            0
        }
    }

    /// The command that renders the demo, as the closing line offers it.
    pub fn next_command(&self) -> &'static str {
        "aevk demo"
    }

    /// The table as text for people, ending with the offer to run the demo.
    pub fn to_text(&self) -> String {
        let title_width = self
            .checks
            .iter()
            .map(|c| c.title.len())
            .max()
            .unwrap_or(0)
            .max("CHECK".len());
        let status_width = "skipped".len();
        let mut out = format!("aevk doctor {}\n\n", env!("CARGO_PKG_VERSION"));
        out += &format!(
            "  {:<title_width$}  {:<status_width$}  DETAIL\n",
            "CHECK", "RESULT"
        );
        for check in &self.checks {
            out += &format!(
                "  {:<title_width$}  {:<status_width$}  {}\n",
                check.title,
                check.status.column(),
                check.detail
            );
            if let Some(fix) = &check.fix {
                out += &format!(
                    "  {:<title_width$}  {:<status_width$}  fix: {fix}\n",
                    "", ""
                );
            }
        }
        let total = self.checks.len();
        let same_options = if self.tools_named {
            " with the same --ffmpeg and --ffprobe options"
        } else {
            ""
        };
        out.push('\n');
        if self.failed() == 0 {
            out += &format!(
                "All {total} checks passed. Nothing was downloaded.\n\
                 Next: {}{same_options}\n\
                 It renders the bundled six-second example to demo.mp4, without a network or a model.\n",
                self.next_command()
            );
        } else {
            out += &format!(
                "{} of {total} checks failed, {} skipped. Nothing was downloaded.\n\
                 Fix what failed and run `aevk doctor` again. When every check passes: {}{same_options}\n",
                self.failed(),
                self.skipped(),
                self.next_command()
            );
        }
        out
    }

    /// The report as a JSON object with the keys `checks`, `summary` and `next`.
    pub fn to_json(&self) -> Value {
        let checks: Vec<Value> = self
            .checks
            .iter()
            .map(|check| {
                let mut row = json!({
                    "id": check.id,
                    "title": check.title,
                    "status": check.status.as_str(),
                    "detail": check.detail,
                    "fix": check.fix,
                });
                if let (Some(tool), Some(map)) = (&check.tool, row.as_object_mut()) {
                    map.insert("path".into(), json!(tool.path.display().to_string()));
                    map.insert("source".into(), json!(tool.source.describe(tool.kind)));
                    map.insert("version".into(), json!(tool.version));
                }
                row
            })
            .collect();
        json!({
            "checks": checks,
            "summary": {
                "passed": self.passed(),
                "failed": self.failed(),
                "skipped": self.skipped(),
            },
            "downloads": 0,
            "next": self.next_command(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(kind: Kind, status: Status) -> Check {
        Check {
            status,
            fix: (status == Status::Fail).then(|| "do this".to_string()),
            ..Check::ok("x", "a check", kind, "detail".to_string())
        }
    }

    fn report(checks: Vec<Check>) -> Report {
        Report {
            checks,
            tools_named: false,
        }
    }

    #[test]
    fn the_exit_code_tells_the_machine_from_the_binary() {
        use Kind::{Bundled, Environment};
        use Status::{Fail, Ok, Skipped};
        assert_eq!(report(vec![]).exit_code(), 0);
        assert_eq!(
            report(vec![check(Environment, Ok), check(Bundled, Ok)]).exit_code(),
            0
        );
        assert_eq!(
            report(vec![check(Environment, Fail), check(Environment, Skipped)]).exit_code(),
            2
        );
        assert_eq!(
            report(vec![check(Environment, Ok), check(Bundled, Fail)]).exit_code(),
            3
        );
        assert_eq!(
            report(vec![check(Bundled, Fail), check(Environment, Fail)]).exit_code(),
            2
        );
    }

    #[test]
    fn the_built_in_pieces_pass() {
        let fonts = fonts_check();
        assert_eq!(fonts.status, Status::Ok, "{}", fonts.detail);
        assert_eq!(
            fonts.detail,
            "Poppins 600, Poppins 800 (built in, each draws text)"
        );
        let scene = demo_scene_check();
        assert_eq!(scene.status, Status::Ok, "{}", scene.detail);
        assert_eq!(
            scene.detail,
            "valid: 1080x1920, 6 s, 30 fps, 180 frames, 11 objects, 12 caption words in 6 chunks"
        );
        // the scene facts are the ones `aevk demo` prints, in the same order
        let step = demo::Event::Scene {
            width: 1080,
            height: 1920,
            fps: crate::Fps::new(30, 1).unwrap(),
            frames: 180,
            seconds: 6.0,
            objects: 11,
        };
        let line = step.text();
        let facts = line.strip_prefix("scene").unwrap().trim();
        assert!(scene.detail.starts_with(&format!("{facts}, ")), "{line}");
    }

    /// A fresh directory for one test.
    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("aevk-doctor-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_output_check_is_about_the_directory_the_demo_writes_to() {
        let dir = scratch("output");
        let passed = output_check(&dir);
        assert_eq!(
            (passed.id, passed.title, passed.status),
            ("output-dir", "output directory", Status::Ok)
        );
        assert_eq!(
            passed.detail,
            format!(
                "{} can be written to; aevk demo writes demo.mp4 there",
                dir.display()
            )
        );
        // the file that was created to find out is gone again
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);

        let missing = output_check(&dir.join("not-there"));
        assert_eq!(missing.status, Status::Fail);
        assert_eq!(missing.kind, Kind::Environment);
        assert!(
            missing.detail.starts_with("cannot write ")
                && missing.detail.ends_with("not-there does not exist"),
            "{}",
            missing.detail
        );
        assert!(missing
            .fix
            .unwrap()
            .contains("a directory you can write to"));

        // what would stop the demo stops the check: something at demo.mp4 that is not a file
        std::fs::create_dir(dir.join("demo.mp4")).unwrap();
        let blocked = output_check(&dir);
        assert_eq!(blocked.status, Status::Fail);
        assert!(
            blocked.detail.ends_with("demo.mp4: it is a directory"),
            "{}",
            blocked.detail
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_current_directory_is_called_that() {
        // an empty path and `.` both mean the directory aevk was started in
        assert_eq!(place_name(Path::new("")), "the current directory");
        assert_eq!(place_name(Path::new(".")), "the current directory");
        assert_eq!(place_name(Path::new("out")), "out");
        assert_eq!(place_name(Path::new("a\nb")), "a\\u{000a}b");
    }

    #[test]
    fn the_directory_for_temporary_files_plays_no_part() {
        // The demo writes beside its target and nowhere else, so a temporary directory that is
        // missing must not fail a check. Nothing in the report is about it.
        let dir = scratch("no-temp");
        let vars = EnvVars {
            work_dir: dir.clone(),
            ..EnvVars::default()
        };
        let found = run(&ToolChoice::default(), &vars, Duration::from_secs(5));
        let ids: Vec<&str> = found.checks.iter().map(|c| c.id).collect();
        assert_eq!(
            ids,
            [
                "ffmpeg",
                "ffprobe",
                "encoder-h264",
                "encoder-aac",
                "output-dir",
                "fonts",
                "demo-scene"
            ]
        );
        assert!(
            !found.to_text().contains("temporary"),
            "{}",
            found.to_text()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn without_ffmpeg_the_encoder_checks_are_skipped() {
        // no PATH, and an output directory that does not exist
        let vars = EnvVars {
            work_dir: "/no/such/dir/for/aevk".into(),
            ..EnvVars::default()
        };
        let found = run(&ToolChoice::default(), &vars, Duration::from_secs(5));
        let by_id = |id: &str| found.checks.iter().find(|c| c.id == id).unwrap();
        assert_eq!(by_id("ffmpeg").status, Status::Fail);
        assert_eq!(by_id("ffmpeg").detail, "ffmpeg is not on PATH");
        assert_eq!(by_id("ffprobe").status, Status::Fail);
        assert_eq!(by_id("encoder-h264").status, Status::Skipped);
        assert_eq!(by_id("encoder-aac").status, Status::Skipped);
        assert_eq!(by_id("output-dir").status, Status::Fail);
        // the separator before the file name is the system's own
        let target = Path::new("/no/such/dir/for/aevk").join("demo.mp4");
        assert_eq!(
            by_id("output-dir").detail,
            format!(
                "cannot write {}: the directory /no/such/dir/for/aevk does not exist",
                target.display()
            )
        );
        assert_eq!(by_id("fonts").status, Status::Ok);
        assert_eq!(by_id("demo-scene").status, Status::Ok);
        assert_eq!(found.exit_code(), 2);
        assert_eq!((found.failed(), found.skipped()), (3, 2));

        let text = found.to_text();
        assert!(
            text.contains("  ffmpeg            FAIL     ffmpeg is not on PATH\n"),
            "{text}"
        );
        assert!(text.contains("fix: install ffmpeg"), "{text}");
        assert!(
            text.contains("  H.264 encoder     skipped  needs ffmpeg\n"),
            "{text}"
        );
        assert!(
            text.ends_with("When every check passes: aevk demo\n"),
            "{text}"
        );

        let json = found.to_json();
        assert_eq!(json["summary"]["failed"], 3);
        assert_eq!(json["checks"][0]["status"], "fail");
        assert!(json["checks"][0]["fix"]
            .as_str()
            .unwrap()
            .contains("--ffmpeg <PATH>"));
        assert!(json["checks"][5]["fix"].is_null());
        assert_eq!(json["next"], "aevk demo");
    }

    #[test]
    fn a_passing_report_ends_by_offering_the_demo() {
        let passing = Report {
            checks: vec![
                check(Kind::Environment, Status::Ok),
                check(Kind::Bundled, Status::Ok),
            ],
            tools_named: true,
        };
        let text = passing.to_text();
        assert!(text.contains("All 2 checks passed. Nothing was downloaded.\n"));
        assert!(text.contains("Next: aevk demo with the same --ffmpeg and --ffprobe options\n"));
    }
}
