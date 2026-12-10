use crate::vendor::ruby_string::is_blank;
use openssl::rand::rand_bytes;
use sqlx::PgPool;

use crate::error::AppResult;
use crate::models::user_role::Privilege;

pub const EVENTS: [&str; 7] = [
    "account.approved",
    "account.created",
    "account.updated",
    "report.created",
    "report.updated",
    "status.created",
    "status.updated",
];

pub const SECRET_LENGTH_MIN: usize = 12;
pub const SECRET_SIZE: usize = 20;

pub fn permission_for_event(event: &str) -> Option<Privilege> {
    Some(match event {
        "account.approved" | "account.created" | "account.updated" => Privilege::ManageUsers,
        "report.created" | "report.updated" => Privilege::ManageReports,
        "status.created" | "status.updated" => Privilege::ViewDevops,
        _ => return None,
    })
}

pub fn normalize_events(events: &[&str]) -> Vec<String> {
    events
        .iter()
        .filter_map(|event| {
            let stripped = crate::vendor::ruby_string::strip(event);
            if is_blank(stripped) {
                None
            } else {
                Some(stripped.to_owned())
            }
        })
        .collect()
}

pub fn invalid_events(events: &[&str]) -> bool {
    events.is_empty() || events.iter().any(|event| !EVENTS.contains(event))
}

pub fn required_permissions(events: &[&str]) -> Vec<Option<Privilege>> {
    let mut out: Vec<Option<Privilege>> = Vec::new();
    for event in events {
        let permission = permission_for_event(event);
        if !out.contains(&permission) {
            out.push(permission);
        }
    }
    out
}

pub fn lacks_required_permissions(events: &[&str], can: impl Fn(Privilege) -> bool) -> bool {
    required_permissions(events)
        .iter()
        .any(|permission| match permission {
            Some(privilege) => !can(*privilege),
            None => true,
        })
}

pub fn template_parses(template: &str) -> bool {
    let chars: Vec<char> = template.chars().collect();
    let n = chars.len();
    let at = |i: usize, a: char, b: char| i + 1 < n && chars[i] == a && chars[i + 1] == b;
    let is_prop = |c: char| c.is_ascii_lowercase() || c == '_';

    let match_path = |mut k: usize| -> Option<usize> {
        let start = k;
        while k < n && is_prop(chars[k]) {
            k += 1;
        }
        if k == start {
            return None;
        }
        while k < n && chars[k] == '.' {
            let after_dot = k + 1;
            let mut m = after_dot;
            if after_dot < n && is_prop(chars[after_dot]) {
                while m < n && is_prop(chars[m]) {
                    m += 1;
                }
            } else if after_dot < n && chars[after_dot].is_ascii_digit() {
                while m < n && chars[m].is_ascii_digit() {
                    m += 1;
                }
            } else {
                break;
            }
            k = m;
        }
        Some(k)
    };

    let match_expression = |i: usize| -> Option<usize> {
        if !at(i, '{', '{') {
            return None;
        }
        let mut j = i + 2;
        loop {
            if at(j, '}', '}') {
                break;
            }
            match match_path(j) {
                Some(nj) => j = nj,
                None => break,
            }
        }
        if at(j, '}', '}') {
            Some(j + 2)
        } else {
            None
        }
    };

    let mut i = 0;
    loop {
        if i == n {
            return true;
        }
        let start = i;
        while i < n && !at(i, '{', '{') {
            i += 1;
        }
        if i > start {
            continue;
        }
        match match_expression(i) {
            Some(ni) => i = ni,
            None => return false,
        }
    }
}

