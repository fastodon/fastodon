use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JsonLdError {
    ContextOverflow(String),
    CyclicIriMapping(String),
    InvalidBaseDirection(String),
    InvalidBaseIri(String),
    InvalidContainerMapping(String),
    InvalidContextEntry(String),
    InvalidContextNullification(String),
    InvalidDefaultLanguage(String),
    InvalidImportValue(String),
    InvalidIriMapping(String),
    InvalidKeywordAlias(String),
    InvalidLanguageMapping(String),
    InvalidLocalContext(String),
    InvalidNestValue(String),
    InvalidPrefixValue(String),
    InvalidPropagateValue(String),
    InvalidRemoteContext(String),
    InvalidReverseProperty(String),
    InvalidScopedContext(String),
    InvalidTermDefinition(String),
    InvalidTypeMapping(String),
    InvalidVersionValue(String),
    InvalidVocabMapping(String),
    IriConfusedWithPrefix(String),
    KeywordRedefinition(String),
    LoadingDocumentFailed(String),
    LoadingRemoteContextFailed(String),
    ProcessingModeConflict(String),
    ProtectedTermRedefinition(String),
    CollidingKeywords(String),
    InvalidIdValue(String),
    InvalidIndexValue(String),
    InvalidLanguageTaggedString(String),
    InvalidLanguageTaggedValue(String),
    InvalidReverseValue(String),
    InvalidSetOrListObject(String),
    InvalidTypeValue(String),
    InvalidTypedValue(String),
    InvalidValueObject(String),
    InvalidValueObjectValue(String),
    ListOfLists(String),
    JsonParse(String),
    NormalizationLimit(String),
    WriterError(String),
    /// `JSON::LD::JsonLdError` itself, raised without a subclass and so without a code.
    Unclassified(String),
}

impl JsonLdError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::ContextOverflow(_) => "context overflow",
            Self::CyclicIriMapping(_) => "cyclic IRI mapping",
            Self::InvalidBaseDirection(_) => "invalid base direction",
            Self::InvalidBaseIri(_) => "invalid base IRI",
            Self::InvalidContainerMapping(_) => "invalid container mapping",
            Self::InvalidContextEntry(_) => "invalid context entry",
            Self::InvalidContextNullification(_) => "invalid context nullification",
            Self::InvalidDefaultLanguage(_) => "invalid default language",
            Self::InvalidImportValue(_) => "invalid @import value",
            Self::InvalidIriMapping(_) => "invalid IRI mapping",
            Self::InvalidKeywordAlias(_) => "invalid keyword alias",
            Self::InvalidLanguageMapping(_) => "invalid language mapping",
            Self::InvalidLocalContext(_) => "invalid local context",
            Self::InvalidNestValue(_) => "invalid @nest value",
            Self::InvalidPrefixValue(_) => "invalid @prefix value",
            Self::InvalidPropagateValue(_) => "invalid @propagate value",
            Self::InvalidRemoteContext(_) => "invalid remote context",
            Self::InvalidReverseProperty(_) => "invalid reverse property",
            Self::InvalidScopedContext(_) => "invalid scoped context",
            Self::InvalidTermDefinition(_) => "invalid term definition",
            Self::InvalidTypeMapping(_) => "invalid type mapping",
            Self::InvalidVersionValue(_) => "invalid @version value",
            Self::InvalidVocabMapping(_) => "invalid vocab mapping",
            Self::IriConfusedWithPrefix(_) => "IRI confused with prefix",
            Self::KeywordRedefinition(_) => "keyword redefinition",
            Self::LoadingDocumentFailed(_) => "loading document failed",
            Self::LoadingRemoteContextFailed(_) => "loading remote context failed",
            Self::ProcessingModeConflict(_) => "processing mode conflict",
            Self::ProtectedTermRedefinition(_) => "protected term redefinition",
            Self::CollidingKeywords(_) => "colliding keywords",
            Self::InvalidIdValue(_) => "invalid @id value",
            Self::InvalidIndexValue(_) => "invalid @index value",
            Self::InvalidLanguageTaggedString(_) => "invalid language-tagged string",
            Self::InvalidLanguageTaggedValue(_) => "invalid language-tagged value",
            Self::InvalidReverseValue(_) => "invalid @reverse value",
            Self::InvalidSetOrListObject(_) => "invalid set or list object",
            Self::InvalidTypeValue(_) => "invalid type value",
            Self::InvalidTypedValue(_) => "invalid typed value",
            Self::InvalidValueObject(_) => "invalid value object",
            Self::InvalidValueObjectValue(_) => "invalid value object value",
            Self::ListOfLists(_) => "list of lists",
            Self::JsonParse(_) => "json parse error",
            Self::NormalizationLimit(_) => "normalization limit exceeded",
            Self::WriterError(_) => "writer error",
            Self::Unclassified(_) => "",
        }
    }

    pub fn message(&self) -> &str {
        match self {
            Self::ContextOverflow(m)
            | Self::CyclicIriMapping(m)
            | Self::InvalidBaseDirection(m)
            | Self::InvalidBaseIri(m)
            | Self::InvalidContainerMapping(m)
            | Self::InvalidContextEntry(m)
            | Self::InvalidContextNullification(m)
            | Self::InvalidDefaultLanguage(m)
            | Self::InvalidImportValue(m)
            | Self::InvalidIriMapping(m)
            | Self::InvalidKeywordAlias(m)
            | Self::InvalidLanguageMapping(m)
            | Self::InvalidLocalContext(m)
            | Self::InvalidNestValue(m)
            | Self::InvalidPrefixValue(m)
            | Self::InvalidPropagateValue(m)
            | Self::InvalidRemoteContext(m)
            | Self::InvalidReverseProperty(m)
            | Self::InvalidScopedContext(m)
            | Self::InvalidTermDefinition(m)
            | Self::InvalidTypeMapping(m)
            | Self::InvalidVersionValue(m)
            | Self::InvalidVocabMapping(m)
            | Self::IriConfusedWithPrefix(m)
            | Self::KeywordRedefinition(m)
            | Self::LoadingDocumentFailed(m)
            | Self::LoadingRemoteContextFailed(m)
            | Self::ProcessingModeConflict(m)
            | Self::ProtectedTermRedefinition(m)
            | Self::CollidingKeywords(m)
            | Self::InvalidIdValue(m)
            | Self::InvalidIndexValue(m)
            | Self::InvalidLanguageTaggedString(m)
            | Self::InvalidLanguageTaggedValue(m)
            | Self::InvalidReverseValue(m)
            | Self::InvalidSetOrListObject(m)
            | Self::InvalidTypeValue(m)
            | Self::InvalidTypedValue(m)
            | Self::InvalidValueObject(m)
            | Self::InvalidValueObjectValue(m)
            | Self::ListOfLists(m)
            | Self::JsonParse(m)
            | Self::NormalizationLimit(m)
            | Self::WriterError(m)
            | Self::Unclassified(m) => m,
        }
    }
}

impl fmt::Display for JsonLdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code(), self.message())
    }
}

impl std::error::Error for JsonLdError {}

pub type Result<T> = std::result::Result<T, JsonLdError>;
