use mastodon::models::record_filters::{
    admin_action_log, admin_appeal, admin_status, admin_tag, FilterExecutionError,
};
use serde_json::Value;
use sqlx::PgPool;

const ACCOUNT: i64 = 9_695_000_001;
const OTHER: i64 = 9_695_000_002;
const USER: i64 = 9_695_000_003;
const TAG_BASE: i64 = 9_695_100_000;
const STATUS_BASE: i64 = 9_695_200_000;
const MEDIA_BASE: i64 = 9_695_300_000;
const APPEAL_BASE: i64 = 9_695_400_000;
const WARNING_BASE: i64 = 9_695_500_000;
const LOG_BASE: i64 = 9_695_600_000;

fn document() -> Value {
    serde_json::from_str(include_str!("fixtures/admin_filters.json")).expect("valid JSON")
}

async fn cleanup(pool: &PgPool) {
    for statement in [
        "DELETE FROM admin_action_logs WHERE id > 9695600000 AND id < 9695700000",
        "DELETE FROM appeals WHERE id > 9695400000 AND id < 9695500000",
        "DELETE FROM account_warnings WHERE id > 9695500000 AND id < 9695600000",
        "DELETE FROM media_attachments WHERE id > 9695300000 AND id < 9695400000",
        "DELETE FROM statuses WHERE id > 9695200000 AND id < 9695300000",
        "DELETE FROM tags WHERE id > 9695100000 AND id < 9695200000",
        "DELETE FROM users WHERE id = 9695000003",
        "DELETE FROM accounts WHERE id IN (9695000001, 9695000002)",
    ] {
        let _ = sqlx::query(statement).execute(pool).await;
    }
}

