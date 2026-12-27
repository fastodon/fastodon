use crate::vendor::action_view::{self, AttrValue};
use crate::vendor::ruby_string::is_blank;

pub const BUTTON_CLASS: &str = "btn";

pub const BOOLEAN_LABEL_CLASS: &str = "checkbox";

pub const ERROR_NOTIFICATION_TAG: &str = "div";

pub const ERROR_NOTIFICATION_CLASS: &str = "error_notification";

pub const HINT_CLASS: &str = "field_with_hint";

pub const ERROR_CLASS: &str = "field_with_errors";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Label,
    Input,
    LabelInput,
    Hint,
    Error,
    Append,
    Recommended,
    WarningHint,
}

#[derive(Debug, Clone)]
pub enum Node {
    Leaf(Part),
    Single {
        part: Part,
        tag: &'static str,
        class: &'static [&'static str],
    },
    Group {
        tag: &'static str,
        class: &'static [&'static str],
        children: &'static [Node],
    },
}

pub struct Wrapper {
    pub class: &'static [&'static str],
    pub nodes: &'static [Node],
}

pub const DEFAULT: Wrapper = Wrapper {
    class: &["input"],
    nodes: &[
        Node::Leaf(Part::Input),
        Node::Single {
            part: Part::Hint,
            tag: "span",
            class: &["hint"],
        },
        Node::Single {
            part: Part::Error,
            tag: "span",
            class: &["error"],
        },
    ],
};

const WITH_LABEL_WRAPPER: &[Node] = &[
    Node::Leaf(Part::Input),
    Node::Single {
        part: Part::Append,
        tag: "div",
        class: &["label_input__append"],
    },
];

const WITH_LABEL_GROUP: &[Node] = &[
    Node::Leaf(Part::Recommended),
    Node::Leaf(Part::Label),
    Node::Group {
        tag: "div",
        class: &["label_input__wrapper"],
        children: WITH_LABEL_WRAPPER,
    },
];

pub const WITH_LABEL: Wrapper = Wrapper {
    class: &["input", "with_label"],
    nodes: &[
        Node::Group {
            tag: "div",
            class: &["label_input"],
            children: WITH_LABEL_GROUP,
        },
        Node::Single {
            part: Part::WarningHint,
            tag: "span",
            class: &["hint", "warning-hint"],
        },
        Node::Single {
            part: Part::Hint,
            tag: "span",
            class: &["hint"],
        },
        Node::Single {
            part: Part::Error,
            tag: "span",
            class: &["error"],
        },
    ],
};

pub const WITH_FLOATING_LABEL: Wrapper = Wrapper {
    class: &["input", "with_floating_label"],
    nodes: &[
        Node::Single {
            part: Part::LabelInput,
            tag: "div",
            class: &["label_input"],
        },
        Node::Single {
            part: Part::Hint,
            tag: "span",
            class: &["hint"],
        },
        Node::Single {
            part: Part::Error,
            tag: "span",
            class: &["error"],
        },
    ],
};

pub const WITH_BLOCK_LABEL: Wrapper = Wrapper {
    class: &["input", "with_block_label"],
    nodes: &[
        Node::Leaf(Part::Recommended),
        Node::Leaf(Part::Label),
        Node::Single {
            part: Part::WarningHint,
            tag: "span",
            class: &["hint", "warning-hint"],
        },
        Node::Single {
            part: Part::Hint,
            tag: "span",
            class: &["hint"],
        },
        Node::Single {
            part: Part::Input,
            tag: "div",
            class: &["label_input"],
        },
        Node::Single {
            part: Part::Error,
            tag: "span",
            class: &["error"],
        },
    ],
};

pub fn sanitized_object_name(object_name: &str) -> String {
    let replaced = object_name.replace("][", "_");
    let mapped: String = replaced
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '-' | ':' | '.' | '_') {
                character
            } else {
                '_'
            }
        })
        .collect();
    mapped.strip_suffix('_').unwrap_or(&mapped).to_owned()
}

pub fn nested_object_name(parent: &str, child: &str) -> String {
    format!("{parent}[{child}]")
}

pub fn lookup_model_names(object_name: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut current = String::new();
    for character in object_name.chars() {
        if character.is_alphanumeric() || character == '_' {
            if current.is_empty() && character.is_numeric() {
                continue;
            }
            current.push(character);
        } else if !current.is_empty() {
            names.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        names.push(current);
    }
    names
        .into_iter()
        .map(|name| {
            name.strip_suffix("_attributes")
                .map(str::to_owned)
                .unwrap_or(name)
        })
        .collect()
}

pub fn wrapper(name: &str) -> &'static Wrapper {
    match name {
        "with_label" => &WITH_LABEL,
        "with_floating_label" => &WITH_FLOATING_LABEL,
        "with_block_label" => &WITH_BLOCK_LABEL,
        _ => &DEFAULT,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    String,
    Text,
    DateTime,
    Url,
    Email,
    Password,
    Integer,
    Boolean,
    Hidden,
    File,
    Select,
    Date,
    GroupedSelect,
    RadioButtons,
    CheckBoxes,
}

impl Kind {
    pub fn input_type(self) -> &'static str {
        match self {
            Self::String => "string",
            Self::Text => "text",
            Self::DateTime => "datetime",
            Self::Url => "url",
            Self::Email => "email",
            Self::Password => "password",
            Self::Integer => "integer",
            Self::Boolean => "boolean",
            Self::Hidden => "hidden",
            Self::File => "file",
            Self::Select => "select",
            Self::Date => "date",
            Self::GroupedSelect => "grouped_select",
            Self::RadioButtons => "radio_buttons",
            Self::CheckBoxes => "check_boxes",
        }
    }

    fn has_required_class(self) -> bool {
        self != Self::Hidden
    }

    fn labelled(self) -> bool {
        self != Self::Hidden
    }
}

