use crate::vendor::ruby_string::strip as ruby_strip;
use std::collections::BTreeMap;

#[derive(Debug, Clone)]
pub struct HumanOptions {
    pub precision: i64,
    pub significant: bool,
    pub strip_insignificant_zeros: bool,
    pub format: String,
    pub separator: String,
    pub delimiter: String,
    pub units: BTreeMap<i32, String>,
    pub plural_units: BTreeMap<i32, PluralUnits>,
    pub plural_rule: PluralRule,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HumanProfile {
    Significant,
    Default,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluralUnits {
    pub one: String,
    pub few: String,
    pub other: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PluralRule {
    Other,
    BosnianCroatian,
}

pub const STORAGE_BASE: f64 = 1024.0;

pub const STORAGE_MAX_EXPONENT: i32 = 7;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoragePluralRule {
    Default,
    Arabic,
    ScottishGaelic,
    UpperSorbian,
    Lithuanian,
    Latvian,
    Macedonian,
    Polish,
    Slovenian,
    EastSlavic,
    OneFewOther,
    WestSlavic,
    Romanian,
    OneOther,
    OneTwoOther,
    OneUptoTwoOther,
    OneWithZeroOther,
    Other,
}

struct ResolvedStorageUnits {
    locale: &'static str,
    format: &'static str,
    byte: &'static [(&'static str, &'static str)],
    units: [&'static str; 7],
    rule: StoragePluralRule,
    precision: i64,
    significant: bool,
    strip_insignificant_zeros: bool,
    separator: &'static str,
    delimiter: &'static str,
}

include!("number_helper_storage_units.rs");

#[derive(Debug, Clone)]
pub struct StorageOptions {
    pub format: String,
    pub byte: Vec<(String, String)>,
    pub units: Vec<String>,
    pub rule: StoragePluralRule,
    pub human: HumanOptions,
}

pub fn plural_category(rule: StoragePluralRule, count: i64) -> &'static str {
    let mod10 = count.rem_euclid(10);
    let mod100 = count.rem_euclid(100);
    match rule {
        StoragePluralRule::Default | StoragePluralRule::OneOther => {
            if count == 1 {
                "one"
            } else {
                "other"
            }
        }
        StoragePluralRule::Arabic => {
            if count == 0 {
                "zero"
            } else if count == 1 {
                "one"
            } else if count == 2 {
                "two"
            } else if (3..=10).contains(&mod100) {
                "few"
            } else if (11..=99).contains(&mod100) {
                "many"
            } else {
                "other"
            }
        }
        StoragePluralRule::ScottishGaelic => {
            if count == 1 || count == 11 {
                "one"
            } else if count == 2 || count == 12 {
                "two"
            } else if (3..=19).contains(&count) {
                "few"
            } else {
                "other"
            }
        }
        StoragePluralRule::UpperSorbian | StoragePluralRule::Slovenian => match mod100 {
            1 => "one",
            2 => "two",
            3 | 4 => "few",
            _ => "other",
        },
        StoragePluralRule::Lithuanian => {
            if mod10 == 1 && !(11..=19).contains(&mod100) {
                "one"
            } else if (2..=9).contains(&mod10) && !(11..=19).contains(&mod100) {
                "few"
            } else {
                "other"
            }
        }
        StoragePluralRule::Latvian => {
            if mod10 == 1 && mod100 != 11 {
                "one"
            } else {
                "other"
            }
        }
        StoragePluralRule::Macedonian => {
            if mod10 == 1 && count != 11 {
                "one"
            } else {
                "other"
            }
        }
        StoragePluralRule::Polish => {
            if count == 1 {
                "one"
            } else if (2..=4).contains(&mod10) && !(12..=14).contains(&mod100) {
                "few"
            } else if matches!(mod10, 0 | 1 | 5 | 6 | 7 | 8 | 9) || (12..=14).contains(&mod100) {
                "many"
            } else {
                "other"
            }
        }
        StoragePluralRule::EastSlavic => {
            if mod10 == 1 && mod100 != 11 {
                "one"
            } else if (2..=4).contains(&mod10) && !(12..=14).contains(&mod100) {
                "few"
            } else if mod10 == 0 || (5..=9).contains(&mod10) || (11..=14).contains(&mod100) {
                "many"
            } else {
                "other"
            }
        }
        StoragePluralRule::OneFewOther => {
            if mod10 == 1 && mod100 != 11 {
                "one"
            } else if (2..=4).contains(&mod10) && !(12..=14).contains(&mod100) {
                "few"
            } else {
                "other"
            }
        }
        StoragePluralRule::WestSlavic => match count {
            1 => "one",
            2..=4 => "few",
            _ => "other",
        },
        StoragePluralRule::Romanian => {
            if count == 1 {
                "one"
            } else if count == 0 || (1..=19).contains(&mod100) {
                "few"
            } else {
                "other"
            }
        }
        StoragePluralRule::OneTwoOther => match count {
            1 => "one",
            2 => "two",
            _ => "other",
        },
        StoragePluralRule::OneUptoTwoOther => {
            if (0..2).contains(&count) {
                "one"
            } else {
                "other"
            }
        }
        StoragePluralRule::OneWithZeroOther => {
            if count == 0 || count == 1 {
                "one"
            } else {
                "other"
            }
        }
        StoragePluralRule::Other => "other",
    }
}

pub fn storage_options_for_locale(locale: &str) -> Option<StorageOptions> {
    let resolved = STORAGE_UNITS.iter().find(|entry| entry.locale == locale)?;
    let human = HumanOptions {
        precision: resolved.precision,
        significant: resolved.significant,
        strip_insignificant_zeros: resolved.strip_insignificant_zeros,
        format: resolved.format.to_owned(),
        separator: resolved.separator.to_owned(),
        delimiter: resolved.delimiter.to_owned(),
        units: BTreeMap::new(),
        plural_units: BTreeMap::new(),
        plural_rule: PluralRule::Other,
    };
    Some(StorageOptions {
        format: resolved.format.to_owned(),
        byte: resolved
            .byte
            .iter()
            .map(|(category, text)| ((*category).to_owned(), (*text).to_owned()))
            .collect(),
        units: resolved
            .units
            .iter()
            .map(|unit| (*unit).to_owned())
            .collect(),
        rule: resolved.rule,
        human,
    })
}

fn storage_byte_unit(opts: &StorageOptions, count: i64) -> String {
    if let [(category, text)] = opts.byte.as_slice() {
        if category.is_empty() {
            return text.clone();
        }
    }
    let category = plural_category(opts.rule, count);
    opts.byte
        .iter()
        .find(|(candidate, _)| candidate == category)
        .or_else(|| opts.byte.iter().find(|(candidate, _)| candidate == "other"))
        .map(|(_, text)| text.clone())
        .unwrap_or_default()
}

fn storage_exponent(number: i64) -> i32 {
    let exponent = ((number.unsigned_abs() as f64).ln() / STORAGE_BASE.ln()) as i32;
    exponent.min(STORAGE_MAX_EXPONENT)
}

pub fn number_to_human_size(number: i64, opts: &StorageOptions) -> String {
    let (formatted, unit) = if number.unsigned_abs() < STORAGE_BASE as u64 {
        (number.to_string(), storage_byte_unit(opts, number))
    } else {
        let exponent = storage_exponent(number);
        let scaled = number as f64 / STORAGE_BASE.powi(exponent);
        (
            number_to_rounded(&Decimal::from_f64(scaled), &opts.human),
            opts.units[(exponent - 1) as usize].clone(),
        )
    };
    opts.format.replace("%n", &formatted).replace("%u", &unit)
}

pub fn number_to_human_size_for_locale(number: i64, locale: &str) -> Option<String> {
    storage_options_for_locale(locale).map(|opts| number_to_human_size(number, &opts))
}

struct ResolvedOptions {
    locale: &'static str,
    profile: HumanProfile,
    precision: i64,
    significant: bool,
    strip_insignificant_zeros: bool,
    format: &'static str,
    separator: &'static str,
    delimiter: &'static str,
    units: &'static [(i32, &'static str)],
    plural_units: &'static [(i32, &'static str, &'static str, &'static str)],
    plural_rule: PluralRule,
    number_separator: &'static str,
    number_delimiter: &'static str,
}

