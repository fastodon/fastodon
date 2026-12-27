use chrono::Utc;
use mastodon::error::AppError;
use mastodon::models::ip_block::{IpBlock, Severity};
use mastodon::support::mastodon::cli::ip_blocks::{self, AddOptions, ExportFormat};
use mastodon::vendor::cidr::Cidr;
use serde_json::Value;
use sqlx::PgPool;

async fn wipe_exact(pool: &PgPool, ips: &[&str]) {
    for ip in ips {
        let _ = sqlx::query("DELETE FROM ip_blocks WHERE ip = $1::inet")
            .bind(*ip)
            .execute(pool)
            .await;
    }
}

fn cidr(text: &str) -> Cidr {
    Cidr::parse(text).unwrap_or_else(|e| panic!("{text}: {e:?}"))
}

fn add_output(summary: &ip_blocks::AddSummary) -> String {
    let mut lines = summary.messages.clone();
    lines.push(ip_blocks::add_summary(summary));
    format!("{}\n", lines.join("\n"))
}

fn remove_output(summary: &ip_blocks::RemoveSummary) -> String {
    let mut lines = summary.messages.clone();
    lines.push(ip_blocks::remove_summary(summary));
    format!("{}\n", lines.join("\n"))
}

#[tokio::test]
async fn create_masks_the_ip_exactly_like_active_record() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    let Some(mut redis) = crate::support::db::redis("redis://127.0.0.1:6379").await else {
        return;
    };
    let fixture = ["192.0.2.0/24", "192.0.2.9/32"];
    wipe_exact(&pool, &fixture).await;

    let row = IpBlock::create(
        &pool,
        &mut redis,
        Some(cidr("192.0.2.5/24")),
        Some(Severity::SignUpBlock.value()),
        "",
        None,
    )
    .await
    .expect("create");
    assert_eq!(row.to_cidr(), "192.0.2.0/24");
    assert_eq!(row.ip().network().to_string(), "192.0.2.0");
    assert_eq!(row.ip().prefix(), 24);
    assert_eq!(row.severity(), Some(Severity::SignUpBlock));

    let raw: String = sqlx::query_scalar("SELECT ip::text FROM ip_blocks WHERE id = $1")
        .bind(row.id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(raw, "192.0.2.0/24");

    let host = IpBlock::create(
        &pool,
        &mut redis,
        Some(cidr("192.0.2.9")),
        Some(Severity::NoAccess.value()),
        "",
        None,
    )
    .await
    .unwrap();
    assert_eq!(host.to_cidr(), "192.0.2.9/32");
    assert_eq!(host.to_log_human_identifier(), host.to_cidr());

    wipe_exact(&pool, &fixture).await;
}

#[tokio::test]
async fn validation_order_and_messages_match_the_real_model() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    let Some(mut redis) = crate::support::db::redis("redis://127.0.0.1:6379").await else {
        return;
    };
    let fixture = ["203.0.113.2/32", "203.0.113.0/28", "203.0.113.3/32"];
    wipe_exact(&pool, &fixture).await;

    match IpBlock::create(&pool, &mut redis, None, None, "", None).await {
        Err(error @ AppError::RecordInvalid(_)) => {
            assert_eq!(
                error.to_string(),
                "Validation failed: Severity is not included in the list, Ip can't be blank, \
                 Severity can't be blank"
            );
        }
        other => panic!("expected a validation error, got {other:?}"),
    }

    match IpBlock::create(
        &pool,
        &mut redis,
        Some(cidr("203.0.113.1")),
        Some(1234),
        "",
        None,
    )
    .await
    {
        Err(error @ AppError::RecordInvalid(_)) => {
            let message = error.to_string();
            assert!(message.contains("Severity is not included in the list"));
            assert!(!message.contains("can't be blank"));
        }
        other => panic!("expected a validation error, got {other:?}"),
    }

    let first = IpBlock::create(
        &pool,
        &mut redis,
        Some(cidr("203.0.113.2")),
        Some(Severity::SignUpBlock.value()),
        "",
        None,
    )
    .await
    .unwrap();
    match IpBlock::create(
        &pool,
        &mut redis,
        Some(cidr("203.0.113.2")),
        Some(Severity::NoAccess.value()),
        "",
        None,
    )
    .await
    {
        Err(error @ AppError::RecordInvalid(_)) => {
            assert_eq!(
                error.to_string(),
                "Validation failed: Ip has already been taken"
            );
        }
        other => panic!("expected uniqueness rejection, got {other:?}"),
    }
    IpBlock::create(
        &pool,
        &mut redis,
        Some(cidr("203.0.113.2/28")),
        Some(Severity::NoAccess.value()),
        "",
        None,
    )
    .await
    .expect("a different prefix over the same address is not a duplicate");

    first
        .update(
            &pool,
            &mut redis,
            Some(cidr("203.0.113.2")),
            None,
            None,
            None,
        )
        .await
        .expect("updating a record to its own current ip must not self-collide");
    let second = IpBlock::create(
        &pool,
        &mut redis,
        Some(cidr("203.0.113.3")),
        Some(Severity::SignUpBlock.value()),
        "",
        None,
    )
    .await
    .unwrap();
    match second
        .update(
            &pool,
            &mut redis,
            Some(cidr("203.0.113.2")),
            None,
            None,
            None,
        )
        .await
    {
        Err(error @ AppError::RecordInvalid(_)) => {
            assert_eq!(
                error.to_string(),
                "Validation failed: Ip has already been taken"
            );
        }
        other => panic!("expected uniqueness rejection on cross-record update, got {other:?}"),
    }

    wipe_exact(&pool, &fixture).await;
}

