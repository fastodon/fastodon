use chrono::NaiveDateTime;
use mastodon::models::admin_server_check::result::CheckResult;
use mastodon::models::admin_server_check::rules_runner;
use mastodon::models::admin_server_check::Severity;
use mastodon::models::rule::{Rule, RuleTranslation};
use sqlx::PgPool;

const FIRST: i64 = 9_641_001;
const SECOND: i64 = 9_641_002;
const THIRD: i64 = 9_641_003;
const GONE: i64 = 9_641_004;

fn mine() -> Vec<i64> {
    vec![FIRST, SECOND, THIRD, GONE]
}

async fn seed_rule(pool: &PgPool, id: i64, text: &str, priority: i32, discarded: bool) {
    sqlx::query(
        "INSERT INTO rules (id, text, hint, priority, deleted_at, created_at, updated_at) \
         VALUES ($1, $2, '', $3, $4, now(), now())",
    )
    .bind(id)
    .bind(text)
    .bind(priority)
    .bind(if discarded {
        Some(chrono::Utc::now().naive_utc())
    } else {
        None
    })
    .execute(pool)
    .await
    .unwrap();
}

async fn seed_translation(pool: &PgPool, rule_id: i64, language: &str, text: &str) {
    sqlx::query(
        "INSERT INTO rule_translations (rule_id, language, text, hint, created_at, updated_at) \
         VALUES ($1, $2, $3, '', now(), now())",
    )
    .bind(rule_id)
    .bind(language)
    .bind(text)
    .execute(pool)
    .await
    .unwrap();
}

async fn hide_foreign_rules(pool: &PgPool) -> Vec<(i64, i32, Option<NaiveDateTime>)> {
    let existing: Vec<(i64, i32, Option<NaiveDateTime>)> =
        sqlx::query_as("SELECT id, priority, deleted_at FROM rules WHERE id <> ALL($1)")
            .bind(mine())
            .fetch_all(pool)
            .await
            .unwrap();
    sqlx::query("UPDATE rules SET deleted_at = now() WHERE id <> ALL($1)")
        .bind(mine())
        .execute(pool)
        .await
        .unwrap();
    existing
}

async fn restore_foreign_rules(pool: &PgPool, saved: &[(i64, i32, Option<NaiveDateTime>)]) {
    for (id, priority, deleted_at) in saved {
        let _ = sqlx::query("UPDATE rules SET priority = $2, deleted_at = $3 WHERE id = $1")
            .bind(id)
            .bind(priority)
            .bind(deleted_at)
            .execute(pool)
            .await;
    }
}

async fn cleanup(pool: &PgPool) {
    let _ = sqlx::query("DELETE FROM rule_translations WHERE rule_id = ANY($1)")
        .bind(mine())
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM rules WHERE id = ANY($1)")
        .bind(mine())
        .execute(pool)
        .await;
}

async fn priorities(pool: &PgPool) -> Vec<(i64, i32)> {
    Rule::ordered(pool)
        .await
        .unwrap()
        .into_iter()
        .map(|rule| (rule.id, rule.priority))
        .collect()
}

#[tokio::test]
async fn ordering_translations_and_discarding() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    cleanup(&pool).await;
    let saved = hide_foreign_rules(&pool).await;
    assert_eq!(
        rules_runner::check(&pool).await.unwrap(),
        CheckResult::pending().severity(Severity::Warning)
    );

    seed_rule(&pool, THIRD, "third", 2, false).await;
    seed_rule(&pool, FIRST, "first", 0, false).await;
    seed_rule(&pool, SECOND, "second", 1, false).await;
    seed_rule(&pool, GONE, "gone", 3, true).await;

    assert_eq!(
        rules_runner::check(&pool).await.unwrap(),
        CheckResult::ok().severity(Severity::Warning)
    );

    seed_translation(&pool, FIRST, "fr", "premier").await;
    seed_translation(&pool, FIRST, "de", "erste").await;
    seed_translation(&pool, GONE, "it", "andato").await;

    assert_eq!(
        priorities(&pool).await,
        vec![(FIRST, 0), (SECOND, 1), (THIRD, 2)],
        "ordered is kept, by priority then id"
    );

    let first = Rule::find(&pool, FIRST).await.unwrap();
    assert!(!first.is_discarded());
    assert!(Rule::find(&pool, GONE).await.unwrap().is_discarded());

    assert_eq!(
        first
            .translations(&pool)
            .await
            .unwrap()
            .into_iter()
            .map(|row| row.language)
            .collect::<Vec<_>>(),
        vec!["de", "fr"],
        "the association orders by language ascending"
    );

    assert_eq!(
        mastodon::app::serializers::ap_serializer::render_rest(
            &mastodon::app::serializers::rest_serializer::rule(
                &first.facts(&first.translations(&pool).await.unwrap())
            )
        ),
        serde_json::json!({
            "id": FIRST.to_string(),
            "text": "first",
            "hint": "",
            "translations": {
                "de": { "text": "erste", "hint": "" },
                "fr": { "text": "premier", "hint": "" },
            }
        })
    );

    let exact = first.translation_for(&pool, "fr").await.unwrap();
    assert_eq!(exact.text, "premier");

    let regional = first.translation_for(&pool, "fr-CA").await.unwrap();
    assert_eq!(
        regional.text, "premier",
        "for_locale matches on the primary subtag"
    );

    let missing = first.translation_for(&pool, "es").await.unwrap();
    assert_eq!(missing.id, 0);
    assert_eq!(missing.language, "es");
    assert_eq!(missing.text, first.text);
    assert_eq!(missing.hint, first.hint);

    assert_eq!(
        RuleTranslation::languages(&pool).await.unwrap(),
        vec!["de", "fr"],
        "discarded rules contribute no languages"
    );

    let second = Rule::find(&pool, SECOND).await.unwrap();
    second.discard(&pool).await.unwrap();
    assert!(Rule::find(&pool, SECOND).await.unwrap().is_discarded());
    second.undiscard(&pool).await.unwrap();
    assert!(!Rule::find(&pool, SECOND).await.unwrap().is_discarded());

    sqlx::query("DELETE FROM rule_translations WHERE rule_id = $1")
        .bind(GONE)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM rules WHERE id = $1")
        .bind(GONE)
        .execute(&pool)
        .await
        .unwrap();

    let third = Rule::find(&pool, THIRD).await.unwrap();
    third.move_by(&pool, -1).await.unwrap();
    assert_eq!(
        priorities(&pool).await,
        vec![(FIRST, 0), (THIRD, 1), (SECOND, 2)]
    );

    let untouched = Rule::find(&pool, FIRST).await.unwrap();
    assert_eq!(
        untouched.updated_at, untouched.created_at,
        "a rule whose priority did not change is not touched"
    );

    let first = Rule::find(&pool, FIRST).await.unwrap();
    first.move_by(&pool, -1).await.unwrap();
    assert_eq!(
        priorities(&pool).await,
        vec![(FIRST, 0), (THIRD, 1), (SECOND, 2)],
        "moving the first rule up is a no-op, not a jump to the bottom"
    );

    let last = Rule::find(&pool, SECOND).await.unwrap();
    last.move_by(&pool, 1).await.unwrap();
    assert_eq!(
        priorities(&pool).await,
        vec![(FIRST, 0), (THIRD, 1), (SECOND, 2)],
        "moving the last rule down is a no-op, not a nil dereference"
    );

    restore_foreign_rules(&pool, &saved).await;
    cleanup(&pool).await;
}
