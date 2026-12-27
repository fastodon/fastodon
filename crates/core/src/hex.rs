pub const LOWER: &[u8; 16] = b"0123456789abcdef";
pub const UPPER: &[u8; 16] = b"0123456789ABCDEF";

fn push(output: &mut String, bytes: &[u8], digits: &[u8; 16]) {
    output.reserve(bytes.len().saturating_mul(2));
    for &byte in bytes {
        output.push(digits[usize::from(byte >> 4)] as char);
        output.push(digits[usize::from(byte & 0x0f)] as char);
    }
}

pub fn push_lower(output: &mut String, bytes: &[u8]) {
    push(output, bytes, LOWER);
}

pub fn lower(bytes: &[u8]) -> String {
    let mut output = String::with_capacity(bytes.len().saturating_mul(2));
    push_lower(&mut output, bytes);
    output
}

pub fn push_upper(output: &mut String, bytes: &[u8]) {
    push(output, bytes, UPPER);
}

pub fn upper(bytes: &[u8]) -> String {
    let mut output = String::with_capacity(bytes.len().saturating_mul(2));
    push_upper(&mut output, bytes);
    output
}

/// The value of one hex digit, either case.
pub fn digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// The bytes of an even-length hex string, or `None` if it is not one.
pub fn decode(input: &str) -> Option<Vec<u8>> {
    let (pairs, rest) = input.as_bytes().as_chunks::<2>();
    if !rest.is_empty() {
        return None;
    }
    pairs
        .iter()
        .map(|&[high, low]| Some(digit(high)? << 4 | digit(low)?))
        .collect()
}

/// `value` with every byte that `keep` rejects `%XX`-escaped.
pub fn percent_escape(value: &str, keep: impl Fn(u8) -> bool) -> String {
    escape(value, keep, false)
}

fn escape(value: &str, keep: impl Fn(u8) -> bool, plus_for_space: bool) -> String {
    let mut output = String::with_capacity(value.len());
    for byte in value.bytes() {
        if keep(byte) {
            output.push(char::from(byte));
        } else if plus_for_space && byte == b' ' {
            output.push('+');
        } else {
            push_percent_upper(&mut output, byte);
        }
    }
    output
}

fn unreserved(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~')
}

/// `ERB::Util.url_encode`: everything but unreserved characters is `%XX`-escaped.
pub fn url_encode(value: &str) -> String {
    escape(value, unreserved, false)
}

/// `CGI.escape`: `url_encode`, with spaces as `+`.
pub fn cgi_escape(value: &str) -> String {
    escape(value, unreserved, true)
}

/// `URI.encode_www_form_component`.
pub fn www_form_component(value: &str) -> String {
    escape(
        value,
        |byte| byte.is_ascii_alphanumeric() || matches!(byte, b'*' | b'-' | b'.' | b'_'),
        true,
    )
}

/// Whether every `%` in `value` starts a `%XX` escape.
pub fn valid_percent_escapes(value: &str) -> bool {
    let bytes = value.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            match bytes.get(index + 1..index + 3) {
                Some([high, low]) if high.is_ascii_hexdigit() && low.is_ascii_hexdigit() => {}
                _ => return false,
            }
            index += 3;
        } else {
            index += 1;
        }
    }
    true
}

pub fn push_percent_upper(output: &mut String, byte: u8) {
    output.reserve(3);
    output.push('%');
    output.push(UPPER[usize::from(byte >> 4)] as char);
    output.push(UPPER[usize::from(byte & 0x0f)] as char);
}
