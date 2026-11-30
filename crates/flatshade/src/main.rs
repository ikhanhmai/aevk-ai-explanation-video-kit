//! The `flatshade` command: validate, still, render, check, hash.
//!
//! Exit codes: 0 success; 1 the scene is invalid or the check found an error; 2 usage or
//! environment problem; 3 internal error.

use flatshade::{
    check, Antialiasing, CheckOptions, Diagnostic, FontSet, Frame, RenderOptions, Renderer, Scene,
    MAX_FRAME_SIDE,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Condvar, Mutex, MutexGuard};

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
  --out <path>           A directory, or a .png file when one time is given
                         (required). Files in a directory are named
                         still_<seconds>.png with three decimals, so times
                         must differ by at least 0.001 s.
";

const HELP_RENDER: &str = "\
flatshade render <scene.json> (--out <dir> | --raw) [options]

Renders every frame of the scene. Frames are rendered in parallel and written
in order. No video is encoded here: pipe --raw into an encoder.

  --out <dir>            Write frame_000000.png, frame_000001.png, ...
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
area, an entity that never owns a pixel. Exit code 1 when an error is found.

  --step <seconds>       Time between samples (default 0.1)
  --margin <pixels>      Frame margin (default 2% of the shorter side)
  --persist <n>          Consecutive samples a fault must last (default 2)
  --min-visible <0..1>   Share of an arrow that must be visible (default 0.5)
  --size <WxH>           Check at this size instead of the scene's own
  --scale <factor>       Check at the scene's size times this factor
";

