//! Rendering every frame of a scene on several threads and handing the frames on in order.

use std::collections::BTreeMap;
use std::sync::{Condvar, Mutex, MutexGuard};

use flatshade::{Frame, RenderOptions, Renderer, Scene};

use crate::fps::Fps;

/// What the worker threads and the calling thread share.
struct Shared {
    /// The next frame index to hand to a worker.
    next: usize,
    /// How many frames the sink has taken.
    delivered: usize,
    /// Finished frames that are waiting for their turn.
    ready: BTreeMap<usize, Vec<u8>>,
    /// Buffers the sink is done with, for the workers to fill again.
    spare: Vec<Vec<u8>>,
    /// Set when no more frames are wanted.
    stop: bool,
    /// Set when a worker ended by a panic, so that nobody waits for its frame.
    worker_lost: bool,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Tells the calling thread when a worker unwinds.
struct WorkerGuard<'a> {
    shared: &'a Mutex<Shared>,
    wake: &'a Condvar,
}

impl Drop for WorkerGuard<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            lock(self.shared).worker_lost = true;
            self.wake.notify_all();
        }
    }
}

/// Releases the workers when the calling thread leaves, whether it returns or unwinds. Without
/// it, a panic in the sink would leave them waiting for room and the scope waiting for them.
struct StopGuard<'a> {
    shared: &'a Mutex<Shared>,
    wake: &'a Condvar,
}

impl Drop for StopGuard<'_> {
    fn drop(&mut self) {
        lock(self.shared).stop = true;
        self.wake.notify_all();
    }
}

/// What takes the frames: it is called with the frame index and the frame's RGBA bytes, and
/// gives a buffer back to be filled with a later frame. That can be the buffer it was given, or
/// any other, an empty one included.
pub type FrameSink<'a, E> = dyn FnMut(usize, Vec<u8>) -> Result<Vec<u8>, E> + 'a;

/// Finished frames that wait for their turn may hold this many bytes, whatever the frame size
/// and the number of threads.
const QUEUE_BYTES: usize = 1 << 30;

/// How many threads render and how many frames may be in flight, for `threads` asked-for
/// threads, `frames` frames and frames of `frame_bytes` bytes: at most two frames per thread,
/// and no more frames than fit into [`QUEUE_BYTES`], but always two.
fn plan(threads: usize, frames: usize, frame_bytes: usize) -> (usize, usize) {
    let room = (QUEUE_BYTES / frame_bytes.max(1)).max(2);
    let threads = threads.clamp(1, frames.max(1)).min(room);
    (threads, (threads * 2).min(room))
}

/// The number of threads [`frames_in_order`] really renders on when it is asked for `threads`:
/// no more than there are frames, and no more than frames of this size fit into its queue.
pub fn threads_used(threads: usize, frames: usize, width: u32, height: u32) -> usize {
    plan(threads, frames, frame_bytes(width, height)).0
}

fn frame_bytes(width: u32, height: u32) -> usize {
    (width as usize)
        .saturating_mul(height as usize)
        .saturating_mul(4)
}

/// The number of threads to render on when none was asked for: one per processor.
pub fn default_threads() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get())
}