#[derive(Debug, Clone, Default)]
pub struct Input {
    pub object_name: String,
    pub attribute: String,
    pub kind: Option<Kind>,
    pub wrapper: String,
    pub value: Option<String>,
    pub checked: bool,
    pub label: Option<String>,
    pub show_label: bool,
    pub hint: Option<String>,
    pub warning_hint: Option<String>,
    pub append: Option<String>,
    pub recommended: Option<(String, String)>,
    pub required: bool,
    pub readonly: bool,
    pub autofocus: bool,
    pub placeholder: Option<String>,
    pub disabled: bool,
    pub collection: Vec<(String, String)>,
    /// For a select, each collection item's own HTML options (`[label, value, { ... }]`),
    /// by index; `options_for_select` puts them before `selected` and `value`.
    pub option_html: Vec<Vec<(String, AttrValue)>>,
    pub include_blank: bool,
    pub input_html: Vec<(String, AttrValue)>,
    pub wrapper_html_class: Option<String>,
    pub wrapper_html_data: Vec<(String, String)>,
    pub errors: Vec<String>,
    pub input_type: Option<String>,
    pub custom_input: Option<String>,
    pub label_for: Option<String>,
    pub wrapper_id_class: Option<String>,
    pub collection_wrapper_tag: Option<String>,
    pub item_wrapper_tag: Option<String>,
    pub selected: Vec<String>,
    pub collection_html_labels: bool,
    pub emit_selected_attribute: bool,
    pub grouped_collection: Vec<(String, Vec<(String, String)>)>,
    pub date: Option<(i32, u32, u32)>,
    pub start_year: i32,
    pub end_year: i32,
    pub month_names: Vec<String>,
    pub blank_label: Option<String>,
    pub required_class_only: bool,
    pub disabled_values: Vec<String>,
    pub field_id_override: Option<String>,
}

pub fn sanitized_value(value: &str) -> String {
    value
        .chars()
        .map(|character| {
            if character.is_whitespace() || character == '.' {
                '_'
            } else {
                character
            }
        })
        .filter(|character| *character == '-' || character.is_alphanumeric() || *character == '_')
        .flat_map(char::to_lowercase)
        .collect()
}

impl Input {
    pub fn new(object_name: &str, attribute: &str, kind: Kind, wrapper: &str) -> Self {
        Self {
            object_name: object_name.to_owned(),
            attribute: attribute.to_owned(),
            kind: Some(kind),
            wrapper: wrapper.to_owned(),
            show_label: true,
            ..Self::default()
        }
    }

    pub fn translate_label_and_hint(&mut self, locale: &str) {
        let models = [self.object_name.as_str()];
        self.label = translate_from_namespace(locale, "labels", &models, None, &self.attribute)
            .map(str::to_owned);
        self.hint = translate_from_namespace(locale, "hints", &models, None, &self.attribute)
            .map(str::to_owned);
    }

    pub fn translate_label_and_hint_or_humanize(&mut self, locale: &str) {
        self.translate_label_and_hint(locale);
        if self.label.is_none() {
            self.label = Some(humanize(&self.attribute));
        }
    }

    fn kind(&self) -> Kind {
        self.kind.unwrap_or(Kind::String)
    }

    /// The id the input element gets: an `input_html: { id: }` replaces the generated one.
    fn element_id(&self) -> String {
        self.input_html
            .iter()
            .find_map(|(key, value)| match value {
                AttrValue::Str(id) if key == "id" => Some(id.clone()),
                _ => None,
            })
            .unwrap_or_else(|| self.field_id())
    }

    fn field_id(&self) -> String {
        self.field_id_override.clone().unwrap_or_else(|| {
            format!(
                "{}_{}",
                sanitized_object_name(&self.object_name),
                self.attribute
            )
        })
    }

    fn lookup_class(&self) -> String {
        format!(
            "{}_{}",
            lookup_model_names(&self.object_name).join("_"),
            self.attribute
        )
    }

    /// `add_default_name_and_id`: a `name` in `input_html` replaces the generated one.
    fn field_name(&self) -> String {
        self.input_html
            .iter()
            .find_map(|(key, value)| match (key.as_str(), value) {
                ("name", AttrValue::Str(name) | AttrValue::Safe(name)) => Some(name.clone()),
                _ => None,
            })
            .unwrap_or_else(|| format!("{}[{}]", self.object_name, self.attribute))
    }