#[tokio::test]
async fn expireable_and_find_and_destroy() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    let Some(mut redis) = crate::support::db::redis("redis://127.0.0.1:6379").await else {
        return;
    };
    let fixture = ["203.0.113.10/32"];
    wipe_exact(&pool, &fixture).await;

    let row = IpBlock::create(
        &pool,
        &mut redis,
        Some(cidr("203.0.113.10")),
        Some(Severity::SignUpBlock.value()),
        "hello",
        Some(3600),
    )
    .await
    .unwrap();
    assert!(row.expires());
    assert!(!row.expired(Utc::now()));
    assert!(row.expired(Utc::now() + chrono::Duration::seconds(7200)));
    let expires_in = row.expires_in().unwrap();
    assert!(
        (3599..=3600).contains(&expires_in),
        "expires_in={expires_in}"
    );

    let found = IpBlock::find(&pool, row.id).await.unwrap();
    assert_eq!(found.comment, "hello");

    let updated = row
        .update(&pool, &mut redis, None, None, Some("bye"), None)
        .await
        .unwrap();
    assert!(updated.expires());
    let cleared = updated
        .update(&pool, &mut redis, None, None, None, Some(None))
        .await
        .unwrap();
    assert!(!cleared.expires());
    assert_eq!(cleared.expires_in(), None);

    cleared.destroy(&pool, &mut redis).await.unwrap();
    assert!(matches!(
        IpBlock::find(&pool, row.id).await,
        Err(AppError::NotFound)
    ));
}

#[tokio::test]
async fn containing_contained_by_and_severity_scoped_exists() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    let Some(mut redis) = crate::support::db::redis("redis://127.0.0.1:6379").await else {
        return;
    };
    let fixture = ["203.0.113.16/28"];
    wipe_exact(&pool, &fixture).await;

    let range = IpBlock::create(
        &pool,
        &mut redis,
        Some(cidr("203.0.113.16/28")),
        Some(Severity::NoAccess.value()),
        "",
        None,
    )
    .await
    .unwrap();

    let inside: std::net::IpAddr = "203.0.113.20".parse().unwrap();
    let outside: std::net::IpAddr = "203.0.113.40".parse().unwrap();

    assert!(
        IpBlock::exists_containing(&pool, Severity::NoAccess, inside)
            .await
            .unwrap()
    );
    assert!(
        !IpBlock::exists_containing(&pool, Severity::NoAccess, outside)
            .await
            .unwrap()
    );
    assert!(
        !IpBlock::exists_containing(&pool, Severity::SignUpBlock, inside)
            .await
            .unwrap()
    );

    let contains_inside: Vec<i64> = IpBlock::containing(&pool, inside)
        .await
        .unwrap()
        .into_iter()
        .map(|r| r.id)
        .collect();
    assert_eq!(contains_inside, vec![range.id]);
    assert!(IpBlock::containing(&pool, outside)
        .await
        .unwrap()
        .is_empty());

    let within_24: Vec<i64> = IpBlock::contained_by(&pool, cidr("203.0.113.0/24"))
        .await
        .unwrap()
        .into_iter()
        .map(|r| r.id)
        .collect();
    assert!(within_24.contains(&range.id));
    let within_29: Vec<i64> = IpBlock::contained_by(&pool, cidr("203.0.113.16/29"))
        .await
        .unwrap()
        .into_iter()
        .map(|r| r.id)
        .collect();
    assert!(!within_29.contains(&range.id));

    let no_access_ips = IpBlock::severity_no_access_ips(&pool).await.unwrap();
    assert!(no_access_ips.contains(&range.ip()));
    assert!(IpBlock::is_blocked(&pool, &mut redis, inside)
        .await
        .unwrap());
    assert!(!IpBlock::is_blocked(&pool, &mut redis, outside)
        .await
        .unwrap());

    wipe_exact(&pool, &fixture).await;
}

