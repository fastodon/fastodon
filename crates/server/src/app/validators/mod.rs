pub use mastodon_data::reaction_emoji_data;

use crate::vendor::ruby_string::is_blank;
use unicode_segmentation::UnicodeSegmentation;

pub mod domain_validator;
pub mod email_address;

use crate::app::lib::extractor::{self, Entity};

pub fn grapheme_count(text: &str) -> usize {
    text.graphemes(true).count()
}

pub mod status_length {
    use super::*;

    pub const MAX_CHARS: usize = 500;
    pub const URL_PLACEHOLDER_CHARS: usize = 23;
    pub const URL_PLACEHOLDER: &str = "xxxxxxxxxxxxxxxxxxxxxxx";

    pub fn countable_text(text: &str) -> String {
        if is_blank(text) {
            return String::new();
        }

        let mut entities: Vec<Entity> = Vec::new();
        entities.extend(extractor::extract_urls(text).into_iter().map(Entity::Url));
        entities.extend(
            extractor::extract_mentions(text)
                .into_iter()
                .map(Entity::Mention),
        );

        let entities = extractor::remove_overlapping_entities(entities);

        rewrite_entities(text, &entities)
    }

    fn rewrite_entities(text: &str, entities: &[Entity]) -> String {
        let chars: Vec<char> = text.chars().collect();
        let mut result = String::with_capacity(text.len());
        let mut last = 0usize;

        for entity in entities {
            let [start, end] = entity.indices();

            result.extend(chars[last.min(chars.len())..start.min(chars.len())].iter());

            match entity {
                Entity::Url(_) => result.push_str(URL_PLACEHOLDER),
                Entity::Mention(mention) => {
                    let local = mention.screen_name.split('@').next().unwrap_or("");
                    result.push('@');
                    result.push_str(local);
                }
                Entity::Hashtag(_) => {}
            }

            last = end;
        }

        result.extend(chars[last.min(chars.len())..].iter());
        result
    }

    pub fn combined_text(spoiler_text: &str, text: &str) -> String {
        format!("{spoiler_text}{}", countable_text(text))
    }

    pub fn is_too_long(spoiler_text: &str, text: &str) -> bool {
        grapheme_count(&combined_text(spoiler_text, text)) > MAX_CHARS
    }
}

pub mod note_length {
    use super::*;
    use fancy_regex::Captures;

    /// `NoteLengthValidator#countable_text`: every UTS #58 link (overlaps included, sorted by
    /// start) becomes the URL placeholder, then each mention is cut down to `@username`.
    pub fn countable_text(value: Option<&str>) -> String {
        let Some(value) = value else {
            return String::new();
        };

        let mut entities = extractor::extract_urls(value);
        entities.sort_by_key(|entity| entity.indices[0]);

        let chars: Vec<char> = value.chars().collect();
        let mut result = String::with_capacity(value.len());
        let mut last = 0usize;
        for entity in &entities {
            let [start, end] = entity.indices;
            if last < start {
                result.extend(&chars[last..start]);
            }
            result.push_str(status_length::URL_PLACEHOLDER);
            last = end;
        }
        result.extend(&chars[last.min(chars.len())..]);

        crate::models::account::mention_re()
            .replace_all(&result, |caps: &Captures<'_, str>| {
                format!("@{}", caps.get(2).map_or("", |m| m.as_str()))
            })
            .into_owned()
    }

    pub fn is_too_long(value: Option<&str>, maximum: usize) -> bool {
        grapheme_count(&countable_text(value)) > maximum
    }
}

pub mod poll_options {
    use super::*;

    pub const MAX_OPTIONS: usize = 4;
    pub const MAX_OPTION_CHARS: usize = 50;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Error {
        TooFewOptions,
        TooManyOptions,
        OverCharacterLimit,
        DuplicateOptions,
    }

