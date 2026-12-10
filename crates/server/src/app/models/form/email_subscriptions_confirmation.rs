#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EmailSubscriptionsConfirmation {
    pub agreement_email_volume: Option<bool>,
    pub agreement_privacy_and_terms: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    AgreementEmailVolumeNotAccepted,
    AgreementPrivacyAndTermsNotAccepted,
}

pub const MODEL_NAME: &str = "form/email_subscriptions_confirmation";

impl crate::app::lib::validation_error_formatter::ToEntry for Error {
    fn entry(self) -> crate::app::lib::validation_error_formatter::Entry {
        let attribute = match self {
            Self::AgreementEmailVolumeNotAccepted => "agreement_email_volume",
            Self::AgreementPrivacyAndTermsNotAccepted => "agreement_privacy_and_terms",
        };
        crate::app::lib::validation_error_formatter::Entry::new(MODEL_NAME, attribute, "accepted")
    }
}

impl EmailSubscriptionsConfirmation {
    pub fn from_strings(email_volume: Option<&str>, privacy_and_terms: Option<&str>) -> Self {
        Self {
            agreement_email_volume: crate::vendor::active_model::cast(email_volume),
            agreement_privacy_and_terms: crate::vendor::active_model::cast(privacy_and_terms),
        }
    }

    pub fn validate(self) -> Vec<Error> {
        let mut errors = Vec::new();
        if self.agreement_email_volume == Some(false) {
            errors.push(Error::AgreementEmailVolumeNotAccepted);
        }
        if self.agreement_privacy_and_terms == Some(false) {
            errors.push(Error::AgreementPrivacyAndTermsNotAccepted);
        }
        errors
    }

    pub fn is_valid(self) -> bool {
        self.validate().is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::lib::validation_error_formatter::ToEntry;

    #[test]
    fn acceptance_allows_nil_and_rejects_only_explicit_false() {
        assert!(EmailSubscriptionsConfirmation::default().is_valid());
        assert!(EmailSubscriptionsConfirmation::from_strings(Some("1"), Some("true")).is_valid());
        let subject = EmailSubscriptionsConfirmation::from_strings(Some("0"), None);
        assert_eq!(
            subject.validate(),
            vec![Error::AgreementEmailVolumeNotAccepted]
        );
        assert_eq!(
            subject.validate()[0].message(),
            "Agreement email volume must be accepted"
        );
    }
}
