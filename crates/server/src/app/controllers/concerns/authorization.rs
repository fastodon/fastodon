use sqlx::PgPool;

use crate::error::{AppError, AppResult};
use crate::models::user_role::{UserRole, UserRoleRow};
use crate::policies::Actor;

#[derive(Debug, Clone)]
pub struct PunditUser {
    pub role: UserRole,
    pub everyone_permissions: i64,
    pub account_id: Option<i64>,
    pub user_id: Option<i64>,
}

impl PunditUser {
    pub async fn load(
        pool: &PgPool,
        account_id: Option<i64>,
        user_id: Option<i64>,
        role_id: Option<i64>,
    ) -> AppResult<Self> {
        let everyone = UserRoleRow::everyone(pool).await?;
        let role = match role_id {
            Some(id) => UserRoleRow::find(pool, id).await?.as_role(),
            None => everyone.as_role(),
        };
        Ok(Self {
            role,
            everyone_permissions: everyone.permissions,
            account_id,
            user_id,
        })
    }

    pub fn nobody(account_id: Option<i64>, user_id: Option<i64>) -> Self {
        Self {
            role: UserRole::nobody(),
            everyone_permissions: 0,
            account_id,
            user_id,
        }
    }

    pub fn actor(&self) -> Actor<'_> {
        Actor {
            role: &self.role,
            everyone_permissions: self.everyone_permissions,
            current_account_id: self.account_id,
            current_user_id: self.user_id,
        }
    }

    pub fn permits(&self, permitted: impl FnOnce(&Actor<'_>) -> bool) -> bool {
        permitted(&self.actor())
    }

    pub fn authorize(&self, permitted: impl FnOnce(&Actor<'_>) -> bool) -> AppResult<()> {
        if permitted(&self.actor()) {
            Ok(())
        } else {
            Err(AppError::NotPermitted)
        }
    }
}