    pub fn validate<S: AsRef<str>>(options: &[S]) -> Vec<Error> {
        let mut errors = Vec::new();

        if options.len() <= 1 {
            errors.push(Error::TooFewOptions);
        }

        if options.len() > MAX_OPTIONS {
            errors.push(Error::TooManyOptions);
        }

        if options
            .iter()
            .any(|option| grapheme_count(option.as_ref()) > MAX_OPTION_CHARS)
        {
            errors.push(Error::OverCharacterLimit);
        }

        let mut seen: Vec<&str> = Vec::with_capacity(options.len());
        for option in options {
            if !seen.contains(&option.as_ref()) {
                seen.push(option.as_ref());
            }
        }

        if seen.len() != options.len() {
            errors.push(Error::DuplicateOptions);
        }

        errors
    }
}

pub mod poll_expiration {
    pub const MAX_EXPIRATION: i64 = 2_629_746;
    pub const MIN_EXPIRATION: i64 = 300;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Error {
        DurationTooLong,
        DurationTooShort,
    }

    pub fn validate(expires_at: Option<i64>, now: i64) -> Vec<Error> {
        let Some(expires_at) = expires_at else {
            return Vec::new();
        };

        let mut errors = Vec::new();
        let delta = expires_at - now;

        if delta > MAX_EXPIRATION {
            errors.push(Error::DurationTooLong);
        }

        if delta < MIN_EXPIRATION {
            errors.push(Error::DurationTooShort);
        }

        errors
    }
}

pub mod url {
    pub const VALID_SCHEMES: [&str; 2] = ["http", "https"];

    pub fn is_compliant(value: &str) -> bool {
        let Ok(parsed) = crate::vendor::addressable_uri::Uri::parse(value.as_bytes()) else {
            return false;
        };

        let scheme = parsed.scheme().unwrap_or_default();

        if !VALID_SCHEMES.contains(&scheme) {
            return false;
        }

        parsed
            .host()
            .is_some_and(|host| !crate::vendor::ruby_string::is_blank(host))
    }
}

pub mod language {
    pub fn is_valid_locale(value: &str, supported: &[&str]) -> bool {
        !crate::vendor::ruby_string::is_blank(value) && supported.contains(&value)
    }

    pub fn is_valid<S: AsRef<str>>(
        value: Option<&[S]>,
        scalar: Option<&str>,
        supported: &[&str],
    ) -> bool {
        match (value, scalar) {
            (Some(list), _) => list
                .iter()
                .all(|entry| is_valid_locale(entry.as_ref(), supported)),
            (None, Some(scalar)) => is_valid_locale(scalar, supported),
            (None, None) => true,
        }
    }
}

pub fn profile_fields_have_labels(fields: &[(String, String)]) -> bool {
    fields.is_empty()
        || !fields
            .iter()
            .any(|(name, value)| is_blank(name) && !is_blank(value))
}

pub const REGISTRATION_FORM_MIN_TIME: i64 = 3;

pub fn registration_was_too_fast(form_time: Option<i64>, now: i64) -> bool {
    form_time.is_some_and(|at| at > now - REGISTRATION_FORM_MIN_TIME)
}

pub fn is_below_age_limit(date_of_birth: Option<i64>, now: i64, min_age_years: i64) -> bool {
    const YEAR: i64 = 31_556_952;

    date_of_birth.is_some_and(|born| born > now - min_age_years * YEAR)
}

pub mod follow_limit {
    pub const DEFAULT_LIMIT: i64 = 7_500;

    pub const DEFAULT_RATIO: f64 = 1.1;

    pub fn limit_for_account(
        following_count: i64,
        followers_count: i64,
        limit: i64,
        ratio: f64,
    ) -> i128 {
        let limit = i128::from(limit);
        if i128::from(following_count) < limit {
            limit
        } else {
            ((followers_count as f64 * ratio).round() as i128).max(limit)
        }
    }

    pub fn limit_reached(
        following_count: i64,
        followers_count: i64,
        limit: i64,
        ratio: f64,
    ) -> bool {
        i128::from(following_count)
            >= limit_for_account(following_count, followers_count, limit, ratio)
    }

    pub fn is_rejected(
        account_local: Option<bool>,
        following_count: i64,
        followers_count: i64,
        limit: i64,
        ratio: f64,
    ) -> bool {
        matches!(account_local, Some(true))
            && limit_reached(following_count, followers_count, limit, ratio)
    }
}

pub mod status_pin {
    pub const PIN_LIMIT: i64 = 5;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Error {
        Reblog,
        Ownership,
        Direct,
        Limit,
    }

