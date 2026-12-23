//! Caret-anchored link and image picker extensions for [`RichDocumentView`].
//!
//! Opens interactive popovers when `/link` or `/image` is invoked without arguments, while
//! keeping `/link <url> [text]` and `/image <url> [alt]` as single-step direct insertions.

mod autocomplete;
mod chrome;
mod image_view;
mod link_view;

use self::image_view::ImagePickerView;
use self::link_view::LinkPickerView;
use crate::book::BookIndexHandle;
use crate::document_tab::{extract_outline_headings, heading_slug};
use crate::markdown::codec::{
    decode_wikilink_href, decode_wikilink_image_asset_id, encode_wikilink_href,
    encode_wikilink_image_asset_id,
};
use crate::slash_commands::{InsertImage, InsertLink};
use crate::storage::DocumentLocation;
use gpui_kit::{AppContext as _, Context, Entity, Focusable as _, IntoElement as _};
use gpui_rich::gpui::{
    extension::{ExtensionPlugin, ExtensionRegistrationError, ReadCommandOutcome},
    overlay::{
        OverlayAnchor, OverlayDismissPolicy, OverlayId, OverlayKeyAction, OverlayKeyResult,
        OverlayPlacement, OverlaySpec, OverlayZLayer,
    },
    view::{ImageEditRequest, LinkEditRequest, RichDocumentEvent, RichDocumentView},
};
use gpui_rich::model::command::{CommandOutcome, ExtensionCommand, ReadOnly, RichCommand};
use gpui_rich::model::inline::ImageAssetId;
use gpui_rich::model::style::LinkTarget;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// Overlay identifier for Richmark's caret-anchored link picker.
pub const LINK_PICKER_OVERLAY_ID: &str = "richmark.link_picker";
/// Overlay identifier for Richmark's caret-anchored image picker.
pub const IMAGE_PICKER_OVERLAY_ID: &str = "richmark.image_picker";

/// Read-only [`ExtensionCommand`] that opens the caret-anchored link picker.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OpenLinkPicker;

impl ExtensionCommand for OpenLinkPicker {
    const ID: &'static str = "richmark.link.open_picker";
    type Effect = ReadOnly;
}

/// Read-only [`ExtensionCommand`] that opens the caret-anchored image picker.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OpenImagePicker;

impl ExtensionCommand for OpenImagePicker {
    const ID: &'static str = "richmark.image.open_picker";
    type Effect = ReadOnly;
}

/// Heading anchor candidate shown in the link picker for internal `#heading` links.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeadingAnchorCandidate {
    pub level: u8,
    pub title: String,
    pub slug: String,
}

/// Collects in-document heading anchor candidates from `markdown`.
pub fn collect_heading_anchors(markdown: &str) -> Vec<HeadingAnchorCandidate> {
    extract_outline_headings(markdown)
        .into_iter()
        .filter_map(|heading| {
            let slug = heading_slug(heading.text.as_ref());
            if slug.is_empty() {
                return None;
            }
            Some(HeadingAnchorCandidate {
                level: heading.level,
                title: heading.text.to_string(),
                slug,
            })
        })
        .collect()
}

/// Derives a fallback alt-text label from an image URL or relative file path.
pub fn fallback_image_alt(source: &str) -> String {
    let without_fragment = source.split(['?', '#']).next().unwrap_or(source).trim();
    let filename = without_fragment
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .trim();
    let stem = filename
        .rsplit_once('.')
        .map(|(base, _)| base)
        .unwrap_or(filename)
        .trim();
    if stem.is_empty() {
        "image".to_owned()
    } else {
        stem.replace(['-', '_'], " ")
    }
}

/// [`ExtensionPlugin`] installing [`OpenLinkPicker`], [`OpenImagePicker`], and their popovers.
#[derive(Clone, Debug, Default)]
pub struct MediaPickerExtension {
    document_location: Rc<RefCell<Option<DocumentLocation>>>,
    book_index: BookIndexHandle,
}

impl MediaPickerExtension {
    /// Creates a [`MediaPickerExtension`] without a document directory hint.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a [`MediaPickerExtension`] bound to a live document location handle for local path
    /// autocomplete and relative browse formatting.
    pub fn with_document_location(
        document_location: Rc<RefCell<Option<DocumentLocation>>>,
    ) -> Self {
        Self {
            document_location,
            book_index: BookIndexHandle::new(),
        }
    }

