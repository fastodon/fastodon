use std::iter::Peekable;
use std::str::Chars;

fn is_ascii_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\x0b' | '\x0c' | '\r')
}

fn take_underscored_digits(chars: &mut Peekable<Chars>) -> String {
    let mut out = String::new();
    while let Some(&c) = chars.peek() {
        if c.is_ascii_digit() {
            out.push(c);
            chars.next();
        } else if c == '_' && !out.is_empty() {
            let mut lookahead = chars.clone();
            lookahead.next();
            if lookahead.peek().is_some_and(char::is_ascii_digit) {
                chars.next();
            } else {
                break;
            }
        } else {
            break;
        }
    }
    out
}

fn skip_leading_space(chars: &mut Peekable<Chars>) {
    while chars.peek().is_some_and(|c| is_ascii_space(*c)) {
        chars.next();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Overflow;

pub fn to_i_checked(s: &str) -> Result<i64, Overflow> {
    let mut chars = s.chars().peekable();
    skip_leading_space(&mut chars);
    let sign = match chars.peek() {
        Some('-') => {
            chars.next();
            -1
        }
        Some('+') => {
            chars.next();
            1
        }
        _ => 1,
    };
    let digits = take_underscored_digits(&mut chars);
    if digits.is_empty() {
        return Ok(0);
    }
    let magnitude = digits.parse::<i128>().map_err(|_| Overflow)?;
    i64::try_from(i128::from(sign) * magnitude).map_err(|_| Overflow)
}

pub fn to_i_decimal(s: &str) -> String {
    let mut chars = s.chars().peekable();
    skip_leading_space(&mut chars);
    let negative = match chars.peek() {
        Some('-') => {
            chars.next();
            true
        }
        Some('+') => {
            chars.next();
            false
        }
        _ => false,
    };
    let digits = take_underscored_digits(&mut chars);
    let magnitude = digits.trim_start_matches('0');
    if magnitude.is_empty() {
        return "0".to_owned();
    }
    if negative {
        format!("-{magnitude}")
    } else {
        magnitude.to_owned()
    }
}

pub fn to_i(s: &str) -> i64 {
    to_i_checked(s).unwrap_or(0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidInteger;

pub fn kernel_integer(s: &str) -> Result<i64, InvalidInteger> {
    let trimmed = s.trim_matches(is_ascii_space);
    if trimmed.contains('\0') {
        return Err(InvalidInteger);
    }

    let (negative, rest) = match trimmed.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, trimmed.strip_prefix('+').unwrap_or(trimmed)),
    };

    let (base, digits, prefixed) = match rest.get(..2) {
        Some("0x" | "0X") => (16, &rest[2..], true),
        Some("0b" | "0B") => (2, &rest[2..], true),
        Some("0o" | "0O") => (8, &rest[2..], true),
        Some("0d" | "0D") => (10, &rest[2..], true),
        _ if rest.len() > 1 && rest.starts_with('0') => (8, rest, false),
        _ => (10, rest, false),
    };

    if digits.is_empty() || (prefixed && digits.starts_with('_')) {
        return Err(InvalidInteger);
    }

    let mut cleaned = String::with_capacity(digits.len());
    let mut previous_underscore = true;
    for character in digits.chars() {
        if character == '_' {
            if previous_underscore {
                return Err(InvalidInteger);
            }
            previous_underscore = true;
            continue;
        }
        if !character.is_digit(base) {
            return Err(InvalidInteger);
        }
        previous_underscore = false;
        cleaned.push(character);
    }
    if previous_underscore {
        return Err(InvalidInteger);
    }

    let magnitude = i128::from_str_radix(&cleaned, base).map_err(|_| InvalidInteger)?;
    let signed = if negative { -magnitude } else { magnitude };
    i64::try_from(signed).map_err(|_| InvalidInteger)
}

pub fn to_f(s: &str) -> f64 {
    let mut chars = s.chars().peekable();
    skip_leading_space(&mut chars);

    let mut clean = String::new();
    match chars.peek() {
        Some('-') => {
            clean.push('-');
            chars.next();
        }
        Some('+') => {
            chars.next();
        }
        _ => {}
    }

    let int_digits = take_underscored_digits(&mut chars);
    let mut frac_digits = String::new();
    if chars.peek() == Some(&'.') {
        chars.next();
        frac_digits = take_underscored_digits(&mut chars);
    }

    if int_digits.is_empty() && frac_digits.is_empty() {
        return 0.0;
    }

    clean.push_str(if int_digits.is_empty() {
        "0"
    } else {
        &int_digits
    });
    clean.push('.');
    clean.push_str(if frac_digits.is_empty() {
        "0"
    } else {
        &frac_digits
    });

    if matches!(chars.peek(), Some('e' | 'E')) {
        let mut lookahead = chars.clone();
        lookahead.next();
        let exp_sign = match lookahead.peek() {
            Some('-') => {
                lookahead.next();
                "-"
            }
            Some('+') => {
                lookahead.next();
                ""
            }
            _ => "",
        };
        let exp_digits = take_underscored_digits(&mut lookahead);
        if !exp_digits.is_empty() {
            clean.push('e');
            clean.push_str(exp_sign);
            clean.push_str(&exp_digits);
        }
    }

    clean.parse::<f64>().unwrap_or(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kernel_integer_matches_ruby() {
        for (input, expected) in [
            ("1", 1),
            (" 12 ", 12),
            ("\t5\n", 5),
            ("0x1f", 31),
            ("0X1F", 31),
            ("-0x10", -16),
            ("0b101", 5),
            ("0B1_1", 3),
            ("0o17", 15),
            ("017", 15),
            ("0_7", 7),
            ("0d9", 9),
            ("1_0", 10),
            ("+5", 5),
            ("-5", -5),
            ("0", 0),
            ("00", 0),
            ("-0", 0),
            ("0xAb", 171),
        ] {
            assert_eq!(kernel_integer(input), Ok(expected), "{input:?}");
        }

        for input in [
            "_1", "1_", "1__0", "", "abc", "1 2", "0xg", "08", "0b_1", "0d_9", "- 5", "--5", "0o",
            "0x", "0_x1", "0x_1", "+_1", "5\0",
        ] {
            assert_eq!(kernel_integer(input), Err(InvalidInteger), "{input:?}");
        }
    }

    #[test]
    fn to_i_basics() {
        assert_eq!(to_i("128000"), 128000);
        assert_eq!(to_i("12.34"), 12);
        assert_eq!(to_i("  -12ab"), -12);
        assert_eq!(to_i("1_000"), 1000);
        assert_eq!(to_i("1_"), 1);
        assert_eq!(to_i("_1"), 0);
        assert_eq!(to_i(""), 0);
        assert_eq!(to_i("\u{3000}5"), 0);
        assert_eq!(to_i("\u{a0}12"), 0);
        assert_eq!(to_i("\t12"), 12);
    }

    #[test]
    fn to_f_basics() {
        assert_eq!(to_f("12.34"), 12.34);
        assert_eq!(to_f("5e-3"), 0.005);
        assert_eq!(to_f(".5"), 0.5);
        assert_eq!(to_f("5."), 5.0);
        assert_eq!(to_f("5e"), 5.0);
        assert_eq!(to_f("1_2.3_4"), 12.34);
        assert_eq!(to_f("--5"), 0.0);
        assert_eq!(to_f("abc"), 0.0);
        assert_eq!(to_f("1e1e1"), 10.0);
    }
}
