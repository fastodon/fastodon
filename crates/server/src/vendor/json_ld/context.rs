use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};

use indexmap::IndexMap;
use serde_json::{Map, Value};

use super::error::{JsonLdError, Result};
use super::utils;
use super::{is_keyword, looks_like_keyword, MAX_CONTEXTS_LOADED, RDF_NS, XSD_NS};
use crate::vendor::rdf::uri::Uri;

pub trait DocumentLoader: Send + Sync {
    fn load(&self, url: &str) -> Result<Value>;
    fn boxed(&self) -> Box<dyn DocumentLoader>;
}

pub struct NoRemoteContexts;

impl DocumentLoader for NoRemoteContexts {
    fn load(&self, url: &str) -> Result<Value> {
        Err(JsonLdError::LoadingDocumentFailed(url.to_owned()))
    }

    fn boxed(&self) -> Box<dyn DocumentLoader> {
        Box::new(NoRemoteContexts)
    }
}

#[derive(Debug, Clone, Default)]
pub struct Options {
    pub validate: bool,
    pub lowercase_language: bool,
    pub processing_mode: Option<String>,
    /// Mastodon's `safe:` extension of `toRdf` (`lib/json-ld/safe_rdf.rb`): raise instead of
    /// dropping statements with a blank-node predicate or that are not valid extended RDF.
    pub safe: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct ParseFlags {
    pub override_protected: bool,
    pub propagate: bool,
    pub validate_scoped: bool,
}

impl Default for ParseFlags {
    fn default() -> Self {
        Self {
            override_protected: false,
            propagate: true,
            validate_scoped: true,
        }
    }
}

#[derive(Clone, Copy)]
struct LocalContext<'a> {
    map: &'a Map<String, Value>,
    base: Option<&'a str>,
    protected: Option<bool>,
    remote_contexts: &'a [String],
    loader: &'a dyn DocumentLoader,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mapping {
    Null,
    Value(String),
}

