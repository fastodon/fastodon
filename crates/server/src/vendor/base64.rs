const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidBase64;

impl std::fmt::Display for InvalidBase64 {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("invalid base64")
    }
}

impl std::error::Error for InvalidBase64 {}

pub fn strict_encode64(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0];
        let b1 = chunk.get(1).copied();
        let b2 = chunk.get(2).copied();

        out.push(ALPHABET[(b0 >> 2) as usize] as char);
        out.push(ALPHABET[(((b0 & 0b11) << 4) | (b1.unwrap_or(0) >> 4)) as usize] as char);
        match (b1, b2) {
            (None, _) => {
                out.push('=');
                out.push('=');
            }
            (Some(b1), None) => {
                out.push(ALPHABET[((b1 & 0b1111) << 2) as usize] as char);
                out.push('=');
            }
            (Some(b1), Some(b2)) => {
                out.push(ALPHABET[(((b1 & 0b1111) << 2) | (b2 >> 6)) as usize] as char);
                out.push(ALPHABET[(b2 & 0b111111) as usize] as char);
            }
        }
    }
    out
}

fn decode_char(c: u8) -> Option<u8> {
    match c {
        b'A'..=b'Z' => Some(c - b'A'),
        b'a'..=b'z' => Some(c - b'a' + 26),
        b'0'..=b'9' => Some(c - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

fn decode_urlsafe_char(c: u8) -> Option<u8> {
    match c {
        b'-' => Some(62),
        b'_' => Some(63),
        _ => decode_char(c),
    }
}

pub fn decode64(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len().saturating_mul(3) / 4);
    let mut accumulator: u32 = 0;
    let mut bits = 0u32;
    for byte in s.bytes() {
        if byte == b'=' {
            break;
        }
        let Some(value) = decode_char(byte) else {
            continue;
        };
        accumulator = (accumulator << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((accumulator >> bits) as u8);
        }
    }
    out
}

pub fn strict_decode64(s: &str) -> Result<Vec<u8>, InvalidBase64> {
    decode_padded(s.as_bytes(), s.len(), false)
}

fn decode_padded(bytes: &[u8], width: usize, urlsafe: bool) -> Result<Vec<u8>, InvalidBase64> {
    if !width.is_multiple_of(4) || bytes.len() > width {
        return Err(InvalidBase64);
    }
    if width == 0 {
        return Ok(Vec::new());
    }

    let mut pad = 0usize;
    while pad < width && bytes.get(width - 1 - pad).copied().unwrap_or(b'=') == b'=' {
        pad += 1;
    }
    if pad > 2 {
        return Err(InvalidBase64);
    }
    let data_len = width - pad;
    if bytes[..data_len].contains(&b'=') {
        return Err(InvalidBase64);
    }

    let mut out = Vec::with_capacity(width / 4 * 3 - pad);
    let mut i = 0;
    while i < width {
        let quad = [
            bytes.get(i).copied().unwrap_or(b'='),
            bytes.get(i + 1).copied().unwrap_or(b'='),
            bytes.get(i + 2).copied().unwrap_or(b'='),
            bytes.get(i + 3).copied().unwrap_or(b'='),
        ];
        let this_pad = quad.iter().rev().take_while(|&&byte| byte == b'=').count();
        let mut vals = [0u8; 4];
        for (j, &c) in quad.iter().enumerate() {
            if c == b'=' {
                continue;
            }
            vals[j] = if urlsafe {
                decode_urlsafe_char(c)
            } else {
                decode_char(c)
            }
            .ok_or(InvalidBase64)?;
        }
        match this_pad {
            0 => {
                out.push((vals[0] << 2) | (vals[1] >> 4));
                out.push((vals[1] << 4) | (vals[2] >> 2));
                out.push((vals[2] << 6) | vals[3]);
            }
            1 => {
                if vals[2] & 0b11 != 0 {
                    return Err(InvalidBase64);
                }
                out.push((vals[0] << 2) | (vals[1] >> 4));
                out.push((vals[1] << 4) | (vals[2] >> 2));
            }
            2 => {
                if vals[1] & 0b1111 != 0 {
                    return Err(InvalidBase64);
                }
                out.push((vals[0] << 2) | (vals[1] >> 4));
            }
            _ => return Err(InvalidBase64),
        }
        i += 4;
    }
    Ok(out)
}

pub fn urlsafe_encode64(bytes: &[u8], padding: bool) -> String {
    let mut encoded = strict_encode64(bytes).into_bytes();
    for byte in &mut encoded {
        match byte {
            b'+' => *byte = b'-',
            b'/' => *byte = b'_',
            _ => {}
        }
    }
    if !padding {
        while encoded.last() == Some(&b'=') {
            encoded.pop();
        }
    }
    String::from_utf8(encoded).expect("URL-safe Base64 is UTF-8")
}

pub fn urlsafe_decode64(s: &str) -> Result<Vec<u8>, InvalidBase64> {
    let width = if s.ends_with('=') || s.len().is_multiple_of(4) {
        s.len()
    } else {
        (s.len() + 3) & !3
    };
    decode_padded(s.as_bytes(), width, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_matches_ruby() {
        assert_eq!(strict_encode64(b""), "");
        assert_eq!(strict_encode64(b"a"), "YQ==");
        assert_eq!(strict_encode64(b"ab"), "YWI=");
        assert_eq!(strict_encode64(b"abc"), "YWJj");
        assert_eq!(strict_encode64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn decode_boundaries_match_ruby() {
        let ok = |s: &str, len: usize| assert_eq!(strict_decode64(s).map(|v| v.len()), Ok(len));
        let err = |s: &str| assert_eq!(strict_decode64(s), Err(InvalidBase64));
        ok("", 0);
        ok("QQ==", 1);
        ok("QUJD", 3);
        ok("QUJDRA==", 4);
        ok("ABCD", 3);
        ok("+/+/", 3);
        ok("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=", 32);
        err("QQ=");
        err("QQ");
        err("QUJDRA=");
        err("QUJDRA");
        err("A===");
        err("AB==");
        err("ABC=");
        err("AB=C");
        err("A=BC");
        err("====");
        err("=");
        err("!!!!");
        err("Zm9==");
    }

    #[test]
    fn round_trips_a_sha256_length_digest() {
        let digest = [0u8; 32];
        let encoded = strict_encode64(&digest);
        assert_eq!(encoded.len(), 44);
        assert_eq!(strict_decode64(&encoded).map(|v| v.len()), Ok(32));

        let urlsafe = urlsafe_encode64(&[0xfb, 0xff], false);
        assert_eq!(urlsafe, "-_8");
        assert_eq!(urlsafe_decode64(&urlsafe), Ok(vec![0xfb, 0xff]));
    }
}