include!("number_helper_options.rs");

pub fn human_options_for_locale(locale: &str, profile: HumanProfile) -> Option<HumanOptions> {
    let resolved = RESOLVED_OPTIONS
        .iter()
        .find(|entry| entry.locale == locale && entry.profile == profile)?;
    Some(HumanOptions {
        precision: resolved.precision,
        significant: resolved.significant,
        strip_insignificant_zeros: resolved.strip_insignificant_zeros,
        format: resolved.format.to_owned(),
        separator: resolved.separator.to_owned(),
        delimiter: resolved.delimiter.to_owned(),
        units: resolved
            .units
            .iter()
            .map(|(exponent, unit)| (*exponent, (*unit).to_owned()))
            .collect(),
        plural_units: resolved
            .plural_units
            .iter()
            .map(|(exponent, one, few, other)| {
                (
                    *exponent,
                    PluralUnits {
                        one: (*one).to_owned(),
                        few: (*few).to_owned(),
                        other: (*other).to_owned(),
                    },
                )
            })
            .collect(),
        plural_rule: resolved.plural_rule,
    })
}

pub fn delimiter_options_for_locale(locale: &str) -> Option<(&'static str, &'static str)> {
    RESOLVED_OPTIONS
        .iter()
        .find(|entry| entry.locale == locale && entry.profile == HumanProfile::Default)
        .map(|entry| (entry.number_separator, entry.number_delimiter))
}

