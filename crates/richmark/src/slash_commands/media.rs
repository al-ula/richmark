use crate::media_picker::{OpenImagePicker, OpenLinkPicker, fallback_image_alt};
use gpui_rich::gpui::{
    completion::{CompletionAccept, CompletionDetail},
    extension::EditCommandContext,
    slash::{SlashArgSpec, SlashCommandSpec, SlashPlacement},
};
use gpui_rich::model::{
    command::{Edit, ExtensionCommand, RichCommand},
    inline::{
        ImageAssetId, InlineContent, InlineObject, InlineVAlign, OBJECT_REPLACEMENT_UTF8_LEN,
    },
    selection::{Affinity, DocPos, DocumentSelection},
    style::{InlineStyle, LinkTarget},
    transaction::{Step, Transaction},
};
use std::rc::Rc;

const DEFAULT_IMAGE_WIDTH_PT: f32 = 320.0;
const DEFAULT_IMAGE_HEIGHT_PT: f32 = 200.0;

/// Typed edit command that inserts an inline image with a source URL or path and alt text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InsertImage {
    pub url: String,
    pub alt: String,
}

impl InsertImage {
    /// Creates an [`InsertImage`] command with `url` and `alt` text.
    pub fn new(url: impl Into<String>, alt: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            alt: alt.into(),
        }
    }
}

impl ExtensionCommand for InsertImage {
    const ID: &'static str = "richmark.insert_image";
    type Effect = Edit;
}

/// Typed edit command that inserts an inline hyperlink with a destination URL and label.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InsertLink {
    pub url: String,
    pub label: String,
}

impl InsertLink {
    /// Creates an [`InsertLink`] command with destination `url` and display `label`.
    pub fn new(url: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            label: label.into(),
        }
    }
}

impl ExtensionCommand for InsertLink {
    const ID: &'static str = "richmark.insert_link";
    type Effect = Edit;
}

pub(super) fn plan_insert_image(
    command: &InsertImage,
    context: &mut EditCommandContext<'_>,
) -> Option<Transaction> {
    let focus = active_text_focus(context)?;
    let block_id = focus.leaf_block_id()?;
    let asset_id = ImageAssetId::new(&command.url).ok()?;
    let mut content = InlineContent::empty();
    content.push_object(
        InlineObject::Image {
            asset_id,
            alt: command.alt.clone(),
            width_pt: DEFAULT_IMAGE_WIDTH_PT,
            height_pt: DEFAULT_IMAGE_HEIGHT_PT,
            valign: InlineVAlign::Baseline,
        },
        InlineStyle::default(),
    );
    let mut next_focus = focus.clone();
    next_focus.offset = focus.offset.saturating_add(OBJECT_REPLACEMENT_UTF8_LEN);
    let caret = DocumentSelection::caret(next_focus, Affinity::Downstream);
    Some(
        Transaction::new(vec![Step::InsertContent {
            block_id,
            offset: focus.offset,
            content,
        }])
        .with_selections(context.selection().cloned(), Some(caret)),
    )
}

pub(super) fn plan_insert_link(
    command: &InsertLink,
    context: &mut EditCommandContext<'_>,
) -> Option<Transaction> {
    let focus = active_text_focus(context)?;
    let block_id = focus.leaf_block_id()?;
    let label = if command.label.is_empty() {
        command.url.clone()
    } else {
        command.label.clone()
    };
    let mut style = InlineStyle::default();
    style.link = Some(LinkTarget {
        href: command.url.clone(),
        title: None,
    });
    let mut next_focus = focus.clone();
    next_focus.offset = focus.offset.saturating_add(label.len());
    let caret = DocumentSelection::caret(next_focus, Affinity::Downstream);
    Some(
        Transaction::new(vec![Step::InsertText {
            block_id,
            offset: focus.offset,
            text: label,
            style: Some(style),
        }])
        .with_selections(context.selection().cloned(), Some(caret)),
    )
}

fn active_text_focus(context: &EditCommandContext<'_>) -> Option<DocPos> {
    match context.selection()? {
        DocumentSelection::Text { focus, .. } => Some(focus.clone()),
        DocumentSelection::TableCells { .. } => None,
    }
}

pub(super) fn image_command() -> SlashCommandSpec {
    SlashCommandSpec::with_handler(
        "image",
        "Image",
        "Insert a Markdown image from a URL or path",
        Rc::new(|invocation| {
            let Some(url) = invocation
                .args
                .first()
                .map(|value| value.trim())
                .filter(|value| !value.is_empty())
            else {
                return Some(CompletionAccept::command(RichCommand::extension(
                    OpenImagePicker,
                )));
            };
            let alt = invocation
                .args
                .get(1..)
                .map(|rest| rest.join(" "))
                .map(|value| value.trim().to_owned())
                .filter(|value| !value.is_empty())
                .unwrap_or_else(|| fallback_image_alt(url));
            Some(CompletionAccept::command(RichCommand::extension(
                InsertImage::new(url, alt),
            )))
        }),
    )
    .with_aliases(["img", "picture", "photo"])
    .with_keywords([
        "image", "img", "picture", "photo", "media", "graphic", "figure",
    ])
    .with_badge("img")
    .with_category("Media")
    .with_placement(SlashPlacement::Inline)
    .with_args(vec![
        SlashArgSpec::optional_token("url").with_description("Image URL or relative path"),
        SlashArgSpec::optional_rest("alt").with_description("Optional alternative text"),
    ])
    .with_detail(
        CompletionDetail::new(
            "Image",
            "Opens the image picker, or type /image <url> [alt] to insert directly.",
        )
        .with_preview("![Diagram](https://example.com/diagram.png)"),
    )
}

pub(super) fn link_command() -> SlashCommandSpec {
    SlashCommandSpec::with_handler(
        "link",
        "Link",
        "Insert a hyperlink or document heading anchor",
        Rc::new(|invocation| {
            let Some(url) = invocation
                .args
                .first()
                .map(|value| value.trim())
                .filter(|value| !value.is_empty())
            else {
                return Some(CompletionAccept::command(RichCommand::extension(
                    OpenLinkPicker,
                )));
            };
            let label = invocation
                .args
                .get(1..)
                .map(|rest| rest.join(" "))
                .map(|value| value.trim().to_owned())
                .filter(|value| !value.is_empty())
                .unwrap_or_else(|| url.to_owned());
            Some(CompletionAccept::command(RichCommand::extension(
                InsertLink::new(url, label),
            )))
        }),
    )
    .with_aliases(["url", "href", "a"])
    .with_keywords([
        "link",
        "hyperlink",
        "url",
        "href",
        "anchor",
        "web",
        "reference",
    ])
    .with_badge("link")
    .with_category("Insert")
    .with_placement(SlashPlacement::Inline)
    .with_args(vec![
        SlashArgSpec::optional_token("url")
            .with_description("Destination URL or #heading anchor"),
        SlashArgSpec::optional_rest("text").with_description("Optional link text"),
    ])
    .with_detail(
        CompletionDetail::new(
            "Link",
            "Opens the link picker with heading anchors, or type /link <url> [text] to insert directly.",
        )
        .with_preview("[Rust](https://www.rust-lang.org)"),
    )
}
