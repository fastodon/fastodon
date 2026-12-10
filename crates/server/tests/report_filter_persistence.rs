use std::time::Duration;

use indexmap::IndexMap;
use mastodon::models::report_filter::ReportFilter;
use sqlx::postgres::PgPoolOptions;

const REPORTER: i64 = 9_687_300_001;
const LOCAL_TARGET: i64 = 9_687_300_002;
const REMOTE_TARGET: i64 = 9_687_300_003;
const OTHER_TARGET: i64 = 9_687_300_004;
const REPORTS: [i64; 3] = [9_687_300_005, 9_687_300_006, 9_687_300_007];

#[tokio::test]
async fn report_filter_status_ids_domain_origin_and_errors_match_rails() {
    let database_url = std::env::var("TEST_DATABASE_URL")
        .unwrap_or_else(|_| "postgresql://localhost/mastodon_test".to_owned());
    let Ok(pool) = PgPoolOptions::new()
        .acquire_timeout(Duration::from_secs(2))
        .connect(&database_url)
        .await
    else {
        return;
    };
    let _ = sqlx::query("DELETE FROM reports WHERE id=ANY($1)")
        .bind(REPORTS)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id=ANY($1)")
        .bind([REPORTER, LOCAL_TARGET, REMOTE_TARGET, OTHER_TARGET])
        .execute(&pool)
        .await;
    sqlx::query(
        "INSERT INTO accounts (id,username,domain,created_at,updated_at) VALUES \
         ($1,'filter-reporter',NULL,now(),now()),\
         ($2,'filter-local',NULL,now(),now()),\
         ($3,'filter-remote','match.example',now(),now()),\
         ($4,'filter-other','other.example',now(),now())",
    )
    .bind(REPORTER)
    .bind(LOCAL_TARGET)
    .bind(REMOTE_TARGET)
    .bind(OTHER_TARGET)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO reports \
         (id,account_id,target_account_id,action_taken_at,created_at,updated_at) VALUES \
         ($1,$4,$5,NULL,now(),now()),($2,$4,$6,now(),now(),now()),\
         ($3,$4,$7,NULL,now(),now())",
    )
    .bind(REPORTS[0])
    .bind(REPORTS[1])
    .bind(REPORTS[2])
    .bind(REPORTER)
    .bind(LOCAL_TARGET)
    .bind(REMOTE_TARGET)
    .bind(OTHER_TARGET)
    .execute(&pool)
    .await
    .unwrap();
    let unresolved = ReportFilter::new(IndexMap::new())
        .results(&pool)
        .await
        .unwrap();
    let mut unresolved_ids = unresolved
        .iter()
        .filter(|report| REPORTS.contains(&report.id))
        .map(|report| report.id)
        .collect::<Vec<_>>();
    unresolved_ids.sort_unstable();
    assert_eq!(unresolved_ids, [REPORTS[0], REPORTS[2]]);
    let filter = ReportFilter::new(IndexMap::from([
        ("by_target_domain".to_owned(), "match.example".to_owned()),
        ("target_origin".to_owned(), "remote".to_owned()),
        ("resolved".to_owned(), "true".to_owned()),
    ]));
    assert_eq!(filter.results(&pool).await.unwrap()[0].id, REPORTS[1]);
    let both = ReportFilter::new(IndexMap::from([
        ("resolved".to_owned(), "1".to_owned()),
        ("unresolved".to_owned(), "1".to_owned()),
        ("account_id".to_owned(), REPORTER.to_string()),
    ]));
    assert_eq!(both.results(&pool).await.unwrap().len(), 3);
    let invalid = ReportFilter::new(IndexMap::from([("wrong".to_owned(), "true".to_owned())]));
    assert_eq!(
        invalid.results(&pool).await.unwrap_err().to_string(),
        "Unknown filter: wrong"
    );
    let invalid_origin = ReportFilter::new(IndexMap::from([(
        "target_origin".to_owned(),
        "elsewhere".to_owned(),
    )]));
    assert_eq!(
        invalid_origin.results(&pool).await.unwrap_err().to_string(),
        "Unknown value: elsewhere"
    );

    sqlx::query("DELETE FROM reports WHERE id=ANY($1)")
        .bind(REPORTS)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM accounts WHERE id=ANY($1)")
        .bind([REPORTER, LOCAL_TARGET, REMOTE_TARGET, OTHER_TARGET])
        .execute(&pool)
        .await
        .unwrap();
}