impl Mapping {
    fn as_str(&self) -> Option<&str> {
        match self {
            Mapping::Null => None,
            Mapping::Value(value) => Some(value),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct TermDefinition {
    pub term: String,
    pub id: Option<String>,
    pub index: Option<String>,
    pub type_mapping: Option<String>,
    pub container_mapping: Vec<String>,
    pub as_set: bool,
    pub language_mapping: Option<Mapping>,
    pub direction_mapping: Option<Mapping>,
    pub reverse_property: bool,
    pub nest: Option<String>,
    pub protected: Option<bool>,
    pub simple: bool,
    pub prefix: Option<bool>,
    pub context: Option<Value>,
}

impl TermDefinition {
    pub fn new(term: &str) -> Self {
        TermDefinition {
            term: term.to_owned(),
            ..Default::default()
        }
    }

    pub fn with_id(term: &str, id: &str, simple: bool, prefix: bool) -> Self {
        TermDefinition {
            term: term.to_owned(),
            id: Some(id.to_owned()),
            simple,
            prefix: Some(prefix),
            ..Default::default()
        }
    }

    pub fn is_protected(&self) -> bool {
        self.protected.unwrap_or(false)
    }

    pub fn is_prefix(&self) -> bool {
        self.prefix.unwrap_or(false)
    }

    fn match_iri(&self, iri: &str) -> bool {
        self.id.as_ref().is_some_and(|id| iri.starts_with(id))
    }

    fn match_compact_iri(&self, iri: &str) -> bool {
        iri.starts_with(&format!("{}:", self.term))
    }

    fn set_container_mapping(&mut self, mapping: &[String]) {
        let mut ordered: Vec<String> = Vec::new();
        for entry in mapping {
            if !ordered.contains(entry) {
                ordered.push(entry.clone());
            }
        }
        self.as_set = ordered.iter().any(|entry| entry == "@set");
        ordered.retain(|entry| entry != "@set");
        if ordered.iter().any(|entry| entry == "@index") && self.index.is_none() {
            self.index = Some("@index".to_owned());
        }
        self.container_mapping = ordered;
    }

    fn container_includes(&self, entry: &str) -> bool {
        self.container_mapping.iter().any(|value| value == entry)
    }

    fn same_as(&self, other: &TermDefinition) -> bool {
        self.id == other.id
            && self.term == other.term
            && self.type_mapping == other.type_mapping
            && self.container_mapping == other.container_mapping
            && self.nest == other.nest
            && self.language_mapping == other.language_mapping
            && self.direction_mapping == other.direction_mapping
            && self.reverse_property == other.reverse_property
            && self.index == other.index
            && self.context == other.context
            && self.is_prefix() == other.is_prefix()
            && self.as_set == other.as_set
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Base {
    None,
    Null,
    Uri(String),
}

#[derive(Debug, Clone)]
pub struct Context {
    pub term_definitions: IndexMap<String, TermDefinition>,
    pub iri_to_term: IndexMap<String, String>,
    pub base: Base,
    pub context_base: Option<String>,
    pub vocab: Option<String>,
    pub default_language: Option<String>,
    pub default_direction: Option<String>,
    pub processing_mode: Option<String>,
    pub previous_context: Option<Box<Context>>,
    pub options: Options,
    inverse: RefCell<Option<InverseContext>>,
}

type InverseContext = BTreeMap<String, IndexMap<String, TypeLanguageMap>>;

#[derive(Debug, Clone, Default)]
struct TypeLanguageMap {
    language: IndexMap<String, String>,
    type_map: IndexMap<String, String>,
    any: IndexMap<String, String>,
}

impl Context {
    pub fn new(options: Options) -> Self {
        let mut iri_to_term = IndexMap::new();
        iri_to_term.insert(RDF_NS.to_owned(), "rdf".to_owned());
        iri_to_term.insert(XSD_NS.to_owned(), "xsd".to_owned());

        let processing_mode = match options.processing_mode.as_deref() {
            Some("json-ld-1.0") => Some("json-ld-1.0".to_owned()),
            _ => None,
        };

        Context {
            term_definitions: IndexMap::new(),
            iri_to_term,
            base: Base::None,
            context_base: None,
            vocab: None,
            default_language: None,
            default_direction: None,
            processing_mode,
            previous_context: None,
            options,
            inverse: RefCell::new(None),
        }
    }

    fn invalidate(&self) {
        *self.inverse.borrow_mut() = None;
    }

    pub fn is_processing_mode(&self, expected: &str) -> bool {
        match expected {
            "json-ld-1.0" => self.processing_mode.as_deref() == Some("json-ld-1.0"),
            "json-ld-1.1" => {
                self.processing_mode.is_none()
                    || self.processing_mode.as_deref() == Some("json-ld-1.1")
            }
            _ => false,
        }
    }

    fn processing_mode(&self) -> &str {
        self.processing_mode.as_deref().unwrap_or("json-ld-1.1")
    }

    fn set_processing_mode(&mut self, value: &Value) -> Result<()> {
        let value = match value {
            Value::Number(number) if number.as_f64() == Some(1.1) => "json-ld-1.1".to_owned(),
            Value::String(text) => text.clone(),
            other => return Err(JsonLdError::InvalidVersionValue(other.to_string())),
        };
        if value != "json-ld-1.0" && value != "json-ld-1.1" {
            return Err(JsonLdError::InvalidVersionValue(value));
        }
        if let Some(current) = &self.processing_mode {
            if *current != value {
                return Err(JsonLdError::ProcessingModeConflict(format!(
                    "{value} not compatible with {current}"
                )));
            }
        }
        self.processing_mode = Some(value);
        Ok(())
    }

    fn set_base(&mut self, value: &Value) -> Result<()> {
        match value {
            Value::Null => self.base = Base::Null,
            Value::String(text) => {
                let uri = Uri::new(text);
                let resolved = match &self.base {
                    Base::Uri(current) if uri.is_relative() => Uri::new(current).join(text).to_s(),
                    _ => uri.to_s(),
                };
                self.base = Base::Uri(resolved);
            }
            other => {
                return Err(JsonLdError::InvalidBaseIri(format!(
                    "@base must be a string: {other}"
                )));
            }
        }
        Ok(())
    }

    fn set_default_language(&mut self, value: &Value) -> Result<()> {
        self.default_language = match value {
            Value::String(text) => Some(if self.options.lowercase_language {
                crate::vendor::ruby_string::downcase(text)
            } else {
                text.clone()
            }),
            Value::Null => None,
            other => {
                return Err(JsonLdError::InvalidDefaultLanguage(format!(
                    "@language must be a string: {other}"
                )));
            }
        };
        Ok(())
    }

    fn set_default_direction(&mut self, value: &Value) -> Result<()> {
        self.default_direction = match value {
            Value::Null | Value::Bool(false) => None,
            Value::String(text) if text == "ltr" || text == "rtl" => Some(text.clone()),
            other => {
                return Err(JsonLdError::InvalidBaseDirection(format!(
                    "@direction must be one or 'ltr', or 'rtl': {other}"
                )));
            }
        };
        Ok(())
    }

    fn set_vocab(&mut self, value: &Value) -> Result<()> {
        self.vocab = match value {
            Value::Null => None,
            Value::String(text) if text.contains("_:") => Some(text.clone()),
            Value::String(text) => {
                if Uri::new(text).is_relative() && self.is_processing_mode("json-ld-1.0") {
                    return Err(JsonLdError::InvalidVocabMapping(format!(
                        "@vocab must be an absolute IRI in 1.0 mode: {text:?}"
                    )));
                }
                self.expand_iri_str(text, true, true, None, &mut HashMap::new(), None)?
            }
            other => {
                return Err(JsonLdError::InvalidVocabMapping(format!(
                    "@vocab must be an IRI: {other}"
                )));
            }
        };
        Ok(())
    }

    pub fn merge(&self, other: &Context, override_protected: bool) -> Result<Context> {
        let mut ctx = Context::new(self.options.clone());
        ctx.term_definitions = self.term_definitions.clone();
        ctx.context_base = other
            .context_base
            .clone()
            .or_else(|| self.context_base.clone());
        ctx.default_language = other
            .default_language
            .clone()
            .or_else(|| self.default_language.clone());
        ctx.default_direction = other
            .default_direction
            .clone()
            .or_else(|| self.default_direction.clone());
        ctx.vocab = other.vocab.clone().or_else(|| self.vocab.clone());
        if self.base != Base::None {
            ctx.base = self.base.clone();
        }
        if !override_protected {
            for (term, definition) in &ctx.term_definitions {
                if !definition.is_protected() {
                    continue;
                }
                let Some(other_definition) = other.term_definitions.get(term) else {
                    continue;
                };
                if !definition.same_as(other_definition) {
                    return Err(JsonLdError::ProtectedTermRedefinition(format!(
                        "Attempt to redefine protected term {term}"
                    )));
                }
            }
        }
        for (term, definition) in &other.term_definitions {
            ctx.term_definitions
                .insert(term.clone(), definition.clone());
        }
        Ok(ctx)
    }

    pub fn parse(
        &self,
        local_context: &Value,
        base: Option<&str>,
        flags: ParseFlags,
        remote_contexts: &mut Vec<String>,
        loader: &dyn DocumentLoader,
    ) -> Result<Context> {
        let override_protected = flags.override_protected;
        let mut result = self.clone();
        let propagate = match local_context.get("@propagate") {
            Some(Value::Bool(flag)) => *flag,
            _ => flags.propagate,
        };
        if !propagate && result.previous_context.is_none() {
            result.previous_context = Some(Box::new(self.clone()));
        }

        let contexts = utils::as_array(local_context);

        for context in &contexts {
            match context {
                Value::Null | Value::Bool(false) => {
                    if override_protected
                        || !result
                            .term_definitions
                            .values()
                            .any(TermDefinition::is_protected)
                    {
                        let mut null_context = Context::new(result.options.clone());
                        if !propagate {
                            null_context.previous_context = Some(Box::new(result.clone()));
                        }
                        result = null_context;
                    } else {
                        return Err(JsonLdError::InvalidContextNullification(
                            "Attempt to clear a context with protected terms".to_owned(),
                        ));
                    }
                }
                Value::String(reference) => {
                    result = result.parse_remote(
                        reference,
                        base,
                        ParseFlags { propagate, ..flags },
                        remote_contexts,
                        loader,
                        self,
                    )?;
                }
                Value::Object(object) => {
                    result.parse_object(
                        object,
                        base,
                        override_protected,
                        remote_contexts,
                        loader,
                    )?;
                }
                other => {
                    return Err(JsonLdError::InvalidLocalContext(format!(
                        "must be a URL, JSON object or array of same: {other}"
                    )));
                }
            }
        }

        result.invalidate();
        Ok(result)
    }

    fn parse_remote(
        &self,
        reference: &str,
        base: Option<&str>,
        flags: ParseFlags,
        remote_contexts: &mut Vec<String>,
        loader: &dyn DocumentLoader,
        outer: &Context,
    ) -> Result<Context> {
        let ParseFlags {
            override_protected,
            propagate,
            validate_scoped,
        } = flags;
        let resolution_base = self
            .context_base
            .clone()
            .or_else(|| base.map(str::to_owned))
            .unwrap_or_default();
        let resolved = Uri::new(&resolution_base).join(reference);
        let mut canon = resolved.canonicalize();
        if canon.scheme() == Some("https") {
            canon = Uri::new(&format!(
                "http{}",
                canon.to_s().strip_prefix("https").unwrap_or_default()
            ));
        }
        let canon = canon.to_s();
        let resolved = resolved.to_s();

        if !validate_scoped && remote_contexts.contains(&resolved) {
            return Ok(self.clone());
        }

        remote_contexts.push(resolved.clone());
        if remote_contexts.len() >= MAX_CONTEXTS_LOADED {
            return Err(JsonLdError::ContextOverflow(resolved));
        }

        let cached = if let Some(preloaded) = super::preloaded::lookup(&canon, &self.options) {
            preloaded
        } else {
            let document = loader.load(&resolved).map_err(|error| {
                JsonLdError::LoadingRemoteContextFailed(format!("{resolved}: {}", error.message()))
            })?;
            let Some(inner) = document.get("@context") else {
                return Err(JsonLdError::InvalidRemoteContext(resolved));
            };
            let mut ctx = Context::new(self.options.clone());
            ctx.context_base = Some(resolved.clone());
            let mut nested = remote_contexts.clone();
            let mut ctx = ctx.parse(inner, None, ParseFlags::default(), &mut nested, loader)?;
            ctx.context_base = Some(resolved.clone());
            ctx.base = Base::None;
            ctx
        };

        let mut merged = self.merge(&cached, override_protected)?;
        if !propagate {
            merged.previous_context = Some(Box::new(outer.clone()));
        }
        Ok(merged)
    }

    fn parse_object(
        &mut self,
        object: &Map<String, Value>,
        base: Option<&str>,
        override_protected: bool,
        remote_contexts: &[String],
        loader: &dyn DocumentLoader,
    ) -> Result<()> {
        let mut context = object.clone();

        if let Some(version) = context.get("@version").cloned() {
            self.set_processing_mode(&version)?;
            context.shift_remove("@version");
        }
        if context.contains_key("@import") {
            if self.is_processing_mode("json-ld-1.0") {
                return Err(JsonLdError::InvalidContextEntry(
                    "@import may only be used in 1.1 mode}".to_owned(),
                ));
            }
            let Some(Value::String(location)) = context.get("@import") else {
                return Err(JsonLdError::InvalidImportValue(format!(
                    "@import must be a string: {:?}",
                    context.get("@import")
                )));
            };
            let import_base = self
                .context_base
                .clone()
                .or_else(|| base.map(str::to_owned))
                .unwrap_or_default();
            let import_loc = Uri::new(&import_base).join(location).to_s();
            let document = loader.load(&import_loc).map_err(|error| {
                JsonLdError::LoadingRemoteContextFailed(format!(
                    "{import_loc}: {}",
                    error.message()
                ))
            })?;
            let Some(Value::Object(imported)) = document.get("@context") else {
                return Err(JsonLdError::InvalidRemoteContext(import_loc));
            };
            let mut imported = imported.clone();
            imported.shift_remove("@base");
            if imported.contains_key("@import") {
                return Err(JsonLdError::InvalidContextEntry(
                    "must not include @import entry".to_owned(),
                ));
            }
            context.shift_remove("@import");
            let mut merged = imported;
            for (key, value) in &context {
                merged.insert(key.clone(), value.clone());
            }
            context = merged;
        }
        if let Some(value) = context.get("@base").cloned() {
            self.set_base(&value)?;
            context.shift_remove("@base");
        }
        if let Some(value) = context.get("@direction").cloned() {
            self.set_default_direction(&value)?;
            context.shift_remove("@direction");
        }
        if let Some(value) = context.get("@language").cloned() {
            self.set_default_language(&value)?;
            context.shift_remove("@language");
        }
        if let Some(value) = context.get("@propagate").cloned() {
            if self.is_processing_mode("json-ld-1.0") {
                return Err(JsonLdError::InvalidContextEntry(
                    "@propagate may only be set in 1.1 mode".to_owned(),
                ));
            }
            if !value.is_boolean() {
                return Err(JsonLdError::InvalidPropagateValue(format!(
                    "@propagate must be boolean valued: {value}"
                )));
            }
            context.shift_remove("@propagate");
        }
        if let Some(value) = context.get("@vocab").cloned() {
            self.set_vocab(&value)?;
            context.shift_remove("@vocab");
        }

        let local = LocalContext {
            map: &context,
            base,
            protected: context.get("@protected").and_then(Value::as_bool),
            remote_contexts,
            loader,
        };

        let mut defined: HashMap<String, bool> = HashMap::new();
        let keys: Vec<String> = context.keys().cloned().collect();
        for key in keys {
            if matches!(
                key.as_str(),
                "@base" | "@direction" | "@language" | "@protected" | "@version" | "@vocab"
            ) {
                continue;
            }
            self.create_term_definition(&local, &key, &mut defined, override_protected)?;
        }
        Ok(())
    }

    fn create_term_definition(
        &mut self,
        local: &LocalContext<'_>,
        term: &str,
        defined: &mut HashMap<String, bool>,
        override_protected: bool,
    ) -> Result<()> {
        let LocalContext {
            map: local_context,
            base,
            protected,
            remote_contexts,
            loader,
        } = *local;
        match defined.get(term) {
            Some(true) => return Ok(()),
            None => {
                defined.insert(term.to_owned(), false);
            }
            Some(false) => {
                return Err(JsonLdError::CyclicIriMapping(format!(
                    "Cyclical term dependency found: {term:?}"
                )));
            }
        }

        let raw = local_context.get(term).cloned();
        let simple_term = matches!(raw, Some(Value::String(_)) | Some(Value::Null));

        let type_container_only = term == "@type"
            && raw
                .as_ref()
                .and_then(Value::as_object)
                .is_some_and(|value| {
                    !value.is_empty()
                        && self.is_processing_mode("json-ld-1.1")
                        && value
                            .keys()
                            .all(|key| key == "@container" || key == "@protected")
                        && value
                            .get("@container")
                            .is_none_or(|c| c == &Value::String("@set".to_owned()))
                });
        if type_container_only {
        } else if is_keyword(term) {
            if self.options.validate {
                return Err(JsonLdError::KeywordRedefinition(format!(
                    "term must not be a keyword: {term:?}"
                )));
            }
        } else if looks_like_keyword(term) && self.options.validate {
            return Ok(());
        } else if term.is_empty() && self.options.validate {
            return Err(JsonLdError::InvalidTermDefinition(format!(
                "term is invalid: {term:?}"
            )));
        }

        let value = if simple_term {
            let mut object = Map::new();
            object.insert("@id".to_owned(), raw.clone().unwrap_or(Value::Null));
            Value::Object(object)
        } else {
            raw.clone().unwrap_or(Value::Bool(false))
        };

        let previous_definition = self.term_definitions.get(term).cloned();
        if let Some(previous) = &previous_definition {
            if !previous.is_protected() || override_protected {
                self.term_definitions.shift_remove(term);
            }
        }

        let Some(value) = value.as_object().cloned() else {
            return Err(JsonLdError::InvalidTermDefinition(format!(
                "Term definition for {term:?} is not an object on term {term:?}"
            )));
        };

        let mut definition = TermDefinition::new(term);
        definition.simple = simple_term;

        const KEYS_10: [&str; 5] = ["@container", "@id", "@language", "@reverse", "@type"];
        const KEYS_11: [&str; 6] = [
            "@context",
            "@direction",
            "@index",
            "@nest",
            "@prefix",
            "@protected",
        ];
        let expected: Vec<&str> = if self.processing_mode() == "json-ld-1.0" {
            KEYS_10.to_vec()
        } else {
            KEYS_10.iter().chain(KEYS_11.iter()).copied().collect()
        };

        if self.processing_mode.is_none()
            && value.keys().any(|key| !KEYS_11.contains(&key.as_str()))
        {
            self.processing_mode = Some("json-ld-1.1".to_owned());
        }

        if let Some(extra) = value.keys().find(|key| !expected.contains(&key.as_str())) {
            return Err(JsonLdError::InvalidTermDefinition(format!(
                "Term definition for {term:?} has unexpected keys: {extra}"
            )));
        }

        definition.protected = match value.get("@protected") {
            Some(Value::Bool(flag)) => Some(*flag),
            Some(Value::Null) => None,
            Some(_) => Some(true),
            None => protected,
        };

        if let Some(raw_type) = value.get("@type") {
            let mapped = match raw_type {
                Value::Null => None,
                Value::String(text) => Some(
                    self.expand_iri_str(text, true, false, Some(local_context), defined, base)
                        .map_err(|_| {
                            JsonLdError::InvalidTypeMapping(format!(
                                "invalid mapping for '@type': {text:?} on term {term:?}"
                            ))
                        })?
                        .unwrap_or_default(),
                ),
                _ => {
                    return Err(JsonLdError::InvalidTypeMapping(format!(
                        "unknown mapping for '@type' on term {term:?}"
                    )));
                }
            };
            if let Some(mapped) = &mapped {
                let is_11_value = matches!(mapped.as_str(), "@json" | "@none");
                let is_10_value = matches!(mapped.as_str(), "@id" | "@vocab");
                if is_11_value && self.is_processing_mode("json-ld-1.1") {
                } else if !is_10_value && !is_absolute_iri(mapped) {
                    return Err(JsonLdError::InvalidTypeMapping(format!(
                        "unknown mapping for '@type': {mapped:?} on term {term:?}"
                    )));
                }
            }
            definition.type_mapping = mapped;
        }

        if let Some(reverse) = value.get("@reverse") {
            if value.contains_key("@id") || value.contains_key("@nest") {
                return Err(JsonLdError::InvalidReverseProperty(format!(
                    "unexpected key on term {term:?}"
                )));
            }
            let Value::String(reverse) = reverse else {
                return Err(JsonLdError::InvalidIriMapping(format!(
                    "expected value of @reverse to be a string on term {term:?}"
                )));
            };
            if looks_like_keyword(reverse) && self.options.validate {
                return Ok(());
            }
            definition.id =
                self.expand_iri_str(reverse, true, false, Some(local_context), defined, base)?;
            let id_ok = definition
                .id
                .as_deref()
                .is_some_and(|id| id.starts_with("_:") || is_absolute_iri(id));
            if !id_ok {
                return Err(JsonLdError::InvalidIriMapping(format!(
                    "non-absolute @reverse IRI: {:?} on term {term:?}",
                    definition.id
                )));
            }
            if term.len() > 1 && term[1..].contains(':') {
                let term_iri = self.expand_iri_str(term, false, false, None, defined, base)?;
                if term_iri != definition.id {
                    return Err(JsonLdError::InvalidIriMapping(format!(
                        "term {term} expands to {:?}, not {term_iri:?}",
                        definition.id
                    )));
                }
            }
            if let Some(container) = value.get("@container") {
                let ok = matches!(container.as_str(), Some("@set") | Some("@index"));
                if !ok {
                    return Err(JsonLdError::InvalidReverseProperty(format!(
                        "unknown mapping for '@container' on term {term:?}"
                    )));
                }
                let checked = self.check_container(container, term)?;
                definition.set_container_mapping(&checked);
            }
            definition.reverse_property = true;
        } else if value.get("@id").is_some_and(Value::is_null) {
        } else if value.contains_key("@id")
            && value.get("@id") != Some(&Value::String(term.to_owned()))
        {
            let Some(Value::String(id)) = value.get("@id") else {
                return Err(JsonLdError::InvalidIriMapping(format!(
                    "expected value of @id to be a string on term {term:?}"
                )));
            };
            if !is_keyword(id) && looks_like_keyword(id) && self.options.validate {
                return Ok(());
            }
            definition.id =
                self.expand_iri_str(id, true, false, Some(local_context), defined, base)?;
            if definition.id.as_deref() == Some("@context") {
                return Err(JsonLdError::InvalidKeywordAlias(format!(
                    "expected value of @id to not be @context on term {term:?}"
                )));
            }
            if has_colon_nonc(term) || term.contains('/') {
                let mut with_self = defined.clone();
                with_self.insert(term.to_owned(), true);
                let term_iri = self.expand_iri_str(
                    term,
                    true,
                    false,
                    Some(local_context),
                    &mut with_self,
                    base,
                )?;
                if term_iri != definition.id {
                    return Err(JsonLdError::InvalidIriMapping(format!(
                        "term {term} expands to {:?}, not {term_iri:?}",
                        definition.id
                    )));
                }
            }
            if !term.contains(':') && simple_term {
                let id = definition.id.as_deref().unwrap_or("");
                if id.ends_with([':', '/', '?', '#', '[', ']', '@']) || id.starts_with("_:") {
                    definition.prefix = Some(true);
                }
            }
        } else if term.len() > 1 && term[1..].contains(':') {
            let (prefix, suffix) = term.split_once(':').unwrap_or((term, ""));
            if local_context.contains_key(prefix) {
                self.create_term_definition(local, prefix, defined, false)?;
            }
            definition.id = match self.term_definitions.get(prefix) {
                Some(td) => Some(format!("{}{suffix}", td.id.clone().unwrap_or_default())),
                None => Some(term.to_owned()),
            };
        } else if term.contains('/') {
            definition.id = self.expand_iri_str(term, true, false, None, defined, base)?;
            if !definition.id.as_deref().is_some_and(is_absolute_iri) {
                return Err(JsonLdError::InvalidKeywordAlias(format!(
                    "expected term to expand to an absolute IRI {term:?}"
                )));
            }
        } else if is_keyword(term) {
            definition.id = Some(term.to_owned());
        } else {
            let Some(vocab) = self.vocab.clone() else {
                return Err(JsonLdError::InvalidIriMapping(format!(
                    "relative term definition without vocab: {term} on term {term:?}"
                )));
            };
            definition.id = Some(format!("{vocab}{term}"));
        }

        if simple_term {
            if let Some(id) = &definition.id {
                self.iri_to_term.insert(id.clone(), term.to_owned());
            }
        }

        if let Some(container) = value.get("@container") {
            let checked = self.check_container(container, term)?;
            definition.set_container_mapping(&checked);
            if definition.container_includes("@type") {
                if definition.type_mapping.is_none() {
                    definition.type_mapping = Some("@id".to_owned());
                }
                if !matches!(
                    definition.type_mapping.as_deref(),
                    Some("@id") | Some("@vocab")
                ) {
                    return Err(JsonLdError::InvalidTypeMapping(
                        "@container: @type requires @type to be @id or @vocab".to_owned(),
                    ));
                }
            }
        }

        if let Some(index) = value.get("@index") {
            if !definition.container_includes("@index") {
                return Err(JsonLdError::InvalidTermDefinition(format!(
                    "@index without @index in @container: {index} on term {term:?}"
                )));
            }
            let Some(index) = index.as_str().filter(|text| !text.starts_with('@')) else {
                return Err(JsonLdError::InvalidTermDefinition(format!(
                    "@index must expand to an IRI: {index} on term {term:?}"
                )));
            };
            definition.index = Some(index.to_owned());
        }

        if let Some(scoped) = value.get("@context") {
            let mut nested = remote_contexts.to_vec();
            self.parse(
                scoped,
                base,
                ParseFlags {
                    override_protected: true,
                    propagate: true,
                    validate_scoped: false,
                },
                &mut nested,
                loader,
            )
            .map_err(|error| {
                JsonLdError::InvalidScopedContext(format!(
                    "Term definition for {term:?} contains illegal value for @context: {}",
                    error.message()
                ))
            })?;
            definition.context = Some(match scoped {
                Value::String(_) => Value::String(
                    Uri::new(
                        &self
                            .context_base
                            .clone()
                            .or_else(|| base.map(str::to_owned))
                            .unwrap_or_default(),
                    )
                    .join(scoped.as_str().unwrap_or_default())
                    .to_s(),
                ),
                Value::Null => Value::Array(vec![Value::Null]),
                other => other.clone(),
            });
        }

        if let Some(language) = value.get("@language") {
            definition.language_mapping = Some(match language {
                Value::String(text) => Mapping::Value(if self.options.lowercase_language {
                    crate::vendor::ruby_string::downcase(text)
                } else {
                    text.clone()
                }),
                Value::Null => Mapping::Null,
                other => {
                    return Err(JsonLdError::InvalidLanguageMapping(format!(
                        "language must be null or a string, was {other}}} on term {term:?}"
                    )));
                }
            });
        }

        if let Some(direction) = value.get("@direction") {
            definition.direction_mapping = Some(match direction {
                Value::Null => Mapping::Null,
                Value::String(text) if text == "ltr" || text == "rtl" => {
                    Mapping::Value(text.clone())
                }
                other => {
                    return Err(JsonLdError::InvalidBaseDirection(format!(
                        "direction must be null, 'ltr', or 'rtl', was {other} on term {term:?}"
                    )));
                }
            });
        }

        if let Some(nest) = value.get("@nest") {
            let Some(nest) = nest.as_str() else {
                return Err(JsonLdError::InvalidNestValue(format!(
                    "nest must be a string, was {nest}}} on term {term:?}"
                )));
            };
            if looks_like_keyword(nest) && nest != "@nest" {
                return Err(JsonLdError::InvalidNestValue(format!(
                    "nest must not be a keyword other than @nest, was {nest:?} on term {term:?}"
                )));
            }
            definition.nest = Some(nest.to_owned());
        }

        if let Some(prefix) = value.get("@prefix") {
            if term.contains(':') || term.contains('/') {
                return Err(JsonLdError::InvalidTermDefinition(format!(
                    "@prefix used on compact or relative IRI term {term:?}"
                )));
            }
            let Some(flag) = prefix.as_bool() else {
                return Err(JsonLdError::InvalidPrefixValue(format!(
                    "unknown value for '@prefix': {prefix} on term {term:?}"
                )));
            };
            definition.prefix = Some(flag);
            if flag && definition.id.as_deref().is_some_and(is_keyword) {
                return Err(JsonLdError::InvalidTermDefinition(
                    "keywords may not be used as prefixes".to_owned(),
                ));
            }
        }

        if !override_protected {
            if let Some(previous) = &previous_definition {
                if previous.is_protected() {
                    if !definition.same_as(previous) {
                        return Err(JsonLdError::ProtectedTermRedefinition(format!(
                            "Attempt to redefine protected term {term}"
                        )));
                    }
                    definition = previous.clone();
                }
            }
        }

        self.term_definitions.insert(term.to_owned(), definition);
        defined.insert(term.to_owned(), true);
        self.invalidate();
        Ok(())
    }

    fn check_container(&self, container: &Value, term: &str) -> Result<Vec<String>> {
        let entries: Vec<String> = match container {
            Value::Array(items) => {
                if self.is_processing_mode("json-ld-1.0") {
                    return Err(JsonLdError::InvalidContainerMapping(format!(
                        "'@container' on term {term:?} must be a string"
                    )));
                }
                items
                    .iter()
                    .map(|item| item.as_str().unwrap_or_default().to_owned())
                    .collect()
            }
            Value::String(text) => vec![text.clone()],
            Value::Null => Vec::new(),
            other => {
                return Err(JsonLdError::InvalidContainerMapping(format!(
                    "unknown mapping for '@container' to {other} on term {term:?}"
                )));
            }
        };

        let mut set: Vec<String> = Vec::new();
        for entry in &entries {
            if !set.contains(entry) {
                set.push(entry.clone());
            }
        }
        let has_set = set.iter().any(|entry| entry == "@set");
        set.retain(|entry| entry != "@set");
        let contains = |needle: &str| set.iter().any(|entry| entry == needle);

        if contains("@list") {
            if has_set || set.len() != 1 {
                return Err(JsonLdError::InvalidContainerMapping(format!(
                    "'@container' on term {term:?} using @list cannot have any other values"
                )));
            }
        } else if contains("@language") {
            if has_set && self.is_processing_mode("json-ld-1.0") {
                return Err(JsonLdError::InvalidContainerMapping(format!(
                    "unknown mapping for '@container' on term {term:?}"
                )));
            }
            if set.len() != 1 {
                return Err(JsonLdError::InvalidContainerMapping(format!(
                    "'@container' on term {term:?} using @language cannot have any values other than @set"
                )));
            }
        } else if contains("@index") {
            if has_set && self.is_processing_mode("json-ld-1.0") {
                return Err(JsonLdError::InvalidContainerMapping(format!(
                    "unknown mapping for '@container' on term {term:?}"
                )));
            }
            if set
                .iter()
                .any(|entry| entry != "@index" && entry != "@graph")
            {
                return Err(JsonLdError::InvalidContainerMapping(format!(
                    "'@container' on term {term:?} using @index cannot have any values other than @set and/or @graph"
                )));
            }
        } else if contains("@id") {
            if self.is_processing_mode("json-ld-1.0") {
                return Err(JsonLdError::InvalidContainerMapping(format!(
                    "unknown mapping for '@container' on term {term:?}"
                )));
            }
            if set.iter().any(|entry| entry != "@id" && entry != "@graph") {
                return Err(JsonLdError::InvalidContainerMapping(format!(
                    "'@container' on term {term:?} using @id cannot have any values other than @set and/or @graph"
                )));
            }
        } else if contains("@type") || contains("@graph") {
            if self.is_processing_mode("json-ld-1.0") {
                return Err(JsonLdError::InvalidContainerMapping(format!(
                    "unknown mapping for '@container' on term {term:?}"
                )));
            }
            if set.len() != 1 {
                return Err(JsonLdError::InvalidContainerMapping(format!(
                    "'@container' on term {term:?} cannot have any values other than @set"
                )));
            }
        } else if !set.is_empty() {
            return Err(JsonLdError::InvalidContainerMapping(format!(
                "unknown mapping for '@container' on term {term:?}"
            )));
        }

        Ok(entries)
    }

    pub fn container(&self, term: &str) -> Vec<String> {
        if term == "@list" {
            return vec!["@list".to_owned()];
        }
        self.term_definitions
            .get(term)
            .map(|td| td.container_mapping.clone())
            .unwrap_or_default()
    }

    pub fn coerce(&self, term: &str) -> Option<String> {
        if term == "@type" || term == format!("{RDF_NS}type") {
            return Some("@id".to_owned());
        }
        self.term_definitions
            .get(term)
            .and_then(|td| td.type_mapping.clone())
    }

    pub fn as_array(&self, term: &str) -> bool {
        if matches!(term, "@set" | "@list" | "@graph") {
            return true;
        }
        self.term_definitions
            .get(term)
            .is_some_and(|td| td.as_set || td.container_includes("@list"))
    }

    pub fn content(&self, term: &str) -> Option<Value> {
        self.term_definitions
            .get(term)
            .and_then(|td| td.context.clone())
    }

    pub fn nest(&self, term: &str) -> Result<Option<String>> {
        let Some(td) = self.term_definitions.get(term) else {
            return Ok(None);
        };
        match td.nest.as_deref() {
            None | Some("@nest") => {}
            Some(nest) => {
                let ok = self
                    .term_definitions
                    .get(nest)
                    .is_some_and(|nest_td| nest_td.id.as_deref() == Some("@nest"));
                if !ok {
                    return Err(JsonLdError::InvalidNestValue(
                        "nest must a term resolving to @nest".to_owned(),
                    ));
                }
            }
        }
        Ok(td.nest.clone())
    }

    pub fn language(&self, term: &str) -> Option<String> {
        match self
            .term_definitions
            .get(term)
            .and_then(|td| td.language_mapping.clone())
        {
            None => self.default_language.clone(),
            Some(Mapping::Null) => None,
            Some(Mapping::Value(value)) => Some(value),
        }
    }

    pub fn direction(&self, term: &str) -> Option<String> {
        match self
            .term_definitions
            .get(term)
            .and_then(|td| td.direction_mapping.clone())
        {
            None => self.default_direction.clone(),
            Some(Mapping::Null) => None,
            Some(Mapping::Value(value)) => Some(value),
        }
    }

    pub fn is_reverse(&self, term: &str) -> bool {
        self.term_definitions
            .get(term)
            .is_some_and(|td| td.reverse_property)
    }

    pub fn term_alias(&self, value: &str) -> String {
        self.iri_to_term
            .get(value)
            .cloned()
            .unwrap_or_else(|| value.to_owned())
    }

    pub fn expand_iri_str(
        &mut self,
        value: &str,
        vocab: bool,
        document_relative: bool,
        local_context: Option<&Map<String, Value>>,
        defined: &mut HashMap<String, bool>,
        base: Option<&str>,
    ) -> Result<Option<String>> {
        if is_keyword(value) {
            return Ok(Some(value.to_owned()));
        }
        if looks_like_keyword(value) {
            return Ok(None);
        }

        if let Some(local) = local_context {
            if local.contains_key(value) && defined.get(value) != Some(&true) {
                let local = local.clone();
                self.create_term_definition(
                    &LocalContext {
                        map: &local,
                        base,
                        protected: None,
                        remote_contexts: &[],
                        loader: &NoRemoteContexts,
                    },
                    value,
                    defined,
                    false,
                )?;
            }
        }

        if let Some(td) = self.term_definitions.get(value) {
            if td.id.as_deref().is_some_and(is_keyword) {
                return Ok(td.id.clone());
            }
        }
        if let Some(td) = self.term_definitions.get(value) {
            let keyword_id = td.id.as_deref().is_some_and(is_keyword);
            if vocab || keyword_id {
                let id = td.id.clone();
                return Ok(match (base, &id) {
                    (Some(base), Some(id)) => Some(Uri::new(base).join(id).to_s()),
                    _ => id,
                });
            }
        }

        if value.len() > 1 && value[1..].contains(':') {
            let (prefix, suffix) = value.split_once(':').unwrap_or((value, ""));

            if prefix == "_" {
                return Ok(Some(format!("_:{suffix}")));
            }
            if suffix.starts_with("//") {
                return Ok(Some(value.to_owned()));
            }

            if let Some(local) = local_context {
                if local.contains_key(prefix) && defined.get(prefix) != Some(&true) {
                    let local = local.clone();
                    self.create_term_definition(
                        &LocalContext {
                            map: &local,
                            base,
                            protected: None,
                            remote_contexts: &[],
                            loader: &NoRemoteContexts,
                        },
                        prefix,
                        defined,
                        false,
                    )?;
                }
            }

            if let Some(td) = self.term_definitions.get(prefix) {
                if td.id.is_some() && td.is_prefix() {
                    return Ok(Some(format!("{}{suffix}", td.id.clone().unwrap())));
                }
            }
            if is_absolute_iri(value) {
                return Ok(Some(value.to_owned()));
            }
        }

        let iri = Uri::new(value);
        let result = if vocab && self.vocab.is_some() {
            let vocab_value = self.vocab.clone().unwrap();
            let resolved = match base {
                Some(base) if Uri::new(&vocab_value).is_relative() => {
                    Uri::new(base).join(&vocab_value).to_s()
                }
                _ => vocab_value,
            };
            format!("{resolved}{value}")
        } else if document_relative {
            if iri.is_absolute() {
                iri.to_s()
            } else {
                match (&self.base, base) {
                    (Base::Uri(current), _) if Uri::new(current).is_absolute() => {
                        Uri::new(current).join(value).to_s()
                    }
                    (Base::Null, _) => iri.to_s(),
                    (Base::Uri(current), Some(base)) => {
                        Uri::new(base).join(current).join(value).to_s()
                    }
                    (_, Some(base)) => Uri::new(base).join(value).to_s(),
                    _ => iri.to_s(),
                }
            }
        } else if local_context.is_some() && iri.is_relative() {
            return Err(JsonLdError::InvalidIriMapping(format!(
                "not an absolute IRI: {value}"
            )));
        } else {
            iri.to_s()
        };
        Ok(Some(result))
    }

    pub fn expand_iri(&self, value: &str, vocab: bool, document_relative: bool) -> Option<String> {
        let mut clone = self.clone();
        clone
            .expand_iri_str(
                value,
                vocab,
                document_relative,
                None,
                &mut HashMap::new(),
                None,
            )
            .unwrap_or(None)
    }

    fn inverse_context(&self) -> InverseContext {
        if let Some(cached) = self.inverse.borrow().as_ref() {
            return cached.clone();
        }

        let mut result: InverseContext = BTreeMap::new();
        let default_language = crate::vendor::ruby_string::downcase(
            self.default_language.as_deref().unwrap_or("@none"),
        );

        let mut terms: Vec<&String> = self.term_definitions.keys().collect();
        terms.sort_by(|a, b| a.len().cmp(&b.len()).then_with(|| a.cmp(b)));

        for term in terms {
            let Some(td) = self.term_definitions.get(term) else {
                continue;
            };
            let mut container = td.container_mapping.join("");
            if container.is_empty() {
                container = if td.as_set { "@set" } else { "@none" }.to_owned();
            }

            let container_map = result.entry(td.id.clone().unwrap_or_default()).or_default();
            let tl_map = container_map.entry(container).or_default();

            tl_map
                .any
                .entry("@none".to_owned())
                .or_insert_with(|| term.clone());

            if td.reverse_property {
                tl_map
                    .type_map
                    .entry("@reverse".to_owned())
                    .or_insert_with(|| term.clone());
            } else if td.type_mapping.as_deref() == Some("@none") {
                tl_map
                    .type_map
                    .entry("@any".to_owned())
                    .or_insert_with(|| term.clone());
                tl_map
                    .language
                    .entry("@any".to_owned())
                    .or_insert_with(|| term.clone());
                tl_map
                    .any
                    .entry("@any".to_owned())
                    .or_insert_with(|| term.clone());
            } else if let Some(type_mapping) = &td.type_mapping {
                tl_map
                    .type_map
                    .entry(type_mapping.clone())
                    .or_insert_with(|| term.clone());
            } else if td.language_mapping.is_some() && td.direction_mapping.is_some() {
                let language = td.language_mapping.as_ref().and_then(Mapping::as_str);
                let direction = td.direction_mapping.as_ref().and_then(Mapping::as_str);
                let lang_dir = match (language, direction) {
                    (Some(language), Some(direction)) => {
                        crate::vendor::ruby_string::downcase(&format!("{language}_{direction}"))
                    }
                    (Some(language), None) => crate::vendor::ruby_string::downcase(language),
                    (None, Some(direction)) => format!("_{direction}"),
                    (None, None) => "@null".to_owned(),
                };
                tl_map
                    .language
                    .entry(lang_dir)
                    .or_insert_with(|| term.clone());
            } else if td.language_mapping.is_some() {
                let lang_dir = td
                    .language_mapping
                    .as_ref()
                    .and_then(Mapping::as_str)
                    .map(crate::vendor::ruby_string::downcase)
                    .unwrap_or_else(|| "@null".to_owned());
                tl_map
                    .language
                    .entry(lang_dir)
                    .or_insert_with(|| term.clone());
            } else if td.direction_mapping.is_some() {
                let lang_dir = td
                    .direction_mapping
                    .as_ref()
                    .and_then(Mapping::as_str)
                    .map(|direction| format!("_{direction}"))
                    .unwrap_or_else(|| "@none".to_owned());
                tl_map
                    .language
                    .entry(lang_dir)
                    .or_insert_with(|| term.clone());
            } else if let Some(direction) = &self.default_direction {
                tl_map
                    .language
                    .entry(format!("_{direction}"))
                    .or_insert_with(|| term.clone());
                tl_map
                    .language
                    .entry("@none".to_owned())
                    .or_insert_with(|| term.clone());
                tl_map
                    .type_map
                    .entry("@none".to_owned())
                    .or_insert_with(|| term.clone());
            } else {
                tl_map
                    .language
                    .entry(default_language.clone())
                    .or_insert_with(|| term.clone());
                tl_map
                    .language
                    .entry("@none".to_owned())
                    .or_insert_with(|| term.clone());
                tl_map
                    .type_map
                    .entry("@none".to_owned())
                    .or_insert_with(|| term.clone());
            }
        }

        *self.inverse.borrow_mut() = Some(result.clone());
        result
    }

    fn select_term(
        &self,
        iri: &str,
        containers: &[String],
        type_language: &str,
        preferred_values: &[String],
    ) -> Option<String> {
        let inverse = self.inverse_context();
        let container_map = inverse.get(iri)?;
        for container in containers {
            let Some(tl_map) = container_map.get(container) else {
                continue;
            };
            let value_map = match type_language {
                "@type" => &tl_map.type_map,
                "@language" => &tl_map.language,
                _ => &tl_map.any,
            };
            for item in preferred_values {
                if let Some(term) = value_map.get(item) {
                    return Some(term.clone());
                }
            }
        }
        None
    }

    pub fn compact_iri(
        &self,
        iri: &str,
        base: Option<&str>,
        reverse: bool,
        value: Option<&Value>,
        vocab: bool,
    ) -> Result<String> {
        let inverse = self.inverse_context();
        if vocab && inverse.contains_key(iri) {
            let default_language = match &self.default_direction {
                Some(direction) => crate::vendor::ruby_string::downcase(&format!(
                    "{}_{direction}",
                    self.default_language.clone().unwrap_or_default()
                )),
                None => crate::vendor::ruby_string::downcase(
                    self.default_language.as_deref().unwrap_or("@none"),
                ),
            };
            let mut containers: Vec<String> = Vec::new();
            let mut tl = "@language".to_owned();
            let mut tl_value = "@null".to_owned();

            let null = Value::Null;
            let mut value = value.unwrap_or(&null).clone();

            if utils::is_index(&value) && !utils::is_graph(&value) {
                containers.extend(["@index".to_owned(), "@index@set".to_owned()]);
            }

            if let Some(preserve) = value.get("@preserve") {
                value = preserve
                    .as_array()
                    .and_then(|items| items.first().cloned())
                    .unwrap_or_else(|| preserve.clone());
            }

            if reverse {
                tl = "@type".to_owned();
                tl_value = "@reverse".to_owned();
                containers.push("@set".to_owned());
            } else if utils::is_list(&value) {
                if !utils::is_index(&value) {
                    containers.push("@list".to_owned());
                }
                let empty = Vec::new();
                let list = value
                    .get("@list")
                    .and_then(Value::as_array)
                    .unwrap_or(&empty);
                let mut common_type: Option<String> = None;
                let mut common_language: Option<String> = if list.is_empty() {
                    Some(default_language.clone())
                } else {
                    None
                };
                for item in list {
                    let mut item_language = "@none".to_owned();
                    let mut item_type = "@none".to_owned();
                    if utils::is_value(item) {
                        if item.get("@direction").is_some() {
                            item_language = crate::vendor::ruby_string::downcase(&format!(
                                "{}_{}",
                                item.get("@language").and_then(Value::as_str).unwrap_or(""),
                                item.get("@direction").and_then(Value::as_str).unwrap_or("")
                            ));
                        } else if let Some(language) = item.get("@language").and_then(Value::as_str)
                        {
                            item_language = crate::vendor::ruby_string::downcase(language);
                        } else if let Some(item_kind) = item.get("@type") {
                            item_type = json_to_string(item_kind);
                        } else {
                            item_language = "@null".to_owned();
                        }
                    } else {
                        item_type = "@id".to_owned();
                    }
                    if common_language.is_none() {
                        common_language = Some(item_language.clone());
                    }
                    if common_language.as_deref() != Some(item_language.as_str())
                        && utils::is_value(item)
                    {
                        common_language = Some("@none".to_owned());
                    }
                    if common_type.is_none() {
                        common_type = Some(item_type.clone());
                    }
                    if common_type.as_deref() != Some(item_type.as_str()) {
                        common_type = Some("@none".to_owned());
                    }
                }
                let common_language = common_language.unwrap_or_else(|| "@none".to_owned());
                let common_type = common_type.unwrap_or_else(|| "@none".to_owned());
                if common_type == "@none" {
                    tl_value = common_language;
                } else {
                    tl = "@type".to_owned();
                    tl_value = common_type;
                }
            } else if utils::is_graph(&value) {
                if utils::is_index(&value) {
                    containers.extend([
                        "@graph@index".to_owned(),
                        "@graph@index@set".to_owned(),
                        "@index".to_owned(),
                        "@index@set".to_owned(),
                    ]);
                }
                if value.get("@id").is_some() {
                    containers.extend(["@graph@id".to_owned(), "@graph@id@set".to_owned()]);
                }
                containers.extend([
                    "@graph".to_owned(),
                    "@graph@set".to_owned(),
                    "@set".to_owned(),
                ]);
                if !utils::is_index(&value) {
                    containers.extend(["@graph@index".to_owned(), "@graph@index@set".to_owned()]);
                }
                if value.get("@id").is_none() {
                    containers.extend(["@graph@id".to_owned(), "@graph@id@set".to_owned()]);
                }
                if !utils::is_index(&value) {
                    containers.extend(["@index".to_owned(), "@index@set".to_owned()]);
                }
                containers.push("@set".to_owned());
                tl = "@type".to_owned();
                tl_value = "@id".to_owned();
            } else {
                if utils::is_value(&value) {
                    if value.get("@language").is_some() && !utils::is_index(&value) {
                        tl_value = crate::vendor::ruby_string::downcase(
                            value.get("@language").and_then(Value::as_str).unwrap_or(""),
                        );
                        if let Some(direction) = value.get("@direction").and_then(Value::as_str) {
                            tl_value.push_str(&format!("_{direction}"));
                        }
                        containers.extend(["@language".to_owned(), "@language@set".to_owned()]);
                    } else if value.get("@direction").is_some() && !utils::is_index(&value) {
                        tl_value = format!(
                            "_{}",
                            value
                                .get("@direction")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                        );
                    } else if let Some(kind) = value.get("@type") {
                        tl_value = json_to_string(kind);
                        tl = "@type".to_owned();
                    }
                } else {
                    containers.extend([
                        "@id".to_owned(),
                        "@id@set".to_owned(),
                        "@type".to_owned(),
                        "@set@type".to_owned(),
                    ]);
                    tl = "@type".to_owned();
                    tl_value = "@id".to_owned();
                }
                containers.push("@set".to_owned());
            }

            containers.push("@none".to_owned());
            if !utils::is_index(&value) {
                containers.extend(["@index".to_owned(), "@index@set".to_owned()]);
            }
            if utils::is_value(&value)
                && value
                    .as_object()
                    .is_some_and(|object| object.len() == 1 && object.contains_key("@value"))
            {
                containers.extend(["@language".to_owned(), "@language@set".to_owned()]);
            }

            let mut preferred_values: Vec<String> = Vec::new();
            if tl_value == "@reverse" {
                preferred_values.push("@reverse".to_owned());
            }
            let value_id = value.get("@id");
            if (tl_value == "@id" || tl_value == "@reverse")
                && value.is_object()
                && value_id.is_some()
            {
                let t_iri = self.compact_iri(
                    value_id.and_then(Value::as_str).unwrap_or(""),
                    base,
                    false,
                    None,
                    true,
                )?;
                let matches = self
                    .term_definitions
                    .get(&t_iri)
                    .is_some_and(|td| td.id.as_deref() == value_id.and_then(Value::as_str));
                if matches {
                    preferred_values.extend([
                        "@vocab".to_owned(),
                        "@id".to_owned(),
                        "@none".to_owned(),
                    ]);
                } else {
                    preferred_values.extend([
                        "@id".to_owned(),
                        "@vocab".to_owned(),
                        "@none".to_owned(),
                    ]);
                }
            } else {
                if utils::is_list(&value)
                    && value
                        .get("@list")
                        .and_then(Value::as_array)
                        .is_some_and(Vec::is_empty)
                {
                    tl = "@any".to_owned();
                }
                preferred_values.push(tl_value.clone());
                preferred_values.push("@none".to_owned());
            }
            preferred_values.push("@any".to_owned());

            if let Some(lang_dir) = preferred_values
                .iter()
                .find(|value| value.contains('_'))
                .cloned()
            {
                preferred_values.push(format!(
                    "_{}",
                    lang_dir.rsplit('_').next().unwrap_or_default()
                ));
            }

            if let Some(term) = self.select_term(iri, &containers, &tl, &preferred_values) {
                return Ok(term);
            }
        }

        if vocab {
            if let Some(vocab_value) = &self.vocab {
                if iri.starts_with(vocab_value.as_str()) && iri.len() > vocab_value.len() {
                    let suffix = &iri[vocab_value.len()..];
                    if !self.term_definitions.contains_key(suffix) {
                        return Ok(suffix.to_owned());
                    }
                }
            }
        }

        let mut candidates: Vec<String> = Vec::new();
        for (term, td) in &self.term_definitions {
            if !td.is_prefix() {
                continue;
            }
            let Some(id) = &td.id else { continue };
            if id == iri || !td.match_iri(iri) {
                continue;
            }
            let suffix = &iri[id.len()..];
            let ciri = format!("{term}:{suffix}");
            let has_value = value.is_some_and(|value| !value.is_null());
            if !(has_value && self.term_definitions.contains_key(&ciri)) {
                candidates.push(ciri);
            }
        }
        if let Some(best) = candidates.iter().min() {
            return Ok(best.clone());
        }

        for (term, td) in &self.term_definitions {
            if td.is_prefix() && td.match_compact_iri(iri) {
                return Err(JsonLdError::IriConfusedWithPrefix(format!(
                    "Absolute IRI '{iri}' confused with prefix '{term}'"
                )));
            }
        }

        if vocab {
            return Ok(iri.to_owned());
        }

        let base_for_removal = match &self.base {
            Base::Uri(current) => Some(current.clone()),
            _ => base.map(str::to_owned),
        };
        let mut iri = self.remove_base(base_for_removal.as_deref(), iri);
        if looks_like_keyword(&iri) {
            iri = format!("./{iri}");
        }
        Ok(iri)
    }

    fn remove_base(&self, base: Option<&str>, iri: &str) -> String {
        let Some(base) = base else {
            return iri.to_owned();
        };

        let mut iri_set: Vec<String> = if base.ends_with('/') {
            vec![base.to_owned()]
        } else {
            Vec::new()
        };
        let mut current = Some(Uri::new(base));
        while let Some(uri) = current {
            if uri.to_s() == "./" {
                break;
            }
            let Some(parent) = uri.parent() else { break };
            iri_set.push(parent.to_s());
            current = Some(parent);
        }

        if let Some(rest) = iri.strip_prefix(base) {
            if rest.starts_with('?') || rest.starts_with('#') {
                return rest.to_owned();
            }
        }

        for (index, candidate) in iri_set.iter().enumerate() {
            if !iri.starts_with(candidate.as_str()) {
                continue;
            }
            let rel = format!("{}{}", "../".repeat(index), &iri[candidate.len()..]);
            return if rel.is_empty() { "./".to_owned() } else { rel };
        }

        iri.to_owned()
    }

    pub fn expand_value(&self, property: &str, value: &Value, base: Option<&str>) -> Value {
        let type_mapping = self
            .term_definitions
            .get(property)
            .and_then(|td| td.type_mapping.clone());

        if let Value::String(text) = value {
            if type_mapping.as_deref() == Some("@id") {
                let mut object = Map::new();
                let mut clone = self.clone();
                let expanded = clone
                    .expand_iri_str(text, false, true, None, &mut HashMap::new(), base)
                    .ok()
                    .flatten()
                    .unwrap_or_default();
                object.insert("@id".to_owned(), Value::String(expanded));
                return Value::Object(object);
            }
            if type_mapping.as_deref() == Some("@vocab") {
                let mut object = Map::new();
                let mut clone = self.clone();
                let expanded = clone
                    .expand_iri_str(text, true, true, None, &mut HashMap::new(), base)
                    .ok()
                    .flatten()
                    .unwrap_or_default();
                object.insert("@id".to_owned(), Value::String(expanded));
                return Value::Object(object);
            }
        }

        let mut result = Map::new();
        match &type_mapping {
            Some(mapping) if !matches!(mapping.as_str(), "@id" | "@vocab" | "@none") => {
                result.insert("@type".to_owned(), Value::String(mapping.clone()));
            }
            _ => {
                if value.is_string() {
                    if let Some(language) = self.language(property) {
                        result.insert("@language".to_owned(), Value::String(language));
                    }
                    if let Some(direction) = self.direction(property) {
                        result.insert("@direction".to_owned(), Value::String(direction));
                    }
                }
            }
        }
        result.insert("@value".to_owned(), value.clone());
        Value::Object(result)
    }

    pub fn compact_value(
        &self,
        property: &str,
        value: &Value,
        base: Option<&str>,
    ) -> Result<Value> {
        let container = self.container(property);
        let indexing = utils::is_index(value) && container.iter().any(|entry| entry == "@index");
        let language = self.language(property);
        let direction = self.direction(property);
        let coerce = self.coerce(property);

        let only_id_and_index = value
            .as_object()
            .is_some_and(|object| object.keys().all(|key| key == "@id" || key == "@index"));
        let has_id = value.get("@id").is_some();

        let mut result = if coerce.as_deref() == Some("@id") && has_id && only_id_and_index {
            Value::String(self.compact_iri(
                value.get("@id").and_then(Value::as_str).unwrap_or(""),
                base,
                false,
                None,
                false,
            )?)
        } else if coerce.as_deref() == Some("@vocab") && has_id && only_id_and_index {
            Value::String(self.compact_iri(
                value.get("@id").and_then(Value::as_str).unwrap_or(""),
                base,
                false,
                None,
                true,
            )?)
        } else if has_id {
            value.clone()
        } else if value.get("@type").is_some() && value.get("@type").map(json_to_string) == coerce {
            value.get("@value").cloned().unwrap_or(Value::Null)
        } else if coerce.as_deref() == Some("@none") || value.get("@type").is_some() {
            value.clone()
        } else if !value.get("@value").is_some_and(Value::is_string)
            || (value
                .get("@language")
                .and_then(Value::as_str)
                .unwrap_or("")
                .eq_ignore_ascii_case(language.as_deref().unwrap_or(""))
                && value.get("@direction").and_then(Value::as_str) == direction.as_deref())
        {
            if indexing || !utils::is_index(value) {
                value.get("@value").cloned().unwrap_or(Value::Null)
            } else {
                value.clone()
            }
        } else {
            value.clone()
        };

        if result.is_object()
            && result.get("@type").is_some()
            && value.get("@type") != Some(&Value::String("@json".to_owned()))
        {
            let compacted = match result.get("@type") {
                Some(Value::Array(items)) => {
                    let mut out = Vec::new();
                    for item in items {
                        out.push(Value::String(self.compact_iri(
                            &json_to_string(item),
                            base,
                            false,
                            None,
                            true,
                        )?));
                    }
                    Value::Array(out)
                }
                Some(other) => Value::String(self.compact_iri(
                    &json_to_string(other),
                    base,
                    false,
                    None,
                    true,
                )?),
                None => Value::Null,
            };
            if let Some(object) = result.as_object_mut() {
                object.insert("@type".to_owned(), compacted);
            }
        }

        if let Some(object) = result.as_object() {
            if object.keys().any(|key| self.term_alias(key) != *key) {
                let mut renamed = Map::new();
                for (key, value) in object {
                    renamed.insert(self.term_alias(key), value.clone());
                }
                result = Value::Object(renamed);
            }
        }

        Ok(result)
    }

    pub fn serialize(provided_context: &Value) -> Map<String, Value> {
        let use_context = match provided_context {
            Value::Object(object) => object
                .get("@context")
                .cloned()
                .unwrap_or_else(|| provided_context.clone()),
            other => other.clone(),
        };
        let empty = match &use_context {
            Value::Null => true,
            Value::String(text) => text.is_empty(),
            Value::Array(items) => items.is_empty(),
            Value::Object(object) => object.is_empty(),
            _ => false,
        };
        let mut result = Map::new();
        if !empty {
            result.insert("@context".to_owned(), use_context);
        }
        result
    }
}

pub fn json_to_string(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

pub fn is_absolute_iri(value: &str) -> bool {
    Uri::new(value).is_absolute()
}

fn has_colon_nonc(term: &str) -> bool {
    let bytes = term.as_bytes();
    for (index, byte) in bytes.iter().enumerate() {
        if *byte == b':' && bytes.get(index + 1).is_some_and(|next| *next != b':') {
            return true;
        }
    }
    false
}

pub(crate) fn context_from_term_definitions(
    options: &Options,
    context_base: &str,
    vocab: Option<&str>,
    language: Option<&str>,
    processing_mode: Option<&str>,
    term_definitions: Vec<TermDefinition>,
) -> Context {
    let mut context = Context::new(options.clone());
    context.context_base = Some(context_base.to_owned());
    context.vocab = vocab.map(str::to_owned);
    context.default_language = language.map(str::to_owned);
    context.processing_mode = processing_mode.map(str::to_owned);
    let mut seen = HashSet::new();
    for definition in term_definitions {
        seen.insert(definition.term.clone());
        context
            .term_definitions
            .insert(definition.term.clone(), definition);
    }
    context
}
