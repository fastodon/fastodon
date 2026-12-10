use serde_json::{Map, Value};

use super::context::{Context, DocumentLoader, ParseFlags};
use super::error::Result;
use super::utils;

pub struct Compactor<'a> {
    pub context: Context,
    pub base: Option<String>,
    pub loader: &'a dyn DocumentLoader,
}

impl<'a> Compactor<'a> {
    pub fn new(context: Context, loader: &'a dyn DocumentLoader) -> Self {
        Compactor {
            context,
            base: None,
            loader,
        }
    }

    fn base(&self) -> Option<&str> {
        self.base.as_deref()
    }

    fn parse_context(
        &self,
        local: &Value,
        override_protected: bool,
        propagate: bool,
    ) -> Result<Context> {
        self.context.parse(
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

    pub fn compact(&mut self, element: &Value, property: Option<&str>) -> Result<Option<Value>> {
        let input_context = self.context.clone();
        let result = self.compact_inner(element, property, &input_context);
        self.context = input_context;
        result
    }

    fn compact_inner(
        &mut self,
        element: &Value,
        property: Option<&str>,
        input_context: &Context,
    ) -> Result<Option<Value>> {
        match element {
            Value::Array(items) => {
                let mut result = Vec::new();
                for item in items {
                    if let Some(compacted) = self.compact(item, property)? {
                        result.push(compacted);
                    }
                }
                if result.len() == 1
                    && !property.is_some_and(|property| self.context.as_array(property))
                {
                    Ok(Some(result.into_iter().next().unwrap()))
                } else {
                    Ok(Some(Value::Array(result)))
                }
            }
            Value::Object(object) => self.compact_object(object, property, input_context),
            other => Ok(Some(other.clone())),
        }
    }

    fn compact_object(
        &mut self,
        element: &Map<String, Value>,
        property: Option<&str>,
        input_context: &Context,
    ) -> Result<Option<Value>> {
        if element.contains_key("@null") {
            return Ok(None);
        }

        if self.context.previous_context.is_some()
            && !element.contains_key("@value")
            && element.keys().collect::<Vec<_>>() != vec!["@id"]
        {
            self.context = *self.context.previous_context.clone().unwrap();
        }

        if let Some(scoped) = property
            .and_then(|property| input_context.term_definitions.get(property))
            .and_then(|td| td.context.clone())
        {
            self.context = self.parse_context(&scoped, true, true)?;
        }

        if (element.contains_key("@id") || element.contains_key("@value"))
            && !element.contains_key("@annotation")
        {
            let value = Value::Object(element.clone());
            let result = self
                .context
                .compact_value(property.unwrap_or(""), &value, self.base())?;
            if !result.is_object()
                || property
                    .and_then(|property| self.context.coerce(property))
                    .as_deref()
                    == Some("@json")
            {
                return Ok(Some(result));
            }
        }

        let element_value = Value::Object(element.clone());
        if utils::is_list(&element_value)
            && property
                .map(|property| self.context.container(property))
                .is_some_and(|container| container.iter().any(|entry| entry == "@list"))
        {
            return self.compact(&element["@list"], property);
        }

        let inside_reverse = property == Some("@reverse");
        let mut result = Map::new();

        let mut type_terms: Vec<String> = element
            .get("@type")
            .map(utils::as_array)
            .unwrap_or_default()
            .iter()
            .map(|expanded| {
                self.context.compact_iri(
                    &super::context::json_to_string(expanded),
                    self.base(),
                    false,
                    None,
                    true,
                )
            })
            .collect::<Result<Vec<String>>>()?;
        type_terms.sort();
        for term in type_terms {
            if let Some(term_context) = input_context
                .term_definitions
                .get(&term)
                .and_then(|td| td.context.clone())
            {
                self.context = self.parse_context(&term_context, false, false)?;
            }
        }

        for (expanded_property, expanded_value) in element {
            if expanded_property == "@id" {
                let compacted: Vec<Value> = utils::as_array(expanded_value)
                    .iter()
                    .map(|expanded_id| {
                        self.context
                            .compact_iri(
                                &super::context::json_to_string(expanded_id),
                                self.base(),
                                false,
                                None,
                                false,
                            )
                            .map(Value::String)
                    })
                    .collect::<Result<Vec<Value>>>()?;
                let alias = self
                    .context
                    .compact_iri("@id", self.base(), false, None, true)?;
                let value = if compacted.len() > 1 {
                    Value::Array(compacted)
                } else {
                    compacted.into_iter().next().unwrap_or(Value::Null)
                };
                result.insert(alias, value);
                continue;
            }

            if expanded_property == "@type" {
                let compacted: Vec<Value> = utils::as_array(expanded_value)
                    .iter()
                    .map(|expanded_type| {
                        input_context
                            .compact_iri(
                                &super::context::json_to_string(expanded_type),
                                self.base(),
                                false,
                                None,
                                true,
                            )
                            .map(Value::String)
                    })
                    .collect::<Result<Vec<Value>>>()?;
                let alias = self
                    .context
                    .compact_iri("@type", self.base(), false, None, true)?;
                let as_array = compacted.len() > 1
                    || (self.context.as_array(&alias)
                        && !utils::is_value(&element_value)
                        && self.context.is_processing_mode("json-ld-1.1"));
                utils::add_value(
                    &mut result,
                    &alias,
                    &Value::Array(compacted),
                    as_array,
                    false,
                    true,
                );
                continue;
            }

            if expanded_property == "@reverse" {
                let compacted = self
                    .compact(expanded_value, Some("@reverse"))?
                    .unwrap_or(Value::Object(Map::new()));
                let mut compacted = compacted.as_object().cloned().unwrap_or_default();
                let properties: Vec<String> = compacted.keys().cloned().collect();
                for prop in properties {
                    if !self.context.is_reverse(&prop) {
                        continue;
                    }
                    let value = compacted[&prop].clone();
                    let as_array = self.context.as_array(&prop);
                    utils::add_value(&mut result, &prop, &value, as_array, false, true);
                    compacted.shift_remove(&prop);
                }
                if !compacted.is_empty() {
                    let alias =
                        self.context
                            .compact_iri("@reverse", self.base(), false, None, true)?;
                    result.insert(alias, Value::Object(compacted));
                }
                continue;
            }

            if expanded_property == "@preserve" {
                let compacted = self.compact(expanded_value, property)?;
                if let Some(compacted) = compacted {
                    let empty_array = matches!(&compacted, Value::Array(items) if items.is_empty());
                    if !empty_array {
                        result.insert("@preserve".to_owned(), compacted);
                    }
                }
                continue;
            }

            if expanded_property == "@index"
                && property
                    .map(|property| self.context.container(property))
                    .is_some_and(|container| container.iter().any(|entry| entry == "@index"))
            {
                continue;
            }

            if matches!(
                expanded_property.as_str(),
                "@direction" | "@index" | "@value" | "@language"
            ) {
                let alias =
                    self.context
                        .compact_iri(expanded_property, self.base(), false, None, true)?;
                result.insert(alias, expanded_value.clone());
                continue;
            }

            let items = match expanded_value {
                Value::Array(items) => items.clone(),
                other => vec![other.clone()],
            };

            if items.is_empty() {
                let item_active_property = self.context.compact_iri(
                    expanded_property,
                    self.base(),
                    inside_reverse,
                    Some(expanded_value),
                    true,
                )?;
                match self.context.nest(&item_active_property)? {
                    Some(nest_prop) => {
                        let nest = result
                            .entry(nest_prop)
                            .or_insert_with(|| Value::Object(Map::new()));
                        if let Some(nest) = nest.as_object_mut() {
                            utils::add_value(
                                nest,
                                &item_active_property,
                                &Value::Array(Vec::new()),
                                true,
                                false,
                                true,
                            );
                        }
                    }
                    None => utils::add_value(
                        &mut result,
                        &item_active_property,
                        &Value::Array(Vec::new()),
                        true,
                        false,
                        true,
                    ),
                }
            }

            for expanded_item in &items {
                let item_active_property = self.context.compact_iri(
                    expanded_property,
                    self.base(),
                    inside_reverse,
                    Some(expanded_item),
                    true,
                )?;
                let nest_prop = self.context.nest(&item_active_property)?;

                let container = self.context.container(&item_active_property);
                let container_has = |entry: &str| container.iter().any(|value| value == entry);
                let as_array = self.context.as_array(&item_active_property);

                let value = if utils::is_list(expanded_item) {
                    expanded_item["@list"].clone()
                } else if utils::is_graph(expanded_item) {
                    expanded_item["@graph"].clone()
                } else {
                    expanded_item.clone()
                };

                let mut compacted_item = self
                    .compact(&value, Some(&item_active_property))?
                    .unwrap_or(Value::Null);

                let into_nest =
                    |result: &mut Map<String, Value>,
                     apply: &mut dyn FnMut(&mut Map<String, Value>)| {
                        match &nest_prop {
                            Some(nest_prop) => {
                                let entry = result
                                    .entry(nest_prop.clone())
                                    .or_insert_with(|| Value::Object(Map::new()));
                                if let Some(map) = entry.as_object_mut() {
                                    apply(map);
                                }
                            }
                            None => apply(result),
                        }
                    };

                if utils::is_list(expanded_item) {
                    compacted_item = Value::Array(utils::as_array(&compacted_item));
                    if container_has("@list") {
                        let value = compacted_item.clone();
                        into_nest(&mut result, &mut |map| {
                            utils::add_value(map, &item_active_property, &value, false, true, true);
                        });
                        continue;
                    }
                    let alias =
                        self.context
                            .compact_iri("@list", self.base(), false, None, true)?;
                    let mut wrapper = Map::new();
                    wrapper.insert(alias, compacted_item);
                    if let Some(index) = expanded_item.get("@index") {
                        let key =
                            self.context
                                .compact_iri("@index", self.base(), false, None, true)?;
                        wrapper.insert(key, index.clone());
                    }
                    compacted_item = Value::Object(wrapper);
                }

                if utils::is_graph(expanded_item) {
                    if container_has("@graph")
                        && (container_has("@id")
                            || (container_has("@index") && utils::is_simple_graph(expanded_item)))
                    {
                        let map_key = if container_has("@id") && expanded_item.get("@id").is_some()
                        {
                            self.context.compact_iri(
                                expanded_item["@id"].as_str().unwrap_or(""),
                                self.base(),
                                false,
                                None,
                                false,
                            )?
                        } else if container_has("@index") && expanded_item.get("@index").is_some() {
                            self.context.compact_iri(
                                expanded_item["@index"].as_str().unwrap_or(""),
                                self.base(),
                                false,
                                None,
                                true,
                            )?
                        } else {
                            self.context
                                .compact_iri("@none", self.base(), false, None, true)?
                        };
                        let value = compacted_item.clone();
                        into_nest(&mut result, &mut |map| {
                            let entry = map
                                .entry(item_active_property.clone())
                                .or_insert_with(|| Value::Object(Map::new()));
                            if let Some(map_object) = entry.as_object_mut() {
                                utils::add_value(
                                    map_object, &map_key, &value, as_array, false, true,
                                );
                            }
                        });
                    } else if container_has("@graph") && utils::is_simple_graph(expanded_item) {
                        if matches!(&compacted_item, Value::Array(items) if items.len() > 1) {
                            let included_key = self.context.compact_iri(
                                "@included",
                                self.base(),
                                false,
                                None,
                                true,
                            )?;
                            let mut wrapper = Map::new();
                            wrapper.insert(included_key, compacted_item);
                            compacted_item = Value::Object(wrapper);
                        }
                        let value = compacted_item.clone();
                        into_nest(&mut result, &mut |map| {
                            utils::add_value(
                                map,
                                &item_active_property,
                                &value,
                                as_array,
                                false,
                                true,
                            );
                        });
                    } else {
                        let alias =
                            self.context
                                .compact_iri("@graph", self.base(), false, None, true)?;
                        let mut wrapper = Map::new();
                        wrapper.insert(alias, compacted_item);
                        if let Some(id) = expanded_item.get("@id") {
                            let alias =
                                self.context
                                    .compact_iri("@id", self.base(), false, None, true)?;
                            wrapper.insert(
                                alias,
                                Value::String(self.context.compact_iri(
                                    id.as_str().unwrap_or(""),
                                    self.base(),
                                    false,
                                    None,
                                    false,
                                )?),
                            );
                        }
                        if let Some(index) = expanded_item.get("@index") {
                            let key = self.context.compact_iri(
                                "@index",
                                self.base(),
                                false,
                                None,
                                true,
                            )?;
                            wrapper.insert(key, index.clone());
                        }
                        let value = Value::Object(wrapper);
                        into_nest(&mut result, &mut |map| {
                            utils::add_value(
                                map,
                                &item_active_property,
                                &value,
                                as_array,
                                false,
                                true,
                            );
                        });
                    }
                } else if (container_has("@language")
                    || container_has("@index")
                    || container_has("@id")
                    || container_has("@type"))
                    && !container_has("@graph")
                {
                    let first = container.first().cloned().unwrap_or_default();
                    let container_key =
                        self.context
                            .compact_iri(&first, self.base(), false, None, true)?;
                    let mut map_key: Option<String> = None;

                    if container_has("@id") {
                        map_key = compacted_item
                            .get(&container_key)
                            .map(super::context::json_to_string);
                        if let Some(object) = compacted_item.as_object_mut() {
                            object.shift_remove(&container_key);
                        }
                    } else if container_has("@index") {
                        let index_key = self
                            .context
                            .term_definitions
                            .get(&item_active_property)
                            .and_then(|td| td.index.clone())
                            .unwrap_or_else(|| "@index".to_owned());
                        if index_key == "@index" {
                            map_key = expanded_item
                                .get("@index")
                                .map(super::context::json_to_string);
                        } else {
                            let expanded_index_key = self
                                .context
                                .expand_iri(&index_key, true, false)
                                .unwrap_or(index_key);
                            let container_key = self.context.compact_iri(
                                &expanded_index_key,
                                self.base(),
                                false,
                                None,
                                true,
                            )?;
                            let values = compacted_item
                                .get(&container_key)
                                .map(utils::as_array)
                                .unwrap_or_default();
                            let (first, others) = values
                                .split_first()
                                .map_or((None, Vec::new()), |(first, rest)| {
                                    (Some(first.clone()), rest.to_vec())
                                });
                            if let Some(Value::String(key)) = &first {
                                map_key = Some(key.clone());
                                if let Some(object) = compacted_item.as_object_mut() {
                                    match others.len() {
                                        0 => {
                                            object.shift_remove(&container_key);
                                        }
                                        1 => {
                                            object.insert(container_key.clone(), others[0].clone());
                                        }
                                        _ => {
                                            object.insert(
                                                container_key.clone(),
                                                Value::Array(others.clone()),
                                            );
                                        }
                                    }
                                }
                            } else {
                                map_key = Some(self.context.compact_iri(
                                    "@none",
                                    self.base(),
                                    false,
                                    None,
                                    true,
                                )?);
                            }
                        }
                    } else if container_has("@language") {
                        map_key = expanded_item
                            .get("@language")
                            .map(super::context::json_to_string);
                        if utils::is_value(expanded_item) {
                            compacted_item = expanded_item["@value"].clone();
                        }
                    } else if container_has("@type") {
                        let values = compacted_item
                            .get(&container_key)
                            .map(utils::as_array)
                            .unwrap_or_default();
                        let (first, types) = values
                            .split_first()
                            .map_or((None, Vec::new()), |(first, rest)| {
                                (Some(first.clone()), rest.to_vec())
                            });
                        map_key = first.as_ref().map(super::context::json_to_string);
                        if let Some(object) = compacted_item.as_object_mut() {
                            match types.len() {
                                0 => {
                                    object.shift_remove(&container_key);
                                }
                                1 => {
                                    object.insert(container_key.clone(), types[0].clone());
                                }
                                _ => {
                                    object.insert(container_key.clone(), Value::Array(types));
                                }
                            }
                        }
                        let single_key = compacted_item
                            .as_object()
                            .is_some_and(|object| object.len() == 1);
                        if single_key && expanded_item.get("@id").is_some() {
                            let mut reference = Map::new();
                            reference.insert("@id".to_owned(), expanded_item["@id"].clone());
                            compacted_item = self
                                .compact(&Value::Object(reference), Some(&item_active_property))?
                                .unwrap_or(Value::Null);
                        }
                    }

                    let map_key = match map_key {
                        Some(key) => key,
                        None => {
                            self.context
                                .compact_iri("@none", self.base(), false, None, true)?
                        }
                    };
                    let value = compacted_item.clone();
                    into_nest(&mut result, &mut |map| {
                        let entry = map
                            .entry(item_active_property.clone())
                            .or_insert_with(|| Value::Object(Map::new()));
                        if let Some(map_object) = entry.as_object_mut() {
                            utils::add_value(map_object, &map_key, &value, as_array, false, true);
                        }
                    });
                } else {
                    let value = compacted_item.clone();
                    into_nest(&mut result, &mut |map| {
                        utils::add_value(map, &item_active_property, &value, as_array, false, true);
                    });
                }
            }
        }

        Ok(Some(Value::Object(result)))
    }
}

pub fn compact_document(
    input: &Value,
    provided_context: &Value,
    loader: &dyn DocumentLoader,
    options: super::context::Options,
) -> Result<Value> {
    let expanded = super::expand::expand_document(input, None, loader, options.clone())?;

    let base_context = Context::new(options);
    let active = base_context.parse(
        provided_context,
        None,
        ParseFlags::default(),
        &mut Vec::new(),
        loader,
    )?;

    let mut compactor = Compactor::new(active, loader);
    let compacted = compactor
        .compact(&Value::Array(expanded), None)?
        .unwrap_or(Value::Object(Map::new()));

    let mut result = match compacted {
        Value::Array(items) => {
            if items.is_empty() {
                Map::new()
            } else {
                let kwgraph = compactor
                    .context
                    .compact_iri("@graph", None, false, None, true)?;
                let mut object = Map::new();
                object.insert(kwgraph, Value::Array(items));
                object
            }
        }
        Value::Object(object) => object,
        other => {
            let mut object = Map::new();
            object.insert("@value".to_owned(), other);
            object
        }
    };

    let ctx = Context::serialize(provided_context);
    if !ctx.is_empty() {
        let mut merged = ctx;
        for (key, value) in result {
            merged.insert(key, value);
        }
        result = merged;
    }

    Ok(Value::Object(result))
}