    /// Creates a [`MediaPickerExtension`] bound to both a live document location and the shared
    /// [`BookIndexHandle`] for wikilink editing autocomplete.
    pub fn with_context(
        document_location: Rc<RefCell<Option<DocumentLocation>>>,
        book_index: BookIndexHandle,
    ) -> Self {
        Self {
            document_location,
            book_index,
        }
    }
}

pub(crate) fn open_link_picker_for_edit(
    document_view: &mut RichDocumentView,
    request: &LinkEditRequest,
    document_location: &Rc<RefCell<Option<DocumentLocation>>>,
    book_index: &BookIndexHandle,
    document_context: &mut Context<RichDocumentView>,
) {
    let base_dir = base_dir_for_document(document_location);
    let headings = document_view
        .source_buffer()
        .map(|buffer| collect_heading_anchors(buffer.text()))
        .unwrap_or_default();
    document_view.set_overlay(
        build_link_picker_overlay_spec(
            headings,
            base_dir,
            book_index.clone(),
            Rc::clone(document_location),
            Some(request.clone()),
        ),
        document_context,
    );
}

fn base_dir_for_document(document_location: &RefCell<Option<DocumentLocation>>) -> Option<PathBuf> {
    document_location
        .borrow()
        .as_ref()
        .and_then(DocumentLocation::native_path)
        .and_then(|path| {
            path.parent()
                .filter(|dir| !dir.as_os_str().is_empty())
                .map(Path::to_path_buf)
        })
}

impl ExtensionPlugin for MediaPickerExtension {
    fn install(
        self,
        view: &mut RichDocumentView,
        view_context: &mut Context<RichDocumentView>,
    ) -> Result<(), ExtensionRegistrationError> {
        view.register_read_command::<OpenLinkPicker>(|_command, _context| {
            ReadCommandOutcome::Executed
        })?;
        view.register_read_command::<OpenImagePicker>(|_command, _context| {
            ReadCommandOutcome::Executed
        })?;

        let document_location = self.document_location;
        let book_index = self.book_index;
        let link_doc_location = Rc::clone(&document_location);
        let link_book_index = book_index.clone();
        view.set_link_edit_handler(Some(Rc::new(
            move |request, document_view, document_context| {
                open_link_picker_for_edit(
                    document_view,
                    request,
                    &link_doc_location,
                    &link_book_index,
                    document_context,
                );
            },
        )));
        let image_doc_location = Rc::clone(&document_location);
        view.set_image_edit_handler(Some(Rc::new(
            move |request, document_view, document_context| {
                let base_dir = base_dir_for_document(&image_doc_location);
                document_view.set_overlay(
                    build_image_picker_overlay_spec(base_dir, Some(request.clone())),
                    document_context,
                );
            },
        )));
        let sub_book_index = book_index;
        view_context
            .subscribe_self(move |document_view, event, document_context| {
                if let RichDocumentEvent::CommandExecuted {
                    command_id,
                    outcome,
                    ..
                } = event
                    && *outcome == CommandOutcome::Executed
                    && document_view.policy().editing.enabled
                {
                    let base_dir = base_dir_for_document(&document_location);
                    if *command_id == OpenLinkPicker::ID {
                        let headings = document_view
                            .source_buffer()
                            .map(|buffer| collect_heading_anchors(buffer.text()))
                            .unwrap_or_default();
                        document_view.set_overlay(
                            build_link_picker_overlay_spec(
                                headings,
                                base_dir,
                                sub_book_index.clone(),
                                Rc::clone(&document_location),
                                None,
                            ),
                            document_context,
                        );
                    } else if *command_id == OpenImagePicker::ID {
                        document_view.set_overlay(
                            build_image_picker_overlay_spec(base_dir, None),
                            document_context,
                        );
                    }
                }
            })
            .detach();

        Ok(())
    }
}

