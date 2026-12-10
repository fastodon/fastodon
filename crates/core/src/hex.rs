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

pub fn push_percent_upper(output: &mut String, byte: u8) {
    output.reserve(3);
    output.push('%');
    output.push(UPPER[usize::from(byte >> 4)] as char);
    output.push(UPPER[usize::from(byte & 0x0f)] as char);
}
