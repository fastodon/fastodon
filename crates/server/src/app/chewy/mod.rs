use serde_json::{json, Value};

pub mod accounts_index;
pub mod concerns;
pub mod importer;
pub mod instances_index;
pub mod public_statuses_index;
pub mod status_document;
pub mod statuses_index;
pub mod tags_index;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Preset {
    #[default]
    SingleNodeCluster,
    SmallCluster,
    LargeCluster,
}

impl Preset {
    pub fn resolve(value: Option<&str>) -> Self {
        match value.filter(|value| !value.trim().is_empty()) {
            Some("small_cluster") => Self::SmallCluster,
            Some("large_cluster") => Self::LargeCluster,
            _ => Self::SingleNodeCluster,
        }
    }

    pub fn replicas(self) -> i64 {
        match self {
            Self::SingleNodeCluster => 0,
            Self::SmallCluster | Self::LargeCluster => 1,
        }
    }

    pub fn shards(self, base: i64) -> i64 {
        match self {
            Self::LargeCluster => base * 2,
            _ => base,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Index {
    Accounts,
    Instances,
    PublicStatuses,
    Statuses,
    Tags,
}

impl Index {
    pub const ALL: [Self; 5] = [
        Self::Accounts,
        Self::Instances,
        Self::PublicStatuses,
        Self::Statuses,
        Self::Tags,
    ];

    pub const SCHEDULED: [Self; 4] = [
        Self::Accounts,
        Self::Tags,
        Self::PublicStatuses,
        Self::Statuses,
    ];

    pub fn base_name(self) -> &'static str {
        match self {
            Self::Accounts => "accounts",
            Self::Instances => "instances",
            Self::PublicStatuses => "public_statuses",
            Self::Statuses => "statuses",
            Self::Tags => "tags",
        }
    }

    pub fn class_name(self) -> &'static str {
        match self {
            Self::Accounts => "AccountsIndex",
            Self::Instances => "InstancesIndex",
            Self::PublicStatuses => "PublicStatusesIndex",
            Self::Statuses => "StatusesIndex",
            Self::Tags => "TagsIndex",
        }
    }

    pub fn queue_key(self) -> String {
        format!("chewy:queue:{}", self.class_name())
    }

    pub fn settings(self, preset: Preset) -> Value {
        match self {
            Self::Accounts => accounts_index::settings(preset),
            Self::Instances => instances_index::settings(preset),
            Self::PublicStatuses => public_statuses_index::settings(preset),
            Self::Statuses => statuses_index::settings(preset),
            Self::Tags => tags_index::settings(preset),
        }
    }

    pub fn mappings(self) -> Value {
        match self {
            Self::Accounts => accounts_index::mappings(),
            Self::Instances => instances_index::mappings(),
            Self::PublicStatuses => public_statuses_index::mappings(),
            Self::Statuses => statuses_index::mappings(),
            Self::Tags => tags_index::mappings(),
        }
    }

    pub fn specification(self, preset: Preset) -> Value {
        let settings = self.settings(preset);
        json!({
            "settings": settings["settings"],
            "mappings": self.mappings(),
        })
    }
}

/// `index_preset(refresh_interval: '30s', ...)`: every index refreshes every 30 seconds.
pub(crate) fn index_settings(preset: Preset, base_shards: Option<i64>) -> Value {
    let mut index = serde_json::Map::new();
    index.insert(
        "number_of_replicas".to_owned(),
        Value::from(preset.replicas()),
    );
    index.insert(
        "refresh_interval".to_owned(),
        Value::String("30s".to_owned()),
    );
    if let Some(shards) = base_shards {
        index.insert(
            "number_of_shards".to_owned(),
            Value::from(preset.shards(shards)),
        );
    } else if preset == Preset::LargeCluster {
        index.insert("number_of_shards".to_owned(), Value::from(2));
    }
    Value::Object(index)
}

pub(crate) fn statuses_analysis() -> Value {
    json!({
        "filter": {
            "english_stop": { "type": "stop", "stopwords": "_english_" },
            "english_stemmer": { "type": "stemmer", "language": "english" },
            "english_possessive_stemmer": { "type": "stemmer", "language": "possessive_english" },
        },
        "analyzer": {
            "verbatim": {
                "tokenizer": "uax_url_email",
                "filter": ["lowercase"],
            },
            "content": {
                "tokenizer": "standard",
                "filter": [
                    "lowercase",
                    "asciifolding",
                    "cjk_width",
                    "elision",
                    "english_possessive_stemmer",
                    "english_stop",
                    "english_stemmer",
                ],
            },
            "hashtag": {
                "tokenizer": "keyword",
                "filter": [
                    "word_delimiter_graph",
                    "lowercase",
                    "asciifolding",
                    "cjk_width",
                ],
            },
        },
    })
}

pub(crate) fn status_properties(private: bool) -> Value {
    let mut properties = serde_json::Map::new();
    properties.insert("id".to_owned(), json!({ "type": "long" }));
    properties.insert("account_id".to_owned(), json!({ "type": "long" }));
    properties.insert(
        "text".to_owned(),
        json!({
            "type": "text",
            "analyzer": "verbatim",
            "fields": {
                "stemmed": { "type": "text", "analyzer": "content" },
            },
        }),
    );
    properties.insert(
        "tags".to_owned(),
        json!({ "type": "text", "analyzer": "hashtag" }),
    );
    if private {
        properties.insert("searchable_by".to_owned(), json!({ "type": "long" }));
    }
    properties.insert("language".to_owned(), json!({ "type": "keyword" }));
    properties.insert("properties".to_owned(), json!({ "type": "keyword" }));
    properties.insert("created_at".to_owned(), json!({ "type": "date" }));
    Value::Object(properties)
}
