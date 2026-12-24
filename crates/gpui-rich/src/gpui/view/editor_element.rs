use super::*;

/// Stylable GPUI wrapper around [`Entity<RichDocumentView>`] implementing [`Styled`],
/// [`Element`], [`IntoElement`], [`gpui_kit::base::Disableable`], and
/// [`gpui_kit::base::FocusableExt`].
///
/// Apply layout, border, corner radius, shadow, background, disabled state, and focus-ring styles
/// directly in GPUI `render()` trees without mutating [`RichDocumentView`].
pub struct RichEditor {
    pub(super) view: Entity<RichDocumentView>,
    pub(super) style: StyleRefinement,
    pub(super) focus_style: Option<StyleRefinement>,
    pub(super) disabled: bool,
    pub(super) focus_ring_enabled: bool,
}

impl RichEditor {
    /// Wraps `view` in a stylable GPUI element container.
    pub fn new(view: &Entity<RichDocumentView>) -> Self {
        Self {
            view: view.clone(),
            style: StyleRefinement::default(),
            focus_style: None,
            disabled: false,
            focus_ring_enabled: true,
        }
    }

    /// Configures a [`StyleRefinement`] applied while the wrapped editor has keyboard focus and
    /// is enabled.
    pub fn focus_style(mut self, builder: impl FnOnce(StyleRefinement) -> StyleRefinement) -> Self {
        self.focus_style = Some(builder(StyleRefinement::default()));
        self
    }

    /// Returns true when the editor wrapper is currently disabled.
    pub fn is_disabled(&self) -> bool {
        self.disabled
    }
}

impl gpui_kit::base::Disableable for RichEditor {
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl gpui_kit::base::FocusableExt for RichEditor {
    fn focus_ring(mut self, enabled: bool) -> Self {
        self.focus_ring_enabled = enabled;
        self
    }

    fn is_focus_ring_enabled(&self) -> bool {
        self.focus_ring_enabled
    }
}

impl Styled for RichEditor {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl Element for RichEditor {
    type RequestLayoutState = AnyElement;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let (is_focused, focus_ring_color) = {
            let view = self.view.read(cx);
            (
                view.focus_handle.is_focused(window),
                view.active_theme(cx).ui.focus_ring,
            )
        };
        let mut container = div().relative().size_full().overflow_hidden();
        container.style().refine(&self.style);
        if self.disabled {
            container = container.opacity(0.6).cursor_default();
        } else if is_focused && let Some(focus_refinement) = &self.focus_style {
            container.style().refine(focus_refinement);
        }
        let ring_radii = container.style().corner_radii.clone();
        let mut container = container.child(self.view.clone());
        if !self.disabled && is_focused && self.focus_ring_enabled {
            let mut ring = div()
                .absolute()
                .inset_0()
                .border_2()
                .border_color(focus_ring_color);
            ring.style().corner_radii = ring_radii;
            container = container.child(ring);
        }
        if self.disabled {
            container = container.child(
                div()
                    .absolute()
                    .inset_0()
                    .cursor_default()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                    .on_scroll(|_, _, cx| cx.stop_propagation())
                    .on_pinch(|_, _, cx| cx.stop_propagation()),
            );
        }
        let mut element = container.into_any_element();
        let layout_id = element.request_layout(window, cx);
        (layout_id, element)
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        element: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        element.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        element: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        element.paint(window, cx);
    }
}

#[cfg(not(feature = "gpui-fast"))]
impl IntoElement for RichEditor {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}
