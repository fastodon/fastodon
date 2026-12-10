use indexmap::IndexMap;
use serde_json::{Map, Value};

use super::error::{JsonLdError, Result};
use super::utils;

#[derive(Debug, Default)]
pub struct BlankNodeNamer {
    prefix: String,
    counter: usize,
    map: IndexMap<String, String>,
}

impl BlankNodeNamer {
    pub fn new(prefix: &str) -> Self {
        BlankNodeNamer {
            prefix: prefix.to_owned(),
            counter: 0,
            map: IndexMap::new(),
        }
    }

    fn get_sym(&mut self, old: &str) -> String {
        let old = old.strip_prefix("_:").unwrap_or(old);
        if !old.is_empty() {
            if let Some(existing) = self.map.get(old) {
                return existing.clone();
            }
            let identifier = format!("{}{}", self.prefix, self.counter);
            self.counter += 1;
            self.map.insert(old.to_owned(), identifier.clone());
            return identifier;
        }
        let identifier = format!("{}{}", self.prefix, self.counter);
        self.counter += 1;
        identifier
    }

    pub fn get_name(&mut self, old: &str) -> String {
        format!("_:{}", self.get_sym(old))
    }
}

pub fn rename_bnodes(value: &Value, namer: &mut BlankNodeNamer) -> Value {
    match value {
        Value::Array(items) => Value::Array(
            items
                .iter()
                .map(|item| rename_bnodes(item, namer))
                .collect(),
        ),
        Value::Object(object) => {
            let mut out = Map::new();
            for (key, item) in object {
                let item = if key == "@id" {
                    match item.as_str() {
                        Some(text) if text.starts_with("_:") => Value::String(namer.get_name(text)),
                        _ => item.clone(),
                    }
                } else {
                    item.clone()
                };
                out.insert(key.clone(), rename_bnodes(&item, namer));
            }
            Value::Object(out)
        }
        other => other.clone(),
    }
}

type GraphMap = IndexMap<String, IndexMap<String, Map<String, Value>>>;

pub struct NodeMapBuilder<'a> {
    pub namer: &'a mut BlankNodeNamer,
    graph_map: &'a mut GraphMap,
}

