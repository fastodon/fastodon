#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Jpeg,
    Png,
    Gif,
    Webp,
    Heic,
    Heif,
    Avif,
}

struct Cursor<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    fn read(&mut self, len: usize) -> Option<&'a [u8]> {
        let slice = self.bytes.get(self.pos..self.pos + len)?;
        self.pos += len;
        Some(slice)
    }

    fn skip(&mut self, len: usize) -> Option<()> {
        self.pos = self
            .pos
            .checked_add(len)
            .filter(|pos| *pos <= self.bytes.len())?;
        Some(())
    }

    fn u8(&mut self) -> Option<u8> {
        self.read(1).map(|slice| slice[0])
    }

    fn be16(&mut self) -> Option<u16> {
        self.read(2).map(|s| u16::from_be_bytes([s[0], s[1]]))
    }

    fn be32(&mut self) -> Option<u32> {
        self.read(4)
            .map(|s| u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
    }

    fn be64(&mut self) -> Option<u64> {
        self.read(8)
            .map(|s| u64::from_be_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]]))
    }
}

pub fn kind(bytes: &[u8]) -> Option<Kind> {
    let head = bytes.get(..2)?;
    match head {
        b"GI" => Some(Kind::Gif),
        [0xff, 0xd8] => Some(Kind::Jpeg),
        [0x89, b'P'] => Some(Kind::Png),
        b"RI" => (bytes.get(8..12)? == b"WEBP").then_some(Kind::Webp),
        [0, 0] => match bytes.get(4..12)? {
            b"ftypavif" | b"ftypavis" => Some(Kind::Avif),
            b"ftypheic" => Some(Kind::Heic),
            b"ftypmif1" => Some(Kind::Heif),
            _ => None,
        },
        _ => None,
    }
}

pub fn size(bytes: &[u8]) -> Option<(u32, u32)> {
    match kind(bytes)? {
        Kind::Png => png(bytes),
        Kind::Gif => gif(bytes),
        Kind::Jpeg => jpeg(bytes),
        Kind::Webp => webp(bytes),
        Kind::Heic | Kind::Heif | Kind::Avif => iso_bmff(bytes),
    }
}

fn png(bytes: &[u8]) -> Option<(u32, u32)> {
    let head = bytes.get(16..24)?;
    Some((
        u32::from_be_bytes([head[0], head[1], head[2], head[3]]),
        u32::from_be_bytes([head[4], head[5], head[6], head[7]]),
    ))
}

fn gif(bytes: &[u8]) -> Option<(u32, u32)> {
    let head = bytes.get(6..10)?;
    Some((
        u32::from(u16::from_le_bytes([head[0], head[1]])),
        u32::from(u16::from_le_bytes([head[2], head[3]])),
    ))
}

fn jpeg(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut cursor = Cursor::new(bytes);
    let mut orientation: Option<u16> = None;
    cursor.skip(2)?;
    let mut state = State::Started;

    loop {
        state = match state {
            State::Started => {
                if cursor.u8()? == 0xFF {
                    State::Sof
                } else {
                    State::Started
                }
            }
            State::Sof => match cursor.u8()? {
                0xe1 => {
                    let len = usize::from(cursor.be16()?).checked_sub(2)?;
                    let data = cursor.read(len)?;
                    if data.get(..4) == Some(b"Exif") && orientation.is_none() {
                        orientation = exif_orientation(data.get(6..)?);
                    }
                    State::Started
                }
                0xe0..=0xef => State::SkipFrame,
                0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF => State::ReadSize,
                0xFF => State::Sof,
                _ => State::SkipFrame,
            },
            State::SkipFrame => {
                let len = usize::from(cursor.be16()?).checked_sub(2)?;
                cursor.skip(len)?;
                State::Started
            }
            State::ReadSize => {
                cursor.skip(3)?;
                let height = u32::from(cursor.be16()?);
                let width = u32::from(cursor.be16()?);
                return Some(if orientation.is_some_and(|value| value >= 5) {
                    (height, width)
                } else {
                    (width, height)
                });
            }
        };
    }
}

enum State {
    Started,
    Sof,
    SkipFrame,
    ReadSize,
}

