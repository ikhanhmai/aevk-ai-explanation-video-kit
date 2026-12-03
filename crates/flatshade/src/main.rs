//! The `flatshade` command: validate, still, render, check, hash.
//!
//! Exit codes: 0 success; 1 the scene is invalid or the check found an error; 2 usage or
//! environment problem; 3 internal error.

use flatshade::{
    check, render_in_order, Antialiasing, CheckOptions, Diagnostic, FontSet, Frame, FrameRate,
    RenderOptions, Renderer, Scene, BUNDLED_FONT_LICENCE, MAX_FRAME_SIDE,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Mutex, MutexGuard};

// The library writes values into messages with the same rules; see the file.
#[path = "escape.rs"]
mod escape;
use escape::{on_one_line, quoted};

const HELP: &str = "\
flatshade: declarative scenes to flat-shaded animation frames, on the CPU

Usage: flatshade <command> <scene.json> [options]

Commands:
  validate   Load the scene strictly and report every problem found
  still      Write PNG stills at given times
  render     Write every frame, as PNG files or as raw RGBA on standard output
  check      Sweep the timeline for layout faults (experimental)
  hash       Print one SHA-256 per frame

Options for every command:
  --json            Print one JSON document instead of text
  --font <file>     Also load this font file; repeatable. Family and weight are
                    read from the file. Poppins 600 and 800 are built in.
  -h, --help        Print help and do nothing else
  -V, --version     Print the version
  --licences        Print the licence of the built-in fonts
  --                End of options: what follows is the scene file, even if
                    its name starts with a dash

Run `flatshade <command> --help` for the options of one command.

Exit codes: 0 success; 1 the scene is invalid or the check found an error;
2 usage or environment problem; 3 internal error.
";

const HELP_VALIDATE: &str = "\
flatshade validate <scene.json> [--json] [--font <file>]...

Loads the scene strictly and prints every problem found: unknown keys, bad
colours, missing fonts and glyphs, timeline events that overlap or point at
nothing, and so on. Renders nothing. Exit code 0 when the scene is valid, 1 when
it is not.
";

const RENDER_OPTIONS: &str = "\
\x20 --aa <full|adaptive>   Antialiasing. full (default) supersamples the whole
                         frame. adaptive is experimental: faster, but outlines
                         can break where solids pass through each other.
  --samples <1..4>       Samples per pixel along each axis (default 4)
  --size <WxH>           Render at this size instead of the scene's own
  --scale <factor>       Render at the scene's size times this factor
";

const HELP_STILL: &str = "\
flatshade still <scene.json> --at <t[,t...]> --out <path> [options]

Writes one PNG per time. Times are seconds inside the scene.

  --at <t[,t...]>        Times in seconds (required)
  -o, --out <path>       A directory, or a .png file when one time is given
                         (required). A directory is created when it is
                         missing; the directory of a .png file must exist.
                         Files in a directory are named still_<seconds>.png
                         with three decimals, so times must differ by at
                         least 0.001 s.
  --ids <file.png>       Also write the entity-id buffer of the frame as a PNG
                         (needs exactly one time), and beside it, with the
                         extension .json, the table of what each value means.
                         Up to 255 entities: an indexed 8-bit PNG, value 0 the
                         background, value n the n-th entity of the table. More:
                         a 16-bit grayscale PNG with the same values.
";

const HELP_RENDER: &str = "\
flatshade render <scene.json> (--out <dir> | --raw) [options]

Renders every frame of the scene. Frames are rendered in parallel and written
in order. No video is encoded here: pipe --raw into an encoder.

  -o, --out <dir>        Write frame_000000.png, frame_000001.png, ...
  --raw                  Write raw RGBA frames (width * height * 4 bytes each)
                         to standard output; the summary goes to standard error
  --fps <n|n/d>          Frame rate (default: the scene's own), e.g. 30,
                         29.97 or 30000/1001
  --threads <n>          Worker threads (default: one per CPU)
";

const HELP_HASH: &str = "\
flatshade hash <scene.json> [options]

Prints one line per frame, `<frame index> <SHA-256 of the frame's RGBA
bytes>`, then `digest <SHA-256 over all frame hashes>`. Equal output means
equal pixels.

  --fps <n|n/d>          Frame rate (default: the scene's own)
  --threads <n>          Worker threads (default: one per CPU)
";

const HELP_CHECK: &str = "\
flatshade check <scene.json> [options]

Experimental. Renders the scene at regular steps and reads the entity-id buffer
for layout faults: an arrow mostly hidden, a label, arrow or caption beyond the
frame or inside its margin, a label over another label or over the caption
area, an entity that never owns a pixel. Every caption chunk is measured once,
however briefly it is shown. Exit code 1 when an error is found.

  --step <seconds>       Time between samples (default 0.1)
  --margin <pixels>      Frame margin (default 2% of the shorter side)
  --persist <n>          Consecutive samples a fault must last (default 2)
  --min-visible <0..1>   Share of an arrow that must be visible (default 0.5)
  --size <WxH>           Check at this size instead of the scene's own
  --scale <factor>       Check at the scene's size times this factor
";

/// Why a command stopped early.
enum Failure {
    /// Bad or missing arguments: exit code 2, followed by a pointer to the help.
    Usage(String),
    /// A file the user named cannot be read, or is not what the command takes: exit code 2.
    Input(String),
    /// A result cannot be written: exit code 2.
    Output(String),
    /// Something that cannot happen did: exit code 3.
    Internal(String),
    /// The scene did not load: exit code 1.
    Scene(Vec<Diagnostic>),
}

/// What a command printed and how it ended.
struct Done {
    text: String,
    json: Value,
    code: u8,
}

/// Parsed command line: one positional argument and `--name value` options.
struct Args {
    scene: Option<String>,
    values: BTreeMap<&'static str, Vec<String>>,
    flags: Vec<&'static str>,
}

/// (name, takes a value)
type Spec = &'static [(&'static str, bool)];

