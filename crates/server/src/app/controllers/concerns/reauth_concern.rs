//! `ReauthConcern`: an OAuth authorization with `prompt=login` (or `create`) asks for a fresh
//! sign-in; a sign-in or sign-up then marks that request as fulfilled.

use crate::support::action_dispatch::session::Session;

/// The `client_id:state` of the authorization request waiting for a fresh sign-in.
pub const REQUIRE_REAUTH_FOR: &str = "require_reauth_for";
/// The `client_id:state` a fresh sign-in was made for.
pub const REAUTHED_FOR: &str = "reauthed_for";

pub fn reauth_key(client_id: &str, state: &str) -> String {
    format!("{client_id}:{state}")
}

/// `fulfil_reauth_request`.
pub fn fulfil_reauth_request(session: &mut Session) {
    match session.delete(REQUIRE_REAUTH_FOR) {
        Some(value)
            if !matches!(
                value,
                serde_json::Value::Null | serde_json::Value::Bool(false)
            ) =>
        {
            session.set(REAUTHED_FOR, value);
        }
        _ => {
            session.delete(REAUTHED_FOR);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pending_request_becomes_the_fulfilled_one() {
        let mut session = Session::default();
        session.set(REAUTHED_FOR, serde_json::json!("old:state"));
        fulfil_reauth_request(&mut session);
        assert_eq!(session.get(REAUTHED_FOR), None);

        session.set(REQUIRE_REAUTH_FOR, serde_json::json!("client:state"));
        fulfil_reauth_request(&mut session);
        assert_eq!(session.get(REQUIRE_REAUTH_FOR), None);
        assert_eq!(session.get_str(REAUTHED_FOR), Some("client:state"));
    }
}
