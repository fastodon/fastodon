#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Context<T> {
    pub ancestors: Vec<T>,
    pub descendants: Vec<T>,
}

impl<T> Context<T> {
    pub fn new(ancestors: Vec<T>, descendants: Vec<T>) -> Self {
        Self {
            ancestors,
            descendants,
        }
    }
}
