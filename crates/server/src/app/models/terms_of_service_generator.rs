use crate::vendor::ruby_string::is_blank;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Variable {
    AdminEmail,
    ArbitrationAddress,
    ArbitrationWebsite,
    ChoiceOfLaw,
    DmcaAddress,
    DmcaEmail,
    Domain,
    Jurisdiction,
    MinAge,
}

pub const VARIABLES: [Variable; 9] = [
    Variable::AdminEmail,
    Variable::ArbitrationAddress,
    Variable::ArbitrationWebsite,
    Variable::ChoiceOfLaw,
    Variable::DmcaAddress,
    Variable::DmcaEmail,
    Variable::Domain,
    Variable::Jurisdiction,
    Variable::MinAge,
];

pub const MODEL_NAME: &str = "terms_of_service/generator";

impl Variable {
    pub fn key(self) -> &'static str {
        match self {
            Self::AdminEmail => "admin_email",
            Self::ArbitrationAddress => "arbitration_address",
            Self::ArbitrationWebsite => "arbitration_website",
            Self::ChoiceOfLaw => "choice_of_law",
            Self::DmcaAddress => "dmca_address",
            Self::DmcaEmail => "dmca_email",
            Self::Domain => "domain",
            Self::Jurisdiction => "jurisdiction",
            Self::MinAge => "min_age",
        }
    }
}

impl crate::app::lib::validation_error_formatter::ToEntry for Variable {
    fn entry(self) -> crate::app::lib::validation_error_formatter::Entry {
        crate::app::lib::validation_error_formatter::Entry::new(MODEL_NAME, self.key(), "blank")
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Generator {
    pub admin_email: Option<String>,
    pub arbitration_address: Option<String>,
    pub arbitration_website: Option<String>,
    pub choice_of_law: Option<String>,
    pub dmca_address: Option<String>,
    pub dmca_email: Option<String>,
    pub domain: Option<String>,
    pub jurisdiction: Option<String>,
    pub min_age: Option<String>,
}

impl Generator {
    fn value(&self, variable: Variable) -> Option<&str> {
        match variable {
            Variable::AdminEmail => self.admin_email.as_deref(),
            Variable::ArbitrationAddress => self.arbitration_address.as_deref(),
            Variable::ArbitrationWebsite => self.arbitration_website.as_deref(),
            Variable::ChoiceOfLaw => self.choice_of_law.as_deref(),
            Variable::DmcaAddress => self.dmca_address.as_deref(),
            Variable::DmcaEmail => self.dmca_email.as_deref(),
            Variable::Domain => self.domain.as_deref(),
            Variable::Jurisdiction => self.jurisdiction.as_deref(),
            Variable::MinAge => self.min_age.as_deref(),
        }
    }

    pub fn validate(&self) -> Vec<Variable> {
        VARIABLES
            .into_iter()
            .filter(|variable| self.value(*variable).is_none_or(is_blank))
            .collect()
    }

    pub fn is_valid(&self) -> bool {
        self.validate().is_empty()
    }

    pub fn render(&self, template: &str) -> String {
        let replacements =
            VARIABLES.map(|variable| (variable.key(), self.value(variable).unwrap_or_default()));
        crate::vendor::i18n::interpolate(template, &replacements)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::lib::validation_error_formatter::ToEntry;

    fn generator() -> Generator {
        Generator {
            admin_email: Some("admin@example.com".to_owned()),
            arbitration_address: Some("123 Main Street".to_owned()),
            arbitration_website: Some("https://example.com/arbitration".to_owned()),
            choice_of_law: Some("New York".to_owned()),
            dmca_address: Some("456 DMCA Avenue".to_owned()),
            dmca_email: Some("dmca@example.com".to_owned()),
            domain: Some("example.com".to_owned()),
            jurisdiction: Some("New York".to_owned()),
            min_age: Some("16".to_owned()),
        }
    }

    #[test]
    fn every_variable_is_required_and_the_template_is_fully_rendered() {
        let missing = Generator::default().validate();
        assert_eq!(missing, VARIABLES);
        assert_eq!(missing[0].message(), "Admin email can't be blank");
        let generator = generator();
        assert!(generator.is_valid());
        let rails_root = std::path::Path::new(env!("MASTODON_WORKSPACE_ROOT"));
        let template =
            std::fs::read_to_string(rails_root.join("config/templates/terms-of-service.md"))
                .unwrap();
        let rendered = generator.render(&template);
        assert!(rendered.contains("located at example.com"));
        assert!(rendered.contains("at least 16 years old"));
        assert!(rendered.contains("be sent to admin@example.com"));
        assert!(!rendered.contains("%{"));
    }
}