fn exif_orientation(bytes: &[u8]) -> Option<u16> {
    let big_endian = match bytes.get(..2)? {
        b"II" => false,
        b"MM" => true,
        _ => return None,
    };
    let short = |slice: &[u8]| {
        let pair = [slice[0], slice[1]];
        if big_endian {
            u16::from_be_bytes(pair)
        } else {
            u16::from_le_bytes(pair)
        }
    };
    let long = |slice: &[u8]| {
        let quad = [slice[0], slice[1], slice[2], slice[3]];
        if big_endian {
            u32::from_be_bytes(quad)
        } else {
            u32::from_le_bytes(quad)
        }
    };

    let offset = long(bytes.get(4..8)?) as usize;
    let mut pos = offset;
    let tag_count = short(bytes.get(pos..pos + 2)?);
    pos += 2;
    for _ in 0..tag_count {
        let tag = short(bytes.get(pos..pos + 2)?);
        let data_type = short(bytes.get(pos + 2..pos + 4)?);
        let data = if data_type == 4 {
            long(bytes.get(pos + 8..pos + 12)?) as u16
        } else {
            short(bytes.get(pos + 8..pos + 10)?)
        };
        if tag == 0x0112 {
            return Some(data);
        }
        pos += 12;
    }
    None
}

fn webp(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut cursor = Cursor::new(bytes);
    let header = cursor.read(16)?;
    let vp8 = &header[12..16];
    cursor.skip(4)?;
    match vp8 {
        b"VP8 " => {
            let frame = cursor.read(10)?;
            let width = u16::from_le_bytes([frame[6], frame[7]]);
            let height = u16::from_le_bytes([frame[8], frame[9]]);
            Some((u32::from(width & 0x3fff), u32::from(height & 0x3fff)))
        }
        b"VP8L" => {
            cursor.skip(1)?;
            let quad = cursor.read(4)?;
            let (b1, b2, b3, b4) = (
                u32::from(quad[0]),
                u32::from(quad[1]),
                u32::from(quad[2]),
                u32::from(quad[3]),
            );
            Some((
                1 + (((b2 & 0x3f) << 8) | b1),
                1 + (((b4 & 0xF) << 10) | (b3 << 2) | ((b2 & 0xC0) >> 6)),
            ))
        }
        b"VP8X" => {
            cursor.skip(4)?;
            let dims = cursor.read(6)?;
            let width =
                1 + u32::from(dims[0]) + (u32::from(dims[1]) << 8) + (u32::from(dims[2]) << 16);
            let height =
                1 + u32::from(dims[3]) + (u32::from(dims[4]) << 8) + (u32::from(dims[5]) << 16);
            Some((width, height))
        }
        _ => None,
    }
}

#[derive(Default)]
struct IsoBmff {
    rotation: u32,
    primary_box: Option<u16>,
    ipma_boxes: Vec<(u16, i64)>,
    ispe_boxes: Vec<(i64, (u32, u32))>,
    final_size: Option<(u32, u32)>,
    finished: bool,
}

fn iso_bmff(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut cursor = Cursor::new(bytes);
    let mut state = IsoBmff::default();
    read_boxes(&mut cursor, &mut state, None);
    let (width, height) = state.final_size?;
    Some(if matches!(state.rotation, 90 | 270) {
        (height, width)
    } else {
        (width, height)
    })
}