/// Renders the frames `0..frames` of `scene` on `threads` threads and gives each frame's RGBA
/// bytes to `sink` on the calling thread, in frame order.
///
/// Frame `i` shows the time [`Fps::time_of`]`(i)`. The bytes of a frame depend only on the scene,
/// the time and the options, so the thread count changes the speed and nothing else. At most two
/// frames per thread are held at a time, and never more than a gibibyte of them unless two
/// frames are larger than that; with very large frames fewer threads render than were asked
/// for. A slow sink slows the workers down. Frames are handed over as buffers and are not copied
/// on the way.
///
/// The first error of the sink stops the rendering and is returned.
pub fn frames_in_order<E>(
    scene: &Scene,
    options: &RenderOptions,
    fps: Fps,
    frames: usize,
    threads: usize,
    sink: &mut FrameSink<'_, E>,
) -> Result<(), E> {
    let (width, height) = options.size.unwrap_or((scene.width(), scene.height()));
    let (threads, window) = plan(threads, frames, frame_bytes(width, height));
    let shared = Mutex::new(Shared {
        next: 0,
        delivered: 0,
        ready: BTreeMap::new(),
        spare: Vec::new(),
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
                        if let Some(buffer) = state.spare.pop() {
                            frame.rgba = buffer;
                        }
                        state.next += 1;
                        state.next - 1
                    };
                    renderer.render(scene, fps.time_of(index), options, &mut frame);
                    let rgba = std::mem::take(&mut frame.rgba);
                    lock(&shared).ready.insert(index, rgba);
                    wake.notify_all();
                }
            });
        }
        let _stop = StopGuard {
            shared: &shared,
            wake: &wake,
        };
        for index in 0..frames {
            let rgba = {
                let mut state = lock(&shared);
                loop {
                    if let Some(rgba) = state.ready.remove(&index) {
                        break Some(rgba);
                    }
                    if state.worker_lost {
                        break None;
                    }
                    state = wake.wait(state).unwrap_or_else(|e| e.into_inner());
                }
            };
            // A worker panicked: stop here. Leaving the scope raises its panic again.
            let Some(rgba) = rgba else { break };
            let buffer = match sink(index, rgba) {
                Ok(buffer) => buffer,
                Err(error) => {
                    result = Err(error);
                    break;
                }
            };
            let mut state = lock(&shared);
            state.delivered = index + 1;
            state.spare.push(buffer);
            drop(state);
            wake.notify_all();
        }
    });
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use flatshade::{render_frame, FontSet};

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
        Scene::from_json(SCENE, &FontSet::bundled()).expect("the test scene is valid")
    }

    fn all_frames(threads: usize) -> Vec<Vec<u8>> {
        let scene = scene();
        let fps = Fps::new(12, 1).unwrap();
        let mut frames = Vec::new();
        let done: Result<(), ()> = frames_in_order(
            &scene,
            &RenderOptions::default(),
            fps,
            12,
            threads,
            &mut |index, rgba| {
                assert_eq!(index, frames.len(), "frames arrive in order");
                frames.push(rgba.clone());
                Ok(rgba)
            },
        );
        assert_eq!(done, Ok(()));
        frames
    }

    #[test]
    fn frames_arrive_in_order_and_do_not_depend_on_the_thread_count() {
        let one = all_frames(1);
        assert_eq!(one.len(), 12);
        assert_ne!(one[0], one[11], "the scene changes over time");
        for threads in [2, 3, 7, 64] {
            assert_eq!(all_frames(threads), one, "{threads} threads");
        }
        // and they are the frames the renderer gives one at a time
        let scene = scene();
        let fps = Fps::new(12, 1).unwrap();
        for index in [0, 5, 11] {
            let single = render_frame(&scene, fps.time_of(index), &RenderOptions::default());
            assert_eq!(single.rgba, one[index], "frame {index}");
        }
    }

    #[test]
    fn the_first_error_of_the_sink_stops_the_rendering() {
        let scene = scene();
        let mut seen = Vec::new();
        let result = frames_in_order(
            &scene,
            &RenderOptions::default(),
            Fps::new(12, 1).unwrap(),
            12,
            3,
            &mut |index, rgba| {
                seen.push(index);
                if index == 4 {
                    Err("the encoder is gone")
                } else {
                    Ok(rgba)
                }
            },
        );
        assert_eq!(result, Err("the encoder is gone"));
        assert_eq!(seen, [0, 1, 2, 3, 4]);
    }

    #[test]
    fn a_sink_that_panics_does_not_leave_the_workers_waiting() {
        let scene = scene();
        // 12 frames on 2 threads: the workers fill their window of 4 and wait for room
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _: Result<(), ()> = frames_in_order(
                &scene,
                &RenderOptions::default(),
                Fps::new(12, 1).unwrap(),
                12,
                2,
                &mut |index, rgba| {
                    if index == 1 {
                        // give the workers time to fill the window and block
                        std::thread::sleep(std::time::Duration::from_millis(200));
                        panic!("the sink failed on purpose");
                    }
                    Ok(rgba)
                },
            );
        }));
        // reaching this line at all is the point: the scope was left
        assert!(outcome.is_err());
    }

    #[test]
    fn the_frames_in_flight_are_bounded_by_threads_and_by_memory() {
        let full_hd = 1080 * 1920 * 4;
        // two frames per thread
        assert_eq!(plan(4, 180, full_hd), (4, 8));
        assert_eq!(plan(1, 180, full_hd), (1, 2));
        // no more threads than frames, and at least one
        assert_eq!(plan(64, 3, full_hd), (3, 6));
        assert_eq!(plan(0, 0, full_hd), (1, 2));
        // 129 frames of this size fit into the queue
        assert_eq!(plan(256, 1000, full_hd), (129, 129));
        // the largest frame the encoder takes: 16 of them fit
        let largest = 4096 * 4096 * 4;
        assert_eq!(plan(64, 1000, largest), (16, 16));
        // absurd sizes still make progress
        assert_eq!(plan(8, 10, usize::MAX), (2, 2));
        assert_eq!(plan(8, 10, 0), (8, 16));
        assert_eq!(threads_used(64, 1000, 4096, 4096), 16);
        assert_eq!(threads_used(4, 180, 1080, 1920), 4);
    }

    #[test]
    fn no_frames_means_no_calls() {
        let scene = scene();
        let result: Result<(), ()> = frames_in_order(
            &scene,
            &RenderOptions::default(),
            Fps::new(12, 1).unwrap(),
            0,
            4,
            &mut |_, _| panic!("there is nothing to deliver"),
        );
        assert_eq!(result, Ok(()));
    }
}
