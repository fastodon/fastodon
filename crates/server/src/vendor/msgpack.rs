//! The subset of the msgpack gem (`MessagePack.pack` / `MessagePack.unpack`) the port stores:
//! no extension types. Like the gem, `pack` writes each integer in its smallest format and a
//! binary (ASCII-8BIT) string as `bin`.

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Nil,
    Bool(bool),
    Int(i64),
    UInt(u64),
    Float(f64),
    Str(String),
    Bin(Vec<u8>),
    Array(Vec<Value>),
    Map(Vec<(Value, Value)>),
}

impl Value {
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Value::Int(value) => Some(*value),
            Value::UInt(value) => i64::try_from(*value).ok(),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[Value]> {
        match self {
            Value::Array(items) => Some(items),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("unexpected end of msgpack data")]
    Truncated,
    #[error("unsupported msgpack type 0x{0:02x}")]
    Unsupported(u8),
    #[error("invalid UTF-8 in a msgpack str")]
    InvalidUtf8,
    #[error("extra bytes after msgpack data")]
    ExtraBytes,
}

pub fn pack(value: &Value) -> Vec<u8> {
    let mut out = Vec::new();
    write(&mut out, value);
    out
}

fn write_uint(out: &mut Vec<u8>, value: u64) {
    if value < 0x80 {
        out.push(value as u8);
    } else if let Ok(value) = u8::try_from(value) {
        out.extend([0xcc, value]);
    } else if let Ok(value) = u16::try_from(value) {
        out.push(0xcd);
        out.extend(value.to_be_bytes());
    } else if let Ok(value) = u32::try_from(value) {
        out.push(0xce);
        out.extend(value.to_be_bytes());
    } else {
        out.push(0xcf);
        out.extend(value.to_be_bytes());
    }
}

fn write_int(out: &mut Vec<u8>, value: i64) {
    if let Ok(value) = u64::try_from(value) {
        return write_uint(out, value);
    }
    if value >= -32 {
        out.push(value as u8);
    } else if let Ok(value) = i8::try_from(value) {
        out.extend([0xd0, value as u8]);
    } else if let Ok(value) = i16::try_from(value) {
        out.push(0xd1);
        out.extend(value.to_be_bytes());
    } else if let Ok(value) = i32::try_from(value) {
        out.push(0xd2);
        out.extend(value.to_be_bytes());
    } else {
        out.push(0xd3);
        out.extend(value.to_be_bytes());
    }
}

/// A length header: the fix form when `fix_limit` allows it, then the 8 (when `tag8` exists),
/// 16 and 32-bit forms.
fn write_length(out: &mut Vec<u8>, length: usize, fix: Option<(u8, usize)>, tags: [Option<u8>; 3]) {
    if let Some((base, limit)) = fix {
        if length < limit {
            out.push(base | length as u8);
            return;
        }
    }
    match (tags[0], u8::try_from(length), u16::try_from(length)) {
        (Some(tag), Ok(length), _) => out.extend([tag, length]),
        (_, _, Ok(length)) => {
            out.push(tags[1].expect("16-bit form"));
            out.extend(length.to_be_bytes());
        }
        _ => {
            out.push(tags[2].expect("32-bit form"));
            out.extend((length as u32).to_be_bytes());
        }
    }
}

fn write(out: &mut Vec<u8>, value: &Value) {
    match value {
        Value::Nil => out.push(0xc0),
        Value::Bool(false) => out.push(0xc2),
        Value::Bool(true) => out.push(0xc3),
        Value::Int(value) => write_int(out, *value),
        Value::UInt(value) => write_uint(out, *value),
        Value::Float(value) => {
            out.push(0xcb);
            out.extend(value.to_be_bytes());
        }
        Value::Str(text) => {
            write_length(
                out,
                text.len(),
                Some((0xa0, 32)),
                [Some(0xd9), Some(0xda), Some(0xdb)],
            );
            out.extend(text.as_bytes());
        }
        Value::Bin(bytes) => {
            write_length(out, bytes.len(), None, [Some(0xc4), Some(0xc5), Some(0xc6)]);
            out.extend(bytes);
        }
        Value::Array(items) => {
            write_length(
                out,
                items.len(),
                Some((0x90, 16)),
                [None, Some(0xdc), Some(0xdd)],
            );
            for item in items {
                write(out, item);
            }
        }
        Value::Map(entries) => {
            write_length(
                out,
                entries.len(),
                Some((0x80, 16)),
                [None, Some(0xde), Some(0xdf)],
            );
            for (key, value) in entries {
                write(out, key);
                write(out, value);
            }
        }
    }
}

pub fn unpack(bytes: &[u8]) -> Result<Value, Error> {
    let mut reader = Reader { bytes, position: 0 };
    let value = reader.value()?;
    if reader.position != bytes.len() {
        return Err(Error::ExtraBytes);
    }
    Ok(value)
}

struct Reader<'a> {
    bytes: &'a [u8],
    position: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, length: usize) -> Result<&'a [u8], Error> {
        let end = self.position.checked_add(length).ok_or(Error::Truncated)?;
        let slice = self.bytes.get(self.position..end).ok_or(Error::Truncated)?;
        self.position = end;
        Ok(slice)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], Error> {
        Ok(self.take(N)?.try_into().expect("N bytes"))
    }

    fn length(&mut self, size: usize) -> Result<usize, Error> {
        Ok(match size {
            1 => usize::from(self.array::<1>()?[0]),
            2 => usize::from(u16::from_be_bytes(self.array()?)),
            _ => u32::from_be_bytes(self.array()?) as usize,
        })
    }

    fn items(&mut self, count: usize) -> Result<Vec<Value>, Error> {
        (0..count).map(|_| self.value()).collect()
    }

    fn entries(&mut self, count: usize) -> Result<Vec<(Value, Value)>, Error> {
        (0..count)
            .map(|_| Ok((self.value()?, self.value()?)))
            .collect()
    }

    fn str(&mut self, length: usize) -> Result<Value, Error> {
        let bytes = self.take(length)?;
        String::from_utf8(bytes.to_vec())
            .map(Value::Str)
            .map_err(|_| Error::InvalidUtf8)
    }

    fn value(&mut self) -> Result<Value, Error> {
        let tag = self.array::<1>()?[0];
        Ok(match tag {
            0x00..=0x7f => Value::UInt(u64::from(tag)),
            0x80..=0x8f => {
                let entries = self.entries(usize::from(tag & 0x0f))?;
                Value::Map(entries)
            }
            0x90..=0x9f => Value::Array(self.items(usize::from(tag & 0x0f))?),
            0xa0..=0xbf => self.str(usize::from(tag & 0x1f))?,
            0xc0 => Value::Nil,
            0xc2 => Value::Bool(false),
            0xc3 => Value::Bool(true),
            0xc4..=0xc6 => {
                let length = self.length(1 << (tag - 0xc4))?;
                Value::Bin(self.take(length)?.to_vec())
            }
            0xca => Value::Float(f64::from(f32::from_be_bytes(self.array()?))),
            0xcb => Value::Float(f64::from_be_bytes(self.array()?)),
            0xcc => Value::UInt(u64::from(self.array::<1>()?[0])),
            0xcd => Value::UInt(u64::from(u16::from_be_bytes(self.array()?))),
            0xce => Value::UInt(u64::from(u32::from_be_bytes(self.array()?))),
            0xcf => Value::UInt(u64::from_be_bytes(self.array()?)),
            0xd0 => Value::Int(i64::from(i8::from_be_bytes(self.array()?))),
            0xd1 => Value::Int(i64::from(i16::from_be_bytes(self.array()?))),
            0xd2 => Value::Int(i64::from(i32::from_be_bytes(self.array()?))),
            0xd3 => Value::Int(i64::from_be_bytes(self.array()?)),
            0xd9..=0xdb => {
                let length = self.length(1 << (tag - 0xd9))?;
                self.str(length)?
            }
            0xdc | 0xdd => {
                let count = self.length(if tag == 0xdc { 2 } else { 4 })?;
                Value::Array(self.items(count)?)
            }
            0xde | 0xdf => {
                let count = self.length(if tag == 0xde { 2 } else { 4 })?;
                Value::Map(self.entries(count)?)
            }
            0xe0..=0xff => Value::Int(i64::from(tag as i8)),
            other => return Err(Error::Unsupported(other)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integers_take_their_smallest_format() {
        assert_eq!(pack(&Value::Int(5)), [0x05]);
        assert_eq!(pack(&Value::Int(200)), [0xcc, 200]);
        assert_eq!(pack(&Value::Int(959)), [0xcd, 0x03, 0xbf]);
        assert_eq!(pack(&Value::Int(-1)), [0xff]);
        assert_eq!(pack(&Value::Int(-33)), [0xd0, 0xdf]);
    }

    #[test]
    fn binary_strings_pack_as_bin_and_round_trip() {
        let value = Value::Array(vec![
            Value::Array(vec![
                Value::Int(959),
                Value::Int(14),
                Value::Bin(vec![0; 300]),
            ]),
            Value::Str("salt".to_owned()),
        ]);
        let packed = pack(&value);
        assert_eq!(&packed[..5], [0x92, 0x93, 0xcd, 0x03, 0xbf]);
        assert_eq!(&packed[6..9], [0xc5, 0x01, 0x2c]);
        let unpacked = unpack(&packed).unwrap();
        assert_eq!(
            unpacked.as_array().unwrap()[0].as_array().unwrap()[0].as_i64(),
            Some(959)
        );
        assert_eq!(unpack(&[0x92, 0x01]), Err(Error::Truncated));
    }
}
