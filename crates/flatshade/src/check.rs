//! Layout checks read off the entity-id buffer, swept over the whole timeline.
//!
//! Experimental. The check renders the scene at regular steps with one sample per pixel and looks
//! at which entity owns which pixels. It knows nothing about meaning: see the README for what it
//! does not catch.

use crate::render::{caption_area, caption_boxes, EntityKind, Frame, RenderOptions, Renderer};
use crate::scene::Scene;
use std::collections::BTreeMap;
use std::fmt;
use std::sync::atomic::{AtomicUsize, Ordering};

/// A time in seconds without floating-point noise such as 0.30000000000000004: at most four
/// decimals, and no trailing zeros.
pub(crate) fn seconds(t: f64) -> String {
    let s = format!("{t:.4}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() {
        "0".to_string()
    } else {
        s.to_string()
    }
}

/// A measured value for a report: rounded to six decimals, so that 1.9000000000000001 is
/// written as 1.9.
pub(crate) fn round6(x: f64) -> f64 {
    let r = (x * 1e6).round() / 1e6;
    if r.is_finite() {
        r + 0.0
    } else {
        x
    }
}

/// How serious a finding is. Only errors make the check fail.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Severity {
    /// The check fails.
    Error,
    /// Reported, but the check still passes.
    Warning,
}

impl Severity {
    /// Lower-case name used in reports.
    pub fn name(self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
        }
    }
}

/// What a finding is about.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Rule {
    /// The entity owns no pixel at any sampled time.
    NeverVisible,
    /// An arrow is mostly hidden behind other objects.
    Hidden,
    /// A label, an arrow or the captions reach beyond the frame.
    OffFrame,
    /// A label, an arrow or the captions reach into the frame margin.
    Margin,
    /// A label overlaps another label or the area where captions appear.
    Overlap,
    /// A prism, polygon or cylinder is mostly hidden behind other objects.
    SceneryHidden,
    /// A label or the captions cover part of an arrow.
    TextOverArrow,
}

impl Rule {
    /// Stable identifier, `FS0501` to `FS0507`.
    pub fn code(self) -> &'static str {
        match self {
            Rule::NeverVisible => "FS0501",
            Rule::Hidden => "FS0502",
            Rule::OffFrame => "FS0503",
            Rule::Margin => "FS0504",
            Rule::Overlap => "FS0505",
            Rule::SceneryHidden => "FS0506",
            Rule::TextOverArrow => "FS0507",
        }
    }

    /// Short name used in reports.
    pub fn name(self) -> &'static str {
        match self {
            Rule::NeverVisible => "never-visible",
            Rule::Hidden => "hidden",
            Rule::OffFrame => "off-frame",
            Rule::Margin => "margin",
            Rule::Overlap => "overlap",
            Rule::SceneryHidden => "scenery-hidden",
            Rule::TextOverArrow => "text-over-arrow",
        }
    }

    /// Whether a finding of this rule is an error or a warning.
    pub fn severity(self) -> Severity {
        match self {
            Rule::SceneryHidden | Rule::TextOverArrow => Severity::Warning,
            _ => Severity::Error,
        }
    }
}

/// Options for [`check`].
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct CheckOptions {
    /// Seconds between sampled times. The sweep covers `0, step, 2 * step, ...` up to the end of
    /// the scene. Default 0.1.
    pub step: f64,
    /// Width in pixels of the band along the frame edges that labels, arrows and captions must
    /// stay out of. `None` means 2% of the shorter frame side. Default `None`.
    pub margin: Option<f64>,
    /// How many consecutive samples a fault must last to be reported. Default 2.
    pub persist: u32,
    /// An arrow is reported as hidden when less than this share of it is visible. Default 0.5.
    pub min_visible: f64,
    /// A prism, polygon or cylinder is reported (as a warning) when less than this share of it is
    /// visible. Default 0.2.
    pub min_visible_scenery: f64,
    /// Check at another frame size than the scene's own, as for
    /// [`RenderOptions::size`](crate::RenderOptions::size). Smaller is faster and coarser.
    /// Default `None`.
    pub size: Option<(u32, u32)>,
}

