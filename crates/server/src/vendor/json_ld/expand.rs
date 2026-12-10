use serde_json::{Map, Value};

use super::context::{Context, DocumentLoader, ParseFlags};
use super::error::{JsonLdError, Result};
use super::utils;
use super::{is_keyword, RDF_NS};

pub struct Expander<'a> {
    pub base: Option<String>,
    pub loader: &'a dyn DocumentLoader,
}

#[derive(Clone, Copy)]
struct NodeScope<'a> {
    active_property: Option<&'a str>,
    expanded_active_property: Option<&'a str>,
    type_key: Option<&'a str>,
    type_scoped_context: &'a Context,
}

impl<'a> Expander<'a> {
    pub fn new(loader: &'a dyn DocumentLoader) -> Self {
        Expander { base: None, loader }
    }

    fn base(&self) -> Option<&str> {
        self.base.as_deref()
    }

    fn parse_context(
        &self,
        context: &Context,
        local: &Value,
        override_protected: bool,
        propagate: bool,
    ) -> Result<Context> {
        context.parse(
            local,
            self.base(),
            ParseFlags {
                override_protected,
                propagate,
                validate_scoped: true,
            },
            &mut Vec::new(),
            self.loader,
        )
    }

    pub fn expand(
        &self,
        input: &Value,
        active_property: Option<&str>,
        context: &Context,
    ) -> Result<Option<Value>> {
        let expanded_active_property =
            active_property.and_then(|property| context.expand_iri(property, true, false));

        let property_scoped_context = active_property
            .and_then(|property| context.term_definitions.get(property))
            .and_then(|td| td.context.clone());

        match input {
            Value::Array(items) => {
                let is_list = active_property
                    .map(|property| context.container(property))
                    .is_some_and(|container| container.iter().any(|entry| entry == "@list"));
                let mut memo: Vec<Value> = Vec::new();
                for item in items {
                    let expanded = self.expand(item, active_property, context)?;
                    let expanded = match expanded {
                        Some(Value::Array(inner)) if is_list => {
                            let mut list = Map::new();
                            list.insert("@list".to_owned(), Value::Array(inner));
                            Some(Value::Object(list))
                        }
                        other => other,
                    };
                    match expanded {
                        None => {}
                        Some(Value::Array(inner)) => memo.extend(inner),
                        Some(other) => memo.push(other),
                    }
                }
                Ok(Some(Value::Array(memo)))
            }
            Value::Object(object) => self.expand_node(
                object,
                active_property,
                context,
                expanded_active_property.as_deref(),
                property_scoped_context.as_ref(),
            ),
            Value::Null => Ok(None),
            scalar => {
                let Some(active_property) = active_property else {
                    return Ok(None);
                };
                if expanded_active_property.as_deref() == Some("@graph") {
                    return Ok(None);
                }
                let mut context = context.clone();
                if let Some(scoped) = &property_scoped_context {
                    context = self.parse_context(&context, scoped, true, true)?;
                }
                Ok(Some(context.expand_value(
                    active_property,
                    scalar,
                    self.base(),
                )))
            }
        }
    }