    pub fn validate(
        status_reblog: bool,
        account_id: i64,
        status_account_id: i64,
        status_direct: bool,
        pin_count: i64,
        account_local: bool,
    ) -> Vec<Error> {
        let mut errors = Vec::new();

        if status_reblog {
            errors.push(Error::Reblog);
        }

        if account_id != status_account_id {
            errors.push(Error::Ownership);
        }

        if status_direct {
            errors.push(Error::Direct);
        }

        if pin_count >= PIN_LIMIT && account_local {
            errors.push(Error::Limit);
        }

        errors
    }
}

pub mod vote {
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Error {
        Expired,
        InvalidChoice,
        SelfVote,
        AlreadyVoted,
    }

    pub fn validate(
        poll_expired: bool,
        choice: Option<i64>,
        options_size: i64,
        account_id: i64,
        poll_account_id: i64,
        already_voted: bool,
    ) -> Vec<Error> {
        let mut errors = Vec::new();

        if poll_expired {
            errors.push(Error::Expired);
        }

        let invalid_choice = match choice {
            Some(choice) => choice < 0 || choice >= options_size,
            None => true,
        };
        if invalid_choice {
            errors.push(Error::InvalidChoice);
        }

        if account_id == poll_account_id {
            errors.push(Error::SelfVote);
        }

        if already_voted {
            errors.push(Error::AlreadyVoted);
        }

        errors
    }
}

pub mod user_email {
    use regex::RegexBuilder;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Error {
        Blocked,
        Taken,
    }

    pub fn not_allowed_through_configuration(email: &str, allowlist: &str) -> bool {
        if crate::vendor::ruby_string::is_blank(allowlist) {
            return false;
        }

        let domains = allowlist.replace('.', "\\.");
        let pattern = format!("@(.+\\.)?({domains})$");

        match RegexBuilder::new(&pattern)
            .case_insensitive(true)
            .multi_line(true)
            .build()
        {
            Ok(re) => !re.is_match(email),
            Err(_) => true,
        }
    }

    pub fn disallowed_through_configuration(email: &str, denylist: &str) -> bool {
        if crate::vendor::ruby_string::is_blank(denylist) {
            return false;
        }

        let domains = denylist.replace('.', "\\.");
        let pattern = format!("@(.+\\.)?({domains})");

        match RegexBuilder::new(&pattern)
            .case_insensitive(true)
            .multi_line(true)
            .build()
        {
            Ok(re) => re.is_match(email),
            Err(_) => false,
        }
    }

    pub fn validate(
        valid_invitation: bool,
        email: Option<&str>,
        email_domain_blocked: bool,
        allowlist: &str,
        denylist: &str,
        canonical_email_blocked: bool,
    ) -> Vec<Error> {
        let mut errors = Vec::new();

        if valid_invitation || crate::vendor::ruby_string::is_nil_or_blank(email) {
            return errors;
        }

        let email = email.expect("checked non-blank above");

        let blocked_provider = email_domain_blocked
            || disallowed_through_configuration(email, denylist)
            || not_allowed_through_configuration(email, allowlist);

        if blocked_provider {
            errors.push(Error::Blocked);
        }

        if canonical_email_blocked {
            errors.push(Error::Taken);
        }

        errors
    }
}

pub mod reaction {
    use std::collections::HashSet;
    use std::sync::OnceLock;

    pub const LIMIT: i64 = 8;

    fn supported_emojis() -> &'static HashSet<&'static str> {
        static SET: OnceLock<HashSet<&'static str>> = OnceLock::new();
        SET.get_or_init(|| {
            super::reaction_emoji_data::SUPPORTED_EMOJIS
                .iter()
                .copied()
                .collect()
        })
    }

