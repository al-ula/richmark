//! Pluggable [`DocumentCodec`] abstraction with format-typed direct calls, dynamic
//! [`CodecRegistry`] dispatch, and built-in HTML and JSON codecs.
//!
//! Direct Rust codec calls tie [`EncodedDocument<Format>`] to a codec's associated
//! [`DocumentCodec::Format`], so mixing encoded formats fails at compile time:
//! ```compile_fail
//! use gpui_rich::prelude::*;
//!
//! let doc = Document::new();
//! let encoded = JsonCodec.encode(&doc).unwrap();
//! let _ = HtmlCodec::default().decode(&encoded);
//! ```

use crate::model::block::Document;
use crate::model::clipboard::ClipboardFragment;
use std::fmt;
use std::marker::PhantomData;

/// Format marker for [`JsonCodec`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct JsonFormat;

/// Format marker for [`HtmlCodec`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct HtmlFormat;

/// Encoded document text tagged with its concrete codec `Format` marker.
///
/// Direct calls to [`DocumentCodec::encode`] return `EncodedDocument<Self::Format>`, preventing
/// callers from passing one codec's output to another codec's [`DocumentCodec::decode`].
/// Constructing an [`EncodedDocument`] from untrusted input via [`Self::from_raw`] is explicit
/// and still validated by [`DocumentCodec::decode`].
pub struct EncodedDocument<Format> {
    text: String,
    _format: PhantomData<fn() -> Format>,
}

impl<Format> EncodedDocument<Format> {
    /// Tags raw untrusted text as a candidate for `Format`. Validation happens in [`DocumentCodec::decode`].
    pub fn from_raw(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            _format: PhantomData,
        }
    }

    /// Borrows the encoded string content.
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// Unwraps the inner encoded string.
    pub fn into_string(self) -> String {
        self.text
    }
}

impl<Format> Clone for EncodedDocument<Format> {
    fn clone(&self) -> Self {
        Self {
            text: self.text.clone(),
            _format: PhantomData,
        }
    }
}

impl<Format> fmt::Debug for EncodedDocument<Format> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("EncodedDocument")
            .field("text", &self.text)
            .finish()
    }
}

impl<Format> PartialEq for EncodedDocument<Format> {
    fn eq(&self, other: &Self) -> bool {
        self.text == other.text
    }
}

impl<Format> Eq for EncodedDocument<Format> {}

/// Stable codec format identifier such as `"markdown"`, `"html"`, or `"json"`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FormatId(String);