    fn expand_node(
        &self,
        input: &Map<String, Value>,
        active_property: Option<&str>,
        context: &Context,
        expanded_active_property: Option<&str>,
        property_scoped_context: Option<&Value>,
    ) -> Result<Option<Value>> {
        let mut context = context.clone();

        if context.previous_context.is_some() {
            let expanded_values: Vec<Option<String>> = input
                .keys()
                .map(|key| context.expand_iri(key, true, false))
                .collect();
            let revert = !expanded_values
                .iter()
                .any(|value| value.as_deref() == Some("@value"))
                && expanded_values != vec![Some("@id".to_owned())];
            if revert {
                context = *context.previous_context.clone().unwrap();
            }
        }

        if let Some(scoped) = property_scoped_context {
            context = self.parse_context(&context, scoped, true, true)?;
        }

        if let Some(local) = input.get("@context") {
            context = self.parse_context(&context, local, false, true)?;
        }

        let type_scoped_context = context.clone();
        let mut output_object = Map::new();

        let mut type_keys: Vec<&String> = input
            .keys()
            .filter(|key| key.as_str() != "@context")
            .collect();
        type_keys.sort();
        let mut type_key: Option<String> = None;
        for candidate in type_keys {
            if context.expand_iri(candidate, true, false).as_deref() != Some("@type") {
                continue;
            }
            if type_key.is_none() {
                type_key = Some(candidate.clone());
            }
            let mut terms: Vec<String> = utils::as_array(&input[candidate])
                .into_iter()
                .map(|value| super::context::json_to_string(&value))
                .collect();
            terms.sort();
            for term in terms {
                let term_context = type_scoped_context
                    .term_definitions
                    .get(&term)
                    .and_then(|td| td.context.clone());
                if let Some(term_context) = term_context {
                    context = self.parse_context(&context, &term_context, false, false)?;
                }
            }
        }

        let scope = NodeScope {
            active_property,
            expanded_active_property,
            type_key: type_key.as_deref(),
            type_scoped_context: &type_scoped_context,
        };
        let mut nests: Vec<String> = Vec::new();
        self.expand_object(input, &context, scope, &mut output_object, &mut nests)?;

        for key in &nests {
            let nest_context = context
                .term_definitions
                .get(key)
                .and_then(|td| td.context.clone());
            let nest_context = match nest_context {
                None => context.clone(),
                Some(local) => self.parse_context(&context, &local, true, true)?,
            };
            for nested in utils::as_array(input.get(key).unwrap_or(&Value::Null)) {
                let Some(nested) = nested.as_object() else {
                    return Err(JsonLdError::InvalidNestValue(nested.to_string()));
                };
                if nested
                    .keys()
                    .any(|k| nest_context.expand_iri(k, true, false).as_deref() == Some("@value"))
                {
                    return Err(JsonLdError::InvalidNestValue(
                        Value::Object(nested.clone()).to_string(),
                    ));
                }
                let mut inner_nests = Vec::new();
                self.expand_object(
                    nested,
                    &nest_context,
                    scope,
                    &mut output_object,
                    &mut inner_nests,
                )?;
            }
        }

        let output_value = Value::Object(output_object.clone());

        if utils::is_value(&output_value) {
            const ALLOWED: [&str; 6] = [
                "@value",
                "@language",
                "@type",
                "@index",
                "@direction",
                "@annotation",
            ];
            if output_object
                .keys()
                .any(|key| !ALLOWED.contains(&key.as_str()))
            {
                return Err(JsonLdError::InvalidValueObject(format!(
                    "value object has unknown keys: {output_value}"
                )));
            }
            if output_object.contains_key("@type")
                && (output_object.contains_key("@language")
                    || output_object.contains_key("@direction"))
            {
                return Err(JsonLdError::InvalidValueObject(format!(
                    "value object must not include @type with either @language or @direction: {output_value}"
                )));
            }
            if output_object
                .get("@language")
                .is_some_and(|value| matches!(value, Value::Array(items) if items.is_empty()))
            {
                output_object.shift_remove("@language");
            }
            let type_is_json =
                output_object.get("@type") == Some(&Value::String("@json".to_owned()));
            if output_object
                .get("@type")
                .is_some_and(|value| matches!(value, Value::Array(items) if items.is_empty()))
            {
                output_object.shift_remove("@type");
            }

            let values = match output_object.get("@value") {
                None | Some(Value::Null) => Vec::new(),
                Some(Value::Array(items)) => items.clone(),
                Some(other) => vec![other.clone()],
            };
            if values.is_empty() && !type_is_json {
                return Ok(None);
            }

            if type_is_json && context.is_processing_mode("json-ld-1.1") {
            } else if !values
                .iter()
                .all(|value| value.is_string() || is_empty_object(value))
                && output_object.contains_key("@language")
            {
                return Err(JsonLdError::InvalidLanguageTaggedValue(format!(
                    "when @language is used, @value must be a string: {output_value}"
                )));
            } else if let Some(kind) = output_object.get("@type") {
                let types = utils::as_array(kind);
                let all_iris = types.iter().all(|value| {
                    value
                        .as_str()
                        .is_some_and(|text| is_valid_iri(text) && !text.starts_with("_:"))
                        || is_empty_object(value)
                });
                if !all_iris || !kind.is_string() {
                    return Err(JsonLdError::InvalidTypedValue(format!(
                        "value of @type must be an IRI or '@json': {output_value}"
                    )));
                }
            }
        } else if output_object
            .get("@type")
            .is_some_and(|value| !value.is_array())
        {
            let kind = output_object["@type"].clone();
            output_object.insert("@type".to_owned(), Value::Array(vec![kind]));
        } else if output_object.contains_key("@set") || output_object.contains_key("@list") {
            const ALLOWED: [&str; 3] = ["@set", "@list", "@index"];
            if output_object
                .keys()
                .any(|key| !ALLOWED.contains(&key.as_str()))
            {
                return Err(JsonLdError::InvalidSetOrListObject(format!(
                    "@set or @list may only contain @index: {:?}",
                    output_object.keys().collect::<Vec<_>>()
                )));
            }
            if let Some(set) = output_object.get("@set") {
                return Ok(Some(set.clone()));
            }
        }

        if output_object.len() == 1 && output_object.contains_key("@language") {
            return Ok(None);
        }

        if expanded_active_property.unwrap_or("@graph") == "@graph"
            && (output_object.contains_key("@value")
                || output_object.contains_key("@list")
                || output_object.keys().all(|key| key == "@id"))
        {
            return Ok(None);
        }

        Ok(Some(Value::Object(output_object)))
    }