pub(super) fn commit_link(
    document_view: &mut RichDocumentView,
    url: &str,
    label: &str,
    edit_target: Option<&LinkEditRequest>,
    document_context: &mut Context<RichDocumentView>,
) {
    document_view.remove_overlay(&OverlayId::new(LINK_PICKER_OVERLAY_ID), document_context);
    let url = url.trim();
    if url.is_empty() {
        return;
    }
    let is_wikilink = edit_target
        .and_then(|target| decode_wikilink_href(&target.target.href))
        .is_some();
    let label = label.trim();
    let effective_label = if label.is_empty() { url } else { label };
    if let Some(target) = edit_target {
        let href = if is_wikilink {
            encode_wikilink_href(url)
        } else {
            url.to_owned()
        };
        document_view.dispatch_command(
            RichCommand::UpdateLinkRange {
                block_id: target.block_id,
                range: target.range.clone(),
                text: Some(effective_label.to_owned()),
                target: Some(LinkTarget {
                    href,
                    title: target.target.title.clone(),
                }),
            },
            document_context,
        );
    } else {
        document_view.dispatch_command(
            RichCommand::extension(InsertLink::new(url, effective_label)),
            document_context,
        );
    }
}

pub(super) fn commit_image(
    document_view: &mut RichDocumentView,
    url: &str,
    alt: &str,
    edit_target: Option<&ImageEditRequest>,
    document_context: &mut Context<RichDocumentView>,
) {
    document_view.remove_overlay(&OverlayId::new(IMAGE_PICKER_OVERLAY_ID), document_context);
    let url = url.trim();
    if url.is_empty() {
        return;
    }
    let is_wikilink_image = edit_target
        .and_then(|target| decode_wikilink_image_asset_id(&target.source))
        .is_some();
    let alt = alt.trim();
    let effective_alt = if alt.is_empty() && !is_wikilink_image {
        fallback_image_alt(url)
    } else {
        alt.to_owned()
    };
    if let Some(target) = edit_target {
        let encoded_source = if is_wikilink_image {
            encode_wikilink_image_asset_id(url)
        } else {
            url.to_owned()
        };
        if let Ok(asset_id) = ImageAssetId::new(&encoded_source) {
            document_view.dispatch_command(
                RichCommand::UpdateInlineImage {
                    block_id: target.block_id,
                    object_id: target.object_id,
                    asset_id,
                    alt: effective_alt,
                },
                document_context,
            );
        }
    } else {
        document_view.dispatch_command(
            RichCommand::extension(InsertImage::new(url, effective_alt)),
            document_context,
        );
    }
}

fn picker_dismiss_policy() -> OverlayDismissPolicy {
    // Focusing an input inside the picker blurs `RichDocumentView`, so keep the overlay open on
    // document blur and rely on outside click, selection change, document edit, and Escape.
    let mut policy = OverlayDismissPolicy::popover();
    policy.on_blur = false;
    policy
}

fn build_link_picker_overlay_spec(
    headings: Vec<HeadingAnchorCandidate>,
    base_dir: Option<PathBuf>,
    book_index: BookIndexHandle,
    document_location: Rc<RefCell<Option<DocumentLocation>>>,
    edit_target: Option<LinkEditRequest>,
) -> OverlaySpec {
    let picker_entity: Rc<RefCell<Option<Entity<LinkPickerView>>>> = Rc::new(RefCell::new(None));
    let render_entity = Rc::clone(&picker_entity);
    let key_entity = Rc::clone(&picker_entity);
    let anchor = edit_target
        .as_ref()
        .map(|target| OverlayAnchor::TextRange {
            block_id: target.block_id,
            range: target.range.clone(),
        })
        .unwrap_or(OverlayAnchor::Caret);

    OverlaySpec::new(
        OverlayId::new(LINK_PICKER_OVERLAY_ID),
        anchor,
        move |overlay_context, window, application| {
            let mut slot = render_entity.borrow_mut();
            let entity = slot
                .get_or_insert_with(|| {
                    let view_entity = overlay_context.view.clone();
                    let candidates = headings.clone();
                    let dir = base_dir.clone();
                    let book = book_index.clone();
                    let doc_location = Rc::clone(&document_location);
                    let edit = edit_target.clone();
                    application.new(|cx| {
                        LinkPickerView::new(
                            view_entity,
                            candidates,
                            dir,
                            book,
                            doc_location,
                            edit,
                            window,
                            cx,
                        )
                    })
                })
                .clone();
            entity.into_any_element()
        },
    )
    .with_placement(OverlayPlacement::below_start())
    .with_z_layer(OverlayZLayer::Menu)
    .with_dismiss_policy(picker_dismiss_policy())
    .with_key_handler(
        move |action, document_view, window, document_context| match action {
            OverlayKeyAction::Escape => {
                document_view
                    .remove_overlay(&OverlayId::new(LINK_PICKER_OVERLAY_ID), document_context);
                OverlayKeyResult::Handled
            }
            OverlayKeyAction::Up => {
                if let Some(entity) = key_entity.borrow().as_ref() {
                    entity.update(document_context, |picker, cx| {
                        picker.move_selection(-1, window, cx)
                    });
                }
                OverlayKeyResult::Handled
            }
            OverlayKeyAction::Down => {
                if let Some(entity) = key_entity.borrow().as_ref() {
                    entity.update(document_context, |picker, cx| {
                        picker.move_selection(1, window, cx)
                    });
                }
                OverlayKeyResult::Handled
            }
            OverlayKeyAction::Enter => {
                // Focused inputs already emit PressEnter. When the editor owns the
                // key, release its entity before the picker submits back to it.
                if document_view
                    .focus_handle(document_context)
                    .is_focused(window)
                    && let Some(picker) = key_entity.borrow().as_ref().map(Entity::downgrade)
                {
                    window.defer(document_context, move |window, application| {
                        if let Some(picker) = picker.upgrade() {
                            picker
                                .update(application, |picker, cx| picker.handle_enter(window, cx));
                        }
                    });
                }
                OverlayKeyResult::Handled
            }
            _ => OverlayKeyResult::PassThrough,
        },
    )
}

