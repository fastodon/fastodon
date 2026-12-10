use std::fmt::Write as _;

use indexmap::IndexMap;
use serde_json::value::RawValue;

pub const MAX_NESTING: usize = 100;

#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    Null,
    Bool(bool),
    Int(String),
    Float(f64),
    Str(String),
    Array(Vec<Node>),
    Object(Vec<(String, Node)>),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ParseError {
    #[error("JSON::ParserError: {0}")]
    Parser(String),
    #[error("JSON::NestingError: nesting of {MAX_NESTING} is too deep")]
    Nesting,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("JSON::GeneratorError: {0} not allowed in JSON")]
pub struct GeneratorError(pub String);

pub fn truthy(value: &serde_json::Value) -> bool {
    !matches!(
        value,
        serde_json::Value::Null | serde_json::Value::Bool(false)
    )
}

pub fn parse(input: &str) -> Result<Node, ParseError> {
    let raw: &RawValue =
        serde_json::from_str(input).map_err(|error| ParseError::Parser(error.to_string()))?;
    parse_raw(raw, 0)
}

fn parse_raw(raw: &RawValue, depth: usize) -> Result<Node, ParseError> {
    let text = raw.get().trim();
    let first = text
        .as_bytes()
        .first()
        .copied()
        .ok_or_else(|| ParseError::Parser("unexpected end of input".to_owned()))?;

    match first {
        b'n' => Ok(Node::Null),
        b't' => Ok(Node::Bool(true)),
        b'f' => Ok(Node::Bool(false)),
        b'"' => {
            let value: String =
                serde_json::from_str(text).map_err(|e| ParseError::Parser(e.to_string()))?;
            Ok(Node::Str(value))
        }
        b'[' => {
            if depth + 1 > MAX_NESTING {
                return Err(ParseError::Nesting);
            }
            let items: Vec<&RawValue> =
                serde_json::from_str(text).map_err(|e| ParseError::Parser(e.to_string()))?;
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(parse_raw(item, depth + 1)?);
            }
            Ok(Node::Array(out))
        }
        b'{' => {
            if depth + 1 > MAX_NESTING {
                return Err(ParseError::Nesting);
            }
            let entries: IndexMap<String, &RawValue> =
                serde_json::from_str(text).map_err(|e| ParseError::Parser(e.to_string()))?;
            let mut out = Vec::with_capacity(entries.len());
            for (key, value) in entries {
                out.push((key, parse_raw(value, depth + 1)?));
            }
            Ok(Node::Object(out))
        }
        _ => Ok(parse_number(text)),
    }
}

fn parse_number(token: &str) -> Node {
    if token.contains(['.', 'e', 'E']) {
        Node::Float(token.parse::<f64>().unwrap_or(f64::NAN))
    } else if token.trim_start_matches('-').bytes().all(|b| b == b'0') {
        Node::Int("0".to_owned())
    } else {
        Node::Int(token.to_owned())
    }
}

pub fn generate(node: &Node) -> Result<String, GeneratorError> {
    let mut out = String::new();
    write_node(&mut out, node)?;
    Ok(out)
}

fn write_node(out: &mut String, node: &Node) -> Result<(), GeneratorError> {
    match node {
        Node::Null => out.push_str("null"),
        Node::Bool(true) => out.push_str("true"),
        Node::Bool(false) => out.push_str("false"),
        Node::Int(digits) => out.push_str(digits),
        Node::Float(value) => {
            if !value.is_finite() {
                return Err(GeneratorError(ruby_float_to_s(*value)));
            }
            out.push_str(&float_to_json(*value));
        }
        Node::Str(value) => write_string(out, value),
        Node::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_node(out, item)?;
            }
            out.push(']');
        }
        Node::Object(entries) => {
            out.push('{');
            for (index, (key, value)) in entries.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_string(out, key);
                out.push(':');
                write_node(out, value)?;
            }
            out.push('}');
        }
    }
    Ok(())
}

