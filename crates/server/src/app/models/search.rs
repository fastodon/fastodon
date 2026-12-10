#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Search<T> {
    pub accounts: Vec<T>,
    pub statuses: Vec<T>,
    pub hashtags: Vec<T>,
    pub collections: Vec<T>,
}

impl<T> Search<T> {
    pub fn new(accounts: Vec<T>, statuses: Vec<T>, hashtags: Vec<T>, collections: Vec<T>) -> Self {
        Self {
            accounts,
            statuses,
            hashtags,
            collections,
        }
    }
}