impl NodeMapBuilder<'_> {
    fn create_node_map(
        &mut self,
        element: &Value,
        active_graph: &str,
        active_subject: Option<&str>,
        active_property: Option<&str>,
        reverse: bool,
        list: Option<&mut Vec<Value>>,
    ) -> Result<()> {
        match element {
            Value::Array(items) => {
                let mut list = list;
                for item in items {
                    self.create_node_map(
                        item,
                        active_graph,
                        active_subject,
                        active_property,
                        false,
                        list.as_deref_mut(),
                    )?;
                }
                Ok(())
            }
            Value::Object(object) => self.create_node_map_object(
                object,
                active_graph,
                active_subject,
                active_property,
                reverse,
                list,
            ),
            other => Err(JsonLdError::InvalidLocalContext(format!(
                "Expected hash or array to create_node_map, got {other}"
            ))),
        }
    }

    fn create_node_map_object(
        &mut self,
        element: &Map<String, Value>,
        active_graph: &str,
        active_subject: Option<&str>,
        active_property: Option<&str>,
        reverse: bool,
        list: Option<&mut Vec<Value>>,
    ) -> Result<()> {
        let mut element = element.clone();
        self.graph_map.entry(active_graph.to_owned()).or_default();

        if element.contains_key("@type") {
            let types: Vec<Value> = utils::as_array(&element["@type"])
                .iter()
                .map(|value| match value.as_str() {
                    Some(text) if text.starts_with("_:") => {
                        Value::String(self.namer.get_name(text))
                    }
                    _ => value.clone(),
                })
                .collect();
            element.insert("@type".to_owned(), Value::Array(types));
        }

        let element_value = Value::Object(element.clone());

        if utils::is_value(&element_value) {
            if let Some(types) = element.get("@type").and_then(Value::as_array) {
                let first = types.first().cloned().unwrap_or(Value::Null);
                element.insert("@type".to_owned(), first);
            }
            let value = Value::Object(element.clone());
            match list {
                None => {
                    let (Some(subject), Some(property)) = (active_subject, active_property) else {
                        return Ok(());
                    };
                    if reverse {
                        return Ok(());
                    }
                    let graph = self.graph_map.get_mut(active_graph).unwrap();
                    if let Some(node) = graph.get_mut(subject) {
                        utils::add_value(node, property, &value, true, false, false);
                    }
                }
                Some(list) => list.push(value),
            }
            return Ok(());
        }

        if utils::is_list(&element_value) {
            let mut inner: Vec<Value> = Vec::new();
            self.create_node_map(
                &element["@list"],
                active_graph,
                active_subject,
                active_property,
                false,
                Some(&mut inner),
            )?;
            let mut result = Map::new();
            result.insert("@list".to_owned(), Value::Array(inner));
            let result = Value::Object(result);
            match list {
                None => {
                    let (Some(subject), Some(property)) = (active_subject, active_property) else {
                        return Ok(());
                    };
                    let graph = self.graph_map.get_mut(active_graph).unwrap();
                    if let Some(node) = graph.get_mut(subject) {
                        utils::add_value(node, property, &result, true, false, true);
                    }
                }
                Some(list) => list.push(result),
            }
            return Ok(());
        }

        let id = match element.shift_remove("@id") {
            Some(Value::String(id)) => id,
            _ => self.namer.get_name(""),
        };

        {
            let graph = self.graph_map.get_mut(active_graph).unwrap();
            if !graph.contains_key(&id) {
                let mut node = Map::new();
                node.insert("@id".to_owned(), Value::String(id.clone()));
                graph.insert(id.clone(), node);
            }
        }

        if reverse {
            let Some(subject) = active_subject else {
                return Ok(());
            };
            let Some(property) = active_property else {
                return Ok(());
            };
            let mut reference = Map::new();
            reference.insert("@id".to_owned(), Value::String(subject.to_owned()));
            let reference = Value::Object(reference);
            let graph = self.graph_map.get_mut(active_graph).unwrap();
            if let Some(node) = graph.get_mut(&id) {
                utils::add_value(node, property, &reference, true, false, false);
            }
        } else if let Some(property) = active_property {
            let mut reference = Map::new();
            reference.insert("@id".to_owned(), Value::String(id.clone()));
            let reference = Value::Object(reference);
            match list {
                None => {
                    if let Some(subject) = active_subject {
                        let graph = self.graph_map.get_mut(active_graph).unwrap();
                        if let Some(node) = graph.get_mut(subject) {
                            utils::add_value(node, property, &reference, true, false, false);
                        }
                    }
                }
                Some(list) => list.push(reference),
            }
        }

        if let Some(types) = element.shift_remove("@type") {
            let graph = self.graph_map.get_mut(active_graph).unwrap();
            if let Some(node) = graph.get_mut(&id) {
                utils::add_value(node, "@type", &types, true, false, false);
            }
        }

        if let Some(index) = element.get("@index").cloned() {
            let graph = self.graph_map.get_mut(active_graph).unwrap();
            if let Some(node) = graph.get_mut(&id) {
                if let Some(existing) = node.get("@index") {
                    if *existing != index {
                        return Err(JsonLdError::InvalidIndexValue(format!(
                            "Element already has index {existing} dfferent from {index}"
                        )));
                    }
                }
                node.insert("@index".to_owned(), index);
            }
            element.shift_remove("@index");
        }

        if let Some(Value::Object(reverse_map)) = element.shift_remove("@reverse") {
            for (property, values) in &reverse_map {
                for value in utils::as_array(values) {
                    self.create_node_map(
                        &value,
                        active_graph,
                        Some(&id),
                        Some(property),
                        true,
                        None,
                    )?;
                }
            }
        }

        if let Some(graph_value) = element.shift_remove("@graph") {
            self.create_node_map(&graph_value, &id, None, None, false, None)?;
        }

        if let Some(included) = element.shift_remove("@included") {
            self.create_node_map(&included, active_graph, None, None, false, None)?;
        }

        let properties: Vec<String> = element.keys().cloned().collect();
        for property in properties {
            let value = element[&property].clone();
            let property = if property.starts_with("_:") {
                self.namer.get_name(&property)
            } else {
                property
            };
            {
                let graph = self.graph_map.get_mut(active_graph).unwrap();
                if let Some(node) = graph.get_mut(&id) {
                    node.entry(property.clone())
                        .or_insert_with(|| Value::Array(Vec::new()));
                }
            }
            self.create_node_map(
                &value,
                active_graph,
                Some(&id),
                Some(&property),
                false,
                None,
            )?;
        }

        Ok(())
    }
}

pub fn flatten_expanded(expanded: &[Value]) -> Result<Vec<Value>> {
    let mut namer = BlankNodeNamer::new("b");
    let renamed = rename_bnodes(&Value::Array(expanded.to_vec()), &mut namer);

    let mut graph_map: GraphMap = IndexMap::new();
    graph_map.insert("@default".to_owned(), IndexMap::new());
    {
        let mut builder = NodeMapBuilder {
            namer: &mut namer,
            graph_map: &mut graph_map,
        };
        builder.create_node_map(&renamed, "@default", None, None, false, None)?;
    }

    let graph_names: Vec<String> = graph_map
        .keys()
        .filter(|name| *name != "@default")
        .cloned()
        .collect();
    for graph_name in graph_names {
        let graph = graph_map[&graph_name].clone();
        let default_graph = graph_map.get_mut("@default").unwrap();
        let entry = default_graph.entry(graph_name.clone()).or_insert_with(|| {
            let mut node = Map::new();
            node.insert("@id".to_owned(), Value::String(graph_name.clone()));
            node
        });
        let nodes = entry
            .entry("@graph".to_owned())
            .or_insert_with(|| Value::Array(Vec::new()));
        if let Some(nodes) = nodes.as_array_mut() {
            for node in graph.values() {
                if !utils::is_node_reference(&Value::Object(node.clone())) {
                    nodes.push(Value::Object(node.clone()));
                }
            }
        }
    }

    let default_graph = &graph_map["@default"];
    Ok(default_graph
        .values()
        .filter(|node| !utils::is_node_reference(&Value::Object((*node).clone())))
        .map(|node| Value::Object(node.clone()))
        .collect())
}
