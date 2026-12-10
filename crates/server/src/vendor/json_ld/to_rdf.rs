use serde_json::Value;

use super::context::{DocumentLoader, Options};
use super::error::{JsonLdError, Result};
use super::{flatten, utils, RDF_NS, XSD_NS};
use crate::vendor::rdf::term::{canonical_double, Statement, Term};

macro_rules! concat_ns {
    (RDF_NS, $local:literal) => {
        concat!("http://www.w3.org/1999/02/22-rdf-syntax-ns#", $local)
    };
    (XSD_NS, $local:literal) => {
        concat!("http://www.w3.org/2001/XMLSchema#", $local)
    };
}

const _: () = {
    assert!(str_eq(RDF_NS, concat_ns!(RDF_NS, "")));
    assert!(str_eq(XSD_NS, concat_ns!(XSD_NS, "")));
};

const RDF_TYPE: &str = concat_ns!(RDF_NS, "type");
const RDF_FIRST: &str = concat_ns!(RDF_NS, "first");
const RDF_REST: &str = concat_ns!(RDF_NS, "rest");
const RDF_NIL: &str = concat_ns!(RDF_NS, "nil");
const RDF_JSON: &str = concat_ns!(RDF_NS, "JSON");
const RDF_LANG_STRING: &str = concat_ns!(RDF_NS, "langString");
const XSD_STRING: &str = concat_ns!(XSD_NS, "string");
const XSD_BOOLEAN: &str = concat_ns!(XSD_NS, "boolean");
const XSD_INTEGER: &str = concat_ns!(XSD_NS, "integer");
const XSD_DOUBLE: &str = concat_ns!(XSD_NS, "double");

const fn str_eq(left: &str, right: &str) -> bool {
    let (left, right) = (left.as_bytes(), right.as_bytes());
    if left.len() != right.len() {
        return false;
    }
    let mut index = 0;
    while index < left.len() {
        if left[index] != right[index] {
            return false;
        }
        index += 1;
    }
    true
}

struct Emitter {
    namer: flatten::BlankNodeNamer,
    statements: Vec<Statement>,
}

impl Emitter {
    fn fresh_node(&mut self) -> Term {
        Term::Node(
            self.namer
                .get_name("")
                .strip_prefix("_:")
                .unwrap_or_default()
                .to_owned(),
        )
    }

    fn as_resource(&mut self, id: &str) -> Term {
        match id.strip_prefix("_:") {
            Some(label) => Term::Node(
                self.namer
                    .get_name(label)
                    .strip_prefix("_:")
                    .unwrap_or_default()
                    .to_owned(),
            ),
            None => Term::iri(id),
        }
    }

    fn emit(&mut self, statement: Statement) {
        self.statements.push(statement);
    }

    fn item_to_rdf(&mut self, item: &Value, graph_name: Option<&Term>) -> Option<Term> {
        if item.is_null() {
            return None;
        }

        if utils::is_value(item) {
            return Some(self.value_to_term(item));
        }

        if utils::is_list(item) {
            let items = item
                .get("@list")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            return Some(self.parse_list(&items, graph_name));
        }

        let subject = match item.get("@id").and_then(Value::as_str) {
            Some(id) => self.as_resource(id),
            None => self.fresh_node(),
        };

        let object = item.as_object()?;
        for (property, values) in object {
            match property.as_str() {
                "@type" => {
                    for value in utils::as_array(values) {
                        let Some(text) = value.as_str() else { continue };
                        let object = self.as_resource(text);
                        self.emit(Statement::new(
                            subject.clone(),
                            Term::iri(RDF_TYPE),
                            object,
                            graph_name.cloned(),
                        ));
                    }
                }
                "@graph" => {
                    for node in utils::as_array(values) {
                        self.item_to_rdf(&node, Some(&subject));
                    }
                }
                "@reverse" => {
                    let Some(map) = values.as_object() else {
                        continue;
                    };
                    for (property, inner) in map {
                        let predicate = self.as_resource(property);
                        for value in utils::as_array(inner) {
                            if let Some(object) = self.item_to_rdf(&value, graph_name) {
                                self.emit(Statement::new(
                                    object,
                                    predicate.clone(),
                                    subject.clone(),
                                    graph_name.cloned(),
                                ));
                            }
                        }
                    }
                }
                "@included" => {
                    for node in utils::as_array(values) {
                        self.item_to_rdf(&node, graph_name);
                    }
                }
                other if other.starts_with('@') => {}
                property => {
                    let predicate = self.as_resource(property);
                    for value in utils::as_array(values) {
                        let object = if utils::is_list(&value) {
                            let items = value
                                .get("@list")
                                .and_then(Value::as_array)
                                .cloned()
                                .unwrap_or_default();
                            Some(self.parse_list(&items, graph_name))
                        } else {
                            self.item_to_rdf(&value, graph_name)
                        };
                        if let Some(object) = object {
                            self.emit(Statement::new(
                                subject.clone(),
                                predicate.clone(),
                                object,
                                graph_name.cloned(),
                            ));
                        }
                    }
                }
            }
        }

        Some(subject)
    }

