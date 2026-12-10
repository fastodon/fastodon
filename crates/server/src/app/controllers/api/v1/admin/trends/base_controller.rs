use crate::app::controllers::concerns::authorization::PunditUser;
use crate::auth::OptionalCurrentUser;
use crate::error::AppResult;
use crate::AppState;

pub fn authorize_read(user: &OptionalCurrentUser) -> AppResult<()> {
    user.require_scope(&["admin:read"])
}

pub fn authorize_write(user: &OptionalCurrentUser) -> AppResult<()> {
    user.require_scope(&["admin:write"])
}

pub async fn pundit(state: &AppState, user: &OptionalCurrentUser) -> AppResult<PunditUser> {
    match user.resource_owner() {
        Some(current) if !current.user.disabled => {
            PunditUser::load(
                state.reading(),
                Some(current.account_id),
                Some(current.user_id),
                current.user.role_id,
            )
            .await
        }
        Some(current) => Ok(PunditUser::nobody(
            Some(current.account_id),
            Some(current.user_id),
        )),
        None => Ok(PunditUser::nobody(None, None)),
    }
}