    fn expand_object(
        &self,
        input: &Map<String, Value>,
        context: &Context,
        scope: NodeScope<'_>,
        output_object: &mut Map<String, Value>,
        nests: &mut Vec<String>,
    ) -> Result<()> {
        let NodeScope {
            active_property,
            expanded_active_property,
            type_key,
            type_scoped_context,
        } = scope;
        let input_type = type_key
            .and_then(|key| input.get(key))
            .map(utils::as_array)
            .and_then(|values| values.last().cloned())
            .map(|value| super::context::json_to_string(&value))
            .and_then(|value| context.expand_iri(&value, true, false));

        for (key, value) in input {
            let expanded_property = context.expand_iri(key, true, false);

            if let Some(expanded) = &expanded_property {
                if !is_keyword(expanded)
                    && !expanded.starts_with("_:")
                    && !super::context::is_absolute_iri(expanded)
                {
                    continue;
                }
            }
            let Some(expanded_property) = expanded_property else {
                continue;
            };

            if is_keyword(&expanded_property) {
                if expanded_active_property == Some("@reverse") {
                    return Err(JsonLdError::InvalidReverseValue(
                        "@reverse not appropriate at this point".to_owned(),
                    ));
                }
                const REPEATABLE: [&str; 3] = ["@included", "@type", "@reverse"];
                if output_object.contains_key(&expanded_property)
                    && !REPEATABLE.contains(&expanded_property.as_str())
                {
                    return Err(JsonLdError::CollidingKeywords(format!(
                        "{expanded_property} already exists in result"
                    )));
                }

                let expanded_value: Option<Value> = match expanded_property.as_str() {
                    "@id" => {
                        let Value::String(text) = value else {
                            return Err(JsonLdError::InvalidIdValue(format!(
                                "value of @id must be a string unless framing: {value}"
                            )));
                        };
                        let mut clone = context.clone();
                        Some(Value::String(
                            clone
                                .expand_iri_str(
                                    text,
                                    false,
                                    true,
                                    None,
                                    &mut std::collections::HashMap::new(),
                                    self.base(),
                                )?
                                .unwrap_or_default(),
                        ))
                    }
                    "@included" => {
                        if context.is_processing_mode("json-ld-1.0") {
                            continue;
                        }
                        let included = self
                            .expand(value, active_property, context)?
                            .map(|value| utils::as_array(&value))
                            .unwrap_or_default();
                        if !included.iter().all(utils::is_node) {
                            return Err(JsonLdError::InvalidValueObject(
                                "values of @included must expand to node objects".to_owned(),
                            ));
                        }
                        let mut merged = output_object
                            .get("@included")
                            .map(utils::as_array)
                            .unwrap_or_default();
                        merged.extend(included);
                        Some(Value::Array(merged))
                    }
                    "@type" => {
                        let expanded_types: Vec<Value> = match value {
                            Value::Array(items) => {
                                let mut out = Vec::new();
                                for item in items {
                                    let Some(text) = item.as_str() else {
                                        return Err(JsonLdError::InvalidTypeValue(format!(
                                            "@type value must be a string or array of strings: {item}"
                                        )));
                                    };
                                    out.push(Value::String(
                                        self.expand_type(type_scoped_context, text)?,
                                    ));
                                }
                                out
                            }
                            Value::String(text) => {
                                vec![Value::String(self.expand_type(type_scoped_context, text)?)]
                            }
                            other => {
                                return Err(JsonLdError::InvalidTypeValue(format!(
                                    "@type value must be a string or array of strings: {other}"
                                )));
                            }
                        };
                        let mut combined = output_object
                            .get("@type")
                            .map(utils::as_array)
                            .unwrap_or_default();
                        combined.extend(expanded_types);
                        Some(if combined.len() > 1 {
                            Value::Array(combined)
                        } else {
                            combined.into_iter().next().unwrap_or(Value::Null)
                        })
                    }
                    "@graph" => {
                        let expanded = self.expand(value, Some("@graph"), context)?;
                        Some(Value::Array(
                            expanded
                                .map(|value| utils::as_array(&value))
                                .unwrap_or_default(),
                        ))
                    }
                    "@value" => {
                        if input_type.as_deref() == Some("@json")
                            && context.is_processing_mode("json-ld-1.1")
                        {
                            Some(value.clone())
                        } else {
                            match value {
                                Value::String(_) | Value::Bool(_) | Value::Number(_) => {
                                    Some(value.clone())
                                }
                                Value::Null => {
                                    output_object.insert("@value".to_owned(), Value::Null);
                                    continue;
                                }
                                other => {
                                    return Err(JsonLdError::InvalidValueObjectValue(format!(
                                        "Value of @value must be a scalar or null: {other}"
                                    )));
                                }
                            }
                        }
                    }
                    "@language" => match value {
                        Value::String(text) => Some(Value::String(text.clone())),
                        other => {
                            return Err(JsonLdError::InvalidLanguageTaggedString(format!(
                                "Value of @language must be a string: {other}"
                            )));
                        }
                    },
                    "@direction" => match value.as_str() {
                        Some("ltr") | Some("rtl") => Some(value.clone()),
                        _ => {
                            return Err(JsonLdError::InvalidBaseDirection(format!(
                                "Value of @direction must be one of 'ltr' or 'rtl': {value}"
                            )));
                        }
                    },
                    "@index" => {
                        if !value.is_string() {
                            return Err(JsonLdError::InvalidIndexValue(format!(
                                "Value of @index is not a string: {value}"
                            )));
                        }
                        Some(value.clone())
                    }
                    "@list" => {
                        if expanded_active_property.unwrap_or("@graph") == "@graph" {
                            continue;
                        }
                        let expanded = self.expand(value, active_property, context)?;
                        Some(Value::Array(
                            expanded
                                .map(|value| utils::as_array(&value))
                                .unwrap_or_default(),
                        ))
                    }
                    "@set" => self.expand(value, active_property, context)?,
                    "@reverse" => {
                        if !value.is_object() {
                            return Err(JsonLdError::InvalidReverseValue(format!(
                                "@reverse value must be an object: {value}"
                            )));
                        }
                        let expanded = self
                            .expand(value, Some("@reverse"), context)?
                            .unwrap_or(Value::Object(Map::new()));
                        let expanded = expanded.as_object().cloned().unwrap_or_default();

                        if let Some(Value::Object(double)) = expanded.get("@reverse") {
                            for (property, item) in double {
                                let entry = output_object
                                    .entry(property.clone())
                                    .or_insert_with(|| Value::Array(Vec::new()));
                                if let Some(array) = entry.as_array_mut() {
                                    for value in utils::as_array(item) {
                                        if !value.is_null() {
                                            array.push(value);
                                        }
                                    }
                                }
                            }
                        }

                        if !expanded.contains_key("@reverse") || expanded.len() > 1 {
                            if !output_object.contains_key("@reverse") {
                                output_object
                                    .insert("@reverse".to_owned(), Value::Object(Map::new()));
                            }
                            let mut reverse_map = output_object["@reverse"]
                                .as_object()
                                .cloned()
                                .unwrap_or_default();
                            for (property, items) in &expanded {
                                if property == "@reverse" {
                                    continue;
                                }
                                for item in utils::as_array(items) {
                                    if utils::is_value(&item) || utils::is_list(&item) {
                                        return Err(JsonLdError::InvalidReverseValue(
                                            item.to_string(),
                                        ));
                                    }
                                    utils::merge_value(&mut reverse_map, property, &item);
                                }
                            }
                            output_object.insert("@reverse".to_owned(), Value::Object(reverse_map));
                        }
                        continue;
                    }
                    "@nest" => {
                        nests.push(key.clone());
                        continue;
                    }
                    _ => continue,
                };

                if let Some(expanded_value) = expanded_value {
                    output_object.insert(expanded_property.clone(), expanded_value);
                }
                continue;
            }

            let container = context.container(key);
            let container_has = |entry: &str| container.iter().any(|value| value == entry);

            let expanded_value: Option<Value> = if context.coerce(key).as_deref() == Some("@json") {
                let mut object = Map::new();
                object.insert("@value".to_owned(), value.clone());
                object.insert("@type".to_owned(), Value::String("@json".to_owned()));
                Some(Value::Object(object))
            } else if container_has("@language") && value.is_object() {
                let mut ary: Vec<Value> = Vec::new();
                let language_map = value.as_object().unwrap();
                for (language, entries) in language_map {
                    let expanded_language = context.expand_iri(language, true, false);
                    for item in utils::as_array(entries) {
                        if !(item.is_null() || item.is_string()) {
                            return Err(JsonLdError::InvalidLanguageTaggedString(format!(
                                "Expected {item} to be a string"
                            )));
                        }
                        let mut object = Map::new();
                        object.insert("@value".to_owned(), item.clone());
                        if expanded_language.as_deref() != Some("@none") {
                            object.insert("@language".to_owned(), Value::String(language.clone()));
                        }
                        if let Some(direction) = context.direction(key) {
                            object.insert("@direction".to_owned(), Value::String(direction));
                        }
                        if !item.is_null() {
                            ary.push(Value::Object(object));
                        }
                    }
                }
                Some(Value::Array(ary))
            } else if (container_has("@index") || container_has("@id") || container_has("@type"))
                && value.is_object()
            {
                Some(self.expand_index_map(key, value.as_object().unwrap(), context, &container)?)
            } else {
                self.expand(value, Some(key), context)?
            };

            let Some(mut expanded_value) = expanded_value else {
                continue;
            };

            if container.len() == 1
                && container.first().is_some_and(|entry| entry == "@list")
                && !utils::is_list(&expanded_value)
            {
                let mut object = Map::new();
                object.insert(
                    "@list".to_owned(),
                    Value::Array(utils::as_array(&expanded_value)),
                );
                expanded_value = Value::Object(object);
            }

            if container.len() == 1 && container.first().is_some_and(|entry| entry == "@graph") {
                expanded_value = Value::Array(
                    utils::as_array(&expanded_value)
                        .into_iter()
                        .map(|item| {
                            let mut object = Map::new();
                            object
                                .insert("@graph".to_owned(), Value::Array(utils::as_array(&item)));
                            Value::Object(object)
                        })
                        .collect(),
                );
            }

            if context
                .term_definitions
                .get(key)
                .is_some_and(|td| td.reverse_property)
            {
                if !output_object.contains_key("@reverse") {
                    output_object.insert("@reverse".to_owned(), Value::Object(Map::new()));
                }
                let mut reverse_map = output_object["@reverse"]
                    .as_object()
                    .cloned()
                    .unwrap_or_default();
                for item in utils::as_array(&expanded_value) {
                    if utils::is_value(&item) || utils::is_list(&item) {
                        return Err(JsonLdError::InvalidReverseValue(item.to_string()));
                    }
                    utils::merge_value(&mut reverse_map, &expanded_property, &item);
                }
                output_object.insert("@reverse".to_owned(), Value::Object(reverse_map));
            } else {
                let entry = output_object
                    .entry(expanded_property.clone())
                    .or_insert_with(|| Value::Array(Vec::new()));
                if let Some(array) = entry.as_array_mut() {
                    match expanded_value {
                        Value::Array(items) => array.extend(items),
                        other => array.push(other),
                    }
                }
            }
        }

        Ok(())
    }

