use serde_json::Value;

use crate::support::action_dispatch::session::Session;

pub const SESSION_KEY: &str = "warden.user.user.key";

pub const SALT_LENGTH: usize = 29;

pub fn authenticatable_salt(encrypted_password: &str) -> String {
    encrypted_password.chars().take(SALT_LENGTH).collect()
}

pub fn serialize(user_id: i64, encrypted_password: &str) -> Value {
    Value::Array(vec![
        Value::Array(vec![Value::from(user_id)]),
        Value::String(authenticatable_salt(encrypted_password)),
    ])
}

pub fn deserialize(value: &Value) -> Option<(i64, String)> {
    let entries = value.as_array()?;
    let id = entries.first()?.as_array()?.first()?.as_i64()?;
    let salt = entries.get(1)?.as_str()?.to_owned();
    Some((id, salt))
}

pub fn set_user(session: &mut Session, user_id: i64, encrypted_password: &str) {
    session.reset();
    session.set(SESSION_KEY, serialize(user_id, encrypted_password));
}

pub fn user(session: &Session) -> Option<(i64, String)> {
    session.get(SESSION_KEY).and_then(deserialize)
}

pub fn logout(session: &mut Session) {
    session.clear();
}

pub fn valid_salt(stored: &str, encrypted_password: &str) -> bool {
    stored == authenticatable_salt(encrypted_password)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HASH: &str = "$2a$10$abcdefghijklmnopqrstuvABCDEFGHIJKLMNOPQRSTUVWXYZ012345";

    #[test]
    fn the_session_key_carries_the_id_and_the_first_29_characters_of_the_digest() {
        let mut session = Session::default();
        set_user(&mut session, 42, HASH);

        let stored = session.get(SESSION_KEY).expect("warden key is written");
        assert_eq!(
            stored,
            &serde_json::json!([[42], "$2a$10$abcdefghijklmnopqrstuv"])
        );

        let (id, salt) = user(&session).expect("warden key round-trips");
        assert_eq!(id, 42);
        assert!(valid_salt(&salt, HASH));
        assert!(!valid_salt(&salt, "$2a$10$zzzzzzzzzzzzzzzzzzzzzz"));

        logout(&mut session);
        assert_eq!(user(&session), None);
    }
}