const COMMON: Spec = &[("json", false), ("font", true)];
const RENDERING: Spec = &[
    ("aa", true),
    ("samples", true),
    ("size", true),
    ("scale", true),
];

impl Args {
    fn parse(raw: &[String], specs: &[Spec]) -> Result<Args, Failure> {
        let known: Vec<(&'static str, bool)> =
            specs.iter().flat_map(|s| s.iter().copied()).collect();
        let takes_out = known.iter().any(|(k, _)| *k == "out");
        let mut args = Args {
            scene: None,
            values: BTreeMap::new(),
            flags: Vec::new(),
        };
        let mut i = 0;
        // after a bare `--` every argument is the scene file, even one that starts with a dash
        let mut options_ended = false;
        while i < raw.len() {
            let a = &raw[i];
            i += 1;
            if a == "--" && !options_ended {
                options_ended = true;
                continue;
            }
            // `-o` is the short form of `--out`, as `-o <value>` or `-o=<value>`
            let short_out = (takes_out && !options_ended)
                .then(|| a.strip_prefix("-o"))
                .flatten()
                .filter(|rest| rest.is_empty() || rest.starts_with('='))
                .map(|rest| format!("out{rest}"));
            let long = a.strip_prefix("--").filter(|_| !options_ended);
            let Some(body) = short_out.as_deref().or(long) else {
                if a.starts_with('-') && a.len() > 1 && !options_ended {
                    return Err(usage(format!(
                        "unknown option {a}; to name a file that starts with a dash, write ./{a} or put it after --"
                    )));
                }
                if args.scene.is_some() {
                    return Err(usage(format!(
                        "unexpected argument {}: give exactly one scene file",
                        quoted(a, None)
                    )));
                }
                args.scene = Some(a.clone());
                continue;
            };
            let (name, inline) = match body.split_once('=') {
                Some((n, v)) => (n, Some(v.to_string())),
                None => (body, None),
            };
            let Some(&(key, takes_value)) = known.iter().find(|(k, _)| *k == name) else {
                let names: Vec<String> = known.iter().map(|(k, _)| format!("--{k}")).collect();
                return Err(usage(format!(
                    "unknown option --{name}; this command takes {}",
                    names.join(", ")
                )));
            };
            if !takes_value {
                if inline.is_some() {
                    return Err(usage(format!("--{key} takes no value")));
                }
                if !args.flags.contains(&key) {
                    args.flags.push(key);
                }
                continue;
            }
            let value = match inline {
                Some(v) => v,
                None => {
                    let v = raw
                        .get(i)
                        .ok_or_else(|| usage(format!("--{key} needs a value")))?;
                    i += 1;
                    v.clone()
                }
            };
            args.values.entry(key).or_default().push(value);
        }
        // only --font may be repeated; said here, before anything else can go wrong
        if let Some((key, _)) = args
            .values
            .iter()
            .find(|(key, values)| **key != "font" && values.len() > 1)
        {
            return Err(usage(format!("--{key} given more than once")));
        }
        Ok(args)
    }

    fn flag(&self, key: &str) -> bool {
        self.flags.contains(&key)
    }

    /// The value of an option given at most once.
    fn one(&self, key: &str) -> Result<Option<&str>, Failure> {
        match self.values.get(key).map(|v| v.as_slice()) {
            None => Ok(None),
            Some([v]) => Ok(Some(v.as_str())),
            Some(_) => Err(usage(format!("--{key} given more than once"))),
        }
    }

    fn number(&self, key: &str, lo: f64, hi: f64, what: &str) -> Result<Option<f64>, Failure> {
        let Some(v) = self.one(key)? else {
            return Ok(None);
        };
        match v.parse::<f64>() {
            Ok(x) if x.is_finite() && x >= lo && x <= hi => Ok(Some(x)),
            _ => Err(usage(format!(
                "--{key} {}: expected {what}",
                quoted(v, None)
            ))),
        }
    }

    fn integer(&self, key: &str, lo: u64, hi: u64) -> Result<Option<u64>, Failure> {
        let Some(v) = self.one(key)? else {
            return Ok(None);
        };
        match v.parse::<u64>() {
            Ok(x) if x >= lo && x <= hi => Ok(Some(x)),
            _ => Err(usage(format!(
                "--{key} {}: expected a whole number from {lo} to {hi}",
                quoted(v, None)
            ))),
        }
    }
}

fn usage(msg: impl Into<String>) -> Failure {
    Failure::Usage(msg.into())
}

fn input(msg: impl Into<String>) -> Failure {
    Failure::Input(msg.into())
}

fn output(msg: impl Into<String>) -> Failure {
    Failure::Output(msg.into())
}

/// A measured value for a document: rounded to six decimals.
fn round6(x: f64) -> f64 {
    let r = (x * 1e6).round() / 1e6;
    if r.is_finite() {
        r + 0.0
    } else {
        x
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Reads the scene file and the fonts, and loads the scene strictly.
fn load_scene(args: &Args) -> Result<(String, Scene), Failure> {
    let path = args
        .scene
        .clone()
        .ok_or_else(|| usage("no scene file given"))?;
    let text =
        std::fs::read_to_string(&path).map_err(|e| input(format!("cannot read {path}: {e}")))?;
    let mut fonts = FontSet::bundled();
    for file in args.values.get("font").into_iter().flatten() {
        let data =
            std::fs::read(file).map_err(|e| input(format!("cannot read font {file}: {e}")))?;
        fonts
            .add_file(data)
            .map_err(|e| input(format!("cannot use font {file}: {e}")))?;
    }
    let scene = Scene::from_json(&text, &fonts).map_err(Failure::Scene)?;
    Ok((path, scene))
}

/// `--aa`, `--samples`, `--size` and `--scale` as render options.
fn render_options(args: &Args, scene: &Scene) -> Result<RenderOptions, Failure> {
    let antialiasing = match args.one("aa")? {
        None | Some("full") => Antialiasing::Full,
        Some("adaptive") => Antialiasing::Adaptive,
        Some(other) => {
            return Err(usage(format!(
                "--aa {}: expected full or adaptive",
                quoted(other, None)
            )))
        }
    };
    let samples = args.integer("samples", 1, 4)?.unwrap_or(4) as u8;
    Ok(RenderOptions {
        samples,
        antialiasing,
        size: size_option(args, scene)?,
        ..RenderOptions::default()
    })
}

fn size_option(args: &Args, scene: &Scene) -> Result<Option<(u32, u32)>, Failure> {
    let max = MAX_FRAME_SIDE;
    let size = args.one("size")?;
    let scale = args.number("scale", 1e-6, 1e6, "a positive number")?;
    match (size, scale) {
        (None, None) => Ok(None),
        (Some(_), Some(_)) => Err(usage("give --size or --scale, not both")),
        (Some(s), None) => {
            let parsed = s
                .split_once(['x', 'X'])
                .and_then(|(w, h)| Some((w.parse::<u32>().ok()?, h.parse::<u32>().ok()?)));
            match parsed {
                Some((w, h)) if (1..=max).contains(&w) && (1..=max).contains(&h) => {
                    Ok(Some((w, h)))
                }
                _ => Err(usage(format!(
                    "--size {}: expected WIDTHxHEIGHT with both from 1 to {max}",
                    quoted(s, None)
                ))),
            }
        }
        (None, Some(k)) => {
            let side = |v: u32| (v as f64 * k).round();
            let (w, h) = (side(scene.width()), side(scene.height()));
            let ok = |v: f64| v >= 1.0 && v <= max as f64;
            if ok(w) && ok(h) {
                Ok(Some((w as u32, h as u32)))
            } else {
                Err(usage(format!(
                    "--scale {k}: the frame would be {w} x {h}; both sides must be from 1 to {max}"
                )))
            }
        }
    }
}

/// `--fps` as a frame rate; without the option, the scene's own.
fn fps_option(args: &Args, scene: &Scene) -> Result<FrameRate, Failure> {
    let Some(v) = args.one("fps")? else {
        return Ok(FrameRate::of(scene));
    };
    let parsed = match v.split_once('/') {
        Some((n, d)) => n.parse::<f64>().ok().zip(d.parse::<f64>().ok()),
        None => v.parse::<f64>().ok().map(|n| (n, 1.0)),
    };
    parsed
        .and_then(|(n, d)| FrameRate::new(n, d))
        .ok_or_else(|| {
            usage(format!(
                "--fps {}: expected a frame rate above 0 and at most 240, such as 30, 29.97 or 30000/1001, written with numbers of at most 1e15",
                quoted(v, None)
            ))
        })
}

fn threads_option(args: &Args) -> Result<usize, Failure> {
    match args.integer("threads", 1, 256)? {
        Some(n) => Ok(n as usize),
        None => Ok(std::thread::available_parallelism().map_or(1, |n| n.get())),
    }
}

/// The frame as a PNG file. Encoding into memory has no way to fail short of a bug.
fn png_bytes(frame: &Frame) -> Result<Vec<u8>, Failure> {
    let failed = |e: png::EncodingError| Failure::Internal(format!("cannot encode a PNG: {e}"));
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, frame.width, frame.height);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().map_err(failed)?;
    writer.write_image_data(&frame.rgba).map_err(failed)?;
    writer.finish().map_err(failed)?;
    Ok(out)
}

/// The entity-id buffer as a PNG, and the table that says what its values mean in the file beside it.
///
/// With up to 255 entities the PNG is indexed with 8 bits and a palette of distinct colours, so it
/// can be looked at; with more it is 16-bit grayscale. Either way the pixel value is the id the
/// `Frame` carries: 0 the background, `n` the n-th entity.
fn write_ids(path: &Path, t: f64, frame: &Frame) -> Result<(), Failure> {
    let failed = |e: png::EncodingError| Failure::Internal(format!("cannot encode a PNG: {e}"));
    let indexed = frame.entities.len() <= 255;
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, frame.width, frame.height);
    if indexed {
        let mut palette = vec![0u8; 3];
        for n in 1..=frame.entities.len() {
            palette.extend(id_colour(n));
        }
        enc.set_color(png::ColorType::Indexed);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_palette(palette);
    } else {
        enc.set_color(png::ColorType::Grayscale);
        enc.set_depth(png::BitDepth::Sixteen);
    }
    let mut writer = enc.write_header().map_err(failed)?;
    if indexed {
        let bytes: Vec<u8> = frame.ids.iter().map(|&id| id as u8).collect();
        writer.write_image_data(&bytes).map_err(failed)?;
    } else {
        let bytes: Vec<u8> = frame.ids.iter().flat_map(|id| id.to_be_bytes()).collect();
        writer.write_image_data(&bytes).map_err(failed)?;
    }
    writer.finish().map_err(failed)?;
    write_atomic(path, &out)?;
    let table = json!({
        "encoding": if indexed { "indexed8" } else { "gray16" },
        "width": frame.width,
        "height": frame.height,
        "t": round6(t),
        "background": 0,
        "entities": frame.entities.iter().enumerate().map(|(i, e)| json!({
            "value": i + 1,
            "id": e.id,
            "kind": e.kind.name(),
            "drawn": e.drawn,
        })).collect::<Vec<_>>(),
    });
    let text = serde_json::to_string_pretty(&table)
        .map_err(|e| Failure::Internal(format!("cannot write the id table: {e}")))?;
    write_atomic(&path.with_extension("json"), format!("{text}\n").as_bytes())
}

/// A colour for entity `n` of the id picture: neighbours in the table are far apart in hue.
fn id_colour(n: usize) -> [u8; 3] {
    let hue = (n * 137 % 360) as f64 / 60.0;
    let (s, v) = (0.7, [0.95, 0.75, 0.55][n % 3]);
    let f = hue - hue.floor();
    let (p, q, r) = (v * (1.0 - s), v * (1.0 - s * f), v * (1.0 - s * (1.0 - f)));
    let (r, g, b) = match hue as usize % 6 {
        0 => (v, r, p),
        1 => (q, v, p),
        2 => (p, v, r),
        3 => (p, q, v),
        4 => (r, p, v),
        _ => (v, p, q),
    };
    [(r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8]
}

/// Why nothing can be written at `path`, when the reason is its directory: it does not exist, or
/// it is not a directory. Found before any frame is rendered.
fn directory_problem(path: &Path) -> Option<String> {
    let dir = path.parent().filter(|d| !d.as_os_str().is_empty())?;
    let reason = match std::fs::metadata(dir) {
        Ok(meta) if meta.is_dir() => return None,
        Ok(_) => format!("{} is not a directory", dir.display()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            format!("the directory {} does not exist", dir.display())
        }
        // anything else is left to the write itself to report
        Err(_) => return None,
    };
    Some(format!("cannot write {}: {reason}", path.display()))
}

/// Writes to a temporary name beside `path`, then renames it into place.
fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), Failure> {
    let name = path
        .file_name()
        .ok_or_else(|| output(format!("{} is not a file path", path.display())))?
        .to_string_lossy();
    let tmp = path.with_file_name(format!(".{name}.{}.tmp", std::process::id()));
    let result = std::fs::write(&tmp, bytes).and_then(|()| std::fs::rename(&tmp, path));
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result.map_err(|e| output(format!("cannot write {}: {e}", path.display())))
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn scene_summary(path: &str, scene: &Scene) -> (String, Value) {
    let text = format!(
        "{}: {}x{}, {} s, {} fps, {} frames, {} objects",
        on_one_line(path),
        scene.width(),
        scene.height(),
        scene.duration(),
        scene.fps(),
        scene.frame_count(),
        scene.object_ids().len()
    );
    let json = json!({
        "path": path,
        "width": scene.width(),
        "height": scene.height(),
        "duration": round6(scene.duration()),
        "fps": round6(scene.fps()),
        "frames": scene.frame_count(),
        "objects": scene.object_ids().len(),
    });
    (text, json)
}

fn cmd_validate(raw: &[String]) -> Result<Done, Failure> {
    let args = Args::parse(raw, &[COMMON])?;
    let (path, scene) = load_scene(&args)?;
    let (summary, json) = scene_summary(&path, &scene);
    Ok(Done {
        text: format!("valid: {summary}\n"),
        json: json!({ "scene": json, "diagnostics": [] }),
        code: 0,
    })
}

fn cmd_still(raw: &[String]) -> Result<Done, Failure> {
    let args = Args::parse(
        raw,
        &[
            COMMON,
            RENDERING,
            &[("at", true), ("out", true), ("ids", true)],
        ],
    )?;
    let at = args
        .one("at")?
        .ok_or_else(|| usage("still needs --at <t[,t...]>"))?;
    let out = args
        .one("out")?
        .ok_or_else(|| usage("still needs --out <path>"))?;
    let (_, scene) = load_scene(&args)?;
    let opts = render_options(&args, &scene)?;
    let mut times: Vec<f64> = Vec::new();
    for part in at.split(',') {
        match part.trim().parse::<f64>() {
            // adding 0.0 turns a negative zero into a plain one
            Ok(t) if t >= 0.0 && t <= scene.duration() => times.push(t + 0.0),
            _ => {
                return Err(usage(format!(
                    "--at {}: expected a time from 0 to {} seconds",
                    quoted(part, None),
                    scene.duration()
                )))
            }
        }
    }
    let out_path = PathBuf::from(out);
    let single = out.to_ascii_lowercase().ends_with(".png");
    if single && times.len() != 1 {
        return Err(usage(
            "--out names one .png file, so --at must give exactly one time",
        ));
    }
    // File names carry the time to a thousandth of a second: two times that would share a name
    // must not silently overwrite each other.
    let names: Vec<String> = times.iter().map(|t| format!("still_{t:.3}.png")).collect();
    for (i, name) in names.iter().enumerate() {
        if let Some(j) = names[..i].iter().position(|n| n == name) {
            return Err(usage(format!(
                "--at {} and {} would both be written to {name}; give times that differ by at least 0.001 s",
                times[j], times[i]
            )));
        }
    }
    let ids_path = match args.one("ids")? {
        None => None,
        Some(p) if !p.to_ascii_lowercase().ends_with(".png") => {
            return Err(usage("--ids names a .png file"));
        }
        Some(_) if times.len() != 1 => {
            return Err(usage("--ids needs --at to give exactly one time"));
        }
        Some(p) => {
            let path = PathBuf::from(p);
            if let Some(problem) = directory_problem(&path) {
                return Err(output(problem));
            }
            Some(path)
        }
    };
    if single {
        if let Some(problem) = directory_problem(&out_path) {
            return Err(output(problem));
        }
    } else {
        std::fs::create_dir_all(&out_path)
            .map_err(|e| output(format!("cannot create directory {out}: {e}")))?;
    }
    let mut renderer = Renderer::new();
    let mut frame = Frame::default();
    let (mut text, mut items) = (String::new(), Vec::new());
    for (t, name) in times.into_iter().zip(names) {
        renderer.render(&scene, t, &opts, &mut frame);
        let path = if single {
            out_path.clone()
        } else {
            out_path.join(name)
        };
        write_atomic(&path, &png_bytes(&frame)?)?;
        if let Some(ids) = &ids_path {
            write_ids(ids, t, &frame)?;
        }
        let sha = hex(&Sha256::digest(&frame.rgba));
        text += &format!(
            "{}  t={t}  {}x{}  sha256 {sha}\n",
            on_one_line(&path.display().to_string()),
            frame.width,
            frame.height
        );
        items.push(json!({
            "path": path.display().to_string(),
            "t": round6(t),
            "width": frame.width,
            "height": frame.height,
            "sha256": sha,
        }));
    }
    Ok(Done {
        text,
        json: json!({ "stills": items }),
        code: 0,
    })
}

/// Index of an existing `frame_NNNNNN.png` in `dir` that a render of `n` frames would not replace.
fn stale_frame(dir: &Path, n: usize) -> Option<String> {
    let mut stale: Vec<String> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|name| {
            name.strip_prefix("frame_")
                .and_then(|r| r.strip_suffix(".png"))
                .and_then(|digits| digits.parse::<usize>().ok())
                .is_some_and(|i| i >= n)
        })
        .collect();
    stale.sort();
    stale.into_iter().next()
}

fn cmd_render(raw: &[String]) -> Result<Done, Failure> {
    let own: Spec = &[
        ("out", true),
        ("raw", false),
        ("fps", true),
        ("threads", true),
    ];
    let args = Args::parse(raw, &[COMMON, RENDERING, own])?;
    let out = args.one("out")?;
    let raw_mode = args.flag("raw");
    if out.is_some() == raw_mode {
        return Err(usage("render needs exactly one of --out <dir> and --raw"));
    }
    let threads = threads_option(&args)?;
    let (_, scene) = load_scene(&args)?;
    let opts = render_options(&args, &scene)?;
    let rate = fps_option(&args, &scene)?;
    let n = rate.frame_count(&scene);
    let (w, h) = opts.size.unwrap_or((scene.width(), scene.height()));
    let summary = json!({
        "frames": n,
        "width": w,
        "height": h,
        "fps": round6(rate.fps()),
        "threads": threads,
    });
    if raw_mode {
        let stdout = std::io::stdout();
        if stdout.is_terminal() {
            return Err(usage(
                "--raw writes binary frames to standard output; pipe it into an encoder or a file",
            ));
        }
        let mut stdout = stdout.lock();
        let failed =
            |e: std::io::Error| output(format!("cannot write frames to standard output: {e}"));
        // Written buffers go back to the workers, so that a frame costs no fresh allocation.
        let spare: Mutex<Vec<Vec<u8>>> = Mutex::new(Vec::new());
        render_in_order(
            &scene,
            &opts,
            rate,
            threads,
            |_, frame| {
                let next = lock(&spare).pop().unwrap_or_default();
                std::mem::replace(&mut frame.rgba, next)
            },
            |_, rgba: Vec<u8>| {
                let written = stdout.write_all(&rgba).map_err(failed);
                lock(&spare).push(rgba);
                written
            },
        )?;
        stdout.flush().map_err(failed)?;
        return Ok(Done {
            text: format!(
                "{n} frames of {w}x{h} RGBA at {} fps written to standard output\n",
                rate.fps()
            ),
            json: json!({ "render": summary, "output": "stdout" }),
            code: 0,
        });
    }
    let dir = PathBuf::from(out.unwrap_or_default());
    std::fs::create_dir_all(&dir)
        .map_err(|e| output(format!("cannot create directory {}: {e}", dir.display())))?;
    if let Some(name) = stale_frame(&dir, n) {
        return Err(output(format!(
            "{} already holds {name} from a longer render; remove the old frames or choose another directory",
            dir.display()
        )));
    }
    render_in_order(
        &scene,
        &opts,
        rate,
        threads,
        |_, frame| png_bytes(frame),
        |i, png: Result<Vec<u8>, Failure>| {
            write_atomic(&dir.join(format!("frame_{i:06}.png")), &png?)
        },
    )?;
    Ok(Done {
        text: format!(
            "{n} frames of {w}x{h} at {} fps written to {} (frame_000000.png to frame_{:06}.png)\n",
            rate.fps(),
            on_one_line(&dir.display().to_string()),
            n - 1
        ),
        json: json!({ "render": summary, "output": dir.display().to_string() }),
        code: 0,
    })
}

fn cmd_hash(raw: &[String]) -> Result<Done, Failure> {
    let own: Spec = &[("fps", true), ("threads", true)];
    let args = Args::parse(raw, &[COMMON, RENDERING, own])?;
    let threads = threads_option(&args)?;
    let (_, scene) = load_scene(&args)?;
    let opts = render_options(&args, &scene)?;
    let rate = fps_option(&args, &scene)?;
    let mut hashes: Vec<[u8; 32]> = Vec::with_capacity(rate.frame_count(&scene));
    render_in_order(
        &scene,
        &opts,
        rate,
        threads,
        |_, frame| -> [u8; 32] { Sha256::digest(&frame.rgba).into() },
        |_, h| -> Result<(), Failure> {
            hashes.push(h);
            Ok(())
        },
    )?;
    let mut all = Sha256::new();
    let mut text = String::new();
    for (i, h) in hashes.iter().enumerate() {
        all.update(h);
        text += &format!("{i:06} {}\n", hex(h));
    }
    let digest = hex(&all.finalize());
    text += &format!("digest {digest}\n");
    let (w, h) = opts.size.unwrap_or((scene.width(), scene.height()));
    Ok(Done {
        text,
        json: json!({
            "width": w,
            "height": h,
            "fps": round6(rate.fps()),
            "frames": hashes.iter().map(|h| hex(h)).collect::<Vec<_>>(),
            "digest": digest,
        }),
        code: 0,
    })
}

fn cmd_check(raw: &[String]) -> Result<Done, Failure> {
    let own: Spec = &[
        ("step", true),
        ("margin", true),
        ("persist", true),
        ("min-visible", true),
        ("size", true),
        ("scale", true),
    ];
    let args = Args::parse(raw, &[COMMON, own])?;
    let defaults = CheckOptions::default();
    let step = args.number(
        "step",
        1e-4,
        3600.0,
        "a step in seconds from 0.0001 to 3600",
    )?;
    let margin = args.number("margin", 0.0, 4096.0, "a margin in pixels from 0 to 4096")?;
    let persist = args.integer("persist", 1, 100_000)?;
    let min_visible = args.number("min-visible", 0.0, 1.0, "a share from 0 to 1")?;
    let (_, scene) = load_scene(&args)?;
    let opts = CheckOptions {
        step: step.unwrap_or(defaults.step),
        margin,
        persist: persist.map_or(defaults.persist, |p| p as u32),
        min_visible: min_visible.unwrap_or(defaults.min_visible),
        size: size_option(&args, &scene)?,
        ..defaults
    };
    let report = check(&scene, &opts);
    let mut text = String::new();
    for finding in &report.findings {
        text += &format!("{finding}\n");
    }
    let (errors, warnings) = (report.errors(), report.warnings());
    text += &format!(
        "check: {errors} error{}, {warnings} warning{} in {} sample{} ({}x{}, step {} s, margin {} px, persist {})\n",
        if errors == 1 { "" } else { "s" },
        if warnings == 1 { "" } else { "s" },
        report.samples,
        if report.samples == 1 { "" } else { "s" },
        report.size.0,
        report.size.1,
        report.step,
        report.margin,
        report.persist
    );
    Ok(Done {
        text,
        json: json!({ "check": report.to_json() }),
        code: if errors > 0 { 1 } else { 0 },
    })
}

const COMMANDS: [&str; 5] = ["validate", "still", "render", "hash", "check"];

/// What the command line asks for, as far as that is needed to report any outcome.
struct Call {
    /// The command, when it is one of [`COMMANDS`].
    command: Option<&'static str>,
    /// `--json` was given: print one document instead of text.
    as_json: bool,
    /// `render --raw` owns standard output: its report goes to standard error.
    to_stderr: bool,
}

impl Call {
    fn of(raw: &[String]) -> Call {
        // what follows a bare `--` is a file name, whatever it looks like
        let options = &raw[..raw.iter().position(|a| a == "--").unwrap_or(raw.len())];
        let command = raw
            .first()
            .and_then(|a| COMMANDS.iter().find(|c| *c == a))
            .copied();
        Call {
            command,
            as_json: options.iter().any(|a| a == "--json"),
            to_stderr: command == Some("render") && options.iter().any(|a| a == "--raw"),
        }
    }