    fn is_required(&self) -> bool {
        self.required || self.required_class_only
    }

    fn required_class(&self) -> Option<&'static str> {
        if !self.kind().has_required_class() {
            return None;
        }
        Some(if self.is_required() {
            "required"
        } else {
            "optional"
        })
    }

    fn type_name(&self) -> String {
        self.input_type
            .clone()
            .unwrap_or_else(|| self.kind().input_type().to_owned())
    }

    fn additional_classes(&self) -> Vec<String> {
        let mut classes = vec![self.type_name()];
        if let Some(required) = self.required_class() {
            classes.push(required.to_owned());
        }
        if self.readonly {
            classes.push("readonly".to_owned());
        }
        if self.disabled {
            classes.push("disabled".to_owned());
        }
        classes
    }

    fn label_classes(&self) -> Vec<String> {
        self.additional_classes()
            .into_iter()
            .filter(|class| class != "readonly")
            .collect()
    }

    pub fn class_value(&self) -> AttrValue {
        AttrValue::List(self.input_classes())
    }

    fn input_classes(&self) -> Vec<String> {
        let mut classes = self.additional_classes();
        if matches!(self.kind(), Kind::Url | Kind::Email) {
            classes.insert(0, "string".to_owned());
        }
        if self.kind() == Kind::Integer {
            classes.insert(0, "numeric".to_owned());
        }
        classes
    }

    fn has_errors(&self) -> bool {
        !self.errors.is_empty()
    }

    fn has_hint(&self) -> bool {
        self.hint.as_deref().is_some_and(|hint| !is_blank(hint))
    }
}

fn class_attribute(classes: &[String]) -> Vec<(String, AttrValue)> {
    if classes.is_empty() {
        return Vec::new();
    }
    vec![("class".to_owned(), AttrValue::List(classes.to_vec()))]
}

pub(crate) fn merge(attributes: &mut Vec<(String, AttrValue)>, extra: &[(String, AttrValue)]) {
    for (name, value) in extra {
        match attributes.iter_mut().find(|(key, _)| key == name) {
            Some(slot) => slot.1 = value.clone(),
            None => attributes.push((name.clone(), value.clone())),
        }
    }
}

pub fn render(input: &Input) -> String {
    let wrapper = wrapper(&input.wrapper);

    let mut classes: Vec<String> = wrapper
        .class
        .iter()
        .map(|value| (*value).to_owned())
        .collect();
    classes.extend(input.additional_classes());
    classes.push(
        input
            .wrapper_id_class
            .clone()
            .unwrap_or_else(|| input.lookup_class()),
    );
    if input.has_errors() {
        classes.push(ERROR_CLASS.to_owned());
    }
    if input.has_hint() {
        classes.push(HINT_CLASS.to_owned());
    }
    if let Some(extra) = &input.wrapper_html_class {
        classes.push(extra.clone());
    }

    let content = render_nodes(wrapper.nodes, input);
    let mut attributes: Vec<(String, AttrValue)> = input
        .wrapper_html_data
        .iter()
        .map(|(key, value)| (format!("data-{key}"), AttrValue::str(value)))
        .collect();
    attributes.extend(class_attribute(&classes));
    action_view::tag(
        "div",
        Some(&action_view::Content::safe(content)),
        &attributes,
    )
}

fn render_nodes(nodes: &[Node], input: &Input) -> String {
    let mut out = String::new();
    for node in nodes {
        out.push_str(&render_node(node, input));
    }
    out
}

fn render_node(node: &Node, input: &Input) -> String {
    match node {
        Node::Leaf(part) => render_part(*part, input).unwrap_or_default(),
        Node::Single { part, tag, class } => match render_part(*part, input) {
            Some(content) => action_view::tag(
                tag,
                Some(&action_view::Content::safe(content)),
                &class_attribute(
                    &class
                        .iter()
                        .map(|value| (*value).to_owned())
                        .collect::<Vec<_>>(),
                ),
            ),
            None => String::new(),
        },
        Node::Group {
            tag,
            class,
            children,
        } => action_view::tag(
            tag,
            Some(&action_view::Content::safe(render_nodes(children, input))),
            &class_attribute(
                &class
                    .iter()
                    .map(|value| (*value).to_owned())
                    .collect::<Vec<_>>(),
            ),
        ),
    }
}

fn render_part(part: Part, input: &Input) -> Option<String> {
    match part {
        Part::Label => Some(render_label(input)),
        Part::Input => Some(render_input(input)),
        Part::LabelInput => Some(format!("{}{}", render_label(input), render_input(input))),
        Part::Hint => input
            .hint
            .as_deref()
            .filter(|hint| !is_blank(hint))
            .map(str::to_owned),
        Part::Error => input
            .errors
            .first()
            .map(|error| action_view::escape_once_html(error)),
        Part::Append => input
            .append
            .as_deref()
            .filter(|value| !is_blank(value))
            .map(str::to_owned),
        Part::WarningHint => input
            .warning_hint
            .as_deref()
            .filter(|value| !is_blank(value))
            .map(str::to_owned),
        Part::Recommended => None,
    }
}

