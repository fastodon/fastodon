use serde_json::Value;
use sqlx::PgPool;

use crate::error::AppResult;

#[derive(Debug, Clone, Default)]
pub struct InitialStatePresenter {
    pub settings: Value,
    pub push_subscription: Option<crate::app::serializers::ap_serializer::Doc>,
    pub token: Option<String>,
    pub current_account_id: Option<i64>,
    pub admin_account_id: Option<i64>,
    pub owner_account_id: Option<i64>,
    pub text: Option<String>,
    pub visibility: Option<String>,
    pub disabled_account_id: Option<i64>,
    pub moved_to_account_id: Option<i64>,
    pub role: Option<crate::models::user_role::UserRole>,
    pub everyone_permissions: i64,
}

impl InitialStatePresenter {
    pub fn role(&self) -> Option<&crate::models::user_role::UserRole> {
        self.role.as_ref()
    }

    pub fn can_view_devops(&self) -> bool {
        self.role().is_some_and(|role| {
            role.can(
                &[crate::models::user_role::Privilege::ViewDevops],
                self.everyone_permissions,
            )
        })
    }

    pub fn role_doc(&self) -> Option<crate::app::serializers::ap_serializer::Doc> {
        self.role().map(|role| {
            crate::app::serializers::ap_serializer::Doc::new()
                .attr("id", role.id.map(|id| id.to_string()).unwrap_or_default())
                .attr("name", role.name.clone())
                .attr(
                    "permissions",
                    role.computed_permissions(self.everyone_permissions)
                        .to_string(),
                )
                .attr("color", role.color.clone())
                .attr("highlighted", role.highlighted)
                .attr("collection_limit", i64::from(role.collection_limit))
        })
    }

    pub async fn critical_updates_pending(
        &self,
        pool: &PgPool,
        software_update_url: &str,
        runtime_version: &crate::support::version::GemVersion,
    ) -> AppResult<bool> {
        if !self.can_view_devops() {
            return Ok(false);
        }
        crate::models::software_update::SoftwareUpdate::urgent_pending(
            pool,
            software_update_url,
            runtime_version,
        )
        .await
    }
}