fn build_image_picker_overlay_spec(
    base_dir: Option<PathBuf>,
    edit_target: Option<ImageEditRequest>,
) -> OverlaySpec {
    let picker_entity: Rc<RefCell<Option<Entity<ImagePickerView>>>> = Rc::new(RefCell::new(None));
    let render_entity = Rc::clone(&picker_entity);
    let key_entity = Rc::clone(&picker_entity);
    let anchor = edit_target
        .as_ref()
        .map(|target| OverlayAnchor::InlineObject {
            block_id: target.block_id,
            object_id: target.object_id,
        })
        .unwrap_or(OverlayAnchor::Caret);

    OverlaySpec::new(
        OverlayId::new(IMAGE_PICKER_OVERLAY_ID),
        anchor,
        move |overlay_context, window, application| {
            let mut slot = render_entity.borrow_mut();
            let entity = slot
                .get_or_insert_with(|| {
                    let view_entity = overlay_context.view.clone();
                    let dir = base_dir.clone();
                    let edit = edit_target.clone();
                    application.new(|cx| ImagePickerView::new(view_entity, dir, edit, window, cx))
                })
                .clone();
            entity.into_any_element()
        },
    )
    .with_placement(OverlayPlacement::below_start())
    .with_z_layer(OverlayZLayer::Menu)
    .with_dismiss_policy(picker_dismiss_policy())
    .with_key_handler(
        move |action, document_view, window, document_context| match action {
            OverlayKeyAction::Escape => {
                document_view
                    .remove_overlay(&OverlayId::new(IMAGE_PICKER_OVERLAY_ID), document_context);
                OverlayKeyResult::Handled
            }
            OverlayKeyAction::Up => {
                if let Some(entity) = key_entity.borrow().as_ref() {
                    entity.update(document_context, |picker, cx| {
                        picker.move_selection(-1, window, cx)
                    });
                }
                OverlayKeyResult::Handled
            }
            OverlayKeyAction::Down => {
                if let Some(entity) = key_entity.borrow().as_ref() {
                    entity.update(document_context, |picker, cx| {
                        picker.move_selection(1, window, cx)
                    });
                }
                OverlayKeyResult::Handled
            }
            OverlayKeyAction::Enter => {
                if document_view
                    .focus_handle(document_context)
                    .is_focused(window)
                    && let Some(picker) = key_entity.borrow().as_ref().map(Entity::downgrade)
                {
                    window.defer(document_context, move |window, application| {
                        if let Some(picker) = picker.upgrade() {
                            picker
                                .update(application, |picker, cx| picker.handle_enter(window, cx));
                        }
                    });
                }
                OverlayKeyResult::Handled
            }
            _ => OverlayKeyResult::PassThrough,
        },
    )
}