fn ruby_float_to_s(value: f64) -> String {
    if value.is_nan() {
        "NaN".to_owned()
    } else if value.is_sign_positive() {
        "Infinity".to_owned()
    } else {
        "-Infinity".to_owned()
    }
}

pub fn write_string(out: &mut String, value: &str) {
    out.push('"');
    for character in value.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\u{c}' => out.push_str("\\f"),
            '\r' => out.push_str("\\r"),
            control if (control as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", control as u32);
            }
            other => out.push(other),
        }
    }
    out.push('"');
}

const NPOWERS: i32 = 87;
const STEPPOWERS: i32 = 8;
const FIRSTPOWER: i32 = -348;
const EXPMAX: i32 = -32;
const EXPMIN: i32 = -60;

const FRACMASK: u64 = 0x000F_FFFF_FFFF_FFFF;
const EXPMASK: u64 = 0x7FF0_0000_0000_0000;
const HIDDENBIT: u64 = 0x0010_0000_0000_0000;
const SIGNMASK: u64 = 0x8000_0000_0000_0000;
const EXPBIAS: i32 = 1023 + 52;

#[derive(Debug, Clone, Copy)]
struct Fp {
    frac: u64,
    exp: i32,
}

static POWERS_TEN: [Fp; 87] = [
    Fp {
        frac: 18054884314459144840,
        exp: -1220,
    },
    Fp {
        frac: 13451937075301367670,
        exp: -1193,
    },
    Fp {
        frac: 10022474136428063862,
        exp: -1166,
    },
    Fp {
        frac: 14934650266808366570,
        exp: -1140,
    },
    Fp {
        frac: 11127181549972568877,
        exp: -1113,
    },
    Fp {
        frac: 16580792590934885855,
        exp: -1087,
    },
    Fp {
        frac: 12353653155963782858,
        exp: -1060,
    },
    Fp {
        frac: 18408377700990114895,
        exp: -1034,
    },
    Fp {
        frac: 13715310171984221708,
        exp: -1007,
    },
    Fp {
        frac: 10218702384817765436,
        exp: -980,
    },
    Fp {
        frac: 15227053142812498563,
        exp: -954,
    },
    Fp {
        frac: 11345038669416679861,
        exp: -927,
    },
    Fp {
        frac: 16905424996341287883,
        exp: -901,
    },
    Fp {
        frac: 12595523146049147757,
        exp: -874,
    },
    Fp {
        frac: 9384396036005875287,
        exp: -847,
    },
    Fp {
        frac: 13983839803942852151,
        exp: -821,
    },
    Fp {
        frac: 10418772551374772303,
        exp: -794,
    },
    Fp {
        frac: 15525180923007089351,
        exp: -768,
    },
    Fp {
        frac: 11567161174868858868,
        exp: -741,
    },
    Fp {
        frac: 17236413322193710309,
        exp: -715,
    },
    Fp {
        frac: 12842128665889583758,
        exp: -688,
    },
    Fp {
        frac: 9568131466127621947,
        exp: -661,
    },
    Fp {
        frac: 14257626930069360058,
        exp: -635,
    },
    Fp {
        frac: 10622759856335341974,
        exp: -608,
    },
    Fp {
        frac: 15829145694278690180,
        exp: -582,
    },
    Fp {
        frac: 11793632577567316726,
        exp: -555,
    },
    Fp {
        frac: 17573882009934360870,
        exp: -529,
    },
    Fp {
        frac: 13093562431584567480,
        exp: -502,
    },
    Fp {
        frac: 9755464219737475723,
        exp: -475,
    },
    Fp {
        frac: 14536774485912137811,
        exp: -449,
    },
    Fp {
        frac: 10830740992659433045,
        exp: -422,
    },
    Fp {
        frac: 16139061738043178685,
        exp: -396,
    },
    Fp {
        frac: 12024538023802026127,
        exp: -369,
    },
    Fp {
        frac: 17917957937422433684,
        exp: -343,
    },
    Fp {
        frac: 13349918974505688015,
        exp: -316,
    },
    Fp {
        frac: 9946464728195732843,
        exp: -289,
    },
    Fp {
        frac: 14821387422376473014,
        exp: -263,
    },
    Fp {
        frac: 11042794154864902060,
        exp: -236,
    },
    Fp {
        frac: 16455045573212060422,
        exp: -210,
    },
    Fp {
        frac: 12259964326927110867,
        exp: -183,
    },
    Fp {
        frac: 18268770466636286478,
        exp: -157,
    },
    Fp {
        frac: 13611294676837538539,
        exp: -130,
    },
    Fp {
        frac: 10141204801825835212,
        exp: -103,
    },
    Fp {
        frac: 15111572745182864684,
        exp: -77,
    },
    Fp {
        frac: 11258999068426240000,
        exp: -50,
    },
    Fp {
        frac: 16777216000000000000,
        exp: -24,
    },
    Fp {
        frac: 12500000000000000000,
        exp: 3,
    },
    Fp {
        frac: 9313225746154785156,
        exp: 30,
    },
    Fp {
        frac: 13877787807814456755,
        exp: 56,
    },
    Fp {
        frac: 10339757656912845936,
        exp: 83,
    },
    Fp {
        frac: 15407439555097886824,
        exp: 109,
    },
    Fp {
        frac: 11479437019748901445,
        exp: 136,
    },
    Fp {
        frac: 17105694144590052135,
        exp: 162,
    },
    Fp {
        frac: 12744735289059618216,
        exp: 189,
    },
    Fp {
        frac: 9495567745759798747,
        exp: 216,
    },
    Fp {
        frac: 14149498560666738074,
        exp: 242,
    },
    Fp {
        frac: 10542197943230523224,
        exp: 269,
    },
    Fp {
        frac: 15709099088952724970,
        exp: 295,
    },
    Fp {
        frac: 11704190886730495818,
        exp: 322,
    },
    Fp {
        frac: 17440603504673385349,
        exp: 348,
    },
    Fp {
        frac: 12994262207056124023,
        exp: 375,
    },
    Fp {
        frac: 9681479787123295682,
        exp: 402,
    },
    Fp {
        frac: 14426529090290212157,
        exp: 428,
    },
    Fp {
        frac: 10748601772107342003,
        exp: 455,
    },
    Fp {
        frac: 16016664761464807395,
        exp: 481,
    },
    Fp {
        frac: 11933345169920330789,
        exp: 508,
    },
    Fp {
        frac: 17782069995880619868,
        exp: 534,
    },
    Fp {
        frac: 13248674568444952270,
        exp: 561,
    },
    Fp {
        frac: 9871031767461413346,
        exp: 588,
    },
    Fp {
        frac: 14708983551653345445,
        exp: 614,
    },
    Fp {
        frac: 10959046745042015199,
        exp: 641,
    },
    Fp {
        frac: 16330252207878254650,
        exp: 667,
    },
    Fp {
        frac: 12166986024289022870,
        exp: 694,
    },
    Fp {
        frac: 18130221999122236476,
        exp: 720,
    },
    Fp {
        frac: 13508068024458167312,
        exp: 747,
    },
    Fp {
        frac: 10064294952495520794,
        exp: 774,
    },
    Fp {
        frac: 14996968138956309548,
        exp: 800,
    },
    Fp {
        frac: 11173611982879273257,
        exp: 827,
    },
    Fp {
        frac: 16649979327439178909,
        exp: 853,
    },
    Fp {
        frac: 12405201291620119593,
        exp: 880,
    },
    Fp {
        frac: 9242595204427927429,
        exp: 907,
    },
    Fp {
        frac: 13772540099066387757,
        exp: 933,
    },
    Fp {
        frac: 10261342003245940623,
        exp: 960,
    },
    Fp {
        frac: 15290591125556738113,
        exp: 986,
    },
    Fp {
        frac: 11392378155556871081,
        exp: 1013,
    },
    Fp {
        frac: 16975966327722178521,
        exp: 1039,
    },
    Fp {
        frac: 12648080533535911531,
        exp: 1066,
    },
];

