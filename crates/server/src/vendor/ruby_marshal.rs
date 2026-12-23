use crate::vendor::ruby_json::Node;

pub const SIGNATURE: [u8; 2] = [0x04, 0x08];

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("marshal data too short")]
    Truncated,
    #[error("incompatible marshal file format")]
    Signature,
    #[error("dump format error for symbol")]
    Symbol,
    #[error("unsupported marshal type {0:?}")]
    Unsupported(char),
    #[error("marshal string is not valid UTF-8")]
    Encoding,
}

pub fn is_dumped(bytes: &[u8]) -> bool {
    bytes.starts_with(&SIGNATURE)
}

pub fn load(bytes: &[u8]) -> Result<Node, Error> {
    if bytes.len() < 2 {
        return Err(Error::Truncated);
    }
    if !is_dumped(bytes) {
        return Err(Error::Signature);
    }
    let mut reader = Reader {
        bytes,
        position: 2,
        symbols: Vec::new(),
    };
    reader.read()
}

/// `Marshal.dump` of an object of `class` whose `_dump` gave `data` (`TYPE_USERDEF`).
pub fn dump_user_defined(class: &str, data: &[u8]) -> Vec<u8> {
    let mut dumped = SIGNATURE.to_vec();
    dumped.extend(b"u:");
    write_length(&mut dumped, class.len());
    dumped.extend(class.as_bytes());
    write_length(&mut dumped, data.len());
    dumped.extend(data);
    dumped
}

/// The `data` of an object `dump_user_defined` dumped as `class`.
pub fn load_user_defined<'a>(bytes: &'a [u8], class: &str) -> Option<&'a [u8]> {
    if !is_dumped(bytes) {
        return None;
    }
    let mut reader = Reader {
        bytes,
        position: 2,
        symbols: Vec::new(),
    };
    if reader.byte().ok()? != b'u' || reader.symbol().ok()? != class {
        return None;
    }
    let length = reader.length().ok()?;
    let data = reader.slice(length).ok()?;
    (reader.position == bytes.len()).then_some(data)
}