impl Default for CheckOptions {
    fn default() -> Self {
        CheckOptions {
            step: 0.1,
            margin: None,
            persist: 2,
            min_visible: 0.5,
            min_visible_scenery: 0.2,
            size: None,
        }
    }
}

/// One reported fault: a rule broken by an entity over a run of consecutive samples, or by one
/// caption chunk.
///
/// A caption chunk that does not fit the frame or its margin is measured, not sampled: its
/// finding has the entity `"captions"`, a [`pointer`](Finding::pointer) to the chunk, and the time
/// the chunk is on screen.
///
/// `Display` gives the line the `flatshade check` command prints for the finding, without a line
/// break at the end:
///
/// ```text
/// error   FS0502 hidden          buried: 73% hidden (259 of 969 px visible) (0 s to 1.9 s, 20 samples)
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    /// The rule that was broken.
    pub rule: Rule,
    /// Id of the entity concerned.
    pub entity: String,
    /// For overlaps, the other party: an entity id, or `"caption area"`.
    pub other: Option<String>,
    /// For a caption chunk, the JSON pointer to it in the scene, such as `/captions/chunks/3`.
    /// `None` for every other finding.
    pub pointer: Option<String>,
    /// Time of the first sample of the run, in seconds. For a caption chunk: when its first word
    /// appears.
    pub from: f64,
    /// Time of the last sample of the run, in seconds. For a caption chunk: when it goes away, or
    /// the end of the scene if that comes first.
    pub to: f64,
    /// Number of consecutive samples in the run. For a caption chunk: the number of samples that
    /// fall into its time on screen, which can be 0.
    pub samples: usize,
    /// The worst measurement of the run, in words.
    pub detail: String,
}

impl Finding {
    /// The finding as a JSON object with the keys `code`, `rule`, `severity`, `entity`, `other`,
    /// `pointer`, `from`, `to`, `samples` and `detail`. Times are rounded to six decimals.
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "code": self.rule.code(),
            "rule": self.rule.name(),
            "severity": self.rule.severity().name(),
            "entity": self.entity,
            "other": self.other,
            "pointer": self.pointer,
            "from": round6(self.from),
            "to": round6(self.to),
            "samples": self.samples,
            "detail": self.detail,
        })
    }
}

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{:<7} {} {:<15} {}",
            self.rule.severity().name(),
            self.rule.code(),
            self.rule.name(),
            self.entity
        )?;
        if let Some(other) = &self.other {
            write!(f, " x {other}")?;
        }
        write!(
            f,
            ": {} ({} s to {} s, {} sample{})",
            self.detail,
            seconds(self.from),
            seconds(self.to),
            self.samples,
            if self.samples == 1 { "" } else { "s" }
        )
    }
}

/// What the sweep saw of one entity.
#[derive(Clone, Debug, PartialEq)]
pub struct EntitySummary {
    /// The object's id, or `"captions"`.
    pub id: String,
    /// What kind of thing it is.
    pub kind: EntityKind,
    /// Samples in which something of the entity was drawn, visible or not.
    pub samples_drawn: usize,
    /// Samples in which the entity owned at least one pixel.
    pub samples_visible: usize,
    /// The most pixels the entity owned in any sample.
    pub max_pixels: u32,
}

/// The result of [`check`].
#[derive(Clone, Debug, PartialEq)]
pub struct CheckReport {
    /// Errors first, then warnings; within each, by start time.
    pub findings: Vec<Finding>,
    /// Number of sampled times.
    pub samples: usize,
    /// Seconds between samples actually used.
    pub step: f64,
    /// Margin in pixels actually used.
    pub margin: f64,
    /// Persistence actually used.
    pub persist: u32,
    /// Frame size the check ran at.
    pub size: (u32, u32),
    /// Every entity of the scene, in file order.
    pub entities: Vec<EntitySummary>,
}

impl CheckReport {
    /// Number of findings that are errors.
    pub fn errors(&self) -> usize {
        self.findings
            .iter()
            .filter(|f| f.rule.severity() == Severity::Error)
            .count()
    }

