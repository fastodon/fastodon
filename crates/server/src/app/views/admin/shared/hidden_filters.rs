use crate::vendor::action_view::{self, AttrValue};

pub fn render(keys: &[&str], carried: &[(String, String)]) -> String {
    keys.iter()
        .map(|key| {
            match carried
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value.as_str())
            {
                Some(value) => format!(
                    "{}\n",
                    action_view::self_closing(
                        "input",
                        &[
                            ("value".to_owned(), AttrValue::str(value)),
                            ("type".to_owned(), AttrValue::str("hidden")),
                            ("name".to_owned(), AttrValue::str(*key)),
                            ("id".to_owned(), AttrValue::str(*key)),
                        ],
                    )
                ),
                None => "\n".to_owned(),
            }
        })
        .collect()
}