#[tokio::test]
async fn cli_add_remove_and_export_match_ruby_with_exact_removal_fixed() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    let Some(mut redis) = crate::support::db::redis("redis://127.0.0.1:6379").await else {
        return;
    };
    let fixture_ips = [
        "198.51.100.201/32",
        "198.51.100.202/32",
        "198.51.100.203/32",
        "198.51.101.0/24",
        "198.51.102.0/24",
        "198.51.103.4/32",
        "198.51.104.0/24",
        "198.51.104.9/32",
        "198.51.105.0/24",
    ];
    wipe_exact(&pool, &fixture_ips).await;
    let fixture: Value = serde_json::from_str(include_str!("fixtures/cli_ip_blocks.json")).unwrap();
    IpBlock::create(
        &pool,
        &mut redis,
        Some(cidr("198.51.100.202")),
        Some(Severity::SignUpBlock.value()),
        "Keep",
        Some(3_600),
    )
    .await
    .unwrap();

    let mixed = ip_blocks::add(
        &pool,
        &mut redis,
        &[
            "198.51.100.201".to_owned(),
            "320.15.175.0".to_owned(),
            "198.51.100.202".to_owned(),
        ],
        &AddOptions {
            severity: Severity::NoAccess,
            comment: None,
            duration: None,
            force: false,
        },
    )
    .await
    .unwrap();
    assert_eq!(add_output(&mixed), fixture["add_mixed"].as_str().unwrap());

    let forced = ip_blocks::add(
        &pool,
        &mut redis,
        &["198.51.100.202".to_owned()],
        &AddOptions {
            severity: Severity::SignUpRequiresApproval,
            comment: None,
            duration: None,
            force: true,
        },
    )
    .await
    .unwrap();
    assert_eq!(add_output(&forced), fixture["add_force"].as_str().unwrap());
    let forced = IpBlock::find_by_ip(&pool, cidr("198.51.100.202"))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        forced.severity().unwrap().name(),
        fixture["forced"]["severity"]
    );
    assert_eq!(forced.comment, fixture["forced"]["comment"]);
    assert_eq!(forced.expires(), fixture["forced"]["expires"]);

    let timed = ip_blocks::add(
        &pool,
        &mut redis,
        &["198.51.100.203".to_owned()],
        &AddOptions {
            severity: Severity::NoAccess,
            comment: Some("Timed".to_owned()),
            duration: Some(10.9),
            force: false,
        },
    )
    .await
    .unwrap();
    assert_eq!(
        add_output(&timed),
        fixture["add_duration"].as_str().unwrap()
    );
    assert!(IpBlock::find_by_ip(&pool, cidr("198.51.100.203"))
        .await
        .unwrap()
        .unwrap()
        .expires());

    let removed = ip_blocks::remove(
        &pool,
        &mut redis,
        &[
            "198.51.100.201".to_owned(),
            "198.51.100.250".to_owned(),
            "320.15.175.0".to_owned(),
        ],
        false,
    )
    .await
    .unwrap();
    assert_eq!(
        remove_output(&removed),
        fixture["remove_mixed"].as_str().unwrap()
    );

    IpBlock::create(
        &pool,
        &mut redis,
        Some(cidr("198.51.101.0/24")),
        Some(Severity::NoAccess.value()),
        "",
        None,
    )
    .await
    .unwrap();
    let forced = ip_blocks::remove(&pool, &mut redis, &["198.51.101.9".to_owned()], true)
        .await
        .unwrap();
    assert_eq!(
        remove_output(&forced),
        fixture["remove_force"].as_str().unwrap()
    );

    for address in ["198.51.104.0/24", "198.51.104.9"] {
        IpBlock::create(
            &pool,
            &mut redis,
            Some(cidr(address)),
            Some(Severity::NoAccess.value()),
            "",
            None,
        )
        .await
        .unwrap();
    }
    ip_blocks::remove(&pool, &mut redis, &["198.51.104.0/24".to_owned()], false)
        .await
        .unwrap();
    assert!(IpBlock::find_by_ip(&pool, cidr("198.51.104.0/24"))
        .await
        .unwrap()
        .is_none());
    assert!(IpBlock::find_by_ip(&pool, cidr("198.51.104.9"))
        .await
        .unwrap()
        .is_some());

    let netmask = ip_blocks::add(
        &pool,
        &mut redis,
        &["198.51.105.9/255.255.255.0".to_owned()],
        &AddOptions {
            severity: Severity::NoAccess,
            comment: None,
            duration: None,
            force: false,
        },
    )
    .await
    .unwrap();
    assert_eq!(netmask.processed, 1);
    assert!(IpBlock::find_by_ip(&pool, cidr("198.51.105.0/24"))
        .await
        .unwrap()
        .is_some());

    for address in ["198.51.102.0/24", "198.51.103.4"] {
        IpBlock::create(
            &pool,
            &mut redis,
            Some(cidr(address)),
            Some(Severity::NoAccess.value()),
            "",
            None,
        )
        .await
        .unwrap();
    }
    let plain = ip_blocks::export(&pool, ExportFormat::Plain).await.unwrap();
    let plain = plain
        .into_iter()
        .filter(|line| line.starts_with("198.51.102.") || line.starts_with("198.51.103."))
        .collect::<Vec<_>>();
    assert_eq!(format!("{}\n", plain.join("\n")), fixture["export_plain"]);
    let nginx = ip_blocks::export(&pool, ExportFormat::Nginx).await.unwrap();
    let nginx = nginx
        .into_iter()
        .filter(|line| line.contains("198.51.102.") || line.contains("198.51.103."))
        .collect::<Vec<_>>();
    assert_eq!(format!("{}\n", nginx.join("\n")), fixture["export_nginx"]);
    assert_eq!(
        ip_blocks::add(
            &pool,
            &mut redis,
            &[],
            &AddOptions {
                severity: Severity::NoAccess,
                comment: None,
                duration: None,
                force: false,
            },
        )
        .await
        .unwrap_err()
        .to_string(),
        fixture["no_addresses"]
    );
    wipe_exact(&pool, &fixture_ips).await;
}