    pub fn is_unicode_emoji(name: &str) -> bool {
        supported_emojis().contains(name)
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Error {
        UnrecognizedEmoji,
        LimitReached,
    }

    pub fn validate(
        name: Option<&str>,
        custom_emoji_present: bool,
        is_new_reaction: bool,
        distinct_other_name_count: i64,
    ) -> Vec<Error> {
        let mut errors = Vec::new();

        let Some(name) = name else {
            return errors;
        };
        if crate::vendor::ruby_string::is_blank(name) {
            return errors;
        }

        if !custom_emoji_present && !is_unicode_emoji(name) {
            errors.push(Error::UnrecognizedEmoji);
        }

        if is_new_reaction && distinct_other_name_count >= LIMIT {
            errors.push(Error::LimitReached);
        }

        errors
    }
}

pub mod unique_username {
    use sqlx::PgPool;

    use crate::error::AppResult;

    pub fn is_taken(username: Option<&str>, scope_exists: bool) -> bool {
        !crate::vendor::ruby_string::is_nil_or_blank(username) && scope_exists
    }

    pub async fn is_taken_db(
        pool: &PgPool,
        username: Option<&str>,
        domain: Option<&str>,
        exclude_id: Option<i64>,
    ) -> AppResult<bool> {
        if crate::vendor::ruby_string::is_nil_or_blank(username) {
            return Ok(false);
        }
        Ok(sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS (SELECT 1 FROM accounts \
             WHERE lower(username) = lower($1) \
               AND lower(domain) IS NOT DISTINCT FROM lower($2) \
               AND ($3::bigint IS NULL OR id <> $3))",
        )
        .bind(username)
        .bind(domain)
        .bind(exclude_id)
        .fetch_one(pool)
        .await?)
    }
}

pub mod unreserved_username {
    use sqlx::PgPool;

    use crate::error::AppResult;
    use crate::models::username_block;

    // Deviation: upstream also reserves a username that has an account in
    // `PAM_CONTROLLED_SERVICE` when PAM is enabled. PAM is not ported, so only username blocks
    // reserve one.
    pub fn is_reserved(username: Option<&str>, username_blocked: bool) -> bool {
        let Some(username) = username else {
            return false;
        };
        if crate::vendor::ruby_string::is_blank(username) {
            return false;
        }
        username_blocked
    }

    pub async fn is_reserved_db(pool: &PgPool, username: Option<&str>) -> AppResult<bool> {
        let Some(username) = username else {
            return Ok(false);
        };
        if crate::vendor::ruby_string::is_blank(username) {
            return Ok(false);
        }
        username_block::matches(pool, username, false).await
    }
}

pub mod existing_username {
    use sqlx::PgPool;

    use crate::app::lib::tag_manager::TagManager;
    use crate::error::AppResult;
    use crate::models::account;

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Candidate {
        pub source: String,
        pub username: String,
        pub domain: Option<String>,
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum Error {
        NotFoundMultiple(Vec<String>),
        NotFound,
    }

    fn ruby_split(value: &str, separator: char) -> Vec<&str> {
        let mut parts: Vec<&str> = value.split(separator).collect();
        while parts.last().is_some_and(|part| part.is_empty()) {
            parts.pop();
        }
        parts
    }

    pub fn candidates(value: &str, tag_manager: &TagManager) -> Vec<Candidate> {
        ruby_split(value, ',')
            .into_iter()
            .filter_map(|source| {
                let trimmed = crate::vendor::ruby_string::strip(source);
                let rest = trimmed.strip_prefix('@').unwrap_or(trimmed);
                let (username, domain) = match rest.split_once('@') {
                    Some((username, domain)) => (username, Some(domain)),
                    None => (rest, None),
                };
                let domain = if tag_manager.local_domain(domain) {
                    None
                } else {
                    domain
                };
                if crate::vendor::ruby_string::is_blank(username) {
                    return None;
                }
                Some(Candidate {
                    source: source.to_owned(),
                    username: username.to_owned(),
                    domain: domain.map(str::to_owned),
                })
            })
            .collect()
    }

    pub fn validate(
        value: Option<&str>,
        candidates: &[Candidate],
        found: &[bool],
        multiple: bool,
    ) -> Option<Error> {
        let value = value?;
        if crate::vendor::ruby_string::is_blank(value) {
            return None;
        }

        let missing: Vec<String> = candidates
            .iter()
            .zip(found)
            .filter(|(_, found)| !**found)
            .map(|(candidate, _)| candidate.source.clone())
            .collect();

        if multiple {
            (!missing.is_empty()).then_some(Error::NotFoundMultiple(missing))
        } else if !missing.is_empty() || candidates.len() > 1 {
            Some(Error::NotFound)
        } else {
            None
        }
    }

    pub async fn validate_db(
        pool: &PgPool,
        value: Option<&str>,
        tag_manager: &TagManager,
        multiple: bool,
    ) -> AppResult<Option<Error>> {
        let Some(value) = value else {
            return Ok(None);
        };
        if crate::vendor::ruby_string::is_blank(value) {
            return Ok(None);
        }
        let candidates = candidates(value, tag_manager);
        let mut found = Vec::with_capacity(candidates.len());
        for candidate in &candidates {
            found.push(
                account::find_remote(pool, &candidate.username, candidate.domain.as_deref())
                    .await?
                    .is_some(),
            );
        }
        Ok(validate(Some(value), &candidates, &found, multiple))
    }
}

pub mod disallowed_hashtags {
    use sqlx::PgPool;