    /// The document of this call: `body` with `command`, `ok` and `exit_code` added.
    fn document(&self, code: u8, body: Value) -> String {
        let mut map = match body {
            Value::Object(map) => map,
            _ => serde_json::Map::new(),
        };
        map.insert("command".to_string(), json!(self.command));
        map.insert("ok".to_string(), json!(code == 0));
        map.insert("exit_code".to_string(), json!(code));
        format!("{:#}\n", Value::Object(map))
    }

    /// The last line after a usage error: where the help is.
    fn hint(&self) -> String {
        match self.command {
            Some(command) => format!("Try 'flatshade {command} --help'."),
            None => "Try 'flatshade --help'.".to_string(),
        }
    }

    /// What a command that could not do its work reports: the exit code (2, or 3 for an internal
    /// error), the lines for standard error, and with `--json` the document. The message is on
    /// one line, followed by the hint line when the mistake is in the arguments. When the
    /// document itself goes to standard error it is the only thing printed there, so there are
    /// no lines then.
    fn failure(&self, kind: &str, message: &str) -> (u8, String, Option<String>) {
        let code = if kind == "internal" { 3 } else { 2 };
        let mut lines = String::new();
        if !(self.as_json && self.to_stderr) {
            lines = format!("flatshade: {}\n", on_one_line(message));
            if kind == "usage" {
                lines += &self.hint();
                lines.push('\n');
            }
        }
        let document = self.as_json.then(|| {
            let body = json!({ "error": { "kind": kind, "message": message } });
            self.document(code, body)
        });
        (code, lines, document)
    }