fn has_recommended(nodes: &[Node]) -> bool {
    nodes.iter().any(|node| match node {
        Node::Leaf(part) => *part == Part::Recommended,
        Node::Single { part, .. } => *part == Part::Recommended,
        Node::Group { children, .. } => has_recommended(children),
    })
}

fn render_label(input: &Input) -> String {
    if !input.show_label || !input.kind().labelled() {
        return String::new();
    }
    let Some(text) = input.label.as_deref() else {
        return String::new();
    };

    let mut body = action_view::escape_once_html(text);
    if let Some((key, translation)) = input
        .recommended
        .as_ref()
        .filter(|_| has_recommended(wrapper(&input.wrapper).nodes))
    {
        body.push_str(&format!(
            " {}",
            action_view::tag(
                "span",
                Some(&action_view::Content::text(translation.clone())),
                &[("class".to_owned(), AttrValue::str(key))],
            )
        ));
    }
    if input.is_required() {
        body.push_str(" <abbr title=\"required\">*</abbr>");
    }

    let mut attributes = class_attribute(&input.label_classes());
    if matches!(input.kind(), Kind::RadioButtons | Kind::CheckBoxes) {
        return action_view::tag(
            "label",
            Some(&action_view::Content::safe(body)),
            &attributes,
        );
    }
    attributes.push((
        "for".to_owned(),
        AttrValue::str(
            input
                .label_for
                .clone()
                .unwrap_or_else(|| input.element_id()),
        ),
    ));
    action_view::tag(
        "label",
        Some(&action_view::Content::safe(body)),
        &attributes,
    )
}

fn base_attributes(input: &Input) -> Vec<(String, AttrValue)> {
    let mut attributes = input.input_html.clone();
    merge(&mut attributes, &class_attribute(&input.input_classes()));
    if input.readonly {
        attributes.push(("readonly".to_owned(), AttrValue::Boolean(true)));
    }
    if input.autofocus {
        attributes.push(("autofocus".to_owned(), AttrValue::Boolean(true)));
    }
    if input.disabled {
        attributes.push(("disabled".to_owned(), AttrValue::Boolean(true)));
    }
    attributes.push(("required".to_owned(), AttrValue::Boolean(input.required)));
    if input.has_errors() {
        attributes.push(("aria-invalid".to_owned(), AttrValue::str("true")));
    }
    if let Some(placeholder) = &input.placeholder {
        attributes.push(("placeholder".to_owned(), AttrValue::str(placeholder)));
    }
    attributes
}

/// Adds the generated name unless `input_html` already set one, which keeps its position.
fn push_name(attributes: &mut Vec<(String, AttrValue)>, input: &Input) {
    if !attributes.iter().any(|(key, _)| key == "name") {
        attributes.push(("name".to_owned(), AttrValue::str(input.field_name())));
    }
}

/// Adds the generated id unless `input_html` already set one, which keeps its position.
fn push_id(attributes: &mut Vec<(String, AttrValue)>, input: &Input) {
    if !attributes.iter().any(|(key, _)| key == "id") {
        attributes.push(("id".to_owned(), AttrValue::str(input.field_id())));
    }
}

fn with_size(attributes: &mut Vec<(String, AttrValue)>) {
    if attributes.iter().any(|(key, _)| key == "size") {
        return;
    }
    let Some((_, maxlength)) = attributes.iter().find(|(key, _)| key == "maxlength") else {
        return;
    };
    let maxlength = maxlength.clone();
    attributes.push(("size".to_owned(), maxlength));
}