    use crate::app::lib::extractor;
    use crate::error::AppResult;
    use crate::models::tag;

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Error {
        pub names: Vec<String>,
    }

    pub fn extracted_names(text: &str) -> Vec<String> {
        extractor::extract_hashtags(text)
            .into_iter()
            .map(|hashtag| hashtag.hashtag)
            .collect()
    }

    pub fn validate(local: bool, reblog: bool, unusable_names: &[String]) -> Option<Error> {
        if !local || reblog || unusable_names.is_empty() {
            return None;
        }
        Some(Error {
            names: unusable_names.to_vec(),
        })
    }

    pub async fn validate_db(
        pool: &PgPool,
        local: bool,
        reblog: bool,
        text: &str,
    ) -> AppResult<Option<Error>> {
        if !local || reblog {
            return Ok(None);
        }
        let names = extracted_names(text);
        if names.is_empty() {
            return Ok(None);
        }
        let unusable: Vec<String> = tag::TagRow::matching_names(pool, &names)
            .await?
            .into_iter()
            .filter(|row| !row.is_usable())
            .map(|row| row.name)
            .collect();
        Ok(validate(local, reblog, &unusable))
    }
}

pub mod email_mx {
    use crate::vendor::addressable_host;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Error {
        Invalid,
        Unreachable,
        Blocked,
    }

    pub fn domain_of(value: &str) -> Option<String> {
        let (_, domain) = value.split_once('@')?;
        addressable_host::normalize_domain(Some(domain))
            .ok()
            .flatten()
    }

    pub fn on_allowlist(domain: &str, allowlist: &str) -> bool {
        !crate::vendor::ruby_string::is_blank(allowlist) && allowlist.contains(domain)
    }