/// Why a command stopped early.
enum Failure {
    /// Bad command line or environment: exit code 2.
    Usage(String),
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
            let Some(body) = a.strip_prefix("--").filter(|_| !options_ended) else {
                if a.starts_with('-') && a.len() > 1 && !options_ended {
                    return Err(Failure::Usage(format!(
                        "unknown option {a}; to name a file that starts with a dash, write ./{a} or put it after --"
                    )));
                }
                if args.scene.is_some() {
                    return Err(Failure::Usage(format!(
                        "unexpected argument {a:?}: give exactly one scene file"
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
                return Err(Failure::Usage(format!(
                    "unknown option --{name}; this command takes {}",
                    names.join(", ")
                )));
            };
            if !takes_value {
                if inline.is_some() {
                    return Err(Failure::Usage(format!("--{key} takes no value")));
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
                        .ok_or_else(|| Failure::Usage(format!("--{key} needs a value")))?;
                    i += 1;
                    v.clone()
                }
            };
            args.values.entry(key).or_default().push(value);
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
            Some(_) => Err(Failure::Usage(format!("--{key} given more than once"))),
        }
    }

    fn number(&self, key: &str, lo: f64, hi: f64, what: &str) -> Result<Option<f64>, Failure> {
        let Some(v) = self.one(key)? else {
            return Ok(None);
        };
        match v.parse::<f64>() {
            Ok(x) if x.is_finite() && x >= lo && x <= hi => Ok(Some(x)),
            _ => Err(Failure::Usage(format!("--{key} {v:?}: expected {what}"))),
        }
    }

    fn integer(&self, key: &str, lo: u64, hi: u64) -> Result<Option<u64>, Failure> {
        let Some(v) = self.one(key)? else {
            return Ok(None);
        };
        match v.parse::<u64>() {
            Ok(x) if x >= lo && x <= hi => Ok(Some(x)),
            _ => Err(Failure::Usage(format!(
                "--{key} {v:?}: expected a whole number from {lo} to {hi}"
            ))),
        }
    }
}

fn usage(msg: impl Into<String>) -> Failure {
    Failure::Usage(msg.into())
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
        std::fs::read_to_string(&path).map_err(|e| usage(format!("cannot read {path}: {e}")))?;
    let mut fonts = FontSet::bundled();
    for file in args.values.get("font").into_iter().flatten() {
        let data =
            std::fs::read(file).map_err(|e| usage(format!("cannot read font {file}: {e}")))?;
        fonts
            .add_file(data)
            .map_err(|e| usage(format!("cannot use font {file}: {e}")))?;
    }
    let scene = Scene::from_json(&text, &fonts).map_err(Failure::Scene)?;
    Ok((path, scene))
}

/// `--aa`, `--samples`, `--size` and `--scale` as render options.
fn render_options(args: &Args, scene: &Scene) -> Result<RenderOptions, Failure> {
    let antialiasing = match args.one("aa")? {
        None | Some("full") => Antialiasing::Full,
        Some("adaptive") => Antialiasing::Adaptive,
        Some(other) => return Err(usage(format!("--aa {other:?}: expected full or adaptive"))),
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
                    "--size {s:?}: expected WIDTHxHEIGHT with both from 1 to {max}"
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

/// A frame rate as numerator and denominator: frame `i` shows the time `i * den / num`.
fn fps_option(args: &Args, scene: &Scene) -> Result<(f64, f64), Failure> {
    let Some(v) = args.one("fps")? else {
        return Ok((scene.fps(), 1.0));
    };
    let parsed = match v.split_once('/') {
        Some((n, d)) => n.parse::<f64>().ok().zip(d.parse::<f64>().ok()),
        None => v.parse::<f64>().ok().map(|n| (n, 1.0)),
    };
    match parsed {
        Some((n, d)) if n > 0.0 && d > 0.0 && n / d <= 240.0 && (n / d).is_finite() => Ok((n, d)),
        _ => Err(usage(format!(
            "--fps {v:?}: expected a frame rate above 0 and at most 240, such as 30, 29.97 or 30000/1001"
        ))),
    }
}

fn threads_option(args: &Args) -> Result<usize, Failure> {
    match args.integer("threads", 1, 256)? {
        Some(n) => Ok(n as usize),
        None => Ok(std::thread::available_parallelism().map_or(1, |n| n.get())),
    }
}

fn png_bytes(frame: &Frame) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, frame.width, frame.height);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().map_err(|e| e.to_string())?;
    writer
        .write_image_data(&frame.rgba)
        .map_err(|e| e.to_string())?;
    writer.finish().map_err(|e| e.to_string())?;
    Ok(out)
}

/// Writes to a temporary name beside `path`, then renames it into place.
fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let name = path
        .file_name()
        .ok_or_else(|| format!("{} is not a file path", path.display()))?
        .to_string_lossy();
    let tmp = path.with_file_name(format!(".{name}.{}.tmp", std::process::id()));
    let result = std::fs::write(&tmp, bytes).and_then(|()| std::fs::rename(&tmp, path));
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result.map_err(|e| format!("cannot write {}: {e}", path.display()))
}

struct Queue<T> {
    next: usize,
    written: usize,
    done: BTreeMap<usize, T>,
    stop: bool,
    failed: bool,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Marks the queue as failed if a worker unwinds, so the writer does not wait for it for ever.
struct PanicGuard<'a, T> {
    state: &'a Mutex<Queue<T>>,
    cv: &'a Condvar,
}

impl<T> Drop for PanicGuard<'_, T> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            lock(self.state).failed = true;
            self.cv.notify_all();
        }
    }
}

/// Runs `work` for the frames `0..n` on `threads` threads and hands the results to `sink` in frame
/// order. At most a few frames per thread are in flight, so memory stays bounded.
fn in_order<T: Send>(
    n: usize,
    threads: usize,
    work: &(dyn Fn(&mut Renderer, &mut Frame, usize) -> T + Sync),
    sink: &mut dyn FnMut(usize, T) -> Result<(), String>,
) -> Result<(), String> {
    let window = threads * 2;
    let state = Mutex::new(Queue {
        next: 0,
        written: 0,
        done: BTreeMap::new(),
        stop: false,
        failed: false,
    });
    let cv = Condvar::new();
    let mut result = Ok(());
    std::thread::scope(|scope| {
        for _ in 0..threads.min(n.max(1)) {
            scope.spawn(|| {
                let _guard = PanicGuard {
                    state: &state,
                    cv: &cv,
                };
                let mut renderer = Renderer::new();
                let mut frame = Frame::default();
                loop {
                    let k = {
                        let mut q = lock(&state);
                        while !q.stop && q.next < n && q.next >= q.written + window {
                            q = cv.wait(q).unwrap_or_else(|e| e.into_inner());
                        }
                        if q.stop || q.next >= n {
                            break;
                        }
                        q.next += 1;
                        q.next - 1
                    };
                    let out = work(&mut renderer, &mut frame, k);
                    lock(&state).done.insert(k, out);
                    cv.notify_all();
                }
            });
        }
        for k in 0..n {
            let item = {
                let mut q = lock(&state);
                loop {
                    if let Some(item) = q.done.remove(&k) {
                        break Some(item);
                    }
                    if q.failed {
                        break None;
                    }
                    q = cv.wait(q).unwrap_or_else(|e| e.into_inner());
                }
            };
            // a worker panicked: stop here; the scope re-raises its panic
            let Some(item) = item else { break };
            if let Err(e) = sink(k, item) {
                result = Err(e);
                break;
            }
            lock(&state).written = k + 1;
            cv.notify_all();
        }
        lock(&state).stop = true;
        cv.notify_all();
    });
    result
}

