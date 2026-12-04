use super::*;
use crate::model::block::Document;
use crate::model::inline::InlineContent;
use crate::model::style::RgbaColor;
use std::sync::atomic::{AtomicUsize, Ordering};

struct CountingBackend(AtomicUsize);

impl SyntaxHighlightBackend for CountingBackend {
    fn highlight(&self, language: &str, code: &str) -> Vec<SyntaxHighlightSpan> {
        self.0.fetch_add(1, Ordering::SeqCst);
        if language == "rust" && code.starts_with("fn") {
            vec![SyntaxHighlightSpan::new(0..2, "keyword")]
        } else {
            Vec::new()
        }
    }
}

#[test]
fn palette_falls_back_by_dot_prefix() {
    let mut palette = SyntaxPalette::default();
    let gray = RgbaColor::rgb(0x6e, 0x77, 0x81);
    palette.comment = Some(gray);
    assert_eq!(palette.color("comment.doc"), Some(gray));
    assert_eq!(palette.color("unknown.token"), None);
}

#[test]
fn provider_caches_by_block_version_and_emits_foreground() {
    let backend = Arc::new(CountingBackend(AtomicUsize::new(0)));
    let provider = SyntaxDecorationProvider::new(backend.clone(), SyntaxPalette::light());
    let mut document = Document::new();
    let block_id =
        document.add_code_block(Some("rust".to_owned()), InlineContent::plain("fn a() {}"));

    for _ in 0..2 {
        let block = document.find_block(block_id).expect("code block");
        let context = DecorationContext {
            document: &document,
            block,
            selection: None,
        };
        let mut writer = DecorationWriter::new(block);
        provider.collect_decorations(&context, &mut writer);
        let decorations = writer.finish();
        assert_eq!(decorations.inline.len(), 1);
        assert_eq!(
            decorations.inline[0].foreground,
            SyntaxPalette::light().keyword
        );
    }
    assert_eq!(backend.0.load(Ordering::SeqCst), 1);

    document
        .find_block_mut(block_id)
        .expect("code block")
        .bump_version();
    let block = document.find_block(block_id).expect("code block");
    let context = DecorationContext {
        document: &document,
        block,
        selection: None,
    };
    let mut writer = DecorationWriter::new(block);
    provider.collect_decorations(&context, &mut writer);
    assert_eq!(backend.0.load(Ordering::SeqCst), 2);
}

#[test]
fn source_line_highlighting_caches_by_revision_and_slices_to_line_offsets() {
    struct MultiLineBackend(AtomicUsize);
    impl SyntaxHighlightBackend for MultiLineBackend {
        fn highlight(&self, _language: &str, text: &str) -> Vec<SyntaxHighlightSpan> {
            self.0.fetch_add(1, Ordering::SeqCst);
            vec![SyntaxHighlightSpan::new(0..text.len(), "comment")]
        }
    }

    let backend = MultiLineBackend(AtomicUsize::new(0));
    let mut cache = SourceSyntaxCache::new();
    let palette = SyntaxPalette::light();
    let buffer = SourceBuffer::new("first\nsecond".to_owned());

    let mut document = Document::new();
    let line_1 = document.add_paragraph(InlineContent::plain("first"), Default::default());
    let line_2 = document.add_paragraph(InlineContent::plain("second"), Default::default());

    let block_1 = document.find_block(line_1).expect("line 1");
    let mut writer_1 = DecorationWriter::new(block_1);
    cache.emit_line_decorations(
        &buffer,
        "markdown",
        buffer.lines()[0].clone(),
        &backend,
        &palette,
        &mut writer_1,
    );
    let dec_1 = writer_1.finish();
    assert_eq!(dec_1.inline.len(), 1);
    assert_eq!(dec_1.inline[0].range(), 0..5);

    let block_2 = document.find_block(line_2).expect("line 2");
    let mut writer_2 = DecorationWriter::new(block_2);
    cache.emit_line_decorations(
        &buffer,
        "markdown",
        buffer.lines()[1].clone(),
        &backend,
        &palette,
        &mut writer_2,
    );
    let dec_2 = writer_2.finish();
    assert_eq!(dec_2.inline.len(), 1);
    assert_eq!(dec_2.inline[0].range(), 0..6);
    assert_eq!(backend.0.load(Ordering::SeqCst), 1);
}