fn read_boxes(cursor: &mut Cursor<'_>, state: &mut IsoBmff, max_read_bytes: Option<usize>) {
    let end_pos = max_read_bytes.map(|max| cursor.pos + max);
    let mut index: i64 = 0;

    loop {
        if state.finished {
            return;
        }
        if end_pos.is_some_and(|end| cursor.pos >= end) {
            return;
        }
        let Some((box_type, box_size)) = read_box_header(cursor) else {
            return;
        };
        match box_type.as_slice() {
            b"meta" => {
                if box_size < 4 {
                    state.finished = true;
                    return;
                }
                if cursor.read(4).is_none() {
                    return;
                }
                read_boxes(cursor, state, Some(box_size - 4));
                if state.primary_box.is_none() {
                    state.finished = true;
                    return;
                }
                let primary = state.primary_box;
                let indices: Vec<i64> = state
                    .ipma_boxes
                    .iter()
                    .filter(|(id, _)| Some(*id) == primary)
                    .map(|(_, property_index)| *property_index)
                    .collect();
                if let Some((_, size)) = state
                    .ispe_boxes
                    .iter()
                    .find(|(box_index, _)| indices.contains(box_index))
                {
                    state.final_size = Some(*size);
                }
                state.finished = true;
                return;
            }
            b"pitm" => {
                let Some(data) = cursor.read(box_size) else {
                    return;
                };
                if let Some(slice) = data.get(4..6) {
                    state.primary_box = Some(u16::from_be_bytes([slice[0], slice[1]]));
                }
            }
            b"ipma" => {
                if cursor.read(3).is_none() {
                    return;
                }
                let Some(flags3) = cursor.u8() else { return };
                let Some(entries_count) = cursor.be32() else {
                    return;
                };
                for _ in 0..entries_count {
                    let Some(id) = cursor.be16() else { return };
                    let Some(essen_count) = cursor.u8() else {
                        return;
                    };
                    for _ in 0..essen_count {
                        let Some(first) = cursor.u8() else { return };
                        let mut property_index = i64::from(first & 0x7F);
                        if flags3 & 1 == 1 {
                            let Some(second) = cursor.u8() else { return };
                            property_index = (property_index << 7) + i64::from(second);
                        }
                        state.ipma_boxes.push((id, property_index - 1));
                    }
                }
            }
            b"hdlr" => {
                if box_size < 12 {
                    state.finished = true;
                    return;
                }
                let Some(data) = cursor.read(box_size) else {
                    return;
                };
                if data.get(8..12) != Some(b"pict") {
                    state.finished = true;
                    return;
                }
            }
            b"iprp" | b"ipco" => read_boxes(cursor, state, Some(box_size)),
            b"irot" => {
                let Some(value) = cursor.u8() else { return };
                state.rotation = u32::from(value & 0x3) * 90;
            }
            b"ispe" => {
                if box_size < 12 {
                    state.finished = true;
                    return;
                }
                let Some(data) = cursor.read(box_size) else {
                    return;
                };
                let Some(slice) = data.get(4..12) else { return };
                let width = u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]);
                let height = u32::from_be_bytes([slice[4], slice[5], slice[6], slice[7]]);
                state.ispe_boxes.push((index, (width, height)));
            }
            _ => {
                if cursor.skip(box_size).is_none() {
                    return;
                }
            }
        }
        index += 1;
    }
}

fn read_box_header(cursor: &mut Cursor<'_>) -> Option<(Vec<u8>, usize)> {
    let size = cursor.be32()?;
    let box_type = cursor.read(4)?.to_vec();
    let size = if size == 1 {
        cursor.be64()?.checked_sub(8)?
    } else {
        u64::from(size)
    };
    Some((box_type, usize::try_from(size.checked_sub(8)?).ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_and_gif_headers_are_read_from_their_fixed_offsets() {
        let mut png = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
        png.extend_from_slice(&[0, 0, 0, 13]);
        png.extend_from_slice(b"IHDR");
        png.extend_from_slice(&640u32.to_be_bytes());
        png.extend_from_slice(&480u32.to_be_bytes());
        assert_eq!(kind(&png), Some(Kind::Png));
        assert_eq!(size(&png), Some((640, 480)));

        let mut gif = b"GIF89a".to_vec();
        gif.extend_from_slice(&300u16.to_le_bytes());
        gif.extend_from_slice(&200u16.to_le_bytes());
        assert_eq!(kind(&gif), Some(Kind::Gif));
        assert_eq!(size(&gif), Some((300, 200)));
    }

    #[test]
    fn an_unknown_container_has_no_size() {
        assert_eq!(kind(b"not an image at all"), None);
        assert_eq!(size(b"not an image at all"), None);
        assert_eq!(size(&[]), None);
        assert_eq!(size(&[0x89]), None);
    }

    #[test]
    fn a_truncated_png_does_not_panic() {
        let png = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0];
        assert_eq!(size(&png), None);
    }
}