impl FormatId {
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<&str> for FormatId {
    fn from(value: &str) -> Self {
        Self(value.to_owned())
    }
}

impl From<String> for FormatId {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl fmt::Display for FormatId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// MIME media type lookup key such as `"text/markdown"` or `"text/html"`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct MimeType(String);

impl MimeType {
    pub fn new(mime: impl Into<String>) -> Self {
        Self(mime.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<&str> for MimeType {
    fn from(value: &str) -> Self {
        Self(value.to_owned())
    }
}

impl From<String> for MimeType {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl fmt::Display for MimeType {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// File suffix lookup key such as `"md"` or `"html"` (leading dots are normalized away).
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FileExtension(String);

impl FileExtension {
    pub fn new(extension: impl Into<String>) -> Self {
        let raw = extension.into();
        let trimmed = raw.trim_start_matches('.').to_owned();
        Self(trimmed)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<&str> for FileExtension {
    fn from(value: &str) -> Self {
        Self::new(value)
    }
}

impl From<String> for FileExtension {
    fn from(value: String) -> Self {
        Self::new(value)
    }
}

impl fmt::Display for FileExtension {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// Structured error returned by [`DocumentCodec`] and [`CodecRegistry`] operations.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CodecError {
    /// Attempted to register a codec with a `format_id` already present in the registry.
    DuplicateFormatId { format_id: FormatId },
    /// No codec was registered for `format_id`.
    UnknownFormatId { format_id: FormatId },
    /// No codec claimed `mime_type`.
    UnknownMimeType { mime_type: MimeType },
    /// No codec claimed `extension`.
    UnknownFileExtension { extension: FileExtension },
    /// Multiple registered codecs claimed `mime_type`; select explicitly by [`FormatId`].
    AmbiguousMimeType {
        mime_type: MimeType,
        candidates: Vec<FormatId>,
    },
    /// Multiple registered codecs claimed `extension`; select explicitly by [`FormatId`].
    AmbiguousFileExtension {
        extension: FileExtension,
        candidates: Vec<FormatId>,
    },
    /// Input could not be parsed by the codec.
    Parse {
        format_id: FormatId,
        message: String,
    },
    /// Document could not be serialized by the codec.
    Serialize {
        format_id: FormatId,
        message: String,
    },
}

impl CodecError {
    /// Constructs a parse error for `format_id`.
    pub fn parse(format_id: impl Into<FormatId>, message: impl Into<String>) -> Self {
        Self::Parse {
            format_id: format_id.into(),
            message: message.into(),
        }
    }

    /// Constructs a serialization error for `format_id`.
    pub fn serialize(format_id: impl Into<FormatId>, message: impl Into<String>) -> Self {
        Self::Serialize {
            format_id: format_id.into(),
            message: message.into(),
        }
    }
}

impl fmt::Display for CodecError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicateFormatId { format_id } => {
                write!(
                    formatter,
                    "duplicate document codec format ID '{format_id}'"
                )
            }
            Self::UnknownFormatId { format_id } => {
                write!(formatter, "unknown document codec format ID '{format_id}'")
            }
            Self::UnknownMimeType { mime_type } => {
                write!(
                    formatter,
                    "no document codec registered for MIME type '{mime_type}'"
                )
            }
            Self::UnknownFileExtension { extension } => {
                write!(
                    formatter,
                    "no document codec registered for file extension '{extension}'"
                )
            }
            Self::AmbiguousMimeType {
                mime_type,
                candidates,
            } => write!(
                formatter,
                "ambiguous MIME type '{mime_type}' matched multiple codecs: {}",
                candidates
                    .iter()
                    .map(FormatId::as_str)
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Self::AmbiguousFileExtension {
                extension,
                candidates,
            } => write!(
                formatter,
                "ambiguous file extension '{extension}' matched multiple codecs: {}",
                candidates
                    .iter()
                    .map(FormatId::as_str)
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Self::Parse { format_id, message } => {
                write!(
                    formatter,
                    "codec '{format_id}' failed to parse input: {message}"
                )
            }
            Self::Serialize { format_id, message } => {
                write!(
                    formatter,
                    "codec '{format_id}' failed to serialize document: {message}"
                )
            }
        }
    }
}

impl std::error::Error for CodecError {}

/// Pluggable document serializer and deserializer bound to an associated [`Self::Format`] marker.
pub trait DocumentCodec {
    /// Marker type distinguishing this codec's [`EncodedDocument`] from other formats at compile time.
    type Format: 'static;

    /// Stable short identifier such as `"markdown"`, `"html"`, or `"json"`.
    fn format_id(&self) -> &str;

    /// Supported MIME types such as `["text/markdown"]`.
    fn mime_types(&self) -> &[&str];

    /// Supported file extensions (without leading dot) such as `["md", "markdown"]`.
    fn file_extensions(&self) -> &[&str];

    /// Serializes `document` into a format-tagged [`EncodedDocument`].
    fn encode(&self, document: &Document) -> Result<EncodedDocument<Self::Format>, CodecError>;

    /// Parses a format-tagged [`EncodedDocument`] into a fresh [`Document`].
    fn decode(&self, input: &EncodedDocument<Self::Format>) -> Result<Document, CodecError>;

    /// Explicit fallible decode from untrusted raw text (for example from disk or network).
    fn decode_raw(&self, input: &str) -> Result<Document, CodecError> {
        let candidate = EncodedDocument::<Self::Format>::from_raw(input);
        self.decode(&candidate)
    }
}

/// Format-erased dynamic codec interface exposed only inside [`CodecRegistry`] lookup.
pub trait DynamicDocumentCodec {
    /// Stable short identifier such as `"markdown"`, `"html"`, or `"json"`.
    fn format_id(&self) -> &str;

    /// Supported MIME types such as `["text/markdown"]`.
    fn mime_types(&self) -> &[&str];

    /// Supported file extensions (without leading dot) such as `["md", "markdown"]`.
    fn file_extensions(&self) -> &[&str];

    /// Serializes `document` into raw text.
    fn encode_raw(&self, document: &Document) -> Result<String, CodecError>;

    /// Parses untrusted raw text into a fresh [`Document`].
    fn decode_raw(&self, input: &str) -> Result<Document, CodecError>;
}

struct ErasedCodec<C>(C);

impl<C: DocumentCodec> DynamicDocumentCodec for ErasedCodec<C> {
    fn format_id(&self) -> &str {
        self.0.format_id()
    }

    fn mime_types(&self) -> &[&str] {
        self.0.mime_types()
    }

    fn file_extensions(&self) -> &[&str] {
        self.0.file_extensions()
    }

    fn encode_raw(&self, document: &Document) -> Result<String, CodecError> {
        self.0.encode(document).map(EncodedDocument::into_string)
    }

    fn decode_raw(&self, input: &str) -> Result<Document, CodecError> {
        self.0.decode_raw(input)
    }
}

/// Registry of pluggable [`DocumentCodec`] implementations indexed by [`FormatId`], [`MimeType`],
/// or [`FileExtension`].
#[derive(Default)]
pub struct CodecRegistry {
    codecs: Vec<Box<dyn DynamicDocumentCodec>>,
}

mod formats;
pub use formats::{HtmlCodec, JSON_SCHEMA_VERSION, JsonCodec};
