use crate::app::lib::tag_manager::TagManager;

#[derive(Debug, Clone, Default)]
pub struct Config {
    pub local_domain: String,
    pub web_domain: String,
    pub alternate_domains: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolution {
    Representative,
    FindLocalById(i64),
    FindLocal(Option<String>),
    RecordNotFound,
    InvalidRequest,
}

impl Config {
    fn instance_actor_hosts(&self) -> Vec<&str> {
        let mut hosts = vec![self.local_domain.as_str(), self.web_domain.as_str()];
        if !self.alternate_domains.is_empty() {
            hosts.extend(self.alternate_domains.iter().map(String::as_str));
        }
        hosts
    }
}

fn matches_instance_actor(resource: &str, hosts: &[&str]) -> bool {
    let body = resource
        .strip_prefix("https://")
        .or_else(|| resource.strip_prefix("http://"))
        .unwrap_or(resource);

    hosts.iter().any(|host| {
        body.strip_prefix(host)
            .is_some_and(|rest| matches!(rest, "" | "/" | "\n" | "/\n"))
    })
}

fn starts_with_http(resource: &str) -> bool {
    let b = resource.as_bytes();
    b.len() >= 4
        && b[0].eq_ignore_ascii_case(&b'h')
        && b[1].eq_ignore_ascii_case(&b't')
        && b[2].eq_ignore_ascii_case(&b't')
        && b[3].eq_ignore_ascii_case(&b'p')
}

pub fn account(resource: &str, config: &Config) -> Resolution {
    if matches_instance_actor(resource, &config.instance_actor_hosts()) {
        Resolution::Representative
    } else if starts_with_http(resource) {
        account_from_url(resource)
    } else if resource.contains('@') {
        account_from_acct(resource, config)
    } else {
        Resolution::InvalidRequest
    }
}

fn split_acct(resource: &str) -> Vec<&str> {
    let without_acct = resource.strip_prefix("acct:").unwrap_or(resource);
    let mut parts: Vec<&str> = without_acct.split('@').collect();
    while parts.last() == Some(&"") {
        parts.pop();
    }
    parts
}

fn account_from_url(resource: &str) -> Resolution {
    let Some(params) = crate::config::route_recognition::recognize_path(resource, "GET") else {
        return Resolution::RecordNotFound;
    };
    let controller = params.get("controller").map(String::as_str);
    let action = params.get("action").map(String::as_str);

    if controller == Some("accounts") && action == Some("show") {
        if let Some(username) = params.get("username") {
            return Resolution::FindLocal(Some(username.clone()));
        }
        return match params.get("id").and_then(|id| id.parse::<i64>().ok()) {
            Some(id) => Resolution::FindLocalById(id),
            None => Resolution::RecordNotFound,
        };
    }

    if controller == Some("instance_actors") {
        return Resolution::Representative;
    }

    Resolution::RecordNotFound
}

fn account_from_acct(resource: &str, config: &Config) -> Resolution {
    let parts = split_acct(resource);
    let username = parts.first().copied();
    let domain = parts.last().copied();

    if !domain_matches_local(domain, config) {
        return Resolution::RecordNotFound;
    }

    if username == Some(config.local_domain.as_str())
        || username == Some(config.web_domain.as_str())
    {
        return Resolution::Representative;
    }

    Resolution::FindLocal(username.map(str::to_owned))
}

fn domain_matches_local(domain: Option<&str>, config: &Config) -> bool {
    let tag_manager = TagManager::new(config.local_domain.clone(), config.web_domain.clone());
    tag_manager.local_domain(domain)
        || tag_manager.web_domain(domain)
        || domain.is_some_and(|d| config.alternate_domains.iter().any(|alt| alt == d))
}

pub async fn resolve(
    pool: &sqlx::PgPool,
    resource: &str,
    config: &Config,
) -> crate::error::AppResult<crate::models::account::AccountRow> {
    use crate::error::AppError;
    use crate::models::account;

    match account(resource, config) {
        Resolution::Representative => account::representative(pool).await,
        Resolution::FindLocal(Some(username)) => account::find_local_bang(pool, &username).await,
        Resolution::FindLocal(None) => Err(AppError::NotFound),
        Resolution::FindLocalById(id) => account::find_local_by_id(pool, id).await,
        Resolution::RecordNotFound => Err(AppError::NotFound),
        Resolution::InvalidRequest => Err(AppError::Validation(
            "invalid webfinger resource".to_owned(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> Config {
        Config {
            local_domain: "local.example".into(),
            web_domain: "web.example".into(),
            alternate_domains: vec!["alt-one.example".into()],
        }
    }

    fn resolve(resource: &str) -> Resolution {
        account(resource, &config())
    }

    #[test]
    fn instance_actor_forms() {
        for r in [
            "local.example",
            "web.example",
            "alt-one.example",
            "local.example/",
            "https://local.example",
            "http://web.example/",
            "local.example\n",
        ] {
            assert_eq!(resolve(r), Resolution::Representative, "{r:?}");
        }
        assert_eq!(resolve("local.example\n\n"), Resolution::InvalidRequest);
        assert_eq!(resolve("LOCAL.EXAMPLE"), Resolution::InvalidRequest);
    }

    #[test]
    fn url_branch_recognizes_both_account_spellings() {
        assert_eq!(
            resolve("https://example.com/users/alice"),
            Resolution::FindLocal(Some("alice".into()))
        );
        assert_eq!(
            resolve("https://example.com/@alice"),
            Resolution::FindLocal(Some("alice".into()))
        );
        assert_eq!(
            resolve("https://example.com/ap/users/7"),
            Resolution::FindLocalById(7)
        );
        assert_eq!(
            resolve("https://example.com/actor"),
            Resolution::Representative
        );
        assert_eq!(
            resolve("https://example.com/users/alice/statuses/1"),
            Resolution::RecordNotFound
        );
        assert_eq!(
            resolve("https://example.com/nope"),
            Resolution::RecordNotFound
        );
    }

    #[test]
    fn the_url_branch_is_case_insensitive_where_the_instance_actor_branch_is_not() {
        assert_eq!(resolve("HTTPS://local.example"), Resolution::RecordNotFound);
        assert_eq!(resolve("https"), Resolution::RecordNotFound);
    }

    #[test]
    fn acct_branch() {
        assert_eq!(
            resolve("acct:bob@local.example"),
            Resolution::FindLocal(Some("bob".into()))
        );
        assert_eq!(resolve("bob@remote.test"), Resolution::RecordNotFound);
        assert_eq!(
            resolve("acct:local.example@local.example"),
            Resolution::Representative
        );
        assert_eq!(
            resolve("mailto:bob@local.example"),
            Resolution::FindLocal(Some("mailto:bob".into()))
        );
    }

    #[test]
    fn split_at_edges() {
        assert_eq!(resolve("bob@"), Resolution::RecordNotFound);
        assert_eq!(resolve("@"), Resolution::FindLocal(None));
        assert_eq!(
            resolve("acct:@local.example"),
            Resolution::FindLocal(Some(String::new()))
        );
        assert_eq!(resolve("a@b@c"), Resolution::RecordNotFound);
        assert_eq!(
            resolve("a@b@local.example"),
            Resolution::FindLocal(Some("a".into()))
        );
    }

    #[test]
    fn else_branch() {
        for r in ["random-string", "acct:nobody", "", "ftp://local.example"] {
            assert_eq!(resolve(r), Resolution::InvalidRequest, "{r:?}");
        }
    }
}
