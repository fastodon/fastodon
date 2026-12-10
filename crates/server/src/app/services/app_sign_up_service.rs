use crate::vendor::ruby_string::is_blank;
use std::net::IpAddr;

use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};
use crate::models::user::{self, SignUp, SignUpContext};

pub struct Application {
    pub id: i64,
    pub scopes: String,
}

pub struct Registration {
    pub single_user_mode: bool,
    pub omniauth_only: bool,
    pub registrations_mode: String,
    pub access_token_expires_in: Option<i32>,
    pub use_refresh_token: bool,
}

pub async fn call(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    app: &Application,
    remote_ip: IpAddr,
    sign_up: &SignUp,
    registration: &Registration,
    context: &SignUpContext<'_>,
) -> AppResult<i64> {
    let now = chrono::Utc::now();
    let invite_valid_for_use = match sign_up
        .invite_code
        .as_deref()
        .filter(|code| !is_blank(code))
    {
        None => None,
        Some(code) => match crate::models::invite::Invite::find_by_code(pool, code).await? {
            None => None,
            Some(invite) => {
                let expired = invite
                    .expires_at
                    .is_some_and(|expires_at| expires_at < now.naive_utc());
                let inviter_functional: Option<bool> = sqlx::query_scalar(
                    "SELECT users.disabled = FALSE AND users.approved \
                     AND users.confirmed_at IS NOT NULL AND accounts.suspended_at IS NULL AND accounts.requested_deletion_at IS NULL \
                     FROM users JOIN accounts ON accounts.id = users.account_id \
                     WHERE users.id = $1",
                )
                .bind(invite.user_id)
                .fetch_optional(pool)
                .await?;
                Some(crate::models::invite::valid_for_use(
                    invite.max_uses.map(i64::from),
                    i64::from(invite.uses),
                    expired,
                    inviter_functional,
                ))
            }
        },
    };

    let allowed = crate::app::helpers::registrations::allowed_registration_db(
        pool,
        remote_ip,
        registration.single_user_mode,
        registration.omniauth_only,
        crate::app::helpers::registrations::registrations_open(&registration.registrations_mode),
        invite_valid_for_use,
    )
    .await?;

    if allowed != Some(true) {
        return Err(AppError::NotPermitted);
    }

    let mut transaction = pool.begin().await?;
    let created =
        user::create_sign_up_in_transaction(pool, &mut transaction, sign_up, context, now).await?;
    let token_id =
        create_access_token(&mut transaction, app, created.user.id, registration).await?;
    transaction.commit().await?;
    created.post_commit(redis).await?;
    Ok(token_id)
}

async fn create_access_token(
    connection: &mut sqlx::PgConnection,
    app: &Application,
    user_id: i64,
    registration: &Registration,
) -> AppResult<i64> {
    let (id, _) = crate::app::lib::access_token_extension::create(
        connection,
        &crate::app::lib::access_token_extension::NewAccessToken {
            application_id: Some(app.id),
            resource_owner_id: Some(user_id),
            refresh_token: registration
                .use_refresh_token
                .then(crate::vendor::doorkeeper::unique_token),
            scopes: &app.scopes,
            expires_in: registration.access_token_expires_in,
            created_at: crate::app::lib::access_token_extension::CreatedAt::Now,
        },
    )
    .await?;
    Ok(id)
}
