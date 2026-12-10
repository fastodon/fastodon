use crate::vendor::action_view::AttrValue;
use crate::vendor::simple_form::{self, Kind};

include!("../../vendor/date_order_data.rs");

pub const DEFAULT_ORDER: [&str; 3] = ["year", "month", "day"];

pub fn position(part: &str) -> u8 {
    match part {
        "year" => 1,
        "month" => 2,
        "day" => 3,
        "hour" => 4,
        "minute" => 5,
        _ => 6,
    }
}

/// `OPTIONS`
pub fn options(part: &str) -> Vec<(String, AttrValue)> {
    let (autocomplete, length, placeholder) = match part {
        "day" => ("bday-day", "2", "DD"),
        "month" => ("bday-month", "2", "MM"),
        _ => ("bday-year", "4", "YYYY"),
    };
    vec![
        ("autocomplete".to_owned(), AttrValue::str(autocomplete)),
        ("maxlength".to_owned(), AttrValue::str(length)),
        ("size".to_owned(), AttrValue::str(length)),
        ("pattern".to_owned(), AttrValue::str("[0-9]+")),
        ("placeholder".to_owned(), AttrValue::str(placeholder)),
    ]
}

pub fn ordered_parts(locale: &str) -> Vec<&'static str> {
    DATE_ORDER
        .iter()
        .find(|(candidate, _)| *candidate == locale)
        .map(|(_, order)| order.to_vec())
        .unwrap_or_else(|| DEFAULT_ORDER.to_vec())
}

pub fn label_target(attribute: &str, locale: &str) -> String {
    let first = ordered_parts(locale)
        .first()
        .copied()
        .unwrap_or(DEFAULT_ORDER[0]);
    format!("{attribute}_{}i", position(first))
}

pub struct Values {
    pub year: Option<String>,
    pub month: Option<String>,
    pub day: Option<String>,
}

impl Values {
    pub fn parse(raw: &str) -> Self {
        let parsed = crate::vendor::ruby_date::parse(raw).unwrap_or_default();
        Self {
            year: parsed.year.map(|value| value.to_string()),
            month: parsed.mon.map(|value| value.to_string()),
            day: parsed.mday.map(|value| value.to_string()),
        }
    }

    fn get(&self, part: &str) -> Option<&str> {
        match part {
            "day" => self.day.as_deref(),
            "month" => self.month.as_deref(),
            _ => self.year.as_deref(),
        }
    }
}

pub struct Fields<'a> {
    pub object_name: &'a str,
    pub attribute: &'a str,
    pub locale: &'a str,
    pub values: Values,
    pub aria_labels: &'a dyn Fn(u8) -> String,
    pub input_html: Vec<(String, AttrValue)>,
}

pub const INPUT_TYPE: &str = "date_of_birth";

pub fn render(fields: &Fields<'_>) -> String {
    let mut out = String::new();
    let classes = simple_form::Input {
        input_type: Some(INPUT_TYPE.to_owned()),
        ..simple_form::Input::new(
            fields.object_name,
            fields.attribute,
            Kind::String,
            "default",
        )
    };
    for part in ordered_parts(fields.locale) {
        let index = position(part);
        let id = format!("{}_{}_{index}i", fields.object_name, fields.attribute);

        let mut attributes: Vec<(String, AttrValue)> = fields.input_html.clone();
        push(&mut attributes, ("class", classes.class_value()));
        push(&mut attributes, ("inputmode", AttrValue::str("numeric")));
        for (key, value) in options(part) {
            push(&mut attributes, (key.as_str(), value));
        }
        push(&mut attributes, ("id", AttrValue::str(&id)));
        push(
            &mut attributes,
            ("aria-label", AttrValue::str((fields.aria_labels)(index))),
        );
        if let Some(value) = fields.values.get(part) {
            push(&mut attributes, ("value", AttrValue::str(value)));
        }
        // `text_field` sizes the field to `maxlength` unless a size is given.
        if !attributes.iter().any(|(key, _)| key == "size") {
            if let Some(maxlength) = attributes
                .iter()
                .find(|(key, _)| key == "maxlength")
                .map(|(_, value)| value.clone())
            {
                push(&mut attributes, ("size", maxlength));
            }
        }
        push(&mut attributes, ("type", AttrValue::str("text")));
        push(
            &mut attributes,
            (
                "name",
                AttrValue::str(format!(
                    "{}[{}({index}i)]",
                    fields.object_name, fields.attribute
                )),
            ),
        );
        out.push_str(&crate::vendor::action_view::self_closing(
            "input",
            &attributes,
        ));
    }
    out
}

fn push(attributes: &mut Vec<(String, AttrValue)>, entry: (&str, AttrValue)) {
    match attributes.iter_mut().find(|(key, _)| key == entry.0) {
        Some(slot) => slot.1 = entry.1,
        None => attributes.push((entry.0.to_owned(), entry.1)),
    }
}