pub fn number_to_human_for_locale(
    number: i64,
    locale: &str,
    profile: HumanProfile,
) -> Option<String> {
    human_options_for_locale(locale, profile).map(|options| number_to_human(number, &options))
}

pub fn plural_category_for_locale(locale: &str, count: i64) -> Option<&'static str> {
    storage_options_for_locale(locale).map(|options| plural_category(options.rule, count))
}

pub fn number_with_delimiter_for_locale(number: i64, locale: &str) -> Option<String> {
    delimiter_options_for_locale(locale)
        .map(|(separator, delimiter)| number_with_delimiter(number, separator, delimiter))
}

#[derive(Debug, Clone, PartialEq)]
struct Decimal {
    neg: bool,
    mantissa: u128,
    scale: u32,
}

impl Decimal {
    fn from_i64(v: i64) -> Self {
        Decimal {
            neg: v < 0,
            mantissa: v.unsigned_abs() as u128,
            scale: 0,
        }
        .normalized()
    }

    fn from_f64(v: f64) -> Self {
        Self::parse(&format!("{v}"))
    }

    fn parse(s: &str) -> Self {
        let s = s.trim();
        let (neg, rest) = match s.strip_prefix('-') {
            Some(r) => (true, r),
            None => (false, s.strip_prefix('+').unwrap_or(s)),
        };
        let (mantissa_str, exp) = match rest.find(['e', 'E']) {
            Some(i) => (&rest[..i], rest[i + 1..].parse::<i32>().unwrap()),
            None => (rest, 0),
        };
        let (int_part, frac_part) = match mantissa_str.split_once('.') {
            Some((a, b)) => (a, b),
            None => (mantissa_str, ""),
        };
        let digits = format!("{int_part}{frac_part}");
        let mantissa: u128 = if digits.is_empty() {
            0
        } else {
            digits.parse().unwrap()
        };
        let mut scale = frac_part.len() as i64 - exp as i64;
        let mut mantissa = mantissa;
        while scale < 0 {
            mantissa *= 10;
            scale += 1;
        }
        Decimal {
            neg,
            mantissa,
            scale: scale as u32,
        }
        .normalized()
    }

    fn is_zero(&self) -> bool {
        self.mantissa == 0
    }

