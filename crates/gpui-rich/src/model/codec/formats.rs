use super::*;

impl CodecRegistry {
    /// Creates an empty codec registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a registry pre-populated with [`HtmlCodec`] and [`JsonCodec`].
    pub fn with_builtin_codecs() -> Self {
        let mut registry = Self::new();
        for registration in [
            registry.register(HtmlCodec::default()),
            registry.register(JsonCodec),
        ] {
            if let Err(error) = registration {
                debug_assert!(false, "built-in codec registration failed: {error}");
            }
        }
        registry
    }

    /// Registers `codec`, rejecting duplicate format identifiers (case-insensitive).
    pub fn register<C: DocumentCodec + 'static>(&mut self, codec: C) -> Result<(), CodecError> {
        let format_id = codec.format_id();
        if self
            .codecs
            .iter()
            .any(|existing| existing.format_id().eq_ignore_ascii_case(format_id))
        {
            return Err(CodecError::DuplicateFormatId {
                format_id: FormatId::new(format_id),
            });
        }
        self.codecs.push(Box::new(ErasedCodec(codec)));
        Ok(())
    }

    /// Looks up a registered codec by its [`FormatId`] (case-insensitive).
    pub fn get(&self, format_id: &FormatId) -> Result<&dyn DynamicDocumentCodec, CodecError> {
        self.codecs
            .iter()
            .find(|codec| codec.format_id().eq_ignore_ascii_case(format_id.as_str()))
            .map(Box::as_ref)
            .ok_or_else(|| CodecError::UnknownFormatId {
                format_id: format_id.clone(),
            })
    }

    /// Looks up a registered codec matching `mime_type` (case-insensitive), reporting ambiguity
    /// when multiple codecs claim the same MIME type.
    pub fn get_by_mime(
        &self,
        mime_type: &MimeType,
    ) -> Result<&dyn DynamicDocumentCodec, CodecError> {
        let matches: Vec<&dyn DynamicDocumentCodec> = self
            .codecs
            .iter()
            .filter(|codec| {
                codec
                    .mime_types()
                    .iter()
                    .any(|candidate| candidate.eq_ignore_ascii_case(mime_type.as_str()))
            })
            .map(Box::as_ref)
            .collect();
        match matches.as_slice() {
            [] => Err(CodecError::UnknownMimeType {
                mime_type: mime_type.clone(),
            }),
            [single] => Ok(*single),
            many => Err(CodecError::AmbiguousMimeType {
                mime_type: mime_type.clone(),
                candidates: many
                    .iter()
                    .map(|codec| FormatId::new(codec.format_id()))
                    .collect(),
            }),
        }
    }

    /// Looks up a registered codec matching `extension`, reporting ambiguity when multiple codecs
    /// claim the same suffix.
    pub fn get_by_extension(
        &self,
        extension: &FileExtension,
    ) -> Result<&dyn DynamicDocumentCodec, CodecError> {
        let trimmed = extension.as_str().trim_start_matches('.');
        let matches: Vec<&dyn DynamicDocumentCodec> = self
            .codecs
            .iter()
            .filter(|codec| {
                codec
                    .file_extensions()
                    .iter()
                    .any(|candidate| candidate.eq_ignore_ascii_case(trimmed))
            })
            .map(Box::as_ref)
            .collect();
        match matches.as_slice() {
            [] => Err(CodecError::UnknownFileExtension {
                extension: extension.clone(),
            }),
            [single] => Ok(*single),
            many => Err(CodecError::AmbiguousFileExtension {
                extension: extension.clone(),
                candidates: many
                    .iter()
                    .map(|codec| FormatId::new(codec.format_id()))
                    .collect(),
            }),
        }
    }

    /// Encodes `document` using the codec registered for `format_id`.
    pub fn encode_as(
        &self,
        format_id: &FormatId,
        document: &Document,
    ) -> Result<String, CodecError> {
        let codec = self.get(format_id)?;
        codec.encode_raw(document)
    }

    /// Decodes raw `input` using the codec registered for `format_id`.
    pub fn decode_as(&self, format_id: &FormatId, input: &str) -> Result<Document, CodecError> {
        let codec = self.get(format_id)?;
        codec.decode_raw(input)
    }

    /// Decodes raw `input` using the unique codec matching `mime_type`.
    pub fn decode_by_mime(
        &self,
        mime_type: &MimeType,
        input: &str,
    ) -> Result<Document, CodecError> {
        let codec = self.get_by_mime(mime_type)?;
        codec.decode_raw(input)
    }

    /// Decodes raw `input` using the unique codec matching `extension`.
    pub fn decode_by_extension(
        &self,
        extension: &FileExtension,
        input: &str,
    ) -> Result<Document, CodecError> {
        let codec = self.get_by_extension(extension)?;
        codec.decode_raw(input)
    }
}