    /// Number of findings that are warnings.
    pub fn warnings(&self) -> usize {
        self.findings.len() - self.errors()
    }

    /// The report as a JSON object with the keys `ok`, `errors`, `warnings`, `samples`, `step`,
    /// `margin`, `persist`, `size`, `findings` (see [`Finding::to_json`]) and `entities` (each with
    /// `id`, `kind`, `samples_drawn`, `samples_visible` and `max_pixels`). Measured values are
    /// rounded to six decimals.
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "ok": self.errors() == 0,
            "errors": self.errors(),
            "warnings": self.warnings(),
            "samples": self.samples,
            "step": round6(self.step),
            "margin": round6(self.margin),
            "persist": self.persist,
            "size": [self.size.0, self.size.1],
            "findings": self.findings.iter().map(Finding::to_json).collect::<Vec<_>>(),
            "entities": self.entities.iter().map(|e| serde_json::json!({
                "id": e.id,
                "kind": e.kind.name(),
                "samples_drawn": e.samples_drawn,
                "samples_visible": e.samples_visible,
                "max_pixels": e.max_pixels,
            })).collect::<Vec<_>>(),
        })
    }
}

const NO_OTHER: usize = usize::MAX;
const CAPTION_AREA: usize = usize::MAX - 1;

/// A fault at one sample: which rule, which entity, against what, how bad (larger is worse).
struct Fault {
    key: (Rule, usize, usize),
    badness: f64,
    detail: String,
}

struct Run {
    first: usize,
    len: usize,
    badness: f64,
    detail: String,
}

/// A length in pixels for a message: whole pixels, or one decimal below ten.
fn px(v: f64) -> String {
    if v < 9.95 {
        format!("{v:.1}")
    } else {
        format!("{v:.0}")
    }
}

fn overlap(a: [f64; 4], b: [f64; 4]) -> Option<(f64, f64)> {
    let ox = a[2].min(b[2]) - a[0].max(b[0]);
    let oy = a[3].min(b[3]) - a[1].max(b[1]);
    (ox > 0.0 && oy > 0.0).then_some((ox, oy))
}

/// How a box breaks the frame rules: beyond the frame edge, or else inside the margin. The number
/// says by how many pixels.
fn frame_fault(bb: [f64; 4], wf: f64, hf: f64, margin: f64) -> Option<(Rule, f64, String)> {
    let beyond = (-bb[0]).max(-bb[1]).max(bb[2] - wf).max(bb[3] - hf);
    let into_margin = (margin - bb[0])
        .max(margin - bb[1])
        .max(bb[2] - (wf - margin))
        .max(bb[3] - (hf - margin));
    if beyond > 0.0 {
        Some((
            Rule::OffFrame,
            beyond,
            format!("reaches {} px beyond the frame edge", px(beyond)),
        ))
    } else if into_margin > 0.0 {
        Some((
            Rule::Margin,
            into_margin,
            format!(
                "reaches {} px into the {margin:.0} px margin",
                px(into_margin)
            ),
        ))
    } else {
        None
    }
}

