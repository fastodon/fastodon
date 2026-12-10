//! Port of the simpleidn gem's `SimpleIDN.to_unicode` (non-transitional), which `uts58` applies
//! to every host it finds. The UTS #46 mapping is generated from the gem
//! (the gen_uts58_data.rb fixture generator).
//!
//! The Punycode decoder keeps the gem's arithmetic, including its quirks: Ruby integers are
//! signed and divide with floor semantics, so a stray ASCII byte below `0` decodes to a negative
//! digit rather than being refused.

use unicode_normalization::UnicodeNormalization;

use super::uts58_data::UTS46_MAPPING;

const ACE_PREFIX: &str = "xn--";
const ASCII_MAX: i64 = 0x7F;
const LABEL_SEPARATORS: [char; 4] = ['.', '\u{FF0E}', '\u{3002}', '\u{FF61}'];

const INITIAL_N: i64 = 0x80;
const INITIAL_BIAS: i64 = 72;
const DELIMITER: i64 = 0x2D;
const BASE: i64 = 36;
const DAMP: i64 = 700;
const TMIN: i64 = 1;
const TMAX: i64 = 26;
const SKEW: i64 = 38;
const MAXINT: i64 = 0x7FFF_FFFF;

/// Every way `SimpleIDN.to_unicode` can raise: the gem's own `ConversionError`, plus the
/// `RangeError` and `ZeroDivisionError` its decoder lets escape on hostile input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConversionError {
    Conversion(&'static str),
    Range(i64),
    ZeroDivision,
}

fn mapping(codepoint: u32) -> Option<&'static [u32]> {
    UTS46_MAPPING
        .binary_search_by_key(&codepoint, |(from, _)| *from)
        .ok()
        .map(|index| UTS46_MAPPING[index].1)
}

/// `SimpleIDN.uts46map(str, false)`: per-codepoint UTS #46 mapping, then NFC.
pub fn uts46map(input: &str) -> String {
    let mut mapped = String::with_capacity(input.len());
    for character in input.chars() {
        match mapping(character as u32) {
            Some(replacement) => {
                mapped.extend(replacement.iter().filter_map(|&cp| char::from_u32(cp)))
            }
            None => mapped.push(character),
        }
    }
    mapped.nfc().collect()
}

/// `SimpleIDN.to_unicode(domain)`.
pub fn to_unicode(domain: &str) -> Result<String, ConversionError> {
    let mapped = uts46map(domain);
    let mut out: Vec<String> = Vec::new();
    let mut content = false;

    if !mapped.is_empty() {
        for label in mapped.split(LABEL_SEPARATORS) {
            if label.is_empty() && !content {
                continue;
            }
            content = true;

            match label.strip_prefix(ACE_PREFIX) {
                Some(encoded) => {
                    let decoded = decode(encoded)?;
                    if decoded.chars().all(|c| (c as i64) <= ASCII_MAX) {
                        return Err(ConversionError::Conversion(
                            "Punycode label must decode to non-ASCII text",
                        ));
                    }
                    out.push(decoded);
                }
                None => out.push(label.to_owned()),
            }
        }
    }

    if out.is_empty() && !mapped.is_empty() {
        return Ok(".".to_owned());
    }
    Ok(out.join("."))
}

fn floor_div(a: i64, b: i64) -> Result<i64, ConversionError> {
    if b == 0 {
        return Err(ConversionError::ZeroDivision);
    }
    let quotient = a / b;
    if a % b != 0 && ((a < 0) != (b < 0)) {
        Ok(quotient - 1)
    } else {
        Ok(quotient)
    }
}

fn floor_mod(a: i64, b: i64) -> Result<i64, ConversionError> {
    Ok(a - b * floor_div(a, b)?)
}

fn decode_digit(cp: i64) -> i64 {
    if cp - 48 < 10 {
        cp - 22
    } else if cp - 65 < 26 {
        cp - 65
    } else if cp - 97 < 26 {
        cp - 97
    } else {
        BASE
    }
}

