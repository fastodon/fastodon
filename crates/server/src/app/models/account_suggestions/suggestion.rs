#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    pub account_id: i64,
    pub sources: Vec<String>,
}

impl Suggestion {
    pub fn account_id(&self) -> i64 {
        self.account_id
    }
}