/// Current schema version written by [`JsonCodec::encode`].
pub const JSON_SCHEMA_VERSION: u32 = 1;

#[derive(serde::Serialize)]
struct VersionedDocumentEnvelopeRef<'doc> {
    schema_version: u32,
    document: &'doc Document,
}

#[derive(serde::Deserialize)]
struct VersionedDocumentEnvelopeOwned {
    schema_version: u32,
    document: Document,
}

/// Built-in JSON [`DocumentCodec`] writing versioned envelopes (`schema_version`) and decoding
/// both versioned envelopes and raw [`Document`] JSON.
#[derive(Clone, Copy, Debug, Default)]
pub struct JsonCodec;

impl DocumentCodec for JsonCodec {
    type Format = JsonFormat;

    fn format_id(&self) -> &str {
        "json"
    }

    fn mime_types(&self) -> &[&str] {
        &["application/json"]
    }

    fn file_extensions(&self) -> &[&str] {
        &["json"]
    }

    fn encode(&self, document: &Document) -> Result<EncodedDocument<Self::Format>, CodecError> {
        let envelope = VersionedDocumentEnvelopeRef {
            schema_version: JSON_SCHEMA_VERSION,
            document,
        };
        let text = serde_json::to_string_pretty(&envelope)
            .map_err(|error| CodecError::serialize(self.format_id(), error.to_string()))?;
        Ok(EncodedDocument::from_raw(text))
    }

    fn decode(&self, input: &EncodedDocument<Self::Format>) -> Result<Document, CodecError> {
        let value: serde_json::Value = serde_json::from_str(input.as_str())
            .map_err(|error| CodecError::parse(self.format_id(), error.to_string()))?;
        if value
            .as_object()
            .is_some_and(|object| object.contains_key("schema_version"))
        {
            let envelope: VersionedDocumentEnvelopeOwned = serde_json::from_value(value)
                .map_err(|error| CodecError::parse(self.format_id(), error.to_string()))?;
            if envelope.schema_version == 0 || envelope.schema_version > JSON_SCHEMA_VERSION {
                return Err(CodecError::parse(
                    self.format_id(),
                    format!(
                        "unsupported JSON document schema_version {} (supported: 1..={JSON_SCHEMA_VERSION})",
                        envelope.schema_version
                    ),
                ));
            }
            Ok(envelope.document)
        } else {
            serde_json::from_value::<Document>(value)
                .map_err(|error| CodecError::parse(self.format_id(), error.to_string()))
        }
    }
}

/// Built-in HTML [`DocumentCodec`] built over normalized semantic HTML serialization and parsing.
#[derive(Clone, Copy, Debug, Default)]
pub struct HtmlCodec {
    /// When true, wraps encoded HTML in a minimal `<!DOCTYPE html><html><body>...</body></html>` envelope.
    pub full_document: bool,
}

impl HtmlCodec {
    pub const fn new(full_document: bool) -> Self {
        Self { full_document }
    }
}

impl DocumentCodec for HtmlCodec {
    type Format = HtmlFormat;

    fn format_id(&self) -> &str {
        "html"
    }

    fn mime_types(&self) -> &[&str] {
        &["text/html"]
    }

    fn file_extensions(&self) -> &[&str] {
        &["html", "htm"]
    }

    fn encode(&self, document: &Document) -> Result<EncodedDocument<Self::Format>, CodecError> {
        let body = ClipboardFragment::from_document(document).to_html();
        let text = if self.full_document {
            format!(
                "<!DOCTYPE html><html><head><meta charset=\"utf-8\"></head><body>{body}</body></html>"
            )
        } else {
            body
        };
        Ok(EncodedDocument::from_raw(text))
    }

    fn decode(&self, input: &EncodedDocument<Self::Format>) -> Result<Document, CodecError> {
        let fragment = ClipboardFragment::from_html(input.as_str());
        let mut document = Document::new();
        for node in fragment.to_block_nodes(&mut document) {
            document.push_block(node);
        }
        Ok(document)
    }
}