async fn seed(pool: &PgPool) {
    for (index, id) in [ACCOUNT, OTHER].iter().enumerate() {
        sqlx::query(
            "INSERT INTO accounts (id,username,created_at,updated_at) VALUES ($1,$2,now(),now())",
        )
        .bind(id)
        .bind(format!("admin-filter-{index}"))
        .execute(pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO users (id,account_id,email,created_at,updated_at) \
         VALUES ($1,$2,'admin-filter@example.com',now(),now())",
    )
    .bind(USER)
    .bind(OTHER)
    .execute(pool)
    .await
    .unwrap();

    for (index, (name, reviewed, requested, trendable, usable)) in [
        ("adminone", true, false, Some(true), Some(true)),
        ("admintwo", false, true, Some(false), Some(false)),
        ("adminthree", false, false, None, None),
        ("other", true, false, Some(true), Some(true)),
        ("admin_under", false, false, Some(false), Some(false)),
        ("adminfour", false, true, None, Some(false)),
        ("zzz", false, false, Some(true), None),
    ]
    .iter()
    .enumerate()
    {
        sqlx::query(
            "INSERT INTO tags (id,name,reviewed_at,requested_review_at,trendable,usable,\
             created_at,updated_at) \
             VALUES ($1,$2,$3,$4,$5,$6, now() - make_interval(hours => $7::int), now())",
        )
        .bind(TAG_BASE + index as i64 + 1)
        .bind(name)
        .bind(reviewed.then(|| chrono::Utc::now().naive_utc()))
        .bind(requested.then(|| chrono::Utc::now().naive_utc()))
        .bind(trendable)
        .bind(usable)
        .bind(index as i32)
        .execute(pool)
        .await
        .unwrap();
    }

    for (index, (visibility, deleted)) in [(0, false), (1, false), (2, false), (0, true)]
        .iter()
        .enumerate()
    {
        sqlx::query(
            "INSERT INTO statuses (id,account_id,text,visibility,deleted_at,created_at,updated_at) \
             VALUES ($1,$2,'',$3,$4,now(),now())",
        )
        .bind(STATUS_BASE + index as i64 + 1)
        .bind(ACCOUNT)
        .bind(*visibility)
        .bind(deleted.then(|| chrono::Utc::now().naive_utc()))
        .execute(pool)
        .await
        .unwrap();
    }

    for (index, (account, status)) in [(ACCOUNT, STATUS_BASE + 1), (OTHER, STATUS_BASE + 2)]
        .iter()
        .enumerate()
    {
        sqlx::query(
            "INSERT INTO media_attachments (id,account_id,status_id,created_at,updated_at) \
             VALUES ($1,$2,$3,now(),now())",
        )
        .bind(MEDIA_BASE + index as i64 + 1)
        .bind(account)
        .bind(status)
        .execute(pool)
        .await
        .unwrap();
    }

    for index in 0..3_i64 {
        sqlx::query(
            "INSERT INTO account_warnings (id,account_id,target_account_id,action,text,\
             created_at,updated_at) VALUES ($1,$2,$3,0,$4,now(),now())",
        )
        .bind(WARNING_BASE + index + 1)
        .bind(ACCOUNT)
        .bind(OTHER)
        .bind(format!("w{index}"))
        .execute(pool)
        .await
        .unwrap();
    }
    for (index, (approved, rejected)) in [(true, false), (false, true), (false, false)]
        .iter()
        .enumerate()
    {
        sqlx::query(
            "INSERT INTO appeals (id,account_id,account_warning_id,text,approved_at,rejected_at,\
             created_at,updated_at) VALUES ($1,$2,$3,$4,$5,$6,now(),now())",
        )
        .bind(APPEAL_BASE + index as i64 + 1)
        .bind(OTHER)
        .bind(WARNING_BASE + index as i64 + 1)
        .bind(format!("appeal {index}"))
        .bind(approved.then(|| chrono::Utc::now().naive_utc()))
        .bind(rejected.then(|| chrono::Utc::now().naive_utc()))
        .execute(pool)
        .await
        .unwrap();
    }

    for (index, (account, action, target_type, target_id, human)) in [
        (ACCOUNT, "resolve", "Report", 1, None),
        (ACCOUNT, "create", "DomainBlock", 2, Some("example.com")),
        (
            OTHER,
            "create",
            "DomainBlock",
            3,
            Some("xn--n-nga1b.example"),
        ),
        (ACCOUNT, "suspend", "Account", OTHER, Some("someone")),
        (ACCOUNT, "disable", "User", USER, Some("someone")),
    ]
    .iter()
    .enumerate()
    {
        sqlx::query(
            "INSERT INTO admin_action_logs (id,account_id,action,target_type,target_id,\
             human_identifier,created_at,updated_at) VALUES ($1,$2,$3,$4,$5,$6,now(),now())",
        )
        .bind(LOG_BASE + index as i64 + 1)
        .bind(account)
        .bind(action)
        .bind(target_type)
        .bind(target_id)
        .bind(*human)
        .execute(pool)
        .await
        .unwrap();
    }
}

fn params(row: &Value) -> Vec<(String, String)> {
    row["params"]
        .as_object()
        .expect("params")
        .iter()
        .map(|(key, value)| (key.clone(), value.as_str().expect("value").to_owned()))
        .collect()
}

fn expected(row: &Value) -> Vec<i64> {
    row["ids"]
        .as_array()
        .expect("ids")
        .iter()
        .map(|id| id.as_i64().expect("id"))
        .collect()
}

fn seeded(ids: Result<Vec<i64>, FilterExecutionError>) -> Vec<i64> {
    ids.expect("filter executes")
        .into_iter()
        .filter(|id| *id > 9_695_000_000 && *id < 9_696_000_000)
        .collect()
}

#[tokio::test]
async fn the_four_admin_filters_select_what_rails_selects() {
    let Some(pool) = crate::support::db::pg().await else {
        eprintln!("skipping: PostgreSQL unavailable");
        return;
    };
    cleanup(&pool).await;
    seed(&pool).await;

    let document = document();
    let trendable_by_default = document["trendable_by_default"].as_bool().expect("setting");

    for row in document["tag"].as_array().expect("tag") {
        let got = seeded(admin_tag::execute(&pool, &params(row), trendable_by_default).await);
        assert_eq!(got, expected(row), "tag {:?}", row["params"]);
    }
    for row in document["appeal"].as_array().expect("appeal") {
        let got = seeded(admin_appeal::execute(&pool, &params(row)).await);
        assert_eq!(got, expected(row), "appeal {:?}", row["params"]);
    }
    for row in document["status"].as_array().expect("status") {
        let got = seeded(admin_status::execute(&pool, ACCOUNT, &params(row)).await);
        assert_eq!(got, expected(row), "status {:?}", row["params"]);
    }
    for row in document["action_log"].as_array().expect("action_log") {
        let got = seeded(admin_action_log::execute(&pool, &params(row)).await);
        assert_eq!(got, expected(row), "action log {:?}", row["params"]);
    }

    assert!(
        matches!(
            admin_tag::scope_for("status", "nope"),
            Err(ref error) if error.0 == "Unknown status: nope"
        ),
        "an unknown status is the filter's own error"
    );
    assert!(
        admin_action_log::scope_for("target_domain", "a b").is_err(),
        "a host addressable rejects is the filter's own error, not a 500"
    );

    cleanup(&pool).await;
}
