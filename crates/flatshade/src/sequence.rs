//! Every frame of a scene, in order: which time a frame shows, and rendering them on several
//! threads.

use crate::render::{Frame, RenderOptions, Renderer};
use crate::scene::Scene;
use std::collections::BTreeMap;
use std::sync::{Condvar, Mutex, MutexGuard};

/// The largest value either number of a [`FrameRate`] may have.
const MAX_TERM: f64 = 1e15;

/// A frame rate as a fraction: `num / den` frames per second.
///
/// The two numbers are kept as given, so that a rate such as 30000/1001 gives the frame times
/// `i * 1001 / 30000` and not multiples of a rounded quotient. This is the arithmetic the
/// `flatshade` command uses for `render` and `hash`: the same scene, rate and frame index give
/// the same time, and so the same pixels, everywhere.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct FrameRate {
    num: f64,
    den: f64,
}

impl FrameRate {
    /// The highest rate, in frames per second.
    pub const MAX: f64 = 240.0;

    /// The rate `num / den`. `None` unless both numbers are above 0 and at most 1e15, and the
    /// rate is above 0 and at most [`FrameRate::MAX`].
    ///
    /// The limit on the two numbers keeps `index * den` within what a floating-point number
    /// holds: beyond it the product would become infinite for later frames, and each of them
    /// would show the end of the scene.
    pub fn new(num: f64, den: f64) -> Option<FrameRate> {
        let rate = num / den;
        let term = |x: f64| x > 0.0 && x <= MAX_TERM;
        let ok = term(num) && term(den) && rate > 0.0 && rate <= Self::MAX;
        ok.then_some(FrameRate { num, den })
    }

    /// The scene's own frame rate.
    pub fn of(scene: &Scene) -> FrameRate {
        FrameRate {
            num: scene.fps(),
            den: 1.0,
        }
    }

    /// Frames per second, as one number.
    pub fn fps(self) -> f64 {
        self.num / self.den
    }

    /// The time frame `index` shows, in seconds: `index * den / num`.
    pub fn time_of(self, index: usize) -> f64 {
        index as f64 * self.den / self.num
    }

    /// The number of frames of `scene` at this rate: `duration * fps`, rounded, and at least 1.
    /// The last of them shows a time inside the scene.
    pub fn frame_count(self, scene: &Scene) -> usize {
        scene.frame_count_at(self.fps())
    }
}

/// Results that wait for their turn may stand for this many bytes of frames, whatever the frame
/// size and the number of threads.
const QUEUE_BYTES: usize = 1 << 30;

fn frame_bytes(width: usize, height: usize) -> usize {
    width.saturating_mul(height).saturating_mul(4)
}

/// How many threads render and how many frames may be in flight, for `threads` asked-for threads,
/// `frames` frames and frames of `frame_bytes` bytes: at most two frames per thread, and no more
/// frames than fit into [`QUEUE_BYTES`], but always two.
fn plan(threads: usize, frames: usize, frame_bytes: usize) -> (usize, usize) {
    let room = (QUEUE_BYTES / frame_bytes.max(1)).max(2);
    let threads = threads.clamp(1, frames.max(1)).min(room);
    (threads, (threads * 2).min(room))
}

/// The number of threads [`render_in_order`] really renders on when it is asked for `threads`:
/// at least one, no more than there are frames, and no more than frames of this size fit into its
/// queue (a gibibyte of RGBA frames, but always two frames).
pub fn render_threads(threads: usize, frames: usize, width: u32, height: u32) -> usize {
    plan(
        threads,
        frames,
        frame_bytes(width as usize, height as usize),
    )
    .0
}

/// What the worker threads and the calling thread share.
struct Shared<T> {
    /// The next frame index to hand to a worker.
    next: usize,
    /// How many results the sink has taken.
    delivered: usize,
    /// Finished results that wait for their turn.
    ready: BTreeMap<usize, T>,
    /// Set when no more frames are wanted.
    stop: bool,
    /// Set when a worker ended by a panic, so that nobody waits for its frame.
    worker_lost: bool,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Tells the calling thread when a worker unwinds.
struct WorkerGuard<'a, T> {
    shared: &'a Mutex<Shared<T>>,
    wake: &'a Condvar,
}