    fn expand_type(&self, type_scoped_context: &Context, value: &str) -> Result<String> {
        let mut clone = type_scoped_context.clone();
        Ok(clone
            .expand_iri_str(
                value,
                true,
                true,
                None,
                &mut std::collections::HashMap::new(),
                self.base(),
            )?
            .unwrap_or_default())
    }

    fn expand_index_map(
        &self,
        key: &str,
        value: &Map<String, Value>,
        context: &Context,
        container: &[String],
    ) -> Result<Value> {
        let container_has = |entry: &str| container.iter().any(|value| value == entry);
        let index_key = context
            .term_definitions
            .get(key)
            .and_then(|td| td.index.clone())
            .unwrap_or_else(|| "@index".to_owned());

        let container_context = if container_has("@type") && context.previous_context.is_some() {
            *context.previous_context.clone().unwrap()
        } else if container_has("@id") && context.term_definitions.contains_key(key) {
            match context
                .term_definitions
                .get(key)
                .and_then(|td| td.context.clone())
            {
                None => context.clone(),
                Some(local) => self.parse_context(context, &local, false, false)?,
            }
        } else {
            context.clone()
        };

        let mut ary: Vec<Value> = Vec::new();
        for (map_key, map_value) in value {
            let map_context = if container_has("@type") {
                match container_context
                    .term_definitions
                    .get(map_key)
                    .and_then(|td| td.context.clone())
                {
                    None => container_context.clone(),
                    Some(local) => self.parse_context(&container_context, &local, false, false)?,
                }
            } else {
                container_context.clone()
            };

            let expanded_key = container_context.expand_iri(map_key, true, false);
            let items = Value::Array(utils::as_array(map_value));
            let index_value = self
                .expand(&items, Some(key), &map_context)?
                .map(|value| utils::as_array(&value))
                .unwrap_or_default();

            for item in index_value {
                let mut item = item;
                if container_has("@index") {
                    if !utils::is_graph(&item) && container_has("@graph") {
                        item = wrap_graph(&item);
                    }
                    if index_key == "@index" {
                        if expanded_key.as_deref() != Some("@none") {
                            if let Some(object) = item.as_object_mut() {
                                object
                                    .entry("@index".to_owned())
                                    .or_insert_with(|| Value::String(map_key.clone()));
                            }
                        }
                    } else if utils::is_value(&item) {
                        return Err(JsonLdError::InvalidValueObject(format!(
                            "Attempt to add illegal key to value object: {index_key}"
                        )));
                    } else {
                        let expanded_index = if map_key == "@none" {
                            Value::String("@none".to_owned())
                        } else {
                            container_context.expand_value(
                                &index_key,
                                &Value::String(map_key.clone()),
                                self.base(),
                            )
                        };
                        let index_property = container_context
                            .expand_iri(&index_key, true, false)
                            .unwrap_or_else(|| index_key.clone());
                        if expanded_index != Value::String("@none".to_owned()) {
                            let mut values = vec![expanded_index];
                            if let Some(existing) = item.get(&index_property) {
                                values.extend(utils::as_array(existing));
                            }
                            if let Some(object) = item.as_object_mut() {
                                object.insert(index_property, Value::Array(values));
                            }
                        }
                    }
                } else if container_has("@id") {
                    if !utils::is_graph(&item) && container_has("@graph") {
                        item = wrap_graph(&item);
                    }
                    let expanded_key = if expanded_key.as_deref() == Some("@none") {
                        Some("@none".to_owned())
                    } else {
                        let mut clone = container_context.clone();
                        clone.expand_iri_str(
                            map_key,
                            false,
                            true,
                            None,
                            &mut std::collections::HashMap::new(),
                            self.base(),
                        )?
                    };
                    if expanded_key.as_deref() != Some("@none") {
                        if let Some(object) = item.as_object_mut() {
                            object.entry("@id".to_owned()).or_insert_with(|| {
                                Value::String(expanded_key.clone().unwrap_or_default())
                            });
                        }
                    }
                } else if container_has("@type") && expanded_key.as_deref() != Some("@none") {
                    let mut values = vec![Value::String(expanded_key.clone().unwrap_or_default())];
                    if let Some(existing) = item.get("@type") {
                        values.extend(utils::as_array(existing));
                    }
                    if let Some(object) = item.as_object_mut() {
                        object.insert("@type".to_owned(), Value::Array(values));
                    }
                }
                ary.push(item);
            }
        }
        Ok(Value::Array(ary))
    }
}

