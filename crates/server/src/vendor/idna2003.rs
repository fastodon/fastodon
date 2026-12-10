use std::fmt;

use unicode_normalization::UnicodeNormalization;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    Prohibited(char),
    ProhibitedBidirectional,
    Punycode,
    LabelTooLong(usize),
    EmptyLabel,
    AcePrefix,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Prohibited(c) => write!(f, "prohibited character {c:?}"),
            Self::ProhibitedBidirectional => f.write_str("prohibited bidirectional text"),
            Self::Punycode => f.write_str("punycode encoding failed"),
            Self::LabelTooLong(len) => write!(f, "label is {len} characters"),
            Self::EmptyLabel => write!(f, "empty label"),
            Self::AcePrefix => f.write_str("label begins with the ACE prefix"),
        }
    }
}

impl std::error::Error for Error {}

fn is_prohibited_bidirectional(s: &str) -> bool {
    if !s.contains(stringprep::tables::bidi_r_or_al) {
        return false;
    }

    if s.contains(stringprep::tables::bidi_l) {
        return true;
    }

    let mut chars = s.chars();
    match (chars.next(), s.chars().next_back()) {
        (Some(first), Some(last)) => {
            !stringprep::tables::bidi_r_or_al(first) || !stringprep::tables::bidi_r_or_al(last)
        }
        _ => false,
    }
}

/// Nameprep (RFC 3491) with unassigned code points allowed (`IDNA_ALLOW_UNASSIGNED`).
pub fn nameprep(s: &str) -> Result<String, Error> {
    let mapped = s
        .chars()
        .filter(|&c| !stringprep::tables::commonly_mapped_to_nothing(c))
        .flat_map(stringprep::tables::case_fold_for_nfkc);

    let normalized: String = mapped.nfkc().collect();

    if let Some(c) = normalized.chars().find(|&c| {
        stringprep::tables::non_ascii_space_character(c)
            || stringprep::tables::non_ascii_control_character(c)
            || stringprep::tables::private_use(c)
            || stringprep::tables::non_character_code_point(c)
            || stringprep::tables::surrogate_code(c)
            || stringprep::tables::inappropriate_for_plain_text(c)
            || stringprep::tables::inappropriate_for_canonical_representation(c)
            || stringprep::tables::change_display_properties_or_deprecated(c)
            || stringprep::tables::tagging_character(c)
    }) {
        return Err(Error::Prohibited(c));
    }

    if is_prohibited_bidirectional(&normalized) {
        return Err(Error::ProhibitedBidirectional);
    }

    Ok(normalized)
}

const ACE_PREFIX: &str = "xn--";

const MAX_LABEL_LENGTH: usize = 63;

/// The characters libidn reads as label separators (`DOTP`).
const LABEL_SEPARATORS: [char; 4] = ['.', '\u{3002}', '\u{FF0E}', '\u{FF61}'];

/// `Addressable::IDNA.to_ascii` (the native backend): a `.`-separated segment holding a NUL, or
/// of 64 or more characters, is kept as written; the others go through libidn's `toASCII` with
/// `IDNA_ALLOW_UNASSIGNED`.
pub fn to_ascii(domain: &str) -> Result<String, Error> {
    domain
        .split('.')
        .map(|segment| {
            let size = segment.chars().count();
            if segment.contains('\0') || size > MAX_LABEL_LENGTH {
                Ok(segment.to_owned())
            } else if size == 0 {
                Ok(String::new())
            } else {
                idna_to_ascii(segment)
            }
        })
        .collect::<Result<Vec<_>, _>>()
        .map(|labels| labels.join("."))
}

/// libidn's `idna_to_ascii_4z`: the labels between separators, an empty one allowed only last.
fn idna_to_ascii(input: &str) -> Result<String, Error> {
    let mut chars = input.chars();
    if let (Some(first), None) = (chars.next(), chars.next()) {
        if LABEL_SEPARATORS.contains(&first) {
            return Ok(".".to_owned());
        }
    }

    let labels: Vec<&str> = input.split(LABEL_SEPARATORS).collect();
    let last = labels.len() - 1;
    labels
        .iter()
        .enumerate()
        .map(|(index, label)| {
            if label.is_empty() && index == last {
                Ok(String::new())
            } else {
                to_ascii_label(label)
            }
        })
        .collect::<Result<Vec<_>, _>>()
        .map(|labels| labels.join("."))
}

fn has_ace_prefix(label: &str) -> bool {
    label
        .get(..ACE_PREFIX.len())
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(ACE_PREFIX))
}

/// ToASCII (RFC 3490 section 4.1) of one label, as libidn's `idna_to_ascii_4i`.
fn to_ascii_label(label: &str) -> Result<String, Error> {
    let prepped = if label.is_ascii() {
        label.to_owned()
    } else {
        nameprep(label)?
    };

    let ascii = if prepped.is_ascii() {
        prepped
    } else {
        if has_ace_prefix(&prepped) {
            return Err(Error::AcePrefix);
        }
        let encoded = punycode::encode(&prepped).map_err(|_| Error::Punycode)?;
        format!("{ACE_PREFIX}{encoded}")
    };

    match ascii.len() {
        0 => Err(Error::EmptyLabel),
        length if length > MAX_LABEL_LENGTH => Err(Error::LabelTooLong(length)),
        _ => Ok(ascii),
    }
}