static TENS: [u64; 20] = [
    10000000000000000000,
    1000000000000000000,
    100000000000000000,
    10000000000000000,
    1000000000000000,
    100000000000000,
    10000000000000,
    1000000000000,
    100000000000,
    10000000000,
    1000000000,
    100000000,
    10000000,
    1000000,
    100000,
    10000,
    1000,
    100,
    10,
    1,
];

fn find_cachedpow10(exp: i32) -> (Fp, i32) {
    const ONE_LOG_TEN: f64 = 0.30102999566398114;

    let approx = (-f64::from(exp + NPOWERS) * ONE_LOG_TEN) as i32;
    let mut idx = (approx - FIRSTPOWER) / STEPPOWERS;

    loop {
        let current = exp + POWERS_TEN[idx as usize].exp + 64;

        if current < EXPMIN {
            idx += 1;
            continue;
        }

        if current > EXPMAX {
            idx -= 1;
            continue;
        }

        return (POWERS_TEN[idx as usize], FIRSTPOWER + idx * STEPPOWERS);
    }
}

fn build_fp(value: f64) -> Fp {
    let bits = value.to_bits();

    let mut fp = Fp {
        frac: bits & FRACMASK,
        exp: ((bits & EXPMASK) >> 52) as i32,
    };

    if fp.exp != 0 {
        fp.frac += HIDDENBIT;
        fp.exp -= EXPBIAS;
    } else {
        fp.exp = -EXPBIAS + 1;
    }

    fp
}

