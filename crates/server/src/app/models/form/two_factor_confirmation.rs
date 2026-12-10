#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TwoFactorConfirmation {
    pub otp_attempt: Option<String>,
}