#[tokio::test]
async fn order_by_ip_and_cursor_pagination() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };

    const IDS: [i64; 5] = [96_501_101, 96_501_102, 96_501_103, 96_501_104, 96_501_105];

    async fn wipe_ids(pool: &PgPool) {
        sqlx::query("DELETE FROM ip_blocks WHERE id = ANY($1)")
            .bind(IDS.as_slice())
            .execute(pool)
            .await
            .unwrap();
    }
    wipe_ids(&pool).await;

    for (i, id) in IDS.iter().enumerate() {
        sqlx::query(
            "INSERT INTO ip_blocks (id, ip, severity, comment, created_at, updated_at) \
             VALUES ($1, $2::inet, $3, '', now(), now())",
        )
        .bind(id)
        .bind(format!("203.0.113.{}/32", 200 + i))
        .bind(Severity::SignUpBlock.value())
        .execute(&pool)
        .await
        .unwrap();
    }

    let ordered = IpBlock::order_by_ip(&pool).await.unwrap();
    let our_rows: Vec<i64> = ordered
        .iter()
        .filter(|r| IDS.contains(&r.id))
        .map(|r| r.id)
        .collect();
    assert_eq!(our_rows, IDS);

    let max_page = IpBlock::paginate_by_id(&pool, 2, Some(IDS[3]), Some(IDS[0]), None)
        .await
        .unwrap();
    assert_eq!(
        max_page.iter().map(|r| r.id).collect::<Vec<_>>(),
        vec![IDS[2], IDS[1]]
    );

    let min_page = IpBlock::paginate_by_id(&pool, 2, None, None, Some(IDS[0]))
        .await
        .unwrap();
    assert_eq!(
        min_page.iter().map(|r| r.id).collect::<Vec<_>>(),
        vec![IDS[2], IDS[1]]
    );

    wipe_ids(&pool).await;
}
