//! Picture frames as `flatshade-gl render --packed` writes them: every frame as its change from the frame before.
//!
//! All numbers are 32-bit little-endian words. A stream starts with the words of [`MAGIC`], the width, the height and
//! the number of frames. A frame is a head of three words, then its body: how many words the body has, a checksum of the
//! frame's pixels, and 1 when the frame is a change from an empty frame (every pixel 0) rather than from the one before.
//! The body repeats `[same, changed, changed pixels...]` until the frame is full; a pixel is one word, RGBA in memory
//! order.
use std::io::{self, Read};

/// "FSGLPACK"
pub const MAGIC: [u32; 2] = [0x4c47_5346, 0x4b43_4150];

/// What a stream says about itself.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Head {
    pub width: u32,
    pub height: u32,
    pub frames: u32,
}

/// A frame as it arrived.
pub struct Packed {
    words: Vec<u32>,
    checksum: u32,
    from_empty: bool,
}

fn words(from: &mut impl Read, count: usize) -> io::Result<Vec<u32>> {
    let mut bytes = vec![0u8; count * 4];
    from.read_exact(&mut bytes)?;
    Ok(bytes
        .chunks_exact(4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect())
}

impl Head {
    pub fn read(from: &mut impl Read) -> Result<Head, String> {
        let w = words(from, 5).map_err(|e| format!("no packed frames in it ({e})"))?;
        if w[..2] != MAGIC {
            return Err("it does not start as packed frames do".to_string());
        }
        Ok(Head {
            width: w[2],
            height: w[3],
            frames: w[4],
        })
    }

    /// How many pixels a frame has.
    pub fn pixels(self) -> usize {
        self.width as usize * self.height as usize
    }
}

impl Packed {
    /// The next frame of a stream with frames of `pixels` pixels.
    pub fn read(from: &mut impl Read, pixels: usize) -> Result<Packed, String> {
        let head = words(from, 3).map_err(|e| format!("it ends early ({e})"))?;
        // the longest body: every other pixel changed
        if head[0] as usize > 2 * pixels + 2 {
            return Err(format!("a frame of {} words is too long", head[0]));
        }
        Ok(Packed {
            words: words(from, head[0] as usize).map_err(|e| format!("it ends early ({e})"))?,
            checksum: head[1],
            from_empty: head[2] == 1,
        })
    }

    /// How much memory the frame takes.
    pub fn bytes(&self) -> usize {
        self.words.len() * 4
    }

    /// Turns `frame`, the RGBA bytes of the frame before, into this frame. Fails when the result is not the frame that
    /// was packed.
    pub fn unpack(&self, frame: &mut [u8]) -> Result<(), String> {
        if self.from_empty {
            frame.fill(0);
        }
        let damaged = || "a frame is damaged".to_string();
        let mut rest = &self.words[..];
        let mut at = 0;
        while let [same, changed, body @ ..] = rest {
            at += *same as usize * 4;
            let changed = *changed as usize;
            let (pixels, next) = body.split_at_checked(changed).ok_or_else(damaged)?;
            let out = frame.get_mut(at..at + changed * 4).ok_or_else(damaged)?;
            for (to, p) in out.chunks_exact_mut(4).zip(pixels) {
                to.copy_from_slice(&p.to_le_bytes());
            }
            at += changed * 4;
            rest = next;
        }
        if at != frame.len() || !rest.is_empty() || checksum(frame) != self.checksum {
            return Err(damaged());
        }
        Ok(())
    }
}

/// FNV-1a over the words of a frame, as the GL player computes it.
fn checksum(frame: &[u8]) -> u32 {
    frame.chunks_exact(4).fold(0x811c_9dc5, |h, p| {
        (h ^ u32::from_le_bytes([p[0], p[1], p[2], p[3]])).wrapping_mul(0x0100_0193)
    })
}