fn normalize(fp: &mut Fp) {
    while fp.frac & HIDDENBIT == 0 {
        fp.frac <<= 1;
        fp.exp -= 1;
    }

    let shift = 64 - 52 - 1;
    fp.frac <<= shift;
    fp.exp -= shift;
}

fn get_normalized_boundaries(fp: &Fp) -> (Fp, Fp) {
    let mut upper = Fp {
        frac: (fp.frac << 1) + 1,
        exp: fp.exp - 1,
    };

    while upper.frac & (HIDDENBIT << 1) == 0 {
        upper.frac <<= 1;
        upper.exp -= 1;
    }

    let u_shift = 64 - 52 - 2;
    upper.frac <<= u_shift;
    upper.exp -= u_shift;

    let l_shift = if fp.frac == HIDDENBIT { 2 } else { 1 };

    let mut lower = Fp {
        frac: (fp.frac << l_shift) - 1,
        exp: fp.exp - l_shift,
    };

    lower.frac <<= lower.exp - upper.exp;
    lower.exp = upper.exp;

    (lower, upper)
}

fn multiply(a: &Fp, b: &Fp) -> Fp {
    const LOMASK: u64 = 0x0000_0000_FFFF_FFFF;

    let ah_bl = (a.frac >> 32).wrapping_mul(b.frac & LOMASK);
    let al_bh = (a.frac & LOMASK).wrapping_mul(b.frac >> 32);
    let al_bl = (a.frac & LOMASK).wrapping_mul(b.frac & LOMASK);
    let ah_bh = (a.frac >> 32).wrapping_mul(b.frac >> 32);

    let mut tmp = (ah_bl & LOMASK)
        .wrapping_add(al_bh & LOMASK)
        .wrapping_add(al_bl >> 32);
    tmp = tmp.wrapping_add(1u64 << 31);

    Fp {
        frac: ah_bh
            .wrapping_add(ah_bl >> 32)
            .wrapping_add(al_bh >> 32)
            .wrapping_add(tmp >> 32),
        exp: a.exp + b.exp + 64,
    }
}