    fn value_to_term(&mut self, item: &Value) -> Term {
        let value = item.get("@value").cloned().unwrap_or(Value::Null);
        let mut datatype = item.get("@type").and_then(Value::as_str).map(str::to_owned);
        if datatype.as_deref() == Some("@json") {
            datatype = Some(RDF_JSON.to_owned());
        }

        let (lexical, datatype) = match &value {
            Value::Bool(flag) => (
                flag.to_string(),
                Some(datatype.unwrap_or_else(|| XSD_BOOLEAN.to_owned())),
            ),
            Value::Number(number) => {
                if datatype.as_deref() == Some(RDF_JSON) {
                    (json_c14n(&value), datatype)
                } else {
                    let as_f64 = number.as_f64().unwrap_or(0.0);
                    let as_double = as_f64.ceil() != as_f64
                        || as_f64 >= 1e21
                        || datatype.as_deref() == Some(XSD_DOUBLE);
                    if as_double {
                        (
                            canonical_double(as_f64),
                            Some(datatype.unwrap_or_else(|| XSD_DOUBLE.to_owned())),
                        )
                    } else {
                        let integer = if number.is_i64() {
                            number.as_i64().unwrap_or(0).to_string()
                        } else if number.is_u64() {
                            number.as_u64().unwrap_or(0).to_string()
                        } else {
                            format!("{}", as_f64 as i128)
                        };
                        (
                            integer,
                            Some(datatype.unwrap_or_else(|| XSD_INTEGER.to_owned())),
                        )
                    }
                }
            }
            Value::Array(_) | Value::Object(_) => (json_c14n(&value), datatype),
            Value::String(text) => {
                let has_language = item.get("@language").is_some();
                let datatype = datatype.unwrap_or_else(|| {
                    if has_language {
                        RDF_LANG_STRING.to_owned()
                    } else {
                        XSD_STRING.to_owned()
                    }
                });
                let lexical = if datatype == RDF_JSON {
                    json_c14n(&value)
                } else {
                    text.clone()
                };
                (lexical, Some(datatype))
            }
            Value::Null => (String::new(), datatype),
        };

        let datatype = datatype.unwrap_or_else(|| XSD_STRING.to_owned());
        let language = if datatype == RDF_LANG_STRING {
            item.get("@language")
                .and_then(Value::as_str)
                .map(crate::vendor::ruby_string::downcase)
        } else {
            None
        };

        let datatype = if datatype == XSD_STRING || datatype == RDF_LANG_STRING {
            None
        } else {
            Some(datatype)
        };

        Term::Literal {
            value: lexical,
            datatype,
            language,
        }
    }