impl<T> Drop for WorkerGuard<'_, T> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            lock(self.shared).worker_lost = true;
            self.wake.notify_all();
        }
    }
}

/// Releases the workers when the calling thread leaves, whether it returns or unwinds. Without
/// it, a panic in the sink would leave them waiting for room and the scope waiting for them.
struct StopGuard<'a, T> {
    shared: &'a Mutex<Shared<T>>,
    wake: &'a Condvar,
}

impl<T> Drop for StopGuard<'_, T> {
    fn drop(&mut self) {
        lock(self.shared).stop = true;
        self.wake.notify_all();
    }
}

/// Renders every frame of `scene` at `rate` on `threads` threads and hands the frames on in frame
/// order.
///
/// There are [`FrameRate::frame_count`] frames, and frame `i` shows the time
/// [`FrameRate::time_of`]`(i)`. For each frame, `work` is called on the thread that rendered it,
/// with the frame index and the frame; what it returns is given to `sink` on the calling thread,
/// in frame order. Put into `work` what can be done for several frames at once (hashing a frame,
/// encoding it, or just taking its bytes with `std::mem::take(&mut frame.rgba)`), and into `sink`
/// what must happen in order (writing to a file or a pipe).
///
/// The bytes of a frame depend only on the scene, the time and the options, so the thread count
/// changes the speed and nothing else. At most two frames per thread are in flight at a time, and
/// never more than a gibibyte of RGBA frames unless two frames are larger than that; with very
/// large frames fewer threads render than were asked for (see [`render_threads`]). A slow sink
/// slows the workers down. With one thread everything runs on the calling thread and no thread is
/// started.
///
/// The first error of the sink stops the rendering and is returned. A panic in `work` or in
/// `sink` stops the rendering too, and reaches the caller as a panic once the threads have
/// stopped.
///
/// The frame `work` is given is rendered into again for a later frame. A buffer left in
/// `frame.rgba` is reused, so a sink that is done with the bytes of a frame can hand the buffer
/// back to `work` through a shared list, and no frame costs a fresh allocation.
///
/// ```
/// use flatshade::{render_in_order, FontSet, FrameRate, RenderOptions, Scene};
///
/// let text = r##"{
///   "format": "flatshade/0.0",
///   "meta": { "width": 32, "height": 32, "duration": 1.0, "fps": 8 },
///   "style": { "background": "#eaf2f8", "outline": { "color": "#111111", "px": 2 } },
///   "camera": { "fov": 28, "position": [0, 0, 20], "target": [0, 0, 0] },
///   "objects": [
///     { "id": "plate", "type": "polygon", "z": 0,
///       "profile": [[-3, -3], [3, -3], [3, 3], [-3, 3]], "fill": "#4aa3df" }
///   ]
/// }"##;
/// let scene = Scene::from_json(text, &FontSet::new()).expect("a valid scene");
/// let rate = FrameRate::of(&scene);
/// assert_eq!(rate.frame_count(&scene), 8);
///
/// let mut seen = Vec::new();
/// let done: Result<(), String> = render_in_order(
///     &scene,
///     &RenderOptions::default(),
///     rate,
///     2,
///     |_index, frame| frame.pixels_of("plate").unwrap_or(0),
///     |index, pixels| {
///         seen.push(index);
///         if pixels > 0 { Ok(()) } else { Err(format!("frame {index} is empty")) }
///     },
/// );
/// assert_eq!(done, Ok(()));
/// assert_eq!(seen, [0, 1, 2, 3, 4, 5, 6, 7]);
/// ```
pub fn render_in_order<T, E, W, S>(
    scene: &Scene,
    options: &RenderOptions,
    rate: FrameRate,
    threads: usize,
    work: W,
    sink: S,
) -> Result<(), E>
where
    T: Send,
    W: Fn(usize, &mut Frame) -> T + Sync,
    S: FnMut(usize, T) -> Result<(), E>,
{
    let frames = rate.frame_count(scene);
    in_order(
        scene,
        options,
        frames,
        |renderer, i, frame| renderer.render(scene, rate.time_of(i), options, frame),
        threads,
        work,
        sink,
    )
}