/// `w_long`, for a length.
fn write_length(dumped: &mut Vec<u8>, length: usize) {
    match length {
        0 => dumped.push(0),
        1..=122 => dumped.push(length as u8 + 5),
        _ => {
            let bytes = (length as u64).to_le_bytes();
            let count = bytes.iter().rposition(|byte| *byte != 0).unwrap_or(0) + 1;
            dumped.push(count as u8);
            dumped.extend(&bytes[..count]);
        }
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    position: usize,
    symbols: Vec<String>,
}

impl<'a> Reader<'a> {
    fn byte(&mut self) -> Result<u8, Error> {
        let byte = *self.bytes.get(self.position).ok_or(Error::Truncated)?;
        self.position += 1;
        Ok(byte)
    }

    fn slice(&mut self, length: usize) -> Result<&'a [u8], Error> {
        let end = self.position.checked_add(length).ok_or(Error::Truncated)?;
        let slice = self.bytes.get(self.position..end).ok_or(Error::Truncated)?;
        self.position = end;
        Ok(slice)
    }

    fn long(&mut self) -> Result<i64, Error> {
        let first = self.byte()? as i8;
        match first {
            0 => Ok(0),
            1..=4 => {
                let count = first as usize;
                let mut value: i64 = 0;
                for index in 0..count {
                    value |= i64::from(self.byte()?) << (8 * index);
                }
                Ok(value)
            }
            -4..=-1 => {
                let count = (-first) as usize;
                let mut value: i64 = -1;
                for index in 0..count {
                    value &= !(0xff_i64 << (8 * index));
                    value |= i64::from(self.byte()?) << (8 * index);
                }
                Ok(value)
            }
            5..=127 => Ok(i64::from(first) - 5),
            _ => Ok(i64::from(first) + 5),
        }
    }

    fn length(&mut self) -> Result<usize, Error> {
        usize::try_from(self.long()?).map_err(|_| Error::Truncated)
    }

    fn symbol(&mut self) -> Result<String, Error> {
        match self.byte()? {
            b':' => {
                let length = self.length()?;
                let bytes = self.slice(length)?;
                let name = String::from_utf8(bytes.to_vec()).map_err(|_| Error::Symbol)?;
                self.symbols.push(name.clone());
                Ok(name)
            }
            b';' => {
                let index = self.length()?;
                self.symbols.get(index).cloned().ok_or(Error::Symbol)
            }
            other => Err(Error::Unsupported(other as char)),
        }
    }

    fn read(&mut self) -> Result<Node, Error> {
        let tag = self.byte()?;
        match tag {
            b'0' => Ok(Node::Null),
            b'T' => Ok(Node::Bool(true)),
            b'F' => Ok(Node::Bool(false)),
            b'i' => Ok(Node::Int(self.long()?.to_string())),
            b'"' => self.read_string(),
            b':' | b';' => {
                self.position -= 1;
                Ok(Node::Str(self.symbol()?))
            }
            b'I' => {
                let value = self.read()?;
                let count = self.length()?;
                for _ in 0..count {
                    self.symbol()?;
                    self.read()?;
                }
                Ok(value)
            }
            b'[' => {
                let count = self.length()?;
                let mut items = Vec::with_capacity(count.min(1024));
                for _ in 0..count {
                    items.push(self.read()?);
                }
                Ok(Node::Array(items))
            }
            b'{' => {
                let count = self.length()?;
                let mut entries = Vec::with_capacity(count.min(1024));
                for _ in 0..count {
                    let key = match self.read()? {
                        Node::Str(key) => key,
                        Node::Int(key) => key,
                        Node::Bool(key) => key.to_string(),
                        Node::Null => String::new(),
                        _ => return Err(Error::Unsupported('{')),
                    };
                    entries.push((key, self.read()?));
                }
                Ok(Node::Object(entries))
            }
            other => Err(Error::Unsupported(other as char)),
        }
    }

    fn read_string(&mut self) -> Result<Node, Error> {
        let length = self.length()?;
        let bytes = self.slice(length)?;
        String::from_utf8(bytes.to_vec())
            .map(Node::Str)
            .map_err(|_| Error::Encoding)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_a_string_with_its_encoding_ivar() {
        let dumped = b"\x04\x08I\"\x1blegacy marshal payload\x06:\x06ET";
        assert!(is_dumped(dumped));
        assert_eq!(
            load(dumped),
            Ok(Node::Str("legacy marshal payload".to_owned()))
        );
    }

    #[test]
    fn loads_a_bare_string_without_ivars() {
        assert_eq!(
            load(b"\x04\x08\"\x0bhello!"),
            Ok(Node::Str("hello!".to_owned()))
        );
    }

    #[test]
    fn loads_the_singletons_and_small_integers() {
        assert_eq!(load(b"\x04\x080"), Ok(Node::Null));
        assert_eq!(load(b"\x04\x08T"), Ok(Node::Bool(true)));
        assert_eq!(load(b"\x04\x08F"), Ok(Node::Bool(false)));
        assert_eq!(load(b"\x04\x08i\x00"), Ok(Node::Int("0".to_owned())));
        assert_eq!(load(b"\x04\x08i\x06"), Ok(Node::Int("1".to_owned())));
        assert_eq!(load(b"\x04\x08i\xfa"), Ok(Node::Int("-1".to_owned())));
        assert_eq!(load(b"\x04\x08i\x01\xc8"), Ok(Node::Int("200".to_owned())));
        assert_eq!(
            load(b"\x04\x08i\x02\x2c\x01"),
            Ok(Node::Int("300".to_owned()))
        );
        assert_eq!(load(b"\x04\x08i\xff\x38"), Ok(Node::Int("-200".to_owned())));
    }

    #[test]
    fn a_missing_or_wrong_signature_is_refused() {
        assert_eq!(load(b""), Err(Error::Truncated));
        assert_eq!(load(b"\x04"), Err(Error::Truncated));
        assert_eq!(load(b"\x04\x07\"\x06a"), Err(Error::Signature));
        assert!(!is_dumped(b"{\"a\":1}"));
    }

    #[test]
    fn an_object_type_outside_the_supported_subset_is_a_typed_error() {
        assert_eq!(load(b"\x04\x08c\x06A"), Err(Error::Unsupported('c')));
        assert_eq!(load(b"\x04\x08u\x06A"), Err(Error::Unsupported('u')));
    }

    #[test]
    fn a_user_defined_object_is_dumped_as_ruby_does() {
        // `Marshal.dump` of objects whose `_dump` returns a binary string: "{}", 300 bytes.
        assert_eq!(
            dump_user_defined("Fastodon::Cache::Entry", b"{}"),
            b"\x04\x08u:\x1bFastodon::Cache::Entry\x07{}"
        );
        let long = vec![b'a'; 300];
        let dumped = dump_user_defined("A", &long);
        assert_eq!(&dumped[..9], b"\x04\x08u:\x06A\x02\x2c\x01");
        assert_eq!(load_user_defined(&dumped, "A"), Some(long.as_slice()));
        assert_eq!(load_user_defined(&dumped, "B"), None);
        assert_eq!(load_user_defined(&dumped[..dumped.len() - 1], "A"), None);
    }

    #[test]
    fn a_truncated_payload_does_not_panic() {
        assert_eq!(load(b"\x04\x08\"\x7f"), Err(Error::Truncated));
        assert_eq!(load(b"\x04\x08I"), Err(Error::Truncated));
    }
}
