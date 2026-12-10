use super::attachment::{Attachment, Error, Options, UrlOverrides};
use super::interpolations;

pub fn url_for(
    attachment: &Attachment,
    options: &Options,
    style: &str,
    overrides: UrlOverrides,
) -> Result<String, Error> {
    url_for_inner(attachment, options, style, overrides, false)
}

pub(super) fn url_for_inner(
    attachment: &Attachment,
    options: &Options,
    style: &str,
    overrides: UrlOverrides,
    in_url: bool,
) -> Result<String, Error> {
    let pattern = if attachment.original_filename.is_none() {
        &options.default_url
    } else {
        &options.url
    };

    let interpolated = if in_url {
        interpolations::interpolate_guarded(pattern, attachment, options, style)?
    } else {
        interpolations::interpolate(pattern, attachment, options, style)?
    };

    let escaped = if overrides.escape.unwrap_or(options.escape_url) {
        escape_url(&interpolated)
    } else {
        interpolated
    };

    Ok(timestamp_as_needed(
        escaped,
        attachment,
        overrides.timestamp.unwrap_or(options.use_timestamp),
    ))
}

fn timestamp_as_needed(url: String, attachment: &Attachment, timestamp: bool) -> String {
    if !timestamp {
        return url;
    }
    let Some(updated_at) = attachment.updated_at else {
        return url;
    };
    let delimiter = if has_query_assignment(&url) { '&' } else { '?' };
    format!("{url}{delimiter}{updated_at}")
}

fn has_query_assignment(url: &str) -> bool {
    let Some(mark) = url.find('?') else {
        return false;
    };
    let rest = &url[mark + 1..];
    rest.char_indices()
        .any(|(index, c)| c == '=' && index > 0 && !rest[..index].contains('\n'))
}

fn is_url_safe(byte: u8) -> bool {
    matches!(
        byte,
        b'!' | b'$'
            | b'&'
            | b'\''
            | b'*'
            | b','
            | b'-'
            | b'.'
            | b'/'
            | b'0'..=b'9'
            | b':'
            | b';'
            | b'='
            | b'@'
            | b'A'..=b'Z'
            | b'_'
            | b'a'..=b'z'
            | b'~'
    )
}

pub fn escape_url(url: &str) -> String {
    let mut out = String::with_capacity(url.len());
    for byte in url.bytes() {
        if is_url_safe(byte) {
            out.push(byte as char);
        } else {
            crate::vendor::hex::push_percent_upper(&mut out, byte);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_keep_set_is_the_measured_one() {
        let kept: String = (0u8..=0x7f)
            .filter(|byte| is_url_safe(*byte))
            .map(char::from)
            .collect();
        assert_eq!(
            kept,
            "!$&'*,-./0123456789:;=@ABCDEFGHIJKLMNOPQRSTUVWXYZ_abcdefghijklmnopqrstuvwxyz~"
        );
    }

    #[test]
    fn percent_is_escaped_again_and_slash_is_not_escaped() {
        assert_eq!(escape_url("a%20b"), "a%2520b");
        assert_eq!(escape_url("a/b"), "a/b");
    }

    #[test]
    fn the_generators_own_pass_catches_what_rfc_2396_keeps() {
        assert_eq!(escape_url("a?b(c)[d]+e"), "a%3Fb%28c%29%5Bd%5D%2Be");
    }

    #[test]
    fn non_ascii_is_utf8_percent_encoded_uppercase() {
        assert_eq!(escape_url("\u{2603}"), "%E2%98%83");
        assert_eq!(escape_url("\u{fc}"), "%C3%BC");
    }

    #[test]
    fn the_timestamp_delimiter_needs_an_existing_assignment() {
        assert!(has_query_assignment("/a?b=c"));
        assert!(!has_query_assignment("/a?bc"));
        assert!(!has_query_assignment("/a?=c"));
        assert!(!has_query_assignment("/a"));
    }
}