/// The faults visible in one rendered sample.
fn faults_in(
    renderer: &Renderer,
    frame: &Frame,
    opts: &CheckOptions,
    margin: f64,
    captions: Option<[f64; 4]>,
    scratch: &mut [u8],
    counts: &[u32],
) -> Vec<Fault> {
    let (w, h) = (frame.width as usize, frame.height as usize);
    let (wf, hf) = (w as f64, h as f64);
    // where inside a pixel the id buffer is sampled (one sample per pixel)
    let off = 0.5;
    let mut out = Vec::new();
    let is_text = |k: EntityKind| matches!(k, EntityKind::Label | EntityKind::Captions);
    for (ei, e) in frame.entities.iter().enumerate() {
        if !e.drawn {
            continue;
        }
        let extra = &renderer.extra[ei];
        let vis_px = counts[ei];
        let bb = e.bbox.unwrap_or([0.0; 4]);
        if !is_text(e.kind) {
            // the entity alone, unoccluded, sampled exactly like the id buffer
            let (mut y_lo, mut y_hi) = (h, 0usize);
            let (mut x_lo, mut x_hi) = (w, 0usize);
            for t in &renderer.geom.stris[extra.tri0..extra.tri1] {
                let y0 = (t.bb[1] - off).ceil().max(0.0);
                let y1 = (t.bb[3] - off).floor().min(hf - 1.0);
                if y1 < y0 {
                    continue;
                }
                for y in (y0 as usize)..=(y1 as usize) {
                    if let Some((lo, hi)) = t.span(y as f64 + off) {
                        let a = (lo - off).ceil().max(0.0);
                        let b = (hi - off).floor().min(wf - 1.0);
                        if a <= b {
                            scratch[y * w + a as usize..=y * w + b as usize].fill(1);
                            y_lo = y_lo.min(y);
                            y_hi = y_hi.max(y);
                            x_lo = x_lo.min(a as usize);
                            x_hi = x_hi.max(b as usize);
                        }
                    }
                }
            }
            let mut proj_px = 0u32;
            if y_hi >= y_lo {
                for y in y_lo..=y_hi {
                    for v in &scratch[y * w + x_lo..=y * w + x_hi] {
                        proj_px += *v as u32;
                    }
                }
                if e.kind == EntityKind::Arrow {
                    // text drawn over this arrow: count the arrow's own pixels inside each text box
                    for (ti, te) in frame.entities.iter().enumerate() {
                        let (true, true, Some(tb)) = (is_text(te.kind), te.drawn, te.bbox) else {
                            continue;
                        };
                        let x0 = tb[0].floor().clamp(0.0, wf) as usize;
                        let x1 = tb[2].ceil().clamp(0.0, wf) as usize;
                        if x1 <= x0 {
                            continue;
                        }
                        let y0 = (tb[1].floor().clamp(0.0, hf) as usize).max(y_lo);
                        let y1 = (tb[3].ceil().clamp(0.0, hf) as usize).min(y_hi + 1);
                        let mut covered = 0u32;
                        for y in y0..y1 {
                            for v in &scratch[y * w + x0..y * w + x1] {
                                covered += *v as u32;
                            }
                        }
                        if covered > 0 {
                            out.push(Fault {
                                key: (Rule::TextOverArrow, ti, ei),
                                badness: covered as f64,
                                detail: format!("the text box covers {covered} px of the arrow"),
                            });
                        }
                    }
                }
                for y in y_lo..=y_hi {
                    scratch[y * w + x_lo..=y * w + x_hi].fill(0);
                }
            }
            // "hidden" means occluded by something else; an entity with no area inside the frame
            // is off-frame instead, and one that is less than half opaque never owns pixels
            if proj_px > 0 && extra.owns {
                let visible = (vis_px as f64 / proj_px as f64).min(1.0);
                let (rule, limit) = if e.kind == EntityKind::Arrow {
                    (Rule::Hidden, opts.min_visible)
                } else {
                    (Rule::SceneryHidden, opts.min_visible_scenery)
                };
                if visible < limit {
                    out.push(Fault {
                        key: (rule, ei, NO_OTHER),
                        badness: 1.0 - visible,
                        detail: format!(
                            "{:.0}% hidden ({vis_px} of {proj_px} px visible)",
                            (1.0 - visible) * 100.0
                        ),
                    });
                }
            }
        }
        // Scenery may bleed past the frame. Captions are measured chunk by chunk in `check`,
        // whether or not a chunk is on screen at a sampled time.
        if matches!(e.kind, EntityKind::Scenery | EntityKind::Captions) {
            continue;
        }
        if let Some((rule, badness, detail)) = frame_fault(bb, wf, hf, margin) {
            out.push(Fault {
                key: (rule, ei, NO_OTHER),
                badness,
                detail,
            });
        }
        if e.kind != EntityKind::Label {
            continue;
        }
        if let Some((ox, oy)) = captions.and_then(|c| overlap(bb, c)) {
            out.push(Fault {
                key: (Rule::Overlap, ei, CAPTION_AREA),
                badness: ox * oy,
                detail: format!("overlaps by {ox:.0} x {oy:.0} px"),
            });
        }
        for (oi, o) in frame.entities.iter().enumerate().skip(ei + 1) {
            let (EntityKind::Label, true, Some(ob)) = (o.kind, o.drawn, o.bbox) else {
                continue;
            };
            if let Some((ox, oy)) = overlap(bb, ob) {
                out.push(Fault {
                    key: (Rule::Overlap, ei, oi),
                    badness: ox * oy,
                    detail: format!("overlaps by {ox:.0} x {oy:.0} px"),
                });
            }
        }
    }
    out
}

