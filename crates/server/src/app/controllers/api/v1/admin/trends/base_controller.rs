use crate::auth::OptionalCurrentUser;
use crate::error::AppResult;

pub fn authorize_read(user: &OptionalCurrentUser) -> AppResult<()> {
    user.require_scope(&["admin:read"])
}

pub fn authorize_write(user: &OptionalCurrentUser) -> AppResult<()> {
    user.require_scope(&["admin:write"])
}
