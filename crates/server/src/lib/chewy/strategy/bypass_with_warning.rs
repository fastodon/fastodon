#[derive(Debug, Default)]
pub struct BypassWithWarning {
    warning_issued: bool,
}

impl BypassWithWarning {
    pub fn update(&mut self) {
        if !self.warning_issued {
            tracing::warn!("Chewy update without a root strategy");
            self.warning_issued = true;
        }
    }

    pub fn warning_issued(&self) -> bool {
        self.warning_issued
    }
}
