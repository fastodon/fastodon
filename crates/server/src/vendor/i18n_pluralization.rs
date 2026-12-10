include!("i18n_pluralization_data.rs");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    Default,
    OneOther,
    Other,
    OneUptoTwoOther,
    OneWithZeroOther,
    OneFewOther,
    WestSlavic,
    EastSlavic,
    Arabic,
    ScottishGaelic,
    Lithuanian,
    Latvian,
    Macedonian,
    Polish,
    Romanian,
    Slovenian,
}

impl Family {
    pub fn from_name(name: &str) -> Self {
        match name {
            "OneOther" => Self::OneOther,
            "Other" => Self::Other,
            "OneUptoTwoOther" => Self::OneUptoTwoOther,
            "OneWithZeroOther" => Self::OneWithZeroOther,
            "OneFewOther" => Self::OneFewOther,
            "WestSlavic" => Self::WestSlavic,
            "EastSlavic" => Self::EastSlavic,
            "Arabic" => Self::Arabic,
            "ScottishGaelic" => Self::ScottishGaelic,
            "Lithuanian" => Self::Lithuanian,
            "Latvian" => Self::Latvian,
            "Macedonian" => Self::Macedonian,
            "Polish" => Self::Polish,
            "Romanian" => Self::Romanian,
            "Slovenian" => Self::Slovenian,
            _ => Self::Default,
        }
    }

    pub fn key(self, count: i64) -> &'static str {
        let modulo = |divisor: i64| count.rem_euclid(divisor);
        match self {
            Self::Default | Self::OneOther => {
                if count == 1 {
                    "one"
                } else {
                    "other"
                }
            }
            Self::Other => "other",
            Self::OneUptoTwoOther => {
                if (0..2).contains(&count) {
                    "one"
                } else {
                    "other"
                }
            }
            Self::OneWithZeroOther => {
                if count == 0 || count == 1 {
                    "one"
                } else {
                    "other"
                }
            }
            Self::OneFewOther => {
                let (mod10, mod100) = (modulo(10), modulo(100));
                if mod10 == 1 && mod100 != 11 {
                    "one"
                } else if (2..=4).contains(&mod10) && !(12..=14).contains(&mod100) {
                    "few"
                } else {
                    "other"
                }
            }
            Self::WestSlavic => match count {
                1 => "one",
                2..=4 => "few",
                _ => "other",
            },
            Self::EastSlavic => {
                let (mod10, mod100) = (modulo(10), modulo(100));
                if mod10 == 1 && mod100 != 11 {
                    "one"
                } else if (2..=4).contains(&mod10) && !(12..=14).contains(&mod100) {
                    "few"
                } else if mod10 == 0 || (5..=9).contains(&mod10) || (11..=14).contains(&mod100) {
                    "many"
                } else {
                    "other"
                }
            }
            Self::Arabic => {
                let mod100 = modulo(100);
                if count == 0 {
                    "zero"
                } else if count == 1 {
                    "one"
                } else if count == 2 {
                    "two"
                } else if (3..=10).contains(&mod100) {
                    "few"
                } else if (11..=99).contains(&mod100) {
                    "many"
                } else {
                    "other"
                }
            }
            Self::ScottishGaelic => {
                if count == 1 || count == 11 {
                    "one"
                } else if count == 2 || count == 12 {
                    "two"
                } else if (3..=19).contains(&count) {
                    "few"
                } else {
                    "other"
                }
            }
            Self::Lithuanian => {
                let (mod10, mod100) = (modulo(10), modulo(100));
                if mod10 == 1 && !(11..=19).contains(&mod100) {
                    "one"
                } else if (2..=9).contains(&mod10) && !(11..=19).contains(&mod100) {
                    "few"
                } else {
                    "other"
                }
            }
            Self::Latvian => {
                if modulo(10) == 1 && modulo(100) != 11 {
                    "one"
                } else {
                    "other"
                }
            }
            Self::Macedonian => {
                if modulo(10) == 1 && count != 11 {
                    "one"
                } else {
                    "other"
                }
            }
            Self::Polish => {
                let (mod10, mod100) = (modulo(10), modulo(100));
                if count == 1 {
                    "one"
                } else if (2..=4).contains(&mod10) && !(12..=14).contains(&mod100) {
                    "few"
                } else if mod10 == 0
                    || mod10 == 1
                    || (5..=9).contains(&mod10)
                    || (12..=14).contains(&mod100)
                {
                    "many"
                } else {
                    "other"
                }
            }
            Self::Romanian => {
                if count == 1 {
                    "one"
                } else if count == 0 || (1..=19).contains(&modulo(100)) {
                    "few"
                } else {
                    "other"
                }
            }
            Self::Slovenian => match modulo(100) {
                1 => "one",
                2 => "two",
                3 | 4 => "few",
                _ => "other",
            },
        }
    }
}

pub fn family(locale: &str) -> Family {
    PLURAL_FAMILIES
        .iter()
        .find(|(candidate, _)| *candidate == locale)
        .map(|(_, name)| Family::from_name(name))
        .unwrap_or(Family::Default)
}

pub fn key(locale: &str, count: i64) -> &'static str {
    family(locale).key(count)
}