/// `DISPLAY_CHANGING`, `LABEL_SEPARATORS` and `NOT_STD3`: a decoded label that would display
/// differently from what it encodes is shown encoded.
fn changes_display() -> &'static regex::Regex {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| {
        regex::Regex::new(
            r"[\p{Cc}\p{Cf}\p{Default_Ignorable_Code_Point}.\x{3002}\x{FF0E}\x{FF61}\x00-\x2C\x2E\x2F\x3A-\x40\x5B-\x60\x7B-\x7F]|\A-|-\z",
        )
        .expect("the display filters are valid")
    })
}

/// `Addressable::IDNA.to_unicode` (the native backend): libidn's `toUnicode` of each segment,
/// unless the decoded label would change how the domain displays.
pub fn to_unicode(domain: &str) -> String {
    domain
        .split('.')
        .map(|segment| {
            let size = segment.chars().count();
            if segment.contains('\0') || size == 0 || size > MAX_LABEL_LENGTH {
                return segment.to_owned();
            }
            // libidn splits on the other separators and joins with `.`, which `LABEL_SEPARATORS`
            // then refuses.
            if segment.contains(LABEL_SEPARATORS) {
                return segment.to_owned();
            }
            let decoded = to_unicode_label(segment);
            if changes_display().is_match(&decoded) {
                segment.to_owned()
            } else {
                decoded
            }
        })
        .collect::<Vec<_>>()
        .join(".")
}

/// ToUnicode (RFC 3490 section 4.2) of one label, as libidn's `idna_to_unicode_44i`: any
/// failure returns the label as written.
fn to_unicode_label(label: &str) -> String {
    let prepped = if label.is_ascii() {
        label.to_owned()
    } else {
        match nameprep(label) {
            Ok(prepped) => prepped,
            Err(_) => return label.to_owned(),
        }
    };

    if !has_ace_prefix(&prepped) {
        return label.to_owned();
    }

    let Ok(decoded) = punycode::decode(&prepped[ACE_PREFIX.len()..]) else {
        return label.to_owned();
    };

    match to_ascii_label(&decoded) {
        Ok(reencoded) if reencoded.eq_ignore_ascii_case(&prepped) => decoded,
        _ => label.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn to_unicode_matches_libidn() {
        let cases = [
            ("xn--mnchen-3ya.de", "münchen.de"),
            ("XN--MNCHEN-3YA.DE", "MüNCHEN.DE"),
            ("Xn--Mnchen-3ya.DE", "München.DE"),
            ("example.com", "example.com"),
            ("EXAMPLE.COM", "EXAMPLE.COM"),
            ("xn--80akhbyknj4f.xn--p1ai", "испытание.рф"),
            ("a.xn--nxasmq6b.b", "a.βόλοσ.b"),
            ("xn--.de", "xn--.de"),
            ("xn----.de", "xn----.de"),
            ("xn--a.de", "xn--a.de"),
            ("xn--zzz.de", "箥.de"),
            ("", ""),
            ("..", ".."),
            ("a.", "a."),
            ("a..b", "a..b"),
            ("trailing.", "trailing."),
            ("münchen.de", "münchen.de"),
            ("MÜNCHEN.DE", "MÜNCHEN.DE"),
            ("xn--mnchen-3ya", "münchen"),
            ("xn--espaol-zwa", "español"),
            ("plain", "plain"),
            ("xn--bad!!!", "xn--bad!!!"),
            ("xn--0000", "xn--0000"),
            ("mixedXN--case", "mixedXN--case"),
            ("foo.xn--p1ai.bar", "foo.рф.bar"),
        ];
        for (input, expected) in cases {
            assert_eq!(to_unicode(input), expected, "to_unicode({input:?})");
        }
    }

    #[test]
    fn ascii_labels_pass_through_with_their_case() {
        assert_eq!(to_ascii("example.com").unwrap(), "example.com");
        assert_eq!(to_ascii("EXAMPLE.COM").unwrap(), "EXAMPLE.COM");
        assert_eq!(to_ascii("ExAmPlE.cOm").unwrap(), "ExAmPlE.cOm");
    }

    #[test]
    fn idna2003_maps_the_deviation_characters() {
        assert_eq!(to_ascii("faß.de").unwrap(), "fass.de");
        assert_eq!(to_ascii("straße.de").unwrap(), "strasse.de");
    }

    #[test]
    fn zero_width_joiners_are_mapped_to_nothing() {
        assert_eq!(to_ascii("a\u{200c}b.com").unwrap(), "ab.com");
        assert_eq!(to_ascii("a\u{200d}b.com").unwrap(), "ab.com");
    }

    #[test]
    fn unassigned_code_points_are_allowed() {
        assert_eq!(to_ascii("ẞ.de").unwrap(), "xn--kkg.de");
        assert_eq!(to_ascii("🎉.com").unwrap(), "xn--dk8h.com");

        assert!(stringprep::nameprep("ẞ").is_err());
        assert!(stringprep::nameprep("🎉").is_err());
    }

    #[test]
    fn encodes_international_domains() {
        assert_eq!(to_ascii("exämple.com").unwrap(), "xn--exmple-cua.com");
        assert_eq!(to_ascii("日本.jp").unwrap(), "xn--wgv71a.jp");
        assert_eq!(to_ascii("münchen.de").unwrap(), "xn--mnchen-3ya.de");
    }

    #[test]
    fn an_overlong_encoded_label_is_rejected() {
        let long = format!("{}.com", "ä".repeat(63));
        assert!(matches!(to_ascii(&long), Err(Error::LabelTooLong(_))));
    }
}