fn adapt(delta: i64, numpoints: i64, firsttime: bool) -> Result<i64, ConversionError> {
    let mut delta = if firsttime {
        floor_div(delta, DAMP)?
    } else {
        delta >> 1
    };
    delta += floor_div(delta, numpoints)?;

    let mut k = 0;
    while delta > ((BASE - TMIN) * TMAX) / 2 {
        delta = floor_div(delta, BASE - TMIN)?;
        k += BASE;
    }
    Ok(k + floor_div((BASE - TMIN + 1) * delta, delta + SKEW)?)
}

/// `SimpleIDN::Punycode.decode(input)`.
pub fn decode(input: &str) -> Result<String, ConversionError> {
    let input: Vec<i64> = input.chars().map(|c| c as i64).collect();
    let mut output: Vec<i64> = Vec::new();

    let mut n = INITIAL_N;
    let mut i: i64 = 0;
    let mut bias = INITIAL_BIAS;

    let basic = input.iter().rposition(|&c| c == DELIMITER).unwrap_or(0);
    for &character in &input[..basic] {
        if character > ASCII_MAX {
            return Err(ConversionError::Conversion("Illegal input >= 0x80"));
        }
        output.push(character);
    }

    let mut ic = if basic > 0 { basic + 1 } else { 0 };
    while ic < input.len() {
        let oldi = i;
        let mut w: i64 = 1;
        let mut k = BASE;
        loop {
            if ic >= input.len() {
                return Err(ConversionError::Conversion("punycode_bad_input(1)"));
            }
            let digit = decode_digit(input[ic]);
            ic += 1;

            if digit >= BASE {
                return Err(ConversionError::Conversion("punycode_bad_input(2)"));
            }
            if digit > floor_div(MAXINT - i, w)? {
                return Err(ConversionError::Conversion("punycode_overflow(1)"));
            }

            i += digit * w;
            let t = if k <= bias {
                TMIN
            } else if k >= bias + TMAX {
                TMAX
            } else {
                k - bias
            };
            if digit < t {
                break;
            }
            if w > floor_div(MAXINT, BASE - t)? {
                return Err(ConversionError::Conversion("punycode_overflow(2)"));
            }
            w *= BASE - t;
            k += BASE;
        }

        let out = output.len() as i64 + 1;
        bias = adapt(i - oldi, out, oldi == 0)?;

        if floor_div(i, out)? > MAXINT - n {
            return Err(ConversionError::Conversion("punycode_overflow(3)"));
        }
        n += floor_div(i, out)?;
        i = floor_mod(i, out)?;

        output.insert(i as usize, n);
        i += 1;
    }

    output
        .into_iter()
        .map(|cp| {
            u32::try_from(cp)
                .ok()
                .and_then(char::from_u32)
                .ok_or(ConversionError::Range(cp))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_a_labels_and_maps_case() {
        assert_eq!(to_unicode("xn--r8jz45g.xn--zckzah").unwrap(), "例え.テスト");
        assert_eq!(to_unicode("EXAMPLE.ＣＯＭ").unwrap(), "example.com");
        assert_eq!(to_unicode("ﬁ.example").unwrap(), "fi.example");
        assert_eq!(to_unicode("例え。テスト").unwrap(), "例え.テスト");
    }

    #[test]
    fn leading_empty_labels_are_dropped_and_dots_alone_collapse() {
        assert_eq!(to_unicode("..a.b").unwrap(), "a.b");
        assert_eq!(to_unicode("...").unwrap(), ".");
        assert_eq!(to_unicode("a.").unwrap(), "a.");
        assert_eq!(to_unicode("").unwrap(), "");
    }

    #[test]
    fn malformed_punycode_raises_like_the_gem() {
        assert!(to_unicode("xn--9.com").is_err());
        assert!(to_unicode("xn--ü-abc.com").is_err());
        assert!(to_unicode("xn--abc-.com").is_err());
    }
}
