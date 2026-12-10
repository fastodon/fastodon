use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

pub const GIF_HEADERS: [&[u8; 6]; 2] = [b"GIF87a", b"GIF89a"];

pub const EXTENSION_LABELS: [u8; 3] = [0xf9, 0x01, 0xff];

pub fn is_animated(path: &Path) -> bool {
    std::fs::File::open(path)
        .ok()
        .and_then(|mut file| frame_count(&mut file, 2).ok())
        .is_some_and(|frames| frames > 1)
}

fn byte<R: Read>(source: &mut R) -> Result<u8, ()> {
    let mut buffer = [0u8; 1];
    source.read_exact(&mut buffer).map_err(|_| ())?;
    Ok(buffer[0])
}

fn frame_count<R: Read + Seek>(source: &mut R, max_frames: u32) -> Result<u32, ()> {
    let mut header = [0u8; 6];
    source.read_exact(&mut header).map_err(|_| ())?;
    if !GIF_HEADERS.contains(&&header) {
        return Err(());
    }

    source.seek(SeekFrom::Current(4)).map_err(|_| ())?;
    let packed = byte(source)?;
    source.seek(SeekFrom::Current(2)).map_err(|_| ())?;
    if packed & 0x80 != 0 {
        let size = 3i64 * (1i64 << ((packed & 0x07) + 1));
        source.seek(SeekFrom::Current(size)).map_err(|_| ())?;
    }

    let mut frames = 0;
    while frames < max_frames {
        let separator = match byte(source) {
            Ok(separator) => separator,
            Err(()) => return Err(()),
        };
        match separator {
            b',' => {
                frames += 1;
                source.seek(SeekFrom::Current(8)).map_err(|_| ())?;
                let packed = byte(source)?;
                if packed & 0x80 != 0 {
                    let size = 3i64 * (1i64 << ((packed & 0x07) + 1));
                    source.seek(SeekFrom::Current(size)).map_err(|_| ())?;
                }
                if byte(source)? < 2 {
                    return Err(());
                }
                skip_sub_blocks(source)?;
            }
            b'!' => skip_extension_block(source)?,
            b';' => break,
            _ => return Err(()),
        }
    }

    Ok(frames)
}

fn skip_extension_block<R: Read + Seek>(source: &mut R) -> Result<(), ()> {
    let label = byte(source)?;
    if EXTENSION_LABELS.contains(&label) {
        let size = byte(source)?;
        source
            .seek(SeekFrom::Current(i64::from(size)))
            .map_err(|_| ())?;
    }
    skip_sub_blocks(source)
}

fn skip_sub_blocks<R: Read + Seek>(source: &mut R) -> Result<(), ()> {
    loop {
        let size = byte(source)?;
        if size == 0 {
            return Ok(());
        }
        source
            .seek(SeekFrom::Current(i64::from(size)))
            .map_err(|_| ())?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn single_frame_gif() -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"GIF89a");
        bytes.extend_from_slice(&[1, 0, 1, 0]);
        bytes.push(0x80);
        bytes.extend_from_slice(&[0, 0]);
        bytes.extend_from_slice(&[0, 0, 0, 255, 255, 255]);
        bytes.push(b',');
        bytes.extend_from_slice(&[0, 0, 0, 0, 1, 0, 1, 0]);
        bytes.push(0x00);
        bytes.push(2);
        bytes.extend_from_slice(&[2, 0x44, 0x01, 0]);
        bytes.push(b';');
        bytes
    }

    fn two_frame_gif() -> Vec<u8> {
        let mut bytes = single_frame_gif();
        bytes.pop();
        bytes.push(b',');
        bytes.extend_from_slice(&[0, 0, 0, 0, 1, 0, 1, 0]);
        bytes.push(0x00);
        bytes.push(2);
        bytes.extend_from_slice(&[2, 0x44, 0x01, 0]);
        bytes.push(b';');
        bytes
    }

    #[test]
    fn a_single_frame_gif_is_not_animated() {
        assert_eq!(frame_count(&mut Cursor::new(single_frame_gif()), 2), Ok(1));
    }

    #[test]
    fn a_two_frame_gif_is_animated() {
        assert_eq!(frame_count(&mut Cursor::new(two_frame_gif()), 2), Ok(2));
    }

    #[test]
    fn a_non_gif_is_rejected_and_reads_as_not_animated() {
        assert_eq!(
            frame_count(&mut Cursor::new(b"\x89PNG\r\n".to_vec()), 2),
            Err(())
        );
    }
}
