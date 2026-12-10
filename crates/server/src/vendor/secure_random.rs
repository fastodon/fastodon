use openssl::rand::rand_bytes;

pub fn random_below(bound: i64) -> i64 {
    if bound <= 0 {
        return 0;
    }
    let mut buffer = [0_u8; 8];
    rand_bytes(&mut buffer).expect("CSPRNG failure");
    (u64::from_le_bytes(buffer) % bound as u64) as i64
}

pub fn uniform_below(n: u64) -> u64 {
    if n == 0 {
        return 0;
    }
    let zone = u64::MAX - (u64::MAX % n);
    loop {
        let mut buffer = [0_u8; 8];
        rand_bytes(&mut buffer).expect("openssl CSPRNG");
        let value = u64::from_le_bytes(buffer);
        if value < zone {
            return value % n;
        }
    }
}

pub fn hex(bytes: usize) -> String {
    let mut buffer = vec![0_u8; bytes.checked_mul(2).expect("hex length overflow")];
    rand_bytes(&mut buffer[..bytes]).expect("CSPRNG failure");
    for index in (0..bytes).rev() {
        let byte = buffer[index];
        buffer[index * 2] = crate::vendor::hex::LOWER[usize::from(byte >> 4)];
        buffer[index * 2 + 1] = crate::vendor::hex::LOWER[usize::from(byte & 0x0f)];
    }
    String::from_utf8(buffer).expect("hex is UTF-8")
}

pub fn base64(bytes: usize) -> String {
    let mut buffer = vec![0_u8; bytes];
    rand_bytes(&mut buffer).expect("CSPRNG failure");
    crate::vendor::base64::strict_encode64(&buffer)
}

pub fn urlsafe_base64(bytes: usize) -> String {
    let mut buffer = vec![0_u8; bytes];
    rand_bytes(&mut buffer).expect("CSPRNG failure");
    crate::vendor::base64::urlsafe_encode64(&buffer, false)
}

pub fn alphanumeric(length: usize) -> String {
    const ALPHABET: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
    let mut value = String::with_capacity(length);
    while value.len() < length {
        let mut bytes = [0_u8; 64];
        rand_bytes(&mut bytes).expect("CSPRNG failure");
        for byte in bytes {
            if byte < 248 {
                value.push(ALPHABET[usize::from(byte % 62)] as char);
                if value.len() == length {
                    break;
                }
            }
        }
    }
    value
}

pub fn uuid() -> String {
    let mut bytes = [0_u8; 16];
    rand_bytes(&mut bytes).expect("CSPRNG failure");
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;

    let mut output = String::with_capacity(36);
    crate::vendor::hex::push_lower(&mut output, &bytes[..4]);
    output.push('-');
    crate::vendor::hex::push_lower(&mut output, &bytes[4..6]);
    output.push('-');
    crate::vendor::hex::push_lower(&mut output, &bytes[6..8]);
    output.push('-');
    crate::vendor::hex::push_lower(&mut output, &bytes[8..10]);
    output.push('-');
    crate::vendor::hex::push_lower(&mut output, &bytes[10..]);
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_counts_bytes_not_characters() {
        assert_eq!(hex(12).len(), 24);
        assert!(hex(12)
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_uppercase()));
    }

    #[test]
    fn uuid_is_version_4_variant_1() {
        let value = uuid();
        assert_eq!(value.len(), 36);
        let parts: Vec<&str> = value.split('-').collect();
        assert_eq!(
            parts.iter().map(|p| p.len()).collect::<Vec<_>>(),
            vec![8, 4, 4, 4, 12]
        );
        assert_eq!(parts[2].chars().next(), Some('4'));
        assert!(matches!(
            parts[3].chars().next(),
            Some('8') | Some('9') | Some('a') | Some('b')
        ));
    }

    #[test]
    fn two_draws_differ() {
        assert_ne!(uuid(), uuid());
        assert_ne!(hex(16), hex(16));
    }
}