fn random_secret() -> String {
    let mut buf = [0u8; SECRET_SIZE];
    rand_bytes(&mut buf).expect("openssl CSPRNG");
    crate::vendor::hex::lower(&buf)
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Webhook {
    pub id: i64,
    pub enabled: bool,
    pub events: Vec<String>,
    pub secret: String,
    pub template: Option<String>,
    pub url: String,
    pub created_at: chrono::NaiveDateTime,
    pub updated_at: chrono::NaiveDateTime,
}

const COLUMNS: &str = "id, enabled, events, secret, template, url, created_at, updated_at";

pub const MODEL_NAME: &str = "webhook";

fn messages(errors: &[crate::app::lib::validation_error_formatter::Entry]) -> Vec<String> {
    let locale = crate::app::lib::validation_error_formatter::current_locale();
    errors
        .iter()
        .map(|entry| entry.full_message(&locale))
        .collect()
}

impl Webhook {
    pub fn required_permissions(&self) -> Vec<Option<Privilege>> {
        let refs: Vec<&str> = self.events.iter().map(String::as_str).collect();
        required_permissions(&refs)
    }

    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Option<Webhook>> {
        Ok(sqlx::query_as::<_, Webhook>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM webhooks WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?)
    }

    pub async fn enabled(pool: &PgPool) -> AppResult<Vec<Webhook>> {
        Ok(sqlx::query_as::<_, Webhook>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM webhooks WHERE enabled = true ORDER BY id"
        )))
        .fetch_all(pool)
        .await?)
    }

    pub async fn create(
        pool: &PgPool,
        url: &str,
        events: &[&str],
        template: Option<&str>,
        secret: Option<&str>,
        role_can: Option<&(dyn Fn(Privilege) -> bool + Send + Sync)>,
    ) -> AppResult<Webhook> {
        let normalized = normalize_events(events);
        let secret = match secret {
            Some(value) if !is_blank(value) => value.to_owned(),
            _ => random_secret(),
        };
        let errors = Self::validation_errors(url, &normalized, template, &secret, role_can);
        if !errors.is_empty() {
            return Err(crate::app::lib::validation_error_formatter::validation(
                &errors,
            ));
        }

        let row = sqlx::query_as::<_, Webhook>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO webhooks (enabled, events, secret, template, url, created_at, updated_at) \
             VALUES (true, $1, $2, $3, $4, now(), now()) RETURNING {COLUMNS}"
        )))
        .bind(&normalized)
        .bind(&secret)
        .bind(template)
        .bind(url)
        .fetch_one(pool)
        .await?;
        Ok(row)
    }

    pub fn validation_errors(
        url: &str,
        events: &[String],
        template: Option<&str>,
        secret: &str,
        role_can: Option<&(dyn Fn(Privilege) -> bool + Send + Sync)>,
    ) -> Vec<crate::app::lib::validation_error_formatter::Entry> {
        let mut errors = Vec::new();

        if is_blank(url) {
            errors.push(crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME, "url", "blank",
            ));
        }
        if !crate::validators::url::is_compliant(url) {
            errors.push(crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME, "url", "invalid",
            ));
        }

        if is_blank(secret) {
            errors.push(crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME, "secret", "blank",
            ));
        } else if secret.chars().count() < SECRET_LENGTH_MIN {
            errors.push(
                crate::app::lib::validation_error_formatter::Entry::new(
                    MODEL_NAME,
                    "secret",
                    "too_short",
                )
                .counting(SECRET_LENGTH_MIN as i64),
            );
        }

        if events.is_empty() {
            errors.push(crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME, "events", "blank",
            ));
        }

        let event_refs: Vec<&str> = events.iter().map(String::as_str).collect();
        if invalid_events(&event_refs) {
            errors.push(crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME, "events", "invalid",
            ));
        }

        if let Some(can) = role_can {
            if lacks_required_permissions(&event_refs, can) {
                errors.push(crate::app::lib::validation_error_formatter::Entry::new(
                    MODEL_NAME,
                    "events",
                    "invalid_permissions",
                ));
            }
        }

        if let Some(template) = template {
            if !is_blank(template) && !template_parses(template) {
                errors.push(crate::app::lib::validation_error_formatter::Entry::new(
                    MODEL_NAME, "template", "invalid",
                ));
            }
        }

        errors
    }

    pub fn errors_for_create(
        url: &str,
        events: &[&str],
        template: Option<&str>,
        role_can: Option<&(dyn Fn(Privilege) -> bool + Send + Sync)>,
    ) -> Vec<String> {
        messages(&Self::validation_errors(
            url,
            &normalize_events(events),
            template,
            &random_secret(),
            role_can,
        ))
    }

    pub fn errors_for_update(
        &self,
        url: &str,
        events: &[&str],
        template: Option<&str>,
        role_can: Option<&(dyn Fn(Privilege) -> bool + Send + Sync)>,
    ) -> Vec<String> {
        let secret = if is_blank(&self.secret) {
            random_secret()
        } else {
            self.secret.clone()
        };
        messages(&Self::validation_errors(
            url,
            &normalize_events(events),
            template,
            &secret,
            role_can,
        ))
    }

    pub async fn all(pool: &PgPool) -> AppResult<Vec<Webhook>> {
        Ok(sqlx::query_as::<_, Webhook>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM webhooks ORDER BY id"
        )))
        .fetch_all(pool)
        .await?)
    }

    pub async fn update(
        &mut self,
        pool: &PgPool,
        url: &str,
        events: &[&str],
        template: Option<&str>,
        role_can: Option<&(dyn Fn(Privilege) -> bool + Send + Sync)>,
    ) -> AppResult<()> {
        let normalized = normalize_events(events);
        let secret = if is_blank(&self.secret) {
            random_secret()
        } else {
            self.secret.clone()
        };
        let errors = Self::validation_errors(url, &normalized, template, &secret, role_can);
        if !errors.is_empty() {
            return Err(crate::app::lib::validation_error_formatter::validation(
                &errors,
            ));
        }

        let row = sqlx::query_as::<_, Webhook>(sqlx::AssertSqlSafe(format!(
            "UPDATE webhooks SET url = $1, events = $2, template = $3, secret = $4, \
             updated_at = now() WHERE id = $5 RETURNING {COLUMNS}"
        )))
        .bind(url)
        .bind(&normalized)
        .bind(template)
        .bind(&secret)
        .bind(self.id)
        .fetch_one(pool)
        .await?;
        *self = row;
        Ok(())
    }

    pub async fn destroy(&self, pool: &PgPool) -> AppResult<()> {
        sqlx::query("DELETE FROM webhooks WHERE id = $1")
            .bind(self.id)
            .execute(pool)
            .await?;
        Ok(())
    }

    pub async fn rotate_secret(&mut self, pool: &PgPool) -> AppResult<()> {
        let secret = random_secret();
        let row = sqlx::query_as::<_, Webhook>(sqlx::AssertSqlSafe(format!(
            "UPDATE webhooks SET secret = $1, updated_at = now() WHERE id = $2 RETURNING {COLUMNS}"
        )))
        .bind(&secret)
        .bind(self.id)
        .fetch_one(pool)
        .await?;
        *self = row;
        Ok(())
    }

    pub async fn set_enabled(&mut self, pool: &PgPool, enabled: bool) -> AppResult<()> {
        let row = sqlx::query_as::<_, Webhook>(sqlx::AssertSqlSafe(format!(
            "UPDATE webhooks SET enabled = $1, updated_at = now() WHERE id = $2 RETURNING {COLUMNS}"
        )))
        .bind(enabled)
        .bind(self.id)
        .fetch_one(pool)
        .await?;
        *self = row;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_map_to_their_privilege() {
        assert_eq!(
            permission_for_event("account.updated"),
            Some(Privilege::ManageUsers)
        );
        assert_eq!(
            permission_for_event("report.created"),
            Some(Privilege::ManageReports)
        );
        assert_eq!(
            permission_for_event("status.updated"),
            Some(Privilege::ViewDevops)
        );
        assert_eq!(permission_for_event("bogus"), None);
    }

    #[test]
    fn normalize_strips_and_drops_blanks_but_keeps_duplicates() {
        assert_eq!(
            normalize_events(&[
                " account.created ",
                "",
                "  ",
                "report.created",
                "account.created"
            ]),
            ["account.created", "report.created", "account.created"]
        );
    }

    #[test]
    fn invalid_when_empty_or_off_whitelist() {
        assert!(invalid_events(&[]));
        assert!(!invalid_events(&["account.created", "account.created"]));
        assert!(invalid_events(&["account.created", "bogus"]));
    }

    #[test]
    fn required_permissions_are_uniq_and_ordered() {
        assert_eq!(
            required_permissions(&["account.created", "report.created", "account.updated"]),
            [Some(Privilege::ManageUsers), Some(Privilege::ManageReports)]
        );
        assert_eq!(
            required_permissions(&["account.created", "bogus", "other"]),
            [Some(Privilege::ManageUsers), None]
        );
    }

    #[test]
    fn an_unknown_event_fails_closed_instead_of_raising() {
        assert!(lacks_required_permissions(
            &["account.created", "bogus"],
            |_| true
        ));
        assert!(lacks_required_permissions(&["account.created"], |_| false));
        assert!(!lacks_required_permissions(
            &["account.created", "report.created"],
            |_| true
        ));
    }
}
