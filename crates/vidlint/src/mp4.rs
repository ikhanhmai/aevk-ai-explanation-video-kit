//! Reading the order of the top-level boxes of an MP4 or MOV file.

use std::io::{Read, Seek, SeekFrom};

/// Boxes examined before giving up, so that a malformed file cannot keep
/// the scan busy.
const MAX_BOXES: usize = 100_000;

/// Reports whether the index box (`moov`) comes before the media data box
/// (`mdat`).
///
/// Returns `Some(true)` when `moov` is first, `Some(false)` when `mdat` is
/// first, and `None` when neither box is found before the data ends or
/// stops making sense. Only box headers are read; the scan seeks over the
/// contents.
pub fn moov_before_mdat<R: Read + Seek>(reader: &mut R) -> Option<bool> {
    let mut offset: u64 = 0;
    for _ in 0..MAX_BOXES {
        reader.seek(SeekFrom::Start(offset)).ok()?;
        let mut header = [0u8; 8];
        reader.read_exact(&mut header).ok()?;
        let size32 = u32::from_be_bytes([header[0], header[1], header[2], header[3]]);
        match &header[4..8] {
            b"moov" => return Some(true),
            b"mdat" => return Some(false),
            _ => {}
        }
        let size = match size32 {
            // The box runs to the end of the file: nothing can follow it.
            0 => return None,
            1 => {
                let mut large = [0u8; 8];
                reader.read_exact(&mut large).ok()?;
                let size = u64::from_be_bytes(large);
                if size < 16 {
                    return None;
                }
                size
            }
            n if n < 8 => return None,
            n => u64::from(n),
        };
        offset = offset.checked_add(size)?;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn boxed(kind: &[u8; 4], payload: usize) -> Vec<u8> {
        let mut out = ((payload + 8) as u32).to_be_bytes().to_vec();
        out.extend_from_slice(kind);
        out.extend(std::iter::repeat_n(0u8, payload));
        out
    }

    fn scan(bytes: Vec<u8>) -> Option<bool> {
        moov_before_mdat(&mut Cursor::new(bytes))
    }

    #[test]
    fn index_first_is_fast_start() {
        let file = [boxed(b"ftyp", 16), boxed(b"moov", 100), boxed(b"mdat", 500)].concat();
        assert_eq!(scan(file), Some(true));
    }

    #[test]
    fn media_first_is_not_fast_start() {
        let file = [
            boxed(b"ftyp", 16),
            boxed(b"free", 0),
            boxed(b"mdat", 500),
            boxed(b"moov", 100),
        ]
        .concat();
        assert_eq!(scan(file), Some(false));
    }

    #[test]
    fn sixty_four_bit_box_sizes_are_followed() {
        let mut wide = 1u32.to_be_bytes().to_vec();
        wide.extend_from_slice(b"free");
        wide.extend_from_slice(&(16u64 + 32).to_be_bytes());
        wide.extend(std::iter::repeat_n(0u8, 32));
        let file = [boxed(b"ftyp", 8), wide, boxed(b"moov", 4)].concat();
        assert_eq!(scan(file), Some(true));
    }

    #[test]
    fn truncated_and_malformed_data_gives_none() {
        assert_eq!(scan(Vec::new()), None);
        assert_eq!(scan(vec![0, 0, 0]), None);
        assert_eq!(scan(boxed(b"ftyp", 16)), None);
        // A box that claims to be smaller than its own header.
        let mut bad = 4u32.to_be_bytes().to_vec();
        bad.extend_from_slice(b"free");
        bad.extend(boxed(b"moov", 0));
        assert_eq!(scan(bad), None);
        // The same, laid out so that reading on from inside the bad box
        // would find a `moov` header.
        let mut trap = 4u32.to_be_bytes().to_vec();
        trap.extend_from_slice(&8u32.to_be_bytes());
        trap.extend_from_slice(b"moov");
        assert_eq!(scan(trap), None);
        // A box of size zero runs to the end of the file.
        let mut open = 0u32.to_be_bytes().to_vec();
        open.extend_from_slice(b"free");
        open.extend(boxed(b"moov", 0));
        assert_eq!(scan(open), None);
        // A box that points past the end of the data.
        let mut far = 4000u32.to_be_bytes().to_vec();
        far.extend_from_slice(b"free");
        assert_eq!(scan(far), None);
        // A 64-bit size that would overflow the offset.
        let mut huge = boxed(b"ftyp", 8);
        huge.extend_from_slice(&1u32.to_be_bytes());
        huge.extend_from_slice(b"free");
        huge.extend_from_slice(&u64::MAX.to_be_bytes());
        assert_eq!(scan(huge), None);
    }

    #[test]
    fn text_is_not_mistaken_for_boxes() {
        assert_eq!(
            scan(b"this is plain text, not a media file\n".to_vec()),
            None
        );
    }
}