    fn parse_list(&mut self, list: &[Value], graph_name: Option<&Term>) -> Term {
        let Some((last, rest)) = list.split_last() else {
            return Term::iri(RDF_NIL);
        };

        let mut first_bnode = self.fresh_node();
        let result = first_bnode.clone();

        for item in rest {
            let object = self.item_to_rdf(item, graph_name);
            if let Some(object) = object {
                self.emit(Statement::new(
                    first_bnode.clone(),
                    Term::iri(RDF_FIRST),
                    object,
                    graph_name.cloned(),
                ));
            }
            let rest_bnode = self.fresh_node();
            self.emit(Statement::new(
                first_bnode.clone(),
                Term::iri(RDF_REST),
                rest_bnode.clone(),
                graph_name.cloned(),
            ));
            first_bnode = rest_bnode;
        }

        if let Some(object) = self.item_to_rdf(last, graph_name) {
            self.emit(Statement::new(
                first_bnode.clone(),
                Term::iri(RDF_FIRST),
                object,
                graph_name.cloned(),
            ));
        }
        self.emit(Statement::new(
            first_bnode,
            Term::iri(RDF_REST),
            Term::iri(RDF_NIL),
            graph_name.cloned(),
        ));

        result
    }
}

fn json_c14n(value: &Value) -> String {
    match value {
        Value::Object(object) => {
            let mut keys: Vec<&String> = object.keys().collect();
            keys.sort_by_key(|key| key.encode_utf16().collect::<Vec<u16>>());
            let body: Vec<String> = keys
                .iter()
                .map(|key| {
                    format!(
                        "{}:{}",
                        serde_json::to_string(key).unwrap_or_default(),
                        json_c14n(&object[*key])
                    )
                })
                .collect();
            format!("{{{}}}", body.join(","))
        }
        Value::Array(items) => {
            let body: Vec<String> = items.iter().map(json_c14n).collect();
            format!("[{}]", body.join(","))
        }
        Value::Number(number) => {
            let as_f64 = number.as_f64().unwrap_or(0.0);
            if as_f64.fract() == 0.0 && as_f64.abs() < 1e21 {
                format!("{}", as_f64 as i64)
            } else {
                number.to_string()
            }
        }
        other => serde_json::to_string(other).unwrap_or_default(),
    }
}

pub fn to_rdf(
    input: &Value,
    loader: &dyn DocumentLoader,
    options: Options,
) -> Result<Vec<Statement>> {
    let safe = options.safe;
    let expanded = super::expand::expand_document(input, None, loader, options)?;
    let flattened = flatten::flatten_expanded(&expanded)?;

    let mut emitter = Emitter {
        namer: flatten::BlankNodeNamer::new("b"),
        statements: Vec::new(),
    };
    for node in &flattened {
        emitter.item_to_rdf(node, None);
    }

    let mut statements = Vec::with_capacity(emitter.statements.len());
    for statement in emitter.statements {
        if statement.predicate.is_node() {
            if safe {
                return Err(JsonLdError::Unclassified(format!(
                    "blank node: {}",
                    statement_to_s(&statement)
                )));
            }
            continue;
        }
        if !statement.is_valid_extended() {
            if safe {
                return Err(JsonLdError::Unclassified(format!(
                    "invalid statement: {}",
                    statement_to_s(&statement)
                )));
            }
            continue;
        }
        statements.push(statement);
    }
    Ok(statements)
}

/// `RDF::Statement#to_s`: the N-Quads form of the statement without the trailing newline.
fn statement_to_s(statement: &Statement) -> String {
    statement.to_nquads().trim_end_matches('\n').to_owned()
}

pub fn canonicalize(
    input: &Value,
    loader: &dyn DocumentLoader,
    options: Options,
) -> Result<String> {
    let statements = to_rdf(input, loader, options)?;

    let mut deduped: Vec<Statement> = Vec::with_capacity(statements.len());
    for mut statement in statements {
        statement.graph_name = None;
        if !deduped.contains(&statement) {
            deduped.push(statement);
        }
    }

    crate::vendor::rdf::normalize::dump(&deduped).map_err(|error| match error {
        crate::vendor::rdf::normalize::DumpError::MaxCallsExceeded(calls) => {
            super::JsonLdError::NormalizationLimit(format!(
                "exceeded maximum number of calls ({calls}) allowed to hash_n_degree_quads"
            ))
        }
        crate::vendor::rdf::normalize::DumpError::WriterError(message) => {
            super::JsonLdError::WriterError(message)
        }
    })
}