    pub fn validate(
        value: Option<&str>,
        allowlist: &str,
        resolved_ip_count: usize,
        domain_blocked: bool,
    ) -> Option<Error> {
        let value = value?;
        if crate::vendor::ruby_string::is_blank(value) {
            return None;
        }

        let Some(domain) = domain_of(value) else {
            return Some(Error::Invalid);
        };
        if crate::vendor::ruby_string::is_blank(&domain) || domain.contains("..") {
            return Some(Error::Invalid);
        }
        if on_allowlist(&domain, allowlist) {
            return None;
        }
        if resolved_ip_count == 0 {
            return Some(Error::Unreachable);
        }
        domain_blocked.then_some(Error::Blocked)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn graphemes_are_counted_not_codepoints() {
        assert_eq!(grapheme_count("abc"), 3);
        assert_eq!(grapheme_count("é"), 1);
        assert_eq!(grapheme_count("\u{65}\u{301}"), 1);
        assert_eq!(grapheme_count("\u{1F1EF}\u{1F1F5}"), 1);
        assert_eq!(
            grapheme_count("\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}"),
            1
        );
        assert_eq!(grapheme_count("\r\n"), 1);
    }

    #[test]
    fn a_url_costs_a_fixed_width() {
        assert_eq!(
            status_length::countable_text("https://example.com/very/long/path"),
            status_length::URL_PLACEHOLDER
        );
        assert!(!status_length::is_too_long(
            "",
            &format!("{} https://example.com/x", "a".repeat(476))
        ));
        assert!(status_length::is_too_long(
            "",
            &format!("{} https://example.com/x", "a".repeat(477))
        ));
        let glued = format!("{}https://example.com/x", "a".repeat(477));
        assert_eq!(status_length::countable_text(&glued), glued);
    }

    #[test]
    fn a_mention_costs_only_its_local_part() {
        assert_eq!(
            status_length::countable_text("@alice@remote.example"),
            "@alice"
        );
        assert_eq!(
            status_length::countable_text("@alice @bob@remote.example"),
            "@alice @bob"
        );
    }

    #[test]
    fn an_unrecognised_url_counts_in_full() {
        assert_eq!(status_length::countable_text("example.com"), "example.com");
        assert_eq!(
            status_length::countable_text("notaurl://example.com"),
            "notaurl://example.com"
        );
    }

    #[test]
    fn the_spoiler_counts_against_the_same_limit() {
        assert!(!status_length::is_too_long(
            &"a".repeat(100),
            &"b".repeat(400)
        ));
        assert!(status_length::is_too_long(
            &"a".repeat(100),
            &"b".repeat(401)
        ));
    }

    #[test]
    fn poll_options_report_every_failure() {
        use poll_options::{validate, Error};

        assert_eq!(validate(&["one"]), [Error::TooFewOptions]);
        assert!(validate(&["one", "two"]).is_empty());
        assert_eq!(
            validate(&["a", "b", "c", "d", "e"]),
            [Error::TooManyOptions]
        );
        assert_eq!(validate(&["same", "same"]), [Error::DuplicateOptions]);
        assert_eq!(validate(&["x"; 1]), [Error::TooFewOptions]);
        assert_eq!(
            validate(&["same", "same", "same", "same", "same"]),
            [Error::TooManyOptions, Error::DuplicateOptions]
        );
    }

    #[test]
    fn poll_option_length_is_in_graphemes() {
        use poll_options::{validate, Error};

        let long = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}".repeat(51);
        assert!(validate(&[long.as_str(), "b"]).contains(&Error::OverCharacterLimit));

        let ok = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}".repeat(50);
        assert!(!validate(&[ok.as_str(), "b"]).contains(&Error::OverCharacterLimit));
    }

    #[test]
    fn poll_expiration_bounds() {
        use poll_expiration::{validate, Error};
        let now = 1_000_000_000;

        assert!(validate(None, now).is_empty());
        assert!(validate(Some(now + 3600), now).is_empty());
        assert_eq!(validate(Some(now + 299), now), [Error::DurationTooShort]);
        assert!(validate(Some(now + 300), now).is_empty());
        assert_eq!(
            validate(Some(now + poll_expiration::MAX_EXPIRATION + 1), now),
            [Error::DurationTooLong]
        );
    }

    #[test]
    fn url_validation_needs_scheme_and_host() {
        assert!(url::is_compliant("https://example.com"));
        assert!(url::is_compliant("http://example.com"));
        assert!(!url::is_compliant("ftp://example.com"));
        assert!(!url::is_compliant("example.com"));
        assert!(!url::is_compliant(""));
    }

    #[test]
    fn locale_validation_is_case_sensitive_and_exact() {
        let supported = ["en", "de", "zh-CN"];

        assert!(language::is_valid_locale("en", &supported));
        assert!(!language::is_valid_locale("EN", &supported));
        assert!(!language::is_valid_locale("en-GB", &supported));
        assert!(!language::is_valid_locale("", &supported));

        assert!(language::is_valid::<&str>(None, None, &supported));
        assert!(language::is_valid::<&str>(Some(&[]), None, &supported));
        assert!(language::is_valid(Some(&["en", "de"]), None, &supported));
        assert!(!language::is_valid(Some(&["en", "xx"]), None, &supported));
    }

    #[test]
    fn a_field_with_a_value_needs_a_label() {
        assert!(profile_fields_have_labels(&[]));
        assert!(profile_fields_have_labels(&[(
            "name".into(),
            "value".into()
        )]));
        assert!(!profile_fields_have_labels(&[("".into(), "value".into())]));
        assert!(profile_fields_have_labels(&[("".into(), "".into())]));
    }
}