/// [`Renderer::render_ids`] at the given times, in seconds, on several threads as [`render_in_order`] does it: `work` and
/// `sink` get the index of the time.
pub fn ids_in_order<T, E, W, S>(
    scene: &Scene,
    size: Option<(u32, u32)>,
    times: &[f64],
    threads: usize,
    work: W,
    sink: S,
) -> Result<(), E>
where
    T: Send,
    W: Fn(usize, &mut Frame) -> T + Sync,
    S: FnMut(usize, T) -> Result<(), E>,
{
    let options = RenderOptions {
        size,
        ..RenderOptions::default()
    };
    in_order(
        scene,
        &options,
        times.len(),
        |renderer, i, frame| renderer.render_ids(scene, times[i], size, frame),
        threads,
        work,
        sink,
    )
}

/// Runs `draw` for every index below `frames`; `options` say how large a frame is.
fn in_order<T, E, W, S>(
    scene: &Scene,
    options: &RenderOptions,
    frames: usize,
    draw: impl Fn(&mut Renderer, usize, &mut Frame) + Sync,
    threads: usize,
    work: W,
    mut sink: S,
) -> Result<(), E>
where
    T: Send,
    W: Fn(usize, &mut Frame) -> T + Sync,
    S: FnMut(usize, T) -> Result<(), E>,
{
    let (width, height) = Renderer::output_size(scene, options);
    let (threads, window) = plan(threads, frames, frame_bytes(width, height));
    if threads == 1 {
        let mut renderer = Renderer::new();
        let mut frame = Frame::default();
        for index in 0..frames {
            draw(&mut renderer, index, &mut frame);
            sink(index, work(index, &mut frame))?;
        }
        return Ok(());
    }
    let shared = Mutex::new(Shared {
        next: 0,
        delivered: 0,
        ready: BTreeMap::new(),
        stop: false,
        worker_lost: false,
    });
    let wake = Condvar::new();
    let mut result = Ok(());
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                let _guard = WorkerGuard {
                    shared: &shared,
                    wake: &wake,
                };
                let mut renderer = Renderer::new();
                let mut frame = Frame::default();
                loop {
                    let index = {
                        let mut state = lock(&shared);
                        loop {
                            if state.stop || state.next >= frames {
                                return;
                            }
                            if state.next < state.delivered + window {
                                break;
                            }
                            state = wake.wait(state).unwrap_or_else(|e| e.into_inner());
                        }
                        state.next += 1;
                        state.next - 1
                    };
                    draw(&mut renderer, index, &mut frame);
                    let item = work(index, &mut frame);
                    lock(&shared).ready.insert(index, item);
                    wake.notify_all();
                }
            });
        }
        let _stop = StopGuard {
            shared: &shared,
            wake: &wake,
        };
        for index in 0..frames {
            let item = {
                let mut state = lock(&shared);
                loop {
                    if let Some(item) = state.ready.remove(&index) {
                        break Some(item);
                    }
                    if state.worker_lost {
                        break None;
                    }
                    state = wake.wait(state).unwrap_or_else(|e| e.into_inner());
                }
            };
            // A worker panicked: stop here. Leaving the scope raises its panic again.
            let Some(item) = item else { break };
            if let Err(error) = sink(index, item) {
                result = Err(error);
                break;
            }
            lock(&shared).delivered = index + 1;
            wake.notify_all();
        }
    });
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{render_frame, FontSet};

    const SCENE: &str = r##"{
      "format": "flatshade/0.0",
      "meta": { "width": 32, "height": 48, "duration": 1.0, "fps": 12 },
      "style": { "background": "#eaf2f8", "outline": { "color": "#111111", "px": 2 } },
      "camera": { "fov": 28, "position": [0, 0, 40], "target": [0, 0, 0] },
      "objects": [
        { "id": "plate", "type": "polygon", "z": 0, "fill": "#4aa3df",
          "profile": [[-4, -4], [4, -4], [4, 4], [-4, 4]] }
      ],
      "timeline": [
        { "do": "tween", "target": "plate", "prop": "opacity", "to": 0.2, "at": 0, "dur": 1 }
      ]
    }"##;

    fn scene() -> Scene {
        Scene::from_json(SCENE, &FontSet::new()).expect("the test scene is valid")
    }

    fn all_frames(threads: usize, rate: FrameRate) -> Vec<Vec<u8>> {
        let scene = scene();
        let mut frames = Vec::new();
        let done: Result<(), ()> = render_in_order(
            &scene,
            &RenderOptions::default(),
            rate,
            threads,
            |_, frame| std::mem::take(&mut frame.rgba),
            |index, rgba| {
                assert_eq!(index, frames.len(), "frames arrive in order");
                frames.push(rgba);
                Ok(())
            },
        );
        assert_eq!(done, Ok(()));
        frames
    }

    #[test]
    fn frames_arrive_in_order_and_do_not_depend_on_the_thread_count() {
        let scene = scene();
        let rate = FrameRate::of(&scene);
        let one = all_frames(1, rate);
        assert_eq!(one.len(), 12);
        assert_ne!(one[0], one[11], "the scene changes over time");
        for threads in [0, 2, 3, 7, 64] {
            assert_eq!(all_frames(threads, rate), one, "{threads} threads");
        }
        // and they are the frames the renderer gives one at a time
        for index in [0, 5, 11] {
            let single = render_frame(&scene, rate.time_of(index), &RenderOptions::default());
            assert_eq!(single.rgba, one[index], "frame {index}");
        }
    }

    #[test]
    fn frame_times_come_from_the_two_numbers_of_the_rate() {
        let scene = scene();
        let thirty = FrameRate::new(30.0, 1.0).unwrap();
        assert_eq!(thirty.fps(), 30.0);
        assert_eq!(thirty.frame_count(&scene), 30);
        for index in [0usize, 1, 7, 29] {
            assert_eq!(thirty.time_of(index), index as f64 * 1.0 / 30.0);
        }
        let ntsc = FrameRate::new(30000.0, 1001.0).unwrap();
        assert_eq!(ntsc.time_of(30), 30.0 * 1001.0 / 30000.0);
        assert_eq!(ntsc.frame_count(&scene), 30);
        // a fraction that is not in lowest terms gives the same times
        let doubled = FrameRate::new(60.0, 2.0).unwrap();
        assert_eq!(doubled.time_of(7), thirty.time_of(7));
        assert_eq!(FrameRate::of(&scene), FrameRate::new(12.0, 1.0).unwrap());
        // the last frame is inside the scene, and a scene always has a frame
        let slow = FrameRate::new(1.0, 4.0).unwrap();
        assert_eq!(slow.frame_count(&scene), 1);
        assert_eq!(slow.time_of(0), 0.0);
        for (num, den) in [
            (0.0, 1.0),
            (-30.0, 1.0),
            (30.0, 0.0),
            (30.0, -1.0),
            (241.0, 1.0),
            (f64::NAN, 1.0),
            (30.0, f64::NAN),
            (f64::INFINITY, 1.0),
            (1.0, f64::INFINITY),
            (f64::INFINITY, f64::INFINITY),
            // a rate of 30, written with numbers so large that `index * den` would overflow
            (1.5e308, 5e306),
            (3e16, 1e15),
            (30.0, 1.0001e15),
        ] {
            assert_eq!(FrameRate::new(num, den), None, "{num}/{den}");
        }
        assert!(FrameRate::new(240.0, 1.0).is_some());
        assert!(FrameRate::new(29.97, 1.0).is_some());
        // the largest numbers that are taken still give finite, exact frame times
        let large = FrameRate::new(1e15, 1e15 / 32.0).unwrap();
        assert_eq!(large.fps(), 32.0);
        assert_eq!(large.time_of(864_000), 27_000.0);
        // and a rate far below one frame for the whole scene is a rate all the same
        assert_eq!(FrameRate::new(1e-9, 1.0).unwrap().frame_count(&scene), 1);
    }

    #[test]
    fn the_first_error_of_the_sink_stops_the_rendering() {
        let scene = scene();
        for threads in [1, 3] {
            let mut seen = Vec::new();
            let result = render_in_order(
                &scene,
                &RenderOptions::default(),
                FrameRate::of(&scene),
                threads,
                |index, _| index,
                |index, item| {
                    assert_eq!(index, item);
                    seen.push(index);
                    if index == 4 {
                        Err("the encoder is gone")
                    } else {
                        Ok(())
                    }
                },
            );
            assert_eq!(result, Err("the encoder is gone"));
            assert_eq!(seen, [0, 1, 2, 3, 4], "{threads} threads");
        }
    }

    #[test]
    fn a_sink_that_panics_does_not_leave_the_workers_waiting() {
        let scene = scene();
        // 12 frames on 2 threads: the workers fill their window of 4 and wait for room
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _: Result<(), ()> = render_in_order(
                &scene,
                &RenderOptions::default(),
                FrameRate::of(&scene),
                2,
                |_, _| (),
                |index, ()| {
                    if index == 1 {
                        panic!("the sink gave up");
                    }
                    Ok(())
                },
            );
        }));
        assert!(outcome.is_err(), "the panic reaches the caller");
    }

    #[test]
    fn a_worker_that_panics_does_not_leave_the_caller_waiting() {
        let scene = scene();
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _: Result<(), ()> = render_in_order(
                &scene,
                &RenderOptions::default(),
                FrameRate::of(&scene),
                3,
                |index, _| {
                    if index == 5 {
                        panic!("the work gave up");
                    }
                },
                |_, ()| Ok(()),
            );
        }));
        assert!(outcome.is_err(), "the panic reaches the caller");
    }

    #[test]
    fn the_work_runs_once_for_every_frame_and_buffers_can_be_handed_back() {
        let scene = scene();
        let spare: Mutex<Vec<Vec<u8>>> = Mutex::new(Vec::new());
        let calls = std::sync::atomic::AtomicUsize::new(0);
        let mut total = 0usize;
        let done: Result<(), ()> = render_in_order(
            &scene,
            &RenderOptions::default(),
            FrameRate::of(&scene),
            3,
            |_, frame| {
                calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let next = lock(&spare).pop().unwrap_or_default();
                std::mem::replace(&mut frame.rgba, next)
            },
            |_, rgba| {
                assert_eq!(rgba.len(), 32 * 48 * 4);
                total += rgba.len();
                lock(&spare).push(rgba);
                Ok(())
            },
        );
        assert_eq!(done, Ok(()));
        assert_eq!(calls.into_inner(), 12);
        assert_eq!(total, 12 * 32 * 48 * 4);
    }

    #[test]
    fn threads_are_limited_by_the_frames_and_by_the_size_of_a_frame() {
        assert_eq!(render_threads(4, 180, 1080, 1920), 4);
        assert_eq!(render_threads(0, 180, 1080, 1920), 1);
        assert_eq!(render_threads(8, 3, 1080, 1920), 3);
        assert_eq!(render_threads(8, 0, 1080, 1920), 1);
        // 4096 x 4096 frames are 64 MiB each: 16 of them fit into the queue
        assert_eq!(render_threads(64, 1000, 4096, 4096), 16);
        assert_eq!(plan(64, 1000, 4096 * 4096 * 4), (16, 16));
        assert_eq!(plan(4, 180, 1080 * 1920 * 4), (4, 8));
        // two frames are always allowed, however large
        assert_eq!(plan(8, 100, usize::MAX), (2, 2));
        assert_eq!(plan(8, 100, 0), (8, 16));
    }
}
