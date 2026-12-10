use mastodon::models::form::challenge::Challenge;
use mastodon::models::form::delete_confirmation::DeleteConfirmation;
use mastodon::models::form::two_factor_confirmation::TwoFactorConfirmation;

#[test]
fn active_model_form_accessors_default_to_nil_and_retain_values() {
    assert_eq!(Challenge::default().current_password, None);
    assert_eq!(DeleteConfirmation::default().password, None);
    assert_eq!(TwoFactorConfirmation::default().otp_attempt, None);

    let challenge = Challenge {
        current_password: Some("password".to_owned()),
        current_username: Some("alice".to_owned()),
        return_to: Some("/settings".to_owned()),
    };
    assert_eq!(challenge.current_password.as_deref(), Some("password"));
    assert_eq!(challenge.current_username.as_deref(), Some("alice"));
    assert_eq!(challenge.return_to.as_deref(), Some("/settings"));

    let confirmation = DeleteConfirmation {
        password: Some("password".to_owned()),
        username: Some("alice".to_owned()),
    };
    assert_eq!(confirmation.password.as_deref(), Some("password"));
    assert_eq!(confirmation.username.as_deref(), Some("alice"));

    let otp = TwoFactorConfirmation {
        otp_attempt: Some("123456".to_owned()),
    };
    assert_eq!(otp.otp_attempt.as_deref(), Some("123456"));
}
