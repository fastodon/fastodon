use redis::aio::ConnectionManager;
use redis::AsyncCommands;
use sqlx::PgPool;

use crate::error::AppResult;
use crate::vendor::public_suffix;

pub const UNIQUE_SUBDOMAINS_TTL_SECONDS: i64 = 60;

pub fn unique_subdomains_key(domain: &str) -> String {
    let registrable = public_suffix::domain(domain, true).unwrap_or_default();
    format!("unique_subdomains_for:{registrable}")
}

pub async fn instance_exists(pool: &PgPool, domain: &str) -> AppResult<bool> {
    Ok(
        sqlx::query_scalar::<_, bool>("SELECT EXISTS (SELECT 1 FROM instances WHERE domain = $1)")
            .bind(domain)
            .fetch_one(pool)
            .await?,
    )
}

pub async fn refresh_instances_view(pool: &PgPool) -> AppResult<()> {
    sqlx::query("REFRESH MATERIALIZED VIEW CONCURRENTLY instances")
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn count_unique_subdomains(redis: &mut ConnectionManager, domain: &str) -> AppResult<()> {
    let key = unique_subdomains_key(domain);
    let _: bool = redis.pfadd(&key, domain).await?;
    let _: bool = redis.expire(&key, UNIQUE_SUBDOMAINS_TTL_SECONDS).await?;
    Ok(())
}

pub async fn after_create_commit(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    domain: Option<&str>,
) -> AppResult<()> {
    let Some(domain) = domain else {
        return Ok(());
    };
    if instance_exists(pool, domain).await? {
        return Ok(());
    }
    refresh_instances_view(pool).await?;
    count_unique_subdomains(redis, domain).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_key_is_the_registrable_domain() {
        assert_eq!(
            unique_subdomains_key("sub.example.com"),
            "unique_subdomains_for:example.com"
        );
        assert_eq!(
            unique_subdomains_key("a.b.example.co.uk"),
            "unique_subdomains_for:example.co.uk"
        );
    }

    #[test]
    fn private_suffixes_roll_up() {
        assert_eq!(
            unique_subdomains_key("foo.blogspot.com"),
            "unique_subdomains_for:blogspot.com"
        );
    }

    #[test]
    fn an_unregistrable_domain_writes_to_the_bare_prefix() {
        assert_eq!(unique_subdomains_key("com"), "unique_subdomains_for:");
        assert_eq!(unique_subdomains_key(""), "unique_subdomains_for:");
        assert_eq!(
            unique_subdomains_key("http://example.com"),
            "unique_subdomains_for:"
        );
    }
}