pub fn render_input(input: &Input) -> String {
    if let Some(custom) = &input.custom_input {
        return custom.clone();
    }
    match input.kind() {
        Kind::Hidden => {
            let mut attributes: Vec<(String, AttrValue)> = Vec::new();
            attributes.extend(class_attribute(&input.input_classes()));
            attributes.push(("type".to_owned(), AttrValue::str("hidden")));
            if let Some(value) = &input.value {
                attributes.push(("value".to_owned(), AttrValue::str(value)));
            }
            push_name(&mut attributes, input);
            push_id(&mut attributes, input);
            action_view::self_closing("input", &attributes)
        }
        Kind::Text => {
            let mut attributes = base_attributes(input);
            push_name(&mut attributes, input);
            push_id(&mut attributes, input);
            let body = format!(
                "\n{}",
                action_view::escape_once_html(input.value.as_deref().unwrap_or(""))
            );
            action_view::tag(
                "textarea",
                Some(&action_view::Content::safe(body)),
                &attributes,
            )
        }
        Kind::File => {
            let mut attributes = base_attributes(input);
            attributes.push(("type".to_owned(), AttrValue::str("file")));
            push_name(&mut attributes, input);
            push_id(&mut attributes, input);
            action_view::self_closing("input", &attributes)
        }
        Kind::Boolean => {
            let mut hidden_attributes = vec![("value".to_owned(), AttrValue::str("0"))];
            if input.disabled {
                hidden_attributes.push(("disabled".to_owned(), AttrValue::Boolean(true)));
            }
            hidden_attributes.push(("type".to_owned(), AttrValue::str("hidden")));
            hidden_attributes.push(("name".to_owned(), AttrValue::str(input.field_name())));
            let hidden = action_view::self_closing("input", &hidden_attributes);
            let mut attributes = base_attributes(input);
            attributes.push(("type".to_owned(), AttrValue::str("checkbox")));
            attributes.push(("value".to_owned(), AttrValue::str("1")));
            if input.checked {
                attributes.push(("checked".to_owned(), AttrValue::str("checked")));
            }
            push_name(&mut attributes, input);
            push_id(&mut attributes, input);
            let box_tag = action_view::self_closing("input", &attributes);
            format!(
                "{hidden}{}",
                action_view::tag(
                    "label",
                    Some(&action_view::Content::safe(box_tag)),
                    &[("class".to_owned(), AttrValue::str(BOOLEAN_LABEL_CLASS))],
                )
            )
        }
        Kind::Date => {
            let (year, month, day) = input.date.unwrap_or((input.start_year, 1, 1));
            let classes = class_attribute(&input.input_classes());
            let part = |index: u32, options: String| {
                let id = format!("{}_{index}i", input.field_id());
                let name = format!("{}({index}i)]", input.field_name().trim_end_matches(']'));
                let mut attributes: Vec<(String, AttrValue)> = vec![
                    ("id".to_owned(), AttrValue::str(&id)),
                    ("name".to_owned(), AttrValue::str(&name)),
                ];
                attributes.extend(classes.clone());
                action_view::tag(
                    "select",
                    Some(&action_view::Content::safe(format!("\n{options}"))),
                    &attributes,
                )
            };
            let option = |label: String, value: String, selected: bool| {
                let mut attributes: Vec<(String, AttrValue)> =
                    vec![("value".to_owned(), AttrValue::str(&value))];
                if selected {
                    attributes.push(("selected".to_owned(), AttrValue::str("selected")));
                }
                format!(
                    "{}\n",
                    action_view::tag(
                        "option",
                        Some(&action_view::Content::text(label)),
                        &attributes,
                    )
                )
            };
            let years: String = (input.start_year..=input.end_year)
                .map(|value| option(value.to_string(), value.to_string(), value == year))
                .collect();
            let months: String = input
                .month_names
                .iter()
                .enumerate()
                .map(|(index, name)| {
                    let value = index as u32 + 1;
                    option(name.clone(), value.to_string(), value == month)
                })
                .collect();
            let days: String = (1..=31u32)
                .map(|value| option(value.to_string(), value.to_string(), value == day))
                .collect();
            format!(
                "{}\n{}\n{}\n",
                part(1, years),
                part(2, months),
                part(3, days)
            )
        }
        Kind::GroupedSelect => {
            let selected = input.value.as_deref();
            let groups: String = input
                .grouped_collection
                .iter()
                .map(|(label, entries)| {
                    let rendered: Vec<String> = entries
                        .iter()
                        .map(|(text, value)| {
                            let mut attributes: Vec<(String, AttrValue)> = Vec::new();
                            if selected == Some(value.as_str()) {
                                attributes
                                    .push(("selected".to_owned(), AttrValue::str("selected")));
                            }
                            attributes.push(("value".to_owned(), AttrValue::str(value)));
                            action_view::tag(
                                "option",
                                Some(&action_view::Content::text(text.clone())),
                                &attributes,
                            )
                        })
                        .collect();
                    action_view::tag(
                        "optgroup",
                        Some(&action_view::Content::safe(rendered.join("\n"))),
                        &[("label".to_owned(), AttrValue::str(label))],
                    )
                })
                .collect();
            let mut attributes = base_attributes(input);
            push_name(&mut attributes, input);
            push_id(&mut attributes, input);
            action_view::tag(
                "select",
                Some(&action_view::Content::safe(groups)),
                &attributes,
            )
        }
        Kind::Select => {
            let mut options = String::new();
            if input.include_blank {
                match &input.blank_label {
                    Some(label) => options.push_str(&format!(
                        "{}\n",
                        action_view::tag(
                            "option",
                            Some(&action_view::Content::text(label.clone())),
                            &[("value".to_owned(), AttrValue::str(""))],
                        )
                    )),
                    None => options.push_str("<option value=\"\" label=\" \"></option>\n"),
                }
            }
            let selected = input.value.as_deref();
            let rendered: Vec<String> = input
                .collection
                .iter()
                .enumerate()
                .map(|(index, (label, value))| {
                    let mut attributes: Vec<(String, AttrValue)> =
                        input.option_html.get(index).cloned().unwrap_or_default();
                    if selected == Some(value.as_str()) {
                        attributes.push(("selected".to_owned(), AttrValue::str("selected")));
                    }
                    attributes.push(("value".to_owned(), AttrValue::str(value)));
                    action_view::tag(
                        "option",
                        Some(&action_view::Content::text(label.clone())),
                        &attributes,
                    )
                })
                .collect();
            options.push_str(&rendered.join("\n"));
            let mut attributes = base_attributes(input);
            push_name(&mut attributes, input);
            push_id(&mut attributes, input);
            action_view::tag(
                "select",
                Some(&action_view::Content::safe(options)),
                &attributes,
            )
        }
        Kind::Integer => {
            let mut attributes = base_attributes(input);
            attributes.push(("type".to_owned(), AttrValue::str("number")));
            attributes.push(("step".to_owned(), AttrValue::str("1")));
            if let Some(value) = &input.value {
                attributes.push(("value".to_owned(), AttrValue::str(value)));
            }
            push_name(&mut attributes, input);
            push_id(&mut attributes, input);
            action_view::self_closing("input", &attributes)
        }
        Kind::RadioButtons | Kind::CheckBoxes => render_collection(input),
        Kind::Password => {
            let mut attributes = base_attributes(input);
            with_size(&mut attributes);
            attributes.push(("type".to_owned(), AttrValue::str("password")));
            push_name(&mut attributes, input);
            push_id(&mut attributes, input);
            action_view::self_closing("input", &attributes)
        }
        Kind::String | Kind::Url | Kind::Email | Kind::DateTime => {
            let mut attributes = base_attributes(input);
            if input.kind() != Kind::DateTime {
                with_size(&mut attributes);
            }
            let field_type = match input.kind() {
                Kind::Url => "url",
                Kind::Email => "email",
                Kind::DateTime => "datetime-local",
                _ => "text",
            };
            if !attributes.iter().any(|(key, _)| key == "type") {
                attributes.push(("type".to_owned(), AttrValue::str(field_type)));
            }
            if let Some(value) = &input.value {
                attributes.push(("value".to_owned(), AttrValue::str(value)));
            }
            push_name(&mut attributes, input);
            push_id(&mut attributes, input);
            action_view::self_closing("input", &attributes)
        }
    }
}