    /// Reports that the command could not do its work, as [`Call::failure`] says, and returns the
    /// exit code.
    fn fail(&self, kind: &str, message: &str) -> u8 {
        let (code, lines, document) = self.failure(kind, message);
        // nothing more can be done when standard error cannot be written either
        let _ = std::io::stderr().lock().write_all(lines.as_bytes());
        if let Some(document) = document {
            emit(&document, self.to_stderr);
        }
        code
    }
}

const INTERNAL_ERROR: &str = "internal error; this is a bug, please report it";

/// The raw arguments as text, and the first one that is not Unicode, if any.
fn arguments() -> (Vec<String>, Option<String>) {
    // `std::env::args` panics on an argument that is not Unicode; read the raw arguments instead
    let mut raw: Vec<String> = Vec::new();
    let mut not_unicode: Option<String> = None;
    for a in std::env::args_os().skip(1) {
        match a.into_string() {
            Ok(s) => raw.push(s),
            Err(bad) => {
                not_unicode.get_or_insert(bad.to_string_lossy().into_owned());
            }
        }
    }
    (raw, not_unicode)
}

/// Runs the command line and returns the process exit code.
fn run(raw: &[String], not_unicode: Option<&str>, call: &Call) -> u8 {
    let command = raw.first().map(String::as_str).unwrap_or("");
    let options = &raw[..raw.iter().position(|a| a == "--").unwrap_or(raw.len())];
    let wants_help = options.iter().any(|a| a == "--help" || a == "-h");
    let help = match command {
        "validate" => HELP_VALIDATE.to_string(),
        "still" => format!("{HELP_STILL}{RENDER_OPTIONS}"),
        "render" => format!("{HELP_RENDER}{RENDER_OPTIONS}"),
        "hash" => format!("{HELP_HASH}{RENDER_OPTIONS}"),
        "check" => HELP_CHECK.to_string(),
        _ => HELP.to_string(),
    };
    if wants_help || command == "help" {
        return emit(&help, false);
    }
    if options.iter().any(|a| a == "--version" || a == "-V") {
        return emit(&format!("flatshade {}\n", env!("CARGO_PKG_VERSION")), false);
    }
    if options.iter().any(|a| a == "--licences") {
        return emit(&format!("{LICENCES}{BUNDLED_FONT_LICENCE}"), false);
    }
    let rest = raw.get(1..).unwrap_or(&[]);
    let result = if let Some(bad) = not_unicode {
        Err(usage(format!(
            "the argument {} is not valid Unicode; flatshade reads file names and options as UTF-8 text",
            quoted(bad, None)
        )))
    } else {
        match command {
            "validate" => cmd_validate(rest),
            "still" => cmd_still(rest),
            "render" => cmd_render(rest),
            "hash" => cmd_hash(rest),
            "check" => cmd_check(rest),
            "" => Err(usage("no command given")),
            option if option.starts_with('-') => Err(usage(format!(
                "no command given before {}: the command comes first, as in flatshade validate scene.json",
                quoted(option, None)
            ))),
            other => Err(usage(format!(
                "unknown command {}: expected validate, still, render, check or hash",
                quoted(other, None)
            ))),
        }
    };
    match result {
        Ok(done) => {
            let text = if call.as_json {
                call.document(done.code, done.json)
            } else {
                done.text
            };
            match emit(&text, call.to_stderr) {
                0 => done.code,
                failed => failed,
            }
        }
        Err(Failure::Scene(diags)) => {
            let wrote = if call.as_json {
                let list: Vec<Value> = diags.iter().map(Diagnostic::to_json).collect();
                let body = json!({ "diagnostics": list });
                emit(&call.document(1, body), call.to_stderr)
            } else {
                let mut text = String::new();
                for d in &diags {
                    text += &format!("{d}\n");
                }
                text += &format!(
                    "invalid scene: {} problem{}\n",
                    diags.len(),
                    if diags.len() == 1 { "" } else { "s" }
                );
                // for `validate` the diagnostics are the result; elsewhere they are an error report
                emit(&text, call.to_stderr || command != "validate")
            };
            match wrote {
                0 => 1,
                failed => failed,
            }
        }
        Err(Failure::Usage(message)) => call.fail("usage", &message),
        Err(Failure::Input(message)) => call.fail("input", &message),
        Err(Failure::Output(message)) => call.fail("output", &message),
        Err(Failure::Internal(message)) => {
            call.fail("internal", &format!("{INTERNAL_ERROR}: {message}"))
        }
    }
}

const LICENCES: &str = "\
The flatshade program contains the fonts Poppins SemiBold and Poppins
ExtraBold, which are distributed under the SIL Open Font License 1.1:

";

/// Prints to standard output (or standard error); 2 if that fails, 0 otherwise.
fn emit(text: &str, to_stderr: bool) -> u8 {
    let result = if to_stderr {
        std::io::stderr().lock().write_all(text.as_bytes())
    } else {
        let mut out = std::io::stdout().lock();
        out.write_all(text.as_bytes()).and_then(|()| out.flush())
    };
    match result {
        Ok(()) => 0,
        Err(e) => {
            // `eprintln!` would panic if standard error is closed as well
            let line = format!("flatshade: cannot write output: {e}\n");
            let _ = std::io::stderr().lock().write_all(line.as_bytes());
            2
        }
    }
}

fn main() -> ExitCode {
    let (raw, not_unicode) = arguments();
    let call = Call::of(&raw);
    let code = std::panic::catch_unwind(|| run(&raw, not_unicode.as_deref(), &call))
        .unwrap_or_else(|_| call.fail("internal", INTERNAL_ERROR));
    ExitCode::from(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(args: &[&str]) -> Call {
        let raw: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        Call::of(&raw)
    }

    #[test]
    fn every_document_names_the_command_and_how_it_ended() {
        let doc = |args: &[&str], code: u8, body: Value| -> Value {
            serde_json::from_str(&call(args).document(code, body)).unwrap()
        };
        let ok = doc(&["validate", "s.json", "--json"], 0, json!({ "scene": {} }));
        assert_eq!(
            ok,
            json!({ "command": "validate", "ok": true, "exit_code": 0, "scene": {} })
        );
        let found = doc(&["check", "s.json"], 1, json!({ "check": { "ok": false } }));
        assert_eq!(
            (&found["ok"], &found["exit_code"]),
            (&json!(false), &json!(1))
        );
        // no command, or a word that is not one: null
        for args in [&["--json"][..], &["frobnicate", "--json"], &[]] {
            let none = doc(args, 2, json!({}));
            assert_eq!(none["command"], Value::Null, "{args:?}");
            assert_eq!(none["exit_code"], 2);
        }
        // an internal error is exit code 3, whatever the command
        let internal = doc(&["hash", "s.json", "--json"], 3, json!({}));
        assert_eq!(
            internal,
            json!({ "command": "hash", "ok": false, "exit_code": 3 })
        );
    }

    #[test]
    fn a_failure_has_its_exit_code_its_lines_and_its_document() {
        // a mistake in the arguments: exit code 2, the message and the hint line
        let (code, lines, document) =
            call(&["still", "s.json"]).failure("usage", "still needs --at <t[,t...]>");
        assert_eq!(code, 2);
        assert_eq!(
            lines,
            "flatshade: still needs --at <t[,t...]>\nTry 'flatshade still --help'.\n"
        );
        assert_eq!(document, None);
        // anything else that stops a command has no hint line
        for kind in ["input", "output"] {
            let (code, lines, _) = call(&["hash", "s.json"]).failure(kind, "cannot read\ns.json");
            assert_eq!(code, 2, "{kind}");
            assert_eq!(lines, "flatshade: cannot read\\u{000a}s.json\n", "{kind}");
        }
        // an internal error is exit code 3, in the exit code and in the document
        let (code, lines, document) = call(&["hash", "s.json", "--json"]).failure(
            "internal",
            "internal error; this is a bug, please report it",
        );
        assert_eq!(code, 3);
        assert_eq!(
            lines,
            "flatshade: internal error; this is a bug, please report it\n"
        );
        let document: Value = serde_json::from_str(&document.unwrap()).unwrap();
        assert_eq!(
            document,
            json!({
                "command": "hash",
                "ok": false,
                "exit_code": 3,
                "error": {
                    "kind": "internal",
                    "message": "internal error; this is a bug, please report it"
                }
            })
        );
        // `render --raw --json` sends the document to standard error, and nothing else
        let (code, lines, document) =
            call(&["render", "s.json", "--raw", "--json"]).failure("output", "the pipe is closed");
        assert_eq!((code, lines.as_str()), (2, ""));
        let document: Value = serde_json::from_str(&document.unwrap()).unwrap();
        assert_eq!(document["error"]["kind"], "output");
        assert_eq!(document["exit_code"], 2);
    }

    #[test]
    fn the_call_is_read_from_the_arguments_before_any_command_runs() {
        let c = call(&["render", "s.json", "--raw", "--json"]);
        assert_eq!(
            (c.command, c.as_json, c.to_stderr),
            (Some("render"), true, true)
        );
        let c = call(&["render", "s.json", "--out", "frames"]);
        assert_eq!((c.as_json, c.to_stderr), (false, false));
        // --raw only moves the report for `render`
        assert!(!call(&["hash", "s.json", "--raw"]).to_stderr);
        // after a bare -- everything is a file name
        let c = call(&["validate", "--", "--json"]);
        assert_eq!((c.command, c.as_json), (Some("validate"), false));
        assert_eq!(call(&["still"]).hint(), "Try 'flatshade still --help'.");
        assert_eq!(call(&["stil"]).hint(), "Try 'flatshade --help'.");
        assert_eq!(call(&[]).hint(), "Try 'flatshade --help'.");
    }

    #[test]
    fn dash_o_is_the_short_form_of_out() {
        let spec: Spec = &[("out", true), ("at", true)];
        let parse = |args: &[&str]| {
            let raw: Vec<String> = args.iter().map(|a| a.to_string()).collect();
            Args::parse(&raw, &[COMMON, spec])
        };
        let out = |args: &[&str]| match parse(args) {
            Ok(a) => a.one("out").ok().flatten().map(str::to_string),
            Err(_) => None,
        };
        assert_eq!(out(&["s.json", "-o", "x.png"]).as_deref(), Some("x.png"));
        assert_eq!(out(&["-o=x.png", "s.json"]).as_deref(), Some("x.png"));
        assert_eq!(out(&["s.json", "--out", "x.png"]).as_deref(), Some("x.png"));
        assert_eq!(out(&["s.json", "--out=x.png"]).as_deref(), Some("x.png"));
        // the value may start with a dash
        assert_eq!(out(&["s.json", "-o", "-dir"]).as_deref(), Some("-dir"));
        let message = |args: &[&str]| match parse(args).and_then(|a| a.one("out").map(|_| ())) {
            Err(Failure::Usage(m)) => m,
            _ => String::new(),
        };
        // given twice, in either spelling, it is refused
        assert_eq!(
            message(&["-o", "a", "--out", "b"]),
            "--out given more than once"
        );
        assert_eq!(
            message(&["-o", "a", "-o", "b"]),
            "--out given more than once"
        );
        assert_eq!(message(&["s.json", "-o"]), "--out needs a value");
        // nothing is glued to the letter, and other letters stay unknown
        assert!(message(&["s.json", "-ox.png"]).starts_with("unknown option -ox.png"));
        assert!(message(&["s.json", "-x"]).starts_with("unknown option -x"));
        // after -- it is a file name; a command without --out does not take it
        assert!(parse(&["--", "-o"]).is_ok_and(|a| a.scene.as_deref() == Some("-o")));
        let raw = vec!["s.json".to_string(), "-o".to_string(), "x".to_string()];
        assert!(
            matches!(Args::parse(&raw, &[COMMON]), Err(Failure::Usage(m)) if m.starts_with("unknown option -o"))
        );
    }

    #[test]
    fn measured_values_are_rounded_to_six_decimals() {
        assert_eq!(round6(0.1 + 0.2), 0.3);
        assert_eq!(round6(19.0 * 0.1), 1.9);
        assert_eq!(round6(30000.0 / 1001.0), 29.97003);
        assert_eq!(round6(6.0), 6.0);
        assert_eq!(round6(-0.0000001).to_string(), "0");
        assert_eq!(json!(round6(5.966666666666667)).to_string(), "5.966667");
    }

    #[test]
    fn a_missing_directory_is_named() {
        let dir = std::env::temp_dir();
        let missing = dir.join("flatshade-no-such-directory").join("still.png");
        let problem = directory_problem(&missing).unwrap();
        assert!(problem.starts_with("cannot write "), "{problem}");
        assert!(
            problem.ends_with("flatshade-no-such-directory does not exist"),
            "{problem}"
        );
        assert!(problem.contains(": the directory "), "{problem}");
        // an existing directory and a bare file name are fine
        assert_eq!(directory_problem(&dir.join("still.png")), None);
        assert_eq!(directory_problem(Path::new("still.png")), None);
    }
}
