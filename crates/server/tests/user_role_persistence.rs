use mastodon::models::user_role::{
    flags, NewUserRole, Privilege, UserRole, UserRoleChanges, UserRoleRow, EVERYONE_ROLE_ID,
    NOBODY_POSITION,
};
use sqlx::PgPool;

const ACCOUNT_ID: i64 = 9_675_000_001;
const USER_ID: i64 = 9_675_000_002;

async fn cleanup(pool: &PgPool) {
    let _ = sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(USER_ID)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id = $1")
        .bind(ACCOUNT_ID)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM user_roles WHERE name LIKE 'role-persistence-%'")
        .execute(pool)
        .await;
}

#[tokio::test]
async fn complete_role_model_is_wired() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    cleanup(&pool).await;

    let everyone = UserRoleRow::everyone(&pool).await.unwrap();
    assert_eq!(everyone.id, EVERYONE_ROLE_ID);
    assert_eq!(everyone.position, NOBODY_POSITION);
    assert_eq!(everyone.permissions, flags::default());

    let actor = UserRole {
        id: Some(123),
        name: "actor".to_owned(),
        permissions: Privilege::Administrator.bit(),
        position: 100,
        highlighted: true,
        ..UserRole::default()
    };
    let role = UserRoleRow::create(
        &pool,
        NewUserRole {
            name: "role-persistence-moderator".to_owned(),
            permissions: Privilege::ManageReports.bit(),
            position: 10,
            highlighted: true,
            color: "#abc".to_owned(),
            collection_limit: 25,
            require_2fa: false,
        },
        Some(&actor),
    )
    .await
    .unwrap();

    assert!(UserRoleRow::assignable(&pool)
        .await
        .unwrap()
        .iter()
        .any(|candidate| candidate.id == role.id));
    assert!(UserRoleRow::that_can(&pool, &[Privilege::ManageReports])
        .await
        .unwrap()
        .iter()
        .any(|candidate| candidate.id == role.id));

    sqlx::query(
        "INSERT INTO accounts (id, username, created_at, updated_at) \
         VALUES ($1, 'role-persistence-user', now(), now())",
    )
    .bind(ACCOUNT_ID)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO users (id, account_id, role_id, email, created_at, updated_at) \
         VALUES ($1, $2, $3, 'role-persistence@example.com', now(), now())",
    )
    .bind(USER_ID)
    .bind(ACCOUNT_ID)
    .bind(role.id)
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(role.user_ids(&pool).await.unwrap(), [USER_ID]);

    let self_role = role.as_role();
    let own_permissions = role
        .update(
            &pool,
            UserRoleChanges {
                permissions: Some(Privilege::ManageReports.bit() | Privilege::ManageUsers.bit()),
                ..Default::default()
            },
            Some(&self_role),
        )
        .await
        .unwrap_err();
    assert_eq!(
        own_permissions.to_string(),
        "Validation failed: Permissions as keys cannot include permissions your current role \
         does not possess, Permissions as keys cannot be changed with your current role"
    );
    let own_2fa = role
        .update(
            &pool,
            UserRoleChanges {
                require_2fa: Some(true),
                ..Default::default()
            },
            Some(&self_role),
        )
        .await
        .unwrap_err();
    assert_eq!(
        own_2fa.to_string(),
        "Validation failed: Require 2fa cannot be changed with your current role"
    );

    let renamed = role
        .update(
            &pool,
            UserRoleChanges {
                name: Some("role-persistence-renamed".to_owned()),
                ..Default::default()
            },
            Some(&self_role),
        )
        .await
        .unwrap();
    assert_eq!(renamed.name, "role-persistence-renamed");

    renamed.destroy(&pool).await.unwrap();
    let role_id: Option<i64> = sqlx::query_scalar("SELECT role_id FROM users WHERE id = $1")
        .bind(USER_ID)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(role_id, None, "dependent: :nullify");

    cleanup(&pool).await;
}
