//! Screenshots: which PNGs are accepted.

use std::io::Cursor;

/// The largest screenshot, bytes.
pub const PICTURE_MAX: usize = 256 * 1024;
const SIZE: (u32, u32) = (320, 240);
/// What the decoder may allocate. A picture of this size has at most 8 bytes for each pixel.
const DECODER_MAX: usize = 4 * 1024 * 1024;
/// The last chunk of every PNG.
const END: &[u8] = b"\0\0\0\0IEND\xae\x42\x60\x82";

/// Checks that `bytes` are a whole PNG of 320 x 240 pixels and nothing more.
///
/// # Errors
///
/// What is wrong, in words.
pub fn check(bytes: &[u8]) -> Result<(), String> {
    if bytes.len() > PICTURE_MAX {
        return Err(format!("is larger than {PICTURE_MAX} bytes"));
    }
    let broken = |e: png::DecodingError| format!("is not a PNG: {e}");
    let limits = png::Limits { bytes: DECODER_MAX };
    let mut reader = png::Decoder::new_with_limits(Cursor::new(bytes), limits)
        .read_info()
        .map_err(broken)?;
    if reader.info().size() != SIZE || reader.info().is_animated() {
        return Err("is not one picture of 320 x 240 pixels".into());
    }
    let mut pixels = vec![0; reader.output_buffer_size()];
    reader.next_frame(&mut pixels).map_err(broken)?;
    reader.finish().map_err(broken)?;
    if !bytes.ends_with(END) || end(bytes) != Some(bytes.len()) {
        return Err("has something behind its end".into());
    }
    Ok(())
}

/// Where the last chunk of a PNG ends; `None` when there is none, or it has data. Each chunk has the length of its data, a name, the data and a
/// checksum; the text of the last one can also be inside the data of another.
fn end(png: &[u8]) -> Option<usize> {
    let mut at: usize = 8;
    loop {
        let head = png.get(at..at.checked_add(8)?)?;
        let (size, name) = head.split_first_chunk::<4>()?;
        let size = usize::try_from(u32::from_be_bytes(*size)).ok()?;
        at = at.checked_add(12)?.checked_add(size)?;
        if name == b"IEND" {
            return (size == 0).then_some(at);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(w: u32, h: u32) -> Vec<u8> {
        let mut out = Vec::new();
        let mut enc = png::Encoder::new(&mut out, w, h);
        enc.set_color(png::ColorType::Rgb);
        let mut wr = enc.write_header().unwrap();
        wr.write_image_data(&vec![7; (w * h * 3) as usize]).unwrap();
        wr.finish().unwrap();
        out
    }

    #[test]
    fn only_whole_pictures_of_the_right_size() {
        let good = png(320, 240);
        assert_eq!(check(&good), Ok(()));
        assert!(check(&png(240, 320)).is_err());
        assert!(check(&good[..good.len() - 20]).is_err());
        assert!(check(&good[..good.len() - 1]).is_err());
        assert!(check(&[&good[..], b"x"].concat()).is_err());
        assert!(check(&[&good[..], &good[..]].concat()).is_err());
        // The bytes of the last chunk may be in the data of another one.
        let mut out = Vec::new();
        let enc = png::Encoder::new(&mut out, 320, 240);
        let mut wr = enc.write_header().unwrap();
        wr.write_chunk(png::chunk::ChunkType(*b"ruSt"), END)
            .unwrap();
        wr.write_image_data(&[7; 320 * 240]).unwrap();
        wr.finish().unwrap();
        assert_eq!(check(&out), Ok(()));
        assert!(check(&[&out[..], END].concat()).is_err());
        // A last chunk with data, which here looks like a last chunk.
        let body = &good[..good.len() - END.len()];
        let odd = [body, &[0, 0, 0, 8][..], b"IEND", END].concat();
        assert!(check(&odd).is_err());
        // Data can be chosen so that the checksum fits, so this does not rely on it.
        assert_eq!(end(&odd), None);
        assert_eq!(end(&good), Some(good.len()));
        assert!(check(b"").is_err());
        assert!(check(&vec![0; PICTURE_MAX + 1]).is_err());
        let mut bad = good.clone();
        bad[60] ^= 1;
        assert!(check(&bad).is_err());
        // A huge size in the header costs nothing.
        assert!(
            check(&{
                let mut out = Vec::new();
                png::Encoder::new(&mut out, 1 << 30, 1 << 30)
                    .write_header()
                    .unwrap();
                out
            })
            .is_err()
        );
    }
}