    fn normalized(mut self) -> Self {
        while self.scale > 0 && self.mantissa.is_multiple_of(10) {
            self.mantissa /= 10;
            self.scale -= 1;
        }
        if self.mantissa == 0 {
            self.neg = false;
            self.scale = 0;
        }
        self
    }

    fn to_f64(&self) -> f64 {
        let mag = self.mantissa as f64 / 10f64.powi(self.scale as i32);
        if self.neg {
            -mag
        } else {
            mag
        }
    }

    fn digit_count(&self) -> i64 {
        if self.is_zero() {
            return 1;
        }
        (self.to_f64().abs().log10() + 1.0).floor() as i64
    }

    fn round(&self, n: i64) -> Decimal {
        if n >= self.scale as i64 {
            return self.clone();
        }
        let drop = self.scale as i64 - n;
        let divisor = 10u128.pow(drop as u32);
        let mut q = self.mantissa / divisor;
        let r = self.mantissa % divisor;
        if r * 2 >= divisor {
            q += 1;
        }
        let (mantissa, scale) = if n >= 0 {
            (q, n as u32)
        } else {
            (q * 10u128.pow((-n) as u32), 0)
        };
        Decimal {
            neg: self.neg,
            mantissa,
            scale,
        }
        .normalized()
    }

    fn to_s_f(&self) -> String {
        let sign = if self.neg { "-" } else { "" };
        let digits = self.mantissa.to_string();
        if self.scale == 0 {
            return format!("{sign}{digits}.0");
        }
        let scale = self.scale as usize;
        if digits.len() <= scale {
            let frac = format!("{}{}", "0".repeat(scale - digits.len()), digits);
            format!("{sign}0.{frac}")
        } else {
            let split = digits.len() - scale;
            format!("{sign}{}.{}", &digits[..split], &digits[split..])
        }
    }
}

fn rounding_round(number: &Decimal, precision: i64, significant: bool) -> Decimal {
    let abs_precision = if significant && precision > 0 {
        precision - number.digit_count()
    } else {
        precision
    };
    number.round(abs_precision)
}

fn number_to_delimited(number: &str, separator: &str, delimiter: &str) -> String {
    let (left, right) = match number.split_once('.') {
        Some((l, r)) => (l, Some(r)),
        None => (number, None),
    };
    let (sign, digits) = match left.strip_prefix('-') {
        Some(d) => ("-", d),
        None => ("", left),
    };
    let delimited = group_thousands(digits, delimiter);
    let left = format!("{sign}{delimited}");
    match right {
        Some(r) => format!("{left}{separator}{r}"),
        None => left,
    }
}

fn group_thousands(digits: &str, delimiter: &str) -> String {
    let bytes = digits.as_bytes();
    let offset = bytes.len() % 3;
    let mut parts: Vec<&str> = Vec::new();
    if offset > 0 {
        parts.push(&digits[..offset]);
    }
    let mut i = offset;
    while i < digits.len() {
        parts.push(&digits[i..i + 3]);
        i += 3;
    }
    parts.join(delimiter)
}

fn number_to_rounded(number: &Decimal, opts: &HumanOptions) -> String {
    let rounded = rounding_round(number, opts.precision, opts.significant);
    let mut precision = opts.precision;
    if opts.significant && precision > 0 {
        precision -= rounded.digit_count();
        if precision < 0 {
            precision = 0;
        }
    }

    let s = rounded.to_s_f();
    let (a, b) = s.split_once('.').expect("to_s_f always has a point");
    let formatted = if precision != 0 {
        let p = precision as usize;
        let mut bb = b.to_string();
        bb.push_str(&"0".repeat(p));
        format!("{a}.{}", &bb[..p])
    } else {
        a.to_string()
    };

    let delimited = number_to_delimited(&formatted, &opts.separator, &opts.delimiter);
    if opts.strip_insignificant_zeros {
        strip_insignificant_zeros(&delimited, &opts.separator)
    } else {
        delimited
    }
}