fn render_collection(input: &Input) -> String {
    let multiple = input.kind() == Kind::CheckBoxes;
    let name = if multiple {
        format!("{}[]", input.field_name())
    } else {
        input.field_name()
    };
    let item_class = if multiple { "checkbox" } else { "radio" };
    let field_type = if multiple { "checkbox" } else { "radio" };

    let mut out = action_view::self_closing(
        "input",
        &[
            ("type".to_owned(), AttrValue::str("hidden")),
            ("name".to_owned(), AttrValue::str(&name)),
            ("value".to_owned(), AttrValue::str("")),
        ],
    );

    let is_selected = |value: &str| {
        if input.selected.is_empty() {
            input.value.as_deref() == Some(value)
        } else {
            input.selected.iter().any(|entry| entry == value)
        }
    };
    for (label, value) in &input.collection {
        let sanitized = sanitized_value(value);
        let id = format!("{}_{}", input.field_id(), sanitized);
        // `Builder#label`: `for` is an explicit input id, else the tag id of
        // `sanitize_attribute_name(value)`, which drops the suffix of an empty value.
        let label_for = match input.input_html.iter().find(|(name, _)| name == "id") {
            Some((_, explicit)) => explicit.clone(),
            None if sanitized.is_empty() => AttrValue::str(input.field_id()),
            None => AttrValue::str(&id),
        };
        let mut attributes = class_attribute(&input.additional_classes());
        if input.emit_selected_attribute && is_selected(value) {
            attributes.push(("selected".to_owned(), AttrValue::str("selected")));
        }
        if input.disabled || input.disabled_values.iter().any(|entry| entry == value) {
            attributes.push(("disabled".to_owned(), AttrValue::Boolean(true)));
        }
        if input.required {
            attributes.push(("required".to_owned(), AttrValue::Boolean(true)));
        }
        attributes.push(("type".to_owned(), AttrValue::str(field_type)));
        attributes.push(("value".to_owned(), AttrValue::str(value)));
        if is_selected(value) {
            attributes.push(("checked".to_owned(), AttrValue::str("checked")));
        }
        attributes.push(("name".to_owned(), AttrValue::str(&name)));
        attributes.push(("id".to_owned(), AttrValue::str(&id)));
        merge(&mut attributes, &input.input_html);

        let control = action_view::self_closing("input", &attributes);
        let rendered_label = if input.collection_html_labels {
            label.clone()
        } else {
            action_view::escape_once_html(label)
        };
        let inner = action_view::tag(
            "label",
            Some(&action_view::Content::safe(format!(
                "{control}{rendered_label}"
            ))),
            &[("for".to_owned(), label_for)],
        );
        out.push_str(&action_view::tag(
            input.item_wrapper_tag.as_deref().unwrap_or("span"),
            Some(&action_view::Content::safe(inner)),
            &[("class".to_owned(), AttrValue::str(item_class))],
        ));
    }

    match &input.collection_wrapper_tag {
        Some(tag) => action_view::tag(tag, Some(&action_view::Content::safe(out)), &[]),
        None => out,
    }
}

pub use mastodon_data::simple_form_i18n_data::*;

