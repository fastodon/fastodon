use serde_json::{Map, Value};

pub fn is_node(value: &Value) -> bool {
    let Some(object) = value.as_object() else {
        return false;
    };
    !(object.contains_key("@value") || object.contains_key("@list") || object.contains_key("@set"))
        && (object.len() > 1 || !object.contains_key("@id"))
}

pub fn is_node_reference(value: &Value) -> bool {
    value
        .as_object()
        .is_some_and(|object| object.len() == 1 && object.contains_key("@id"))
}

pub fn is_node_or_ref(value: &Value) -> bool {
    value.as_object().is_some_and(|object| {
        !(object.contains_key("@value")
            || object.contains_key("@list")
            || object.contains_key("@set"))
    })
}

pub fn is_graph(value: &Value) -> bool {
    let Some(object) = value.as_object() else {
        return false;
    };
    let remaining: Vec<&String> = object
        .keys()
        .filter(|key| !matches!(key.as_str(), "@context" | "@id" | "@index"))
        .collect();
    remaining.len() == 1 && remaining[0] == "@graph"
}

pub fn is_simple_graph(value: &Value) -> bool {
    is_graph(value) && !value.as_object().is_some_and(|o| o.contains_key("@id"))
}

pub fn is_list(value: &Value) -> bool {
    value
        .as_object()
        .is_some_and(|object| object.contains_key("@list"))
}

pub fn is_index(value: &Value) -> bool {
    value
        .as_object()
        .is_some_and(|object| object.contains_key("@index"))
}

pub fn is_value(value: &Value) -> bool {
    value
        .as_object()
        .is_some_and(|object| object.contains_key("@value"))
}

pub fn as_array(value: &Value) -> Vec<Value> {
    match value {
        Value::Array(items) => items.clone(),
        other => vec![other.clone()],
    }
}

pub fn compare_values(left: &Value, right: &Value) -> bool {
    if is_node_or_ref(left) && is_node_or_ref(right) {
        let left_id = left.get("@id");
        left_id.is_some_and(|id| !id.is_null()) && left_id == right.get("@id")
    } else if is_value(left) && is_value(right) {
        left.get("@value") == right.get("@value")
            && left.get("@type") == right.get("@type")
            && left.get("@language") == right.get("@language")
            && left.get("@index") == right.get("@index")
    } else {
        left == right
    }
}

pub fn has_property(subject: &Map<String, Value>, property: &str) -> bool {
    match subject.get(property) {
        None | Some(Value::Null) | Some(Value::Bool(false)) => false,
        Some(Value::Array(items)) => !items.is_empty(),
        Some(_) => true,
    }
}

pub fn has_value(subject: &Map<String, Value>, property: &str, value: &Value) -> bool {
    if !has_property(subject, property) {
        return false;
    }
    let stored = &subject[property];
    if is_list(stored) {
        let items = stored.get("@list").cloned().unwrap_or(Value::Null);
        return match items {
            Value::Array(items) => items.iter().any(|item| compare_values(value, item)),
            other => compare_values(value, &other),
        };
    }
    match stored {
        Value::Array(items) => items.iter().any(|item| compare_values(value, item)),
        other => compare_values(value, other),
    }
}

pub fn add_value(
    subject: &mut Map<String, Value>,
    property: &str,
    value: &Value,
    property_is_array: bool,
    value_is_array: bool,
    allow_duplicate: bool,
) {
    if value_is_array {
        subject.insert(property.to_owned(), value.clone());
        return;
    }
    if let Value::Array(items) = value {
        if items.is_empty() && property_is_array {
            subject.insert(property.to_owned(), Value::Array(Vec::new()));
        }
        for item in items {
            add_value(
                subject,
                property,
                item,
                property_is_array,
                false,
                allow_duplicate,
            );
        }
        return;
    }
    let existing_truthy = !matches!(
        subject.get(property),
        None | Some(Value::Null) | Some(Value::Bool(false))
    );
    if existing_truthy {
        let already = !allow_duplicate && has_value(subject, property, value);
        let is_array = subject[property].is_array();
        if !is_array && (!already || property_is_array) {
            let current = subject[property].clone();
            subject.insert(property.to_owned(), Value::Array(vec![current]));
        }
        if !already {
            if let Some(Value::Array(items)) = subject.get_mut(property) {
                items.push(value.clone());
            }
        }
    } else if property_is_array {
        subject.insert(property.to_owned(), Value::Array(vec![value.clone()]));
    } else {
        subject.insert(property.to_owned(), value.clone());
    }
}

pub fn merge_value(hash: &mut Map<String, Value>, key: &str, value: &Value) {
    let entry = hash
        .entry(key.to_owned())
        .or_insert_with(|| Value::Array(Vec::new()));
    let Some(values) = entry.as_array_mut() else {
        return;
    };
    if key == "@list" || is_list(value) || !values.contains(value) {
        values.push(value.clone());
    }
}
