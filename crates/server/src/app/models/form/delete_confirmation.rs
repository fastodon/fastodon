#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeleteConfirmation {
    pub password: Option<String>,
    pub username: Option<String>,
}