pub fn translate(locale: &str, key: &str) -> Option<&'static str> {
    let find = |locale: &str| SIMPLE_FORM_TRANSLATIONS.get(locale, key);
    find(locale)
        .or_else(|| find(crate::config::i18n::FALLBACK_LOCALE))
        .filter(|value| !is_blank(value))
}

pub fn translate_from_namespace(
    locale: &str,
    namespace: &str,
    model_names: &[&str],
    action: Option<&str>,
    attribute: &str,
) -> Option<&'static str> {
    if let Some(action) = action {
        for model in model_names {
            let key = format!("{namespace}.{model}.{action}.{attribute}");
            if let Some(value) = translate(locale, &key) {
                return Some(value);
            }
        }
    }
    for model in model_names {
        let key = format!("{namespace}.{model}.{attribute}");
        if let Some(value) = translate(locale, &key) {
            return Some(value);
        }
    }
    if let Some(action) = action {
        let key = format!("{namespace}.defaults.{action}.{attribute}");
        if let Some(value) = translate(locale, &key) {
            return Some(value);
        }
    }
    translate(locale, &format!("{namespace}.defaults.{attribute}"))
}

pub fn label_translation(
    locale: &str,
    model_names: &[&str],
    action: Option<&str>,
    attribute: &str,
    human_attribute_name: &str,
) -> String {
    translate_from_namespace(locale, "labels", model_names, action, attribute)
        .map(str::to_owned)
        .unwrap_or_else(|| human_attribute_name.to_owned())
}

pub fn humanize(attribute: &str) -> String {
    let stripped = attribute.strip_suffix("_id").unwrap_or(attribute);
    let spaced = stripped.replace('_', " ");
    let mut chars = spaced.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

pub const FORM_CLASS: &str = "simple_form";

#[derive(Debug, Clone)]
pub enum Record<'a> {
    Scope(&'a str),
    Model {
        dom_class: &'a str,
        persisted_id: Option<i64>,
    },
    KeylessModel(&'a str),
}

#[derive(Debug, Clone)]
pub struct Form<'a> {
    pub record: Record<'a>,
    pub as_name: Option<&'a str>,
    pub url: &'a str,
    pub html: Vec<(String, AttrValue)>,
    pub authenticity_token: Option<&'a str>,
}

impl Form<'_> {
    fn action(&self) -> &'static str {
        match &self.record {
            Record::Model {
                persisted_id: Some(_),
                ..
            }
            | Record::KeylessModel(_) => "edit",
            _ => "new",
        }
    }

    fn css_class(&self) -> String {
        match (&self.record, self.as_name) {
            (Record::Scope(name), as_name) => (*as_name.unwrap_or(name)).to_owned(),
            (Record::Model { .. } | Record::KeylessModel(_), Some(as_name)) => {
                format!("{}_{as_name}", self.action())
            }
            (Record::Model { dom_class, .. } | Record::KeylessModel(dom_class), None) => {
                format!("{}_{dom_class}", self.action())
            }
        }
    }

    fn dom_id(&self) -> Option<String> {
        match (&self.record, self.as_name) {
            (Record::Scope(_), _) => None,
            (Record::Model { .. } | Record::KeylessModel(_), Some(as_name)) => {
                Some(format!("{}_{as_name}", self.action()))
            }
            (Record::KeylessModel(dom_class), None) => Some(format!("edit_{dom_class}")),
            (
                Record::Model {
                    dom_class,
                    persisted_id,
                },
                None,
            ) => Some(match persisted_id {
                Some(id) => format!("edit_{dom_class}_{id}"),
                None => format!("new_{dom_class}"),
            }),
        }
    }

    fn verb(&self) -> &'static str {
        match self.action() {
            "edit" => "patch",
            _ => "post",
        }
    }
}

