#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Challenge {
    pub current_password: Option<String>,
    pub current_username: Option<String>,
    pub return_to: Option<String>,
}
