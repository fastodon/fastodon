pub const POLICY_FLAGS: [(&str, u32); 5] = [
    ("unsupported_policy", 1 << 0),
    ("public", 1 << 1),
    ("followers", 1 << 2),
    ("following", 1 << 3),
    ("disabled", 1 << 4),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SubPolicy {
    bitmap: u32,
}

impl SubPolicy {
    pub fn new(bitmap: u32) -> Self {
        Self { bitmap }
    }

    pub fn bitmap(self) -> u32 {
        self.bitmap
    }

    fn anybits(self, mask: u32) -> bool {
        self.bitmap & mask != 0
    }

    pub fn as_keys(self) -> Vec<&'static str> {
        POLICY_FLAGS
            .iter()
            .filter(|(_, flag)| self.anybits(*flag))
            .map(|(key, _)| *key)
            .collect()
    }

    pub fn missing(self) -> bool {
        self.bitmap == 0
    }

    pub fn unsupported_policy(self) -> bool {
        self.anybits(POLICY_FLAGS[0].1)
    }

    pub fn public(self) -> bool {
        self.anybits(POLICY_FLAGS[1].1)
    }

    pub fn followers(self) -> bool {
        self.anybits(POLICY_FLAGS[2].1)
    }

    pub fn following(self) -> bool {
        self.anybits(POLICY_FLAGS[3].1)
    }

    pub fn disabled(self) -> bool {
        self.anybits(POLICY_FLAGS[4].1)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InteractionPolicy {
    bitmap: u32,
    automatic: SubPolicy,
    manual: SubPolicy,
}

impl InteractionPolicy {
    pub fn new(bitmap: u32) -> Self {
        Self {
            bitmap,

            automatic: SubPolicy::new(bitmap >> 16),
            manual: SubPolicy::new(bitmap & 0xFFFF),
        }
    }

    pub fn from_i64(bitmap: i64) -> Self {
        Self::new(bitmap as u64 as u32)
    }

    pub fn bitmap(self) -> u32 {
        self.bitmap
    }

    pub fn automatic(self) -> SubPolicy {
        self.automatic
    }

    pub fn manual(self) -> SubPolicy {
        self.manual
    }
}

pub struct AccountUris<'a> {
    pub followers_url: &'a str,
    pub following_url: &'a str,
    pub actor_uri: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnedAccountUris {
    pub followers_url: String,
    pub following_url: String,
    pub actor_uri: String,
}

impl OwnedAccountUris {
    pub async fn load(
        pool: &sqlx::PgPool,
        routes: &crate::config::Routes,
        account_id: i64,
    ) -> crate::error::AppResult<Self> {
        let account = crate::models::account::find(pool, account_id).await?;
        Ok(Self::from_account(&account, routes))
    }

    pub fn from_account(
        account: &crate::models::account::AccountRow,
        routes: &crate::config::Routes,
    ) -> Self {
        use crate::app::lib::activitypub_tag_manager::{AccountRef, Target, Uris};

        let account_ref = AccountRef {
            id: account.id,
            username: account.username.clone(),
            local: account.is_local(),
            instance_actor: account.is_instance_actor(),
            numeric_ap_id: account.is_numeric_ap_id(),
            uri: Some(account.uri.clone()),
            url: account.url.clone(),
            followers_url: Some(account.followers_url.clone()),
        };
        let actor_uri = Uris::new(routes.clone())
            .uri_for(&Target::Account(account_ref))
            .unwrap_or_default();

        Self {
            followers_url: account.followers_url.clone(),
            following_url: account.following_url.clone(),
            actor_uri,
        }
    }

    pub fn as_borrowed(&self) -> AccountUris<'_> {
        AccountUris {
            followers_url: &self.followers_url,
            following_url: &self.following_url,
            actor_uri: &self.actor_uri,
        }
    }
}

const PUBLIC_URIS: [&str; 3] = [
    "as:Public",
    "Public",
    "https://www.w3.org/ns/activitystreams#Public",
];

pub fn parse_bitmap(json: Option<&serde_json::Value>, account: &AccountUris) -> i64 {
    if json_blank(json) {
        return 0;
    }

    let field = |name: &str| json.and_then(|j| j.get(name));
    let automatic = subpolicy(field("automaticApproval"), account);
    let manual = subpolicy(field("manualApproval"), account);
    ((automatic as i64) << 16) | (manual as i64)
}

pub async fn parse_bitmap_for_account(
    pool: &sqlx::PgPool,
    routes: &crate::config::Routes,
    account_id: i64,
    json: Option<&serde_json::Value>,
) -> crate::error::AppResult<i64> {
    let account = OwnedAccountUris::load(pool, routes, account_id).await?;
    Ok(parse_bitmap(json, &account.as_borrowed()))
}

fn subpolicy(partial: Option<&serde_json::Value>, account: &AccountUris) -> u32 {
    use serde_json::Value;

    let mut strings: Vec<String> = Vec::new();
    let mut has_other = false;
    match partial {
        None | Some(Value::Null) => {}
        Some(Value::String(s)) => strings.push(s.clone()),
        Some(Value::Array(items)) => {
            for item in items {
                match item {
                    Value::String(s) if !strings.contains(s) => strings.push(s.clone()),
                    Value::String(_) => {}
                    _ => has_other = true,
                }
            }
        }

        Some(Value::Object(map)) => has_other = !map.is_empty(),

        Some(_) => has_other = true,
    }

    let [unsupported, public, followers, following, disabled] = POLICY_FLAGS.map(|(_, flag)| flag);

    let mut flags = 0u32;

    if PUBLIC_URIS
        .iter()
        .any(|uri| remove_first(&mut strings, uri))
    {
        flags |= public;
    }
    if remove_first(&mut strings, account.followers_url) {
        flags |= followers;
    }
    if remove_first(&mut strings, account.following_url) {
        flags |= following;
    }
    let includes_target = remove_first(&mut strings, account.actor_uri);

    if !strings.is_empty() || has_other {
        flags |= unsupported;
    }

    if flags == 0 && includes_target {
        flags |= disabled;
    }

    flags
}

fn remove_first(strings: &mut Vec<String>, value: &str) -> bool {
    if let Some(pos) = strings.iter().position(|s| s == value) {
        strings.remove(pos);
        true
    } else {
        false
    }
}

fn json_blank(json: Option<&serde_json::Value>) -> bool {
    use serde_json::Value;
    match json {
        None | Some(Value::Null) => true,
        Some(Value::Bool(b)) => !b,
        Some(Value::String(s)) => s.trim().is_empty(),
        Some(Value::Array(a)) => a.is_empty(),
        Some(Value::Object(o)) => o.is_empty(),
        Some(Value::Number(_)) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod rspec_parity {
        use super::*;

        fn subject() -> InteractionPolicy {
            InteractionPolicy::new((0b0101 << 16) | 0b0010)
        }

        #[test]
        fn as_keys_returns_the_expected_values() {
            assert_eq!(
                subject().automatic().as_keys(),
                vec!["unsupported_policy", "followers"]
            );
            assert_eq!(subject().manual().as_keys(), vec!["public"]);
        }

        #[test]
        fn public_returns_the_expected_values() {
            assert!(!subject().automatic().public());
            assert!(subject().manual().public());
        }

        #[test]
        fn unsupported_policy_returns_the_expected_values() {
            assert!(subject().automatic().unsupported_policy());
            assert!(!subject().manual().unsupported_policy());
        }

        #[test]
        fn followers_returns_the_expected_values() {
            assert!(subject().automatic().followers());
            assert!(!subject().manual().followers());
        }
    }

    #[test]
    fn the_halves_do_not_bleed_into_each_other() {
        let policy = InteractionPolicy::new(0xFFFF);
        assert!(policy.automatic().missing());
        assert_eq!(policy.manual().as_keys().len(), 5);

        let policy = InteractionPolicy::new(0xFFFF << 16);
        assert!(policy.manual().missing());
        assert_eq!(policy.automatic().as_keys().len(), 5);
    }

    #[test]
    fn missing_is_not_the_same_as_having_no_keys() {
        let policy = SubPolicy::new(1 << 5);
        assert!(policy.as_keys().is_empty());
        assert!(!policy.missing());

        assert!(SubPolicy::new(0).missing());
    }

    #[test]
    fn as_keys_follows_declaration_order() {
        let all = SubPolicy::new(0b11111);
        assert_eq!(
            all.as_keys(),
            vec![
                "unsupported_policy",
                "public",
                "followers",
                "following",
                "disabled"
            ]
        );
    }

    mod parser {
        use super::*;
        use serde_json::json;

        const FOLLOWERS: &str = "https://ex.test/users/a/followers";
        const FOLLOWING: &str = "https://ex.test/users/a/following";
        const ACTOR: &str = "https://ex.test/users/a";

        fn account() -> AccountUris<'static> {
            AccountUris {
                followers_url: FOLLOWERS,
                following_url: FOLLOWING,
                actor_uri: ACTOR,
            }
        }

        fn parse(json: serde_json::Value) -> InteractionPolicy {
            InteractionPolicy::from_i64(parse_bitmap(Some(&json), &account()))
        }

        #[test]
        fn blank_and_absent_are_zero() {
            assert_eq!(parse_bitmap(None, &account()), 0);
            assert_eq!(parse_bitmap(Some(&json!({})), &account()), 0);
            assert_eq!(parse_bitmap(Some(&json!(null)), &account()), 0);
        }

        #[test]
        fn recognizes_each_actor_class() {
            let p = parse(json!({ "automaticApproval": ["as:Public"] }));
            assert_eq!(p.automatic().as_keys(), vec!["public"]);
            let p = parse(json!({ "manualApproval": [FOLLOWERS] }));
            assert_eq!(p.manual().as_keys(), vec!["followers"]);
            let p = parse(json!({ "automaticApproval": [FOLLOWING] }));
            assert_eq!(p.automatic().as_keys(), vec!["following"]);
        }

        #[test]
        fn only_self_is_disabled() {
            let p = parse(json!({ "automaticApproval": [ACTOR] }));
            assert_eq!(p.automatic().as_keys(), vec!["disabled"]);
        }

        #[test]
        fn public_spellings_short_circuit_leaving_a_duplicate_unsupported() {
            let p = parse(json!({ "automaticApproval": ["as:Public", "Public"] }));
            assert_eq!(
                p.automatic().as_keys(),
                vec!["unsupported_policy", "public"]
            );
        }

        #[test]
        fn unknown_actor_is_unsupported_and_non_strings_too() {
            let p = parse(json!({ "automaticApproval": ["https://other.test/x"] }));
            assert_eq!(p.automatic().as_keys(), vec!["unsupported_policy"]);
            let p = parse(json!({ "automaticApproval": [5, false, { "k": "v" }] }));
            assert_eq!(p.automatic().as_keys(), vec!["unsupported_policy"]);
        }

        #[test]
        fn a_single_bare_string_is_wrapped() {
            let p = parse(json!({ "automaticApproval": "as:Public" }));
            assert_eq!(p.automatic().as_keys(), vec!["public"]);
        }

        #[test]
        fn non_object_fails_closed_instead_of_crashing() {
            assert_eq!(parse_bitmap(Some(&json!(["as:Public"])), &account()), 0);
            assert_eq!(parse_bitmap(Some(&json!(5)), &account()), 0);
            assert_eq!(
                parse_bitmap(Some(&json!("has automaticApproval inside")), &account()),
                0
            );
        }
    }

    #[test]
    fn every_flag_is_a_distinct_single_bit() {
        let mut seen = 0u32;
        for (_, flag) in POLICY_FLAGS {
            assert_eq!(flag.count_ones(), 1, "{flag} is not a single bit");
            assert_eq!(seen & flag, 0, "{flag} is duplicated");
            seen |= flag;
        }
        assert_eq!(seen, 0b11111);
    }
}