/// Sweeps the whole timeline and reports layout faults.
///
/// At every sampled time the scene is rendered with one sample per pixel and its entity-id buffer
/// is examined. A fault is reported only when it lasts [`CheckOptions::persist`] consecutive
/// samples; an entity that never owns a pixel is always reported.
///
/// Captions are not left to the sweep: every caption chunk is measured once, at full size, and
/// one that reaches beyond the frame or into its margin is reported however briefly it is shown.
/// The report is deterministic.
pub fn check(scene: &Scene, opts: &CheckOptions) -> CheckReport {
    check_on_threads(scene, opts, 1)
}

/// [`check()`] on several threads. The thread count changes the speed and nothing else.
pub fn check_on_threads(scene: &Scene, opts: &CheckOptions, threads: usize) -> CheckReport {
    let duration = scene.duration();
    // keep the sweep finite whatever the caller passes
    let step = if opts.step > 0.0 && opts.step.is_finite() {
        opts.step.max(duration / 100_000.0)
    } else {
        0.1
    };
    let persist = opts.persist.max(1);
    let (w, h) = Renderer::output_size(
        scene,
        &RenderOptions {
            size: opts.size,
            ..RenderOptions::default()
        },
    );
    let margin = match opts.margin {
        Some(m) if m >= 0.0 && m.is_finite() => m,
        _ => (0.02 * w.min(h) as f64).round(),
    };
    let captions = caption_area(scene, w, h);
    let time_of = |i: usize| i as f64 * step;
    let mut samples = 0;
    while time_of(samples) < duration {
        samples += 1;
    }

    // Samples are independent: every worker takes the next one, keeps its own sums per entity, and hands the faults back
    // with the number of their sample.
    let next = AtomicUsize::new(0);
    let work = || {
        let mut renderer = Renderer::new();
        let mut frame = Frame::default();
        let mut scratch = vec![0u8; w * h];
        let mut entities: Vec<EntitySummary> = Vec::new();
        let mut found: Vec<(usize, Vec<Fault>)> = Vec::new();
        loop {
            let i = next.fetch_add(1, Ordering::Relaxed);
            if i >= samples {
                return (entities, found);
            }
            renderer.render_ids(scene, time_of(i), opts.size, &mut frame);
            let counts = frame.pixel_counts();
            if entities.is_empty() {
                entities.extend(frame.entities.iter().map(|e| EntitySummary {
                    id: e.id.clone(),
                    kind: e.kind,
                    samples_drawn: 0,
                    samples_visible: 0,
                    max_pixels: 0,
                }));
            }
            for (ei, e) in frame.entities.iter().enumerate() {
                let s = &mut entities[ei];
                s.samples_drawn += usize::from(e.drawn);
                s.samples_visible += usize::from(counts[ei] > 0);
                s.max_pixels = s.max_pixels.max(counts[ei]);
            }
            let faults = faults_in(
                &renderer,
                &frame,
                opts,
                margin,
                captions,
                &mut scratch,
                &counts,
            );
            if !faults.is_empty() {
                found.push((i, faults));
            }
        }
    };
    let parts = if threads <= 1 {
        vec![work()]
    } else {
        std::thread::scope(|scope| {
            let workers: Vec<_> = (0..threads.min(samples.max(1)))
                .map(|_| scope.spawn(work))
                .collect();
            workers
                .into_iter()
                .map(|w| w.join().unwrap_or_else(|p| std::panic::resume_unwind(p)))
                .collect()
        })
    };
    let mut entities: Vec<EntitySummary> = Vec::new();
    let mut by_sample: Vec<Vec<Fault>> = Vec::new();
    by_sample.resize_with(samples, Vec::new);
    for (sums, found) in parts {
        if entities.is_empty() {
            entities = sums;
        } else {
            for (s, more) in entities.iter_mut().zip(sums) {
                s.samples_drawn += more.samples_drawn;
                s.samples_visible += more.samples_visible;
                s.max_pixels = s.max_pixels.max(more.max_pixels);
            }
        }
        for (i, faults) in found {
            by_sample[i] = faults;
        }
    }

    let mut open: BTreeMap<(Rule, usize, usize), Run> = BTreeMap::new();
    let mut closed: Vec<((Rule, usize, usize), Run)> = Vec::new();
    for (i, faults) in by_sample.into_iter().enumerate() {
        // runs that did not continue into this sample are over
        let ended: Vec<(Rule, usize, usize)> = open
            .keys()
            .filter(|k| !faults.iter().any(|f| f.key == **k))
            .copied()
            .collect();
        for k in ended {
            if let Some(run) = open.remove(&k) {
                closed.push((k, run));
            }
        }
        for f in faults {
            let run = open.entry(f.key).or_insert(Run {
                first: i,
                len: 0,
                badness: f64::NEG_INFINITY,
                detail: String::new(),
            });
            run.len += 1;
            if f.badness > run.badness {
                run.badness = f.badness;
                run.detail = f.detail;
            }
        }
    }
    closed.extend(open);

    let mut findings: Vec<Finding> = Vec::new();
    for e in &entities {
        if e.samples_visible == 0 && samples > 0 {
            let detail = if e.samples_drawn == 0 {
                "never drawn: its opacity, grow or scale stays at 0, or it has no extent"
                    .to_string()
            } else {
                format!(
                    "drawn in {} of {samples} samples but always hidden, outside the frame, less than half opaque or too small to own a pixel",
                    e.samples_drawn
                )
            };
            findings.push(Finding {
                rule: Rule::NeverVisible,
                entity: e.id.clone(),
                other: None,
                pointer: None,
                from: 0.0,
                to: time_of(samples - 1),
                samples,
                detail,
            });
        }
    }
    for ((rule, a, b), run) in closed {
        if run.len < persist as usize {
            continue;
        }
        let name = |i: usize| entities.get(i).map(|e| e.id.clone());
        findings.push(Finding {
            rule,
            entity: name(a).unwrap_or_default(),
            other: match b {
                NO_OTHER => None,
                CAPTION_AREA => Some("caption area".to_string()),
                i => name(i),
            },
            pointer: None,
            from: time_of(run.first),
            to: time_of(run.first + run.len - 1),
            samples: run.len,
            detail: run.detail,
        });
    }
    // The index of the first sample at or after a time; `samples` when there is none.
    let first_sample_from = |t: f64| -> usize {
        let mut i = ((t / step).floor().max(0.0) as usize).min(samples);
        while i > 0 && time_of(i - 1) >= t {
            i -= 1;
        }
        while i < samples && time_of(i) < t {
            i += 1;
        }
        i
    };
    for (ci, chunk) in caption_boxes(scene, w, h).iter().enumerate() {
        let Some((rule, _, detail)) = chunk
            .ink
            .and_then(|bb| frame_fault(bb, w as f64, h as f64, margin))
        else {
            continue;
        };
        let pointer = format!("/captions/chunks/{ci}");
        findings.push(Finding {
            rule,
            entity: "captions".to_string(),
            other: None,
            from: chunk.start,
            to: chunk.end,
            samples: first_sample_from(chunk.end).saturating_sub(first_sample_from(chunk.start)),
            detail: format!("{} at {pointer} {detail}", crate::json::quote(&chunk.text)),
            pointer: Some(pointer),
        });
    }
    findings.sort_by(|x, y| {
        (x.rule.severity(), x.from, x.rule, &x.entity, &x.other)
            .partial_cmp(&(y.rule.severity(), y.from, y.rule, &y.entity, &y.other))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    CheckReport {
        findings,
        samples,
        step,
        margin,
        persist,
        size: (w as u32, h as u32),
        entities,
    }
}