fn round_digit(digits: &mut [u8], ndigits: usize, delta: u64, mut rem: u64, kappa: u64, frac: u64) {
    while rem < frac
        && delta.wrapping_sub(rem) >= kappa
        && (rem.wrapping_add(kappa) < frac
            || frac.wrapping_sub(rem) > rem.wrapping_add(kappa).wrapping_sub(frac))
    {
        digits[ndigits - 1] -= 1;
        rem = rem.wrapping_add(kappa);
    }
}

fn generate_digits(fp: &Fp, upper: &Fp, lower: &Fp, digits: &mut [u8], k: &mut i32) -> usize {
    let wfrac = upper.frac.wrapping_sub(fp.frac);
    let mut delta = upper.frac.wrapping_sub(lower.frac);

    let one = Fp {
        frac: 1u64 << (-upper.exp),
        exp: upper.exp,
    };

    let mut part1 = upper.frac >> (-one.exp);
    let mut part2 = upper.frac & (one.frac - 1);

    let mut idx = 0usize;
    let mut kappa: i32 = 10;
    let mut divp = 10usize;

    while kappa > 0 {
        let div = TENS[divp];
        let digit = part1 / div;

        if digit != 0 || idx != 0 {
            digits[idx] = b'0' + digit as u8;
            idx += 1;
        }

        part1 -= digit * div;
        kappa -= 1;

        let tmp = (part1 << (-one.exp)).wrapping_add(part2);
        if tmp <= delta {
            *k += kappa;
            round_digit(digits, idx, delta, tmp, div << (-one.exp), wfrac);
            return idx;
        }

        divp += 1;
    }

    let mut unit = 18usize;

    loop {
        part2 = part2.wrapping_mul(10);
        delta = delta.wrapping_mul(10);
        kappa -= 1;

        let digit = part2 >> (-one.exp);
        if digit != 0 || idx != 0 {
            digits[idx] = b'0' + digit as u8;
            idx += 1;
        }

        part2 &= one.frac - 1;
        if part2 < delta {
            *k += kappa;
            round_digit(
                digits,
                idx,
                delta,
                part2,
                one.frac,
                wfrac.wrapping_mul(TENS[unit]),
            );
            return idx;
        }

        unit -= 1;
    }
}

fn grisu2(value: f64, digits: &mut [u8]) -> (usize, i32) {
    let mut w = build_fp(value);

    let (mut lower, mut upper) = get_normalized_boundaries(&w);

    normalize(&mut w);

    let (cp, k) = find_cachedpow10(upper.exp);

    w = multiply(&w, &cp);
    upper = multiply(&upper, &cp);
    lower = multiply(&lower, &cp);

    lower.frac += 1;
    upper.frac -= 1;

    let mut exponent = -k;
    let ndigits = generate_digits(&w, &upper, &lower, digits, &mut exponent);

    (ndigits, exponent)
}