fn strip_insignificant_zeros(number: &str, separator: &str) -> String {
    let mut result = number.to_string();
    let mut search_start = 0;
    while let Some(rel) = result[search_start..].find(separator) {
        let i = search_start + rel;
        let tail = &result[i + separator.len()..];
        if !tail.is_empty() && tail.bytes().all(|b| b.is_ascii_digit()) && tail.ends_with('0') {
            let significant = tail.trim_end_matches('0');
            result = format!("{}{separator}{significant}", &result[..i]);
            break;
        }
        search_start = i + separator.len();
    }
    if let Some(stripped) = result.strip_suffix(separator) {
        result = stripped.to_string();
    }
    result
}

pub fn number_to_human(number: i64, opts: &HumanOptions) -> String {
    let rounded = rounding_round(&Decimal::from_i64(number), opts.precision, opts.significant);
    let float_number = rounded.to_f64();

    let exponent = calculate_exponent(float_number, opts);

    let scaled = float_number / 10f64.powi(exponent);

    let rounded_str = number_to_rounded(&Decimal::from_f64(scaled), opts);
    let count = scaled.trunc() as i64;
    let unit = opts
        .plural_units
        .get(&exponent)
        .map(|forms| match opts.plural_rule {
            PluralRule::Other => forms.other.clone(),
            PluralRule::BosnianCroatian => {
                let mod10 = count.rem_euclid(10);
                let mod100 = count.rem_euclid(100);
                if mod10 == 1 && mod100 != 11 {
                    forms.one.clone()
                } else if (2..=4).contains(&mod10) && !(12..=14).contains(&mod100) {
                    forms.few.clone()
                } else {
                    forms.other.clone()
                }
            }
        })
        .or_else(|| opts.units.get(&exponent).cloned())
        .unwrap_or_default();

    let out = opts.format.replace("%n", &rounded_str).replace("%u", &unit);
    ruby_strip(&out).to_string()
}

fn calculate_exponent(number: f64, opts: &HumanOptions) -> i32 {
    let exponent = if number != 0.0 {
        number.abs().log10().floor() as i32
    } else {
        0
    };
    let mut available: Vec<i32> = opts.units.keys().copied().collect();
    available.sort_by(|a, b| b.cmp(a));
    available.into_iter().find(|&e| exponent >= e).unwrap_or(0)
}

pub fn number_with_delimiter(number: i64, separator: &str, delimiter: &str) -> String {
    number_to_delimited(&number.to_string(), separator, delimiter)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn en_opts() -> HumanOptions {
        let mut units = BTreeMap::new();
        units.insert(0, String::new());
        units.insert(3, "K".to_string());
        units.insert(6, "M".to_string());
        units.insert(9, "B".to_string());
        units.insert(12, "T".to_string());
        units.insert(15, "Q".to_string());
        HumanOptions {
            precision: 3,
            significant: true,
            strip_insignificant_zeros: true,
            format: "%n%u".to_string(),
            separator: ".".to_string(),
            delimiter: ",".to_string(),
            units,
            plural_units: BTreeMap::new(),
            plural_rule: PluralRule::Other,
        }
    }

    #[test]
    fn matches_probed_values() {
        let o = en_opts();
        for (n, want) in [
            (0, "0"),
            (42, "42"),
            (999, "999"),
            (1000, "1K"),
            (1234, "1.23K"),
            (1999, "2K"),
            (9999, "10K"),
            (12345, "12.3K"),
            (999999, "1M"),
            (1234567, "1.23M"),
            (1500000, "1.5M"),
            (999999999, "1B"),
            (12345678901, "12.3B"),
        ] {
            assert_eq!(number_to_human(n, &o), want, "number_to_human({n})");
        }
    }

    #[test]
    fn decimal_round_half_up() {
        assert_eq!(Decimal::from_i64(9999).round(-1).to_f64(), 10000.0);
        assert_eq!(Decimal::from_i64(1234).round(-1).to_f64(), 1230.0);
        assert_eq!(Decimal::from_f64(1.5).round(0).to_f64(), 2.0);
    }
}