fn wrap_graph(item: &Value) -> Value {
    let mut object = Map::new();
    object.insert("@graph".to_owned(), Value::Array(utils::as_array(item)));
    Value::Object(object)
}

fn is_empty_object(value: &Value) -> bool {
    value.as_object().is_some_and(Map::is_empty)
}

pub fn is_valid_iri(value: &str) -> bool {
    super::context::is_absolute_iri(value)
        && !value.chars().any(|c| c.is_whitespace() || c.is_control())
}

pub fn expand_document(
    input: &Value,
    expand_context: Option<&Value>,
    loader: &dyn DocumentLoader,
    options: super::context::Options,
) -> Result<Vec<Value>> {
    let expander = Expander::new(loader);
    let mut context = Context::new(options);
    if let Some(local) = expand_context {
        context = expander.parse_context(&context, local, false, true)?;
    }
    let result = expander.expand(input, None, &context)?;

    let result = match result {
        Some(Value::Object(object)) if object.len() == 1 && object.contains_key("@graph") => {
            object["@graph"].clone()
        }
        Some(other) => other,
        None => return Ok(Vec::new()),
    };

    Ok(match result {
        Value::Array(items) => items,
        Value::Null => Vec::new(),
        other => vec![other],
    })
}

pub const RDF_TYPE: &str = concat!("http://www.w3.org/1999/02/22-rdf-syntax-ns#", "type");

const _: () = assert!(RDF_TYPE.len() == RDF_NS.len() + 4);