pub fn form_for(form: &Form<'_>, body: &str) -> String {
    let mut html = form.html.clone();

    let enctype = html
        .iter()
        .position(|(key, _)| key == "enctype")
        .map(|index| html.remove(index));
    if !html.iter().any(|(key, _)| key == "novalidate") {
        html.push(("novalidate".to_owned(), AttrValue::Boolean(true)));
    }
    if let Some(enctype) = enctype {
        html.push(enctype);
    }
    let form_class = match html.iter().position(|(key, _)| key == "class") {
        Some(index) => {
            let given = html[index].1.clone();
            let mut classes = vec![FORM_CLASS.to_owned()];
            if let AttrValue::Str(value) = &given {
                if !value.is_empty() {
                    classes.push(value.clone());
                }
            }
            html[index].1 = AttrValue::List(classes);
            None
        }
        None => Some(AttrValue::List(vec![
            FORM_CLASS.to_owned(),
            form.css_class(),
        ])),
    };
    if let Some(value) = form_class {
        html.push(("class".to_owned(), value));
    }

    if matches!(form.record, Record::Model { .. } | Record::KeylessModel(_)) {
        let mut merged: Vec<(String, AttrValue)> = Vec::new();
        for (key, fallback) in [
            ("class", AttrValue::Nil),
            (
                "id",
                form.dom_id().map(AttrValue::Str).unwrap_or(AttrValue::Nil),
            ),
            ("method", AttrValue::str(form.verb())),
        ] {
            match html.iter().find(|(name, _)| name == key) {
                Some((_, value)) => merged.push((key.to_owned(), value.clone())),
                None => merged.push((key.to_owned(), fallback)),
            }
        }
        for (key, value) in &html {
            if !merged.iter().any(|(name, _)| name == key) {
                merged.push((key.clone(), value.clone()));
            }
        }
        html = merged;
    }

    let verb = html
        .iter()
        .position(|(key, _)| key == "method")
        .map(|index| html.remove(index).1)
        .and_then(|value| match value {
            AttrValue::Str(value) => Some(value),
            _ => None,
        })
        .unwrap_or_else(|| "post".to_owned());

    html.push(("action".to_owned(), AttrValue::str(form.url)));
    html.push(("accept-charset".to_owned(), AttrValue::str("UTF-8")));
    let wire_verb = if verb == "get" { "get" } else { "post" };
    html.push(("method".to_owned(), AttrValue::str(wire_verb)));

    let mut extra = String::new();
    if !matches!(verb.as_str(), "get" | "post") {
        extra.push_str(&action_view::self_closing(
            "input",
            &[
                ("type".to_owned(), AttrValue::str("hidden")),
                ("name".to_owned(), AttrValue::str("_method")),
                ("value".to_owned(), AttrValue::str(&verb)),
            ],
        ));
    }
    if let Some(token) = form.authenticity_token {
        extra.push_str(&crate::vendor::action_view::authenticity_token_field(token));
    }

    action_view::tag(
        "form",
        Some(&action_view::Content::safe(format!("{extra}{body}"))),
        &html,
    )
}

/// `f.actions { f.button :button, t(label_key), type: :submit }`.
pub fn actions(locale: &str, label_key: &str) -> String {
    format!(
        "<div class=\"actions\">\n{}\n</div>\n",
        button(
            "button",
            crate::app::views::views_i18n::t(locale, label_key),
            "submit"
        )
    )
}

pub fn button(name: &str, label: &str, button_type: &str) -> String {
    button_with(name, label, button_type, None, false)
}

pub fn button_with_value(
    name: &str,
    value: &str,
    label: &str,
    button_type: &str,
    extra_class: Option<&str>,
) -> String {
    let mut classes = vec![BUTTON_CLASS.to_owned()];
    classes.extend(
        extra_class
            .unwrap_or_default()
            .split_ascii_whitespace()
            .map(str::to_owned),
    );
    action_view::tag(
        "button",
        Some(&action_view::Content::text(label)),
        &[
            ("name".to_owned(), AttrValue::str(name)),
            ("type".to_owned(), AttrValue::str(button_type)),
            ("value".to_owned(), AttrValue::str(value)),
            ("class".to_owned(), AttrValue::List(classes)),
        ],
    )
}

pub fn button_with(
    name: &str,
    label: &str,
    button_type: &str,
    extra_class: Option<&str>,
    disabled: bool,
) -> String {
    let mut classes = vec![BUTTON_CLASS.to_owned()];
    classes.extend(
        extra_class
            .unwrap_or_default()
            .split_ascii_whitespace()
            .map(str::to_owned),
    );
    let mut attributes = vec![
        ("name".to_owned(), AttrValue::str(name)),
        ("type".to_owned(), AttrValue::str(button_type)),
        ("class".to_owned(), AttrValue::List(classes)),
    ];
    if disabled {
        attributes.push(("disabled".to_owned(), AttrValue::Boolean(true)));
    }
    action_view::tag(
        "button",
        Some(&action_view::Content::text(label)),
        &attributes,
    )
}

pub fn submit(label: &str) -> String {
    action_view::self_closing(
        "input",
        &[
            ("type".to_owned(), AttrValue::str("submit")),
            ("name".to_owned(), AttrValue::str("commit")),
            ("value".to_owned(), AttrValue::str(label)),
            ("data-disable-with".to_owned(), AttrValue::str(label)),
        ],
    )
}

pub fn submit_with(value: &str, extra_class: Option<&str>, disable_with: &str) -> String {
    let mut classes = vec![BUTTON_CLASS.to_owned()];
    classes.extend(
        extra_class
            .unwrap_or_default()
            .split_ascii_whitespace()
            .map(str::to_owned),
    );
    action_view::self_closing(
        "input",
        &[
            ("type".to_owned(), AttrValue::str("submit")),
            ("name".to_owned(), AttrValue::str("commit")),
            ("value".to_owned(), AttrValue::str(value)),
            ("class".to_owned(), AttrValue::List(classes)),
            ("data-disable-with".to_owned(), AttrValue::str(disable_with)),
        ],
    )
}

pub fn error_notification(message: &str) -> String {
    action_view::tag(
        ERROR_NOTIFICATION_TAG,
        Some(&action_view::Content::text(message)),
        &[("class".to_owned(), AttrValue::str(ERROR_NOTIFICATION_CLASS))],
    )
}