fn scene_summary(path: &str, scene: &Scene) -> (String, Value) {
    let text = format!(
        "{path}: {}x{}, {} s, {} fps, {} frames, {} objects",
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
        "duration": scene.duration(),
        "fps": scene.fps(),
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
    let args = Args::parse(raw, &[COMMON, RENDERING, &[("at", true), ("out", true)]])?;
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
                    "--at {part:?}: expected a time from 0 to {} seconds",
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
    if !single {
        std::fs::create_dir_all(&out_path)
            .map_err(|e| usage(format!("cannot create directory {out}: {e}")))?;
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
        let bytes = png_bytes(&frame).map_err(Failure::Usage)?;
        write_atomic(&path, &bytes).map_err(Failure::Usage)?;
        let sha = hex(&Sha256::digest(&frame.rgba));
        text += &format!(
            "{}  t={t}  {}x{}  sha256 {sha}\n",
            path.display(),
            frame.width,
            frame.height
        );
        items.push(json!({
            "path": path.display().to_string(),
            "t": t,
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
    let (num, den) = fps_option(&args, &scene)?;
    let n = scene.frame_count_at(num / den);
    let time_of = |i: usize| i as f64 * den / num;
    let (w, h) = opts.size.unwrap_or((scene.width(), scene.height()));
    let summary = json!({
        "frames": n,
        "width": w,
        "height": h,
        "fps": num / den,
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
        // Written buffers go back to the workers, so that a frame costs no fresh allocation.
        let spare: Mutex<Vec<Vec<u8>>> = Mutex::new(Vec::new());
        let work = |r: &mut Renderer, frame: &mut Frame, i: usize| {
            r.render(&scene, time_of(i), &opts, frame);
            let next = lock(&spare).pop().unwrap_or_default();
            std::mem::replace(&mut frame.rgba, next)
        };
        in_order(n, threads, &work, &mut |_, rgba: Vec<u8>| {
            let written = stdout
                .write_all(&rgba)
                .map_err(|e| format!("cannot write frames to standard output: {e}"));
            lock(&spare).push(rgba);
            written
        })
        .map_err(Failure::Usage)?;
        stdout
            .flush()
            .map_err(|e| usage(format!("cannot write frames to standard output: {e}")))?;
        return Ok(Done {
            text: format!(
                "{n} frames of {w}x{h} RGBA at {} fps written to standard output\n",
                num / den
            ),
            json: json!({ "render": summary, "output": "stdout" }),
            code: 0,
        });
    }
    let dir = PathBuf::from(out.unwrap_or_default());
    std::fs::create_dir_all(&dir)
        .map_err(|e| usage(format!("cannot create directory {}: {e}", dir.display())))?;
    if let Some(name) = stale_frame(&dir, n) {
        return Err(usage(format!(
            "{} already holds {name} from a longer render; remove the old frames or choose another directory",
            dir.display()
        )));
    }
    let work = |r: &mut Renderer, frame: &mut Frame, i: usize| {
        r.render(&scene, time_of(i), &opts, frame);
        png_bytes(frame)
    };
    in_order(n, threads, &work, &mut |i, png: Result<Vec<u8>, String>| {
        write_atomic(&dir.join(format!("frame_{i:06}.png")), &png?)
    })
    .map_err(Failure::Usage)?;
    Ok(Done {
        text: format!(
            "{n} frames of {w}x{h} at {} fps written to {} (frame_000000.png to frame_{:06}.png)\n",
            num / den,
            dir.display(),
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
    let (num, den) = fps_option(&args, &scene)?;
    let n = scene.frame_count_at(num / den);
    let work = |r: &mut Renderer, frame: &mut Frame, i: usize| -> [u8; 32] {
        r.render(&scene, i as f64 * den / num, &opts, frame);
        Sha256::digest(&frame.rgba).into()
    };
    let mut hashes: Vec<[u8; 32]> = Vec::with_capacity(n);
    in_order(n, threads, &work, &mut |_, h| {
        hashes.push(h);
        Ok(())
    })
    .map_err(Failure::Usage)?;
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
            "fps": num / den,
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
    for f in &report.findings {
        let who = match &f.other {
            Some(other) => format!("{} x {other}", f.entity),
            None => f.entity.clone(),
        };
        text += &format!(
            "{:<7} {} {:<15} {who}: {} ({} s to {} s, {} sample{})\n",
            f.rule.severity().name(),
            f.rule.code(),
            f.rule.name(),
            f.detail,
            seconds(f.from),
            seconds(f.to),
            f.samples,
            if f.samples == 1 { "" } else { "s" }
        );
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

/// A time in seconds without floating-point noise such as 0.30000000000000004.
fn seconds(t: f64) -> String {
    let s = format!("{t:.4}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() {
        "0".to_string()
    } else {
        s.to_string()
    }
}

/// Runs the command line and returns the process exit code.
fn run() -> u8 {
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
    let command = raw.first().map(String::as_str).unwrap_or("");
    // what follows a bare `--` is a file name, whatever it looks like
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
    let as_json = options.iter().any(|a| a == "--json");
    let rest = raw.get(1..).unwrap_or(&[]);
    let result = if let Some(bad) = &not_unicode {
        Err(usage(format!(
            "the argument {bad:?} is not valid Unicode; flatshade reads file names and options as UTF-8 text"
        )))
    } else {
        match command {
            "validate" => cmd_validate(rest),
            "still" => cmd_still(rest),
            "render" => cmd_render(rest),
            "hash" => cmd_hash(rest),
            "check" => cmd_check(rest),
            "" => Err(usage("no command given")),
            other => Err(usage(format!("unknown command {other:?}"))),
        }
    };
    // `render --raw` owns standard output: its report goes to standard error
    let to_stderr = command == "render" && options.iter().any(|a| a == "--raw");
    let with = |ok: bool, mut body: Value| {
        if let Some(map) = body.as_object_mut() {
            map.insert("command".to_string(), json!(command));
            map.insert("ok".to_string(), json!(ok));
        }
        format!("{body:#}\n")
    };
    match result {
        Ok(done) => {
            let text = if as_json {
                with(done.code == 0, done.json)
            } else {
                done.text
            };
            let wrote = emit(&text, to_stderr);
            if wrote != 0 {
                wrote
            } else {
                done.code
            }
        }
        Err(Failure::Scene(diags)) => {
            if as_json {
                let list: Vec<Value> = diags.iter().map(Diagnostic::to_json).collect();
                emit(&with(false, json!({ "diagnostics": list })), to_stderr);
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
                emit(&text, to_stderr || command != "validate");
            }
            1
        }
        Err(Failure::Usage(msg)) => {
            if as_json {
                emit(&with(false, json!({ "error": msg })), to_stderr);
            } else {
                eprintln!("flatshade: {msg}");
                if matches!(command, "validate" | "still" | "render" | "hash" | "check") {
                    eprintln!("Run `flatshade {command} --help` for usage.");
                } else {
                    eprintln!("Run `flatshade --help` for usage.");
                }
            }
            2
        }
    }
}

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
            eprintln!("flatshade: cannot write output: {e}");
            2
        }
    }
}

fn main() -> ExitCode {
    match std::panic::catch_unwind(run) {
        Ok(code) => ExitCode::from(code),
        Err(_) => {
            eprintln!("flatshade: internal error; this is a bug, please report it");
            ExitCode::from(3)
        }
    }
}