fn emit_digits(digits: &[u8], ndigits: usize, k: i32, neg: bool) -> String {
    let exp = (k + ndigits as i32 - 1).abs();
    let text = |range: std::ops::Range<usize>| {
        std::str::from_utf8(&digits[range]).expect("grisu2 emits ASCII digits")
    };

    if k >= 0 && exp < 15 {
        let mut out = String::from(text(0..ndigits));
        for _ in 0..k {
            out.push('0');
        }
        out.push_str(".0");
        return out;
    }

    if k < 0 && (k > -7 || exp < 10) {
        let offset = ndigits as i32 - k.abs();

        if offset <= 0 {
            let offset = (-offset) as usize;
            let mut out = String::from("0.");
            for _ in 0..offset {
                out.push('0');
            }
            out.push_str(text(0..ndigits));
            return out;
        }

        let offset = offset as usize;
        let mut out = String::from(text(0..offset));
        out.push('.');
        out.push_str(text(offset..ndigits));
        return out;
    }

    let ndigits = ndigits.min(18 - usize::from(neg));

    let mut out = String::new();
    out.push(char::from(digits[0]));

    if ndigits > 1 {
        out.push('.');
        out.push_str(text(1..ndigits));
    }

    out.push('e');
    out.push(if k + ndigits as i32 - 1 < 0 { '-' } else { '+' });

    let mut exp = exp;
    let mut cent = 0;

    if exp > 99 {
        cent = exp / 100;
        out.push(char::from(b'0' + cent as u8));
        exp -= cent * 100;
    }

    if exp > 9 {
        let dec = exp / 10;
        out.push(char::from(b'0' + dec as u8));
        exp -= dec * 10;
    } else if cent != 0 {
        out.push('0');
    }

    out.push(char::from(b'0' + (exp % 10) as u8));

    out
}

pub fn float_to_json(value: f64) -> String {
    let mut out = String::new();
    let neg = value.to_bits() & SIGNMASK != 0;

    if neg {
        out.push('-');
    }

    if value == 0.0 {
        out.push_str("0.0");
        return out;
    }

    let mut digits = [0u8; 24];
    let (ndigits, k) = grisu2(value, &mut digits);
    out.push_str(&emit_digits(&digits, ndigits, k, neg));

    out
}

pub fn node_from_value(value: &serde_json::Value) -> Node {
    match value {
        serde_json::Value::Null => Node::Null,
        serde_json::Value::Bool(value) => Node::Bool(*value),
        serde_json::Value::Number(number) => {
            if number.is_f64() {
                Node::Float(number.as_f64().unwrap_or_default())
            } else {
                Node::Int(number.to_string())
            }
        }
        serde_json::Value::String(value) => Node::Str(value.clone()),
        serde_json::Value::Array(members) => {
            Node::Array(members.iter().map(node_from_value).collect())
        }
        serde_json::Value::Object(members) => Node::Object(
            members
                .iter()
                .map(|(key, value)| (key.clone(), node_from_value(value)))
                .collect(),
        ),
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floats_use_the_json_gem_layout_not_ruby_to_s() {
        assert_eq!(float_to_json(1.0), "1.0");
        assert_eq!(float_to_json(1.5), "1.5");
        assert_eq!(float_to_json(-0.0), "-0.0");
        assert_eq!(float_to_json(100.0), "100.0");
        assert_eq!(float_to_json(0.00001), "0.00001");
        assert_eq!(float_to_json(1e15), "1e+15");
        assert_eq!(float_to_json(1e20), "1e+20");
        assert_eq!(float_to_json(5e-324), "5e-324");
        assert_eq!(float_to_json(f64::MAX), "1.7976931348623157e+308");
        assert_eq!(float_to_json(std::f64::consts::PI), "3.141592653589793");
    }

    #[test]
    fn integers_keep_their_exact_decimal_spelling() {
        let node = parse("[0,-0,9223372036854775808,99999999999999999999999999999]").unwrap();
        assert_eq!(
            generate(&node).unwrap(),
            "[0,0,9223372036854775808,99999999999999999999999999999]"
        );
    }

    #[test]
    fn duplicate_keys_keep_the_first_position_and_the_last_value() {
        let node = parse(r#"{"a":1,"b":2,"a":3}"#).unwrap();
        assert_eq!(generate(&node).unwrap(), r#"{"a":3,"b":2}"#);
    }

    #[test]
    fn nesting_beyond_the_limit_is_rejected() {
        let deep = format!("{}{}", "[".repeat(100), "]".repeat(100));
        assert!(parse(&deep).is_ok());
        let deeper = format!("{}{}", "[".repeat(101), "]".repeat(101));
        assert_eq!(parse(&deeper), Err(ParseError::Nesting));
    }
}
