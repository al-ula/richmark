//! Built-in pure-Rust Mermaid compiler backed by `merman` (gated on `feature = "mermaid"`).

use crate::model::extensions::mermaid::{
    MermaidBackend, MermaidRenderError, MermaidSvg, MermaidThemePalette,
};
use fontdb::{Database, Family, ID, Query, Stretch, Style, Weight};
use merman::svg::{
    DeterministicTextMeasurer, DiagramThemeCompiler, DiagramThemeSpec, FontStack,
    MeasurementProfileId, MermaidThemeCompatibility, SvgEnvironment, SvgPipeline,
    TextMeasurementPolicy, TextMeasurementProfile, TextMeasurementProfileIdentity,
    TextMeasurer as _, TextStyle, ThemeTextStyle, TypographySpec,
};
use merman::{
    MermaidConfig, MermaidThemeId, OperationControl, RenderOutput, RenderRequest, Renderer,
    SemanticParser, SvgRequest,
};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, RwLock};
use ttf_parser::{Face, Tag};

// Used when no system font face is available (for example on wasm32 or missing glyphs).
const FALLBACK_HEURISTIC_WIDTH_SCALE: f64 = 1.25;
// Small scale margin for subpixel hinting differences between ttf-parser advances and resvg.
const REAL_FONT_WIDTH_MARGIN: f64 = 1.02;
// Horizontal breathing room added to every visible label so resvg's overflow:hidden foreignObject
// fallback never clips outer characters.
const LABEL_HORIZONTAL_PADDING_PX: f64 = 8.0;
// Classic Mermaid node wrapping width (px). Merman's built-in schema defaults to 120px with a
// 120px minimum node width, which wraps multi-word node labels into tall, narrow columns.
const DEFAULT_NODE_WRAPPING_WIDTH_PX: f64 = 200.0;
const DEFAULT_MIN_NODE_WIDTH_PX: f64 = 0.0;

// Ordered list of proportional Latin sans-serif fonts to prefer over fontdb's generic sans-serif
// alias, which on Linux can resolve to a non-Latin fontconfig alias (causing usvg to fall back to
// an arbitrary monospace face).
const PREFERRED_SANS_FAMILIES: &[&str] = &[
    "IBM Plex Sans",
    "Inter",
    "Noto Sans",
    "Liberation Sans",
    "DejaVu Sans",
    "Adwaita Sans",
    "Cantarell",
    "Open Sans",
    "Lato",
    "Roboto",
    "Segoe UI",
    "Helvetica Neue",
    "Arial",
    "Helvetica",
];

type CachedFontFace = Arc<(Vec<u8>, u32)>;
type ResolvedFaceKey = (Option<String>, u16, u8);

struct SystemFontMeasurer {
    database: Database,
    face_cache: RwLock<HashMap<ID, CachedFontFace>>,
    latin_glyphs_cache: RwLock<HashMap<ID, bool>>,
    resolved_face_cache: RwLock<HashMap<ResolvedFaceKey, Option<ID>>>,
    preferred_sans_family: Option<String>,
}

impl SystemFontMeasurer {
    fn new() -> Self {
        let mut database = Database::new();
        #[cfg(not(target_family = "wasm"))]
        database.load_system_fonts();
        let mut measurer = Self {
            database,
            face_cache: RwLock::new(HashMap::new()),
            latin_glyphs_cache: RwLock::new(HashMap::new()),
            resolved_face_cache: RwLock::new(HashMap::new()),
            preferred_sans_family: None,
        };
        measurer.preferred_sans_family = measurer.find_preferred_latin_sans_family();
        measurer
    }

    fn face_has_latin_glyphs(&self, id: ID) -> bool {
        if let Ok(cache) = self.latin_glyphs_cache.read()
            && let Some(&cached) = cache.get(&id)
        {
            return cached;
        }
        let has_latin = self
            .load_face_data(id)
            .and_then(|face_data| {
                let face = Face::parse(&face_data.0, face_data.1).ok()?;
                Some(
                    face.glyph_index('A').is_some()
                        && face.glyph_index('a').is_some()
                        && face.glyph_index('e').is_some(),
                )
            })
            .unwrap_or(false);
        if let Ok(mut cache) = self.latin_glyphs_cache.write() {
            cache.insert(id, has_latin);
        }
        has_latin
    }

    fn find_preferred_latin_sans_family(&self) -> Option<String> {
        for &family_name in PREFERRED_SANS_FAMILIES {
            let query = Query {
                families: &[Family::Name(family_name)],
                weight: Weight::NORMAL,
                stretch: Stretch::Normal,
                style: Style::Normal,
            };
            if let Some(id) = self.database.query(&query)
                && self.database.face(id).is_some_and(|info| !info.monospaced)
                && self.face_has_latin_glyphs(id)
            {
                return Some(family_name.to_owned());
            }
        }
        for info in self.database.faces() {
            if info.monospaced || info.style != Style::Normal {
                continue;
            }
            if let Some((name, _)) = info.families.first()
                && self.face_has_latin_glyphs(info.id)
            {
                return Some(name.clone());
            }
        }
        None
    }

    fn diagram_font_stack(&self) -> Option<FontStack> {
        let mut stack: Vec<String> = Vec::with_capacity(6);
        if let Some(primary) = &self.preferred_sans_family {
            stack.push(primary.clone());
        }
        for fallback in [
            "IBM Plex Sans",
            "Noto Sans",
            "Liberation Sans",
            "DejaVu Sans",
            "sans-serif",
        ] {
            if !stack
                .iter()
                .any(|existing| existing.eq_ignore_ascii_case(fallback))
            {
                stack.push(fallback.to_owned());
            }
        }
        FontStack::new(stack).ok()
    }

    fn resolve_face_id(
        &self,
        font_family: Option<&str>,
        weight: Weight,
        font_style: Style,
    ) -> Option<ID> {
        let style_tag = match font_style {
            Style::Normal => 0u8,
            Style::Italic => 1u8,
            Style::Oblique => 2u8,
        };
        let key = (font_family.map(str::to_owned), weight.0, style_tag);
        if let Ok(cache) = self.resolved_face_cache.read()
            && let Some(&cached) = cache.get(&key)
        {
            return cached;
        }
        let resolved = self.resolve_face_id_uncached(font_family, weight, font_style);
        if let Ok(mut cache) = self.resolved_face_cache.write()
            && cache.len() < 256
        {
            cache.insert(key, resolved);
        }
        resolved
    }

    fn resolve_face_id_uncached(
        &self,
        font_family: Option<&str>,
        weight: Weight,
        font_style: Style,
    ) -> Option<ID> {
        let parsed_families = parse_css_font_families(font_family);
        let family_refs: Vec<Family<'_>> = parsed_families
            .iter()
            .map(ParsedFontFamily::as_family)
            .collect();
        let query = Query {
            families: &family_refs,
            weight,
            stretch: Stretch::Normal,
            style: font_style,
        };
        if let Some(id) = self.database.query(&query)
            && self.face_has_latin_glyphs(id)
        {
            return Some(id);
        }
        if let Some(preferred) = &self.preferred_sans_family {
            let preferred_query = Query {
                families: &[Family::Name(preferred.as_str())],
                weight,
                stretch: Stretch::Normal,
                style: font_style,
            };
            if let Some(id) = self.database.query(&preferred_query) {
                return Some(id);
            }
        }
        let fallback_query = Query {
            families: &[Family::SansSerif],
            weight,
            stretch: Stretch::Normal,
            style: font_style,
        };
        self.database
            .query(&fallback_query)
            .or_else(|| self.database.faces().next().map(|face| face.id))
    }

    fn load_face_data(&self, id: ID) -> Option<CachedFontFace> {
        if let Ok(cache) = self.face_cache.read()
            && let Some(cached) = cache.get(&id)
        {
            return Some(Arc::clone(cached));
        }
        let loaded = self.database.with_face_data(id, |bytes, face_index| {
            Arc::new((bytes.to_vec(), face_index))
        })?;
        if let Ok(mut cache) = self.face_cache.write() {
            cache.insert(id, Arc::clone(&loaded));
        }
        Some(loaded)
    }

    fn measure_text_px(
        &self,
        text: &str,
        style: &TextStyle,
        fallback: &DeterministicTextMeasurer,
    ) -> Option<f64> {
        let font_size = style.font_size;
        if !font_size.is_finite() || font_size <= 0.0 {
            return Some(0.0);
        }
        let weight = parse_css_font_weight(style.font_weight.as_deref());
        let font_style = parse_css_font_style(style.font_style.as_deref());
        let face_id = self.resolve_face_id(style.font_family.as_deref(), weight, font_style)?;
        let face_data = self.load_face_data(face_id)?;
        let mut face = Face::parse(&face_data.0, face_data.1).ok()?;
        if face.is_variable() && weight != Weight::NORMAL {
            face.set_variation(Tag::from_bytes(b"wght"), f32::from(weight.0));
        }
        let units_per_em = f64::from(face.units_per_em());
        if !units_per_em.is_finite() || units_per_em <= 0.0 {
            return None;
        }
        let scale = font_size / units_per_em;
        let mut total_width = 0.0;
        let mut char_buffer = [0u8; 4];
        for character in text.chars() {
            if character == '\u{00AD}' {
                continue;
            }
            if let Some(advance) = face
                .glyph_index(character)
                .and_then(|glyph_id| face.glyph_hor_advance(glyph_id))
            {
                total_width += f64::from(advance) * scale;
            } else {
                let encoded = character.encode_utf8(&mut char_buffer);
                total_width +=
                    fallback.measure(encoded, style).width * FALLBACK_HEURISTIC_WIDTH_SCALE;
            }
        }
        Some(total_width)
    }
}

static SYSTEM_FONT_MEASURER: LazyLock<SystemFontMeasurer> = LazyLock::new(SystemFontMeasurer::new);

fn build_mermaid_renderer() -> Renderer {
    let node_layout = serde_json::json!({
        "wrappingWidth": DEFAULT_NODE_WRAPPING_WIDTH_PX,
        "minNodeWidth": DEFAULT_MIN_NODE_WIDTH_PX,
    });
    let site_config = MermaidConfig::from_value(serde_json::json!({
        "flowchart": node_layout,
        "state": node_layout,
        "agentflow": node_layout,
        "usecase": node_layout,
        "c4": { "flowchart": node_layout },
    }));
    Renderer::new().with_semantic_parser(SemanticParser::new().with_site_config(site_config))
}

static MERMAID_RENDERER: LazyLock<Renderer> = LazyLock::new(build_mermaid_renderer);

enum ParsedFontFamily<'a> {
    SansSerif,
    Serif,
    Monospace,
    Cursive,
    Fantasy,
    Name(&'a str),
}

impl<'a> ParsedFontFamily<'a> {
    fn as_family(&self) -> Family<'a> {
        match self {
            Self::SansSerif => Family::SansSerif,
            Self::Serif => Family::Serif,
            Self::Monospace => Family::Monospace,
            Self::Cursive => Family::Cursive,
            Self::Fantasy => Family::Fantasy,
            Self::Name(name) => Family::Name(name),
        }
    }
}

fn parse_css_font_families(raw: Option<&str>) -> Vec<ParsedFontFamily<'_>> {
    let mut families = Vec::new();
    if let Some(stack) = raw {
        for entry in stack.split(',') {
            let trimmed = entry
                .trim()
                .trim_matches(|character| character == '"' || character == '\'')
                .trim();
            if trimmed.is_empty() {
                continue;
            }
            let parsed = if trimmed.eq_ignore_ascii_case("sans-serif")
                || trimmed.eq_ignore_ascii_case("system-ui")
                || trimmed.eq_ignore_ascii_case("ui-sans-serif")
                || trimmed.eq_ignore_ascii_case("-apple-system")
                || trimmed.eq_ignore_ascii_case("blinkmacsystemfont")
            {
                ParsedFontFamily::SansSerif
            } else if trimmed.eq_ignore_ascii_case("serif")
                || trimmed.eq_ignore_ascii_case("ui-serif")
            {
                ParsedFontFamily::Serif
            } else if trimmed.eq_ignore_ascii_case("monospace")
                || trimmed.eq_ignore_ascii_case("ui-monospace")
            {
                ParsedFontFamily::Monospace
            } else if trimmed.eq_ignore_ascii_case("cursive") {
                ParsedFontFamily::Cursive
            } else if trimmed.eq_ignore_ascii_case("fantasy") {
                ParsedFontFamily::Fantasy
            } else {
                ParsedFontFamily::Name(trimmed)
            };
            families.push(parsed);
        }
    }
    if families.is_empty() {
        families.push(ParsedFontFamily::SansSerif);
    }
    families
}

fn parse_css_font_weight(raw: Option<&str>) -> Weight {
    let Some(trimmed) = raw.map(str::trim).filter(|value| !value.is_empty()) else {
        return Weight::NORMAL;
    };
    if trimmed.eq_ignore_ascii_case("bold") || trimmed.eq_ignore_ascii_case("bolder") {
        return Weight::BOLD;
    }
    if trimmed.eq_ignore_ascii_case("normal") || trimmed.eq_ignore_ascii_case("lighter") {
        return Weight::NORMAL;
    }
    trimmed
        .parse::<u16>()
        .ok()
        .map(|numeric| Weight(numeric.clamp(1, 1000)))
        .unwrap_or(Weight::NORMAL)
}

fn parse_css_font_style(raw: Option<&str>) -> Style {
    let Some(trimmed) = raw.map(str::trim).filter(|value| !value.is_empty()) else {
        return Style::Normal;
    };
    if trimmed.eq_ignore_ascii_case("italic") {
        Style::Italic
    } else if trimmed
        .get(..7)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("oblique"))
    {
        Style::Oblique
    } else {
        Style::Normal
    }
}

fn measure_label_width_px(
    text: &str,
    style: &TextStyle,
    fallback: &DeterministicTextMeasurer,
) -> f64 {
    if text.is_empty() {
        return 0.0;
    }
    let measured = match SYSTEM_FONT_MEASURER.measure_text_px(text, style, fallback) {
        Some(width) => width * REAL_FONT_WIDTH_MARGIN,
        None => fallback.measure(text, style).width * FALLBACK_HEURISTIC_WIDTH_SCALE,
    };
    if !measured.is_finite() || measured <= 0.0 {
        return 0.0;
    }
    if text.trim().is_empty() {
        measured
    } else {
        measured + LABEL_HORIZONTAL_PADDING_PX
    }
}

fn resvg_svg_environment() -> SvgEnvironment {
    let fallback = DeterministicTextMeasurer::default();
    let measurer = DeterministicTextMeasurer::default()
        .with_width_callback(move |text, style| measure_label_width_px(text, style, &fallback));
    let environment = SvgEnvironment::deterministic();
    let Ok(profile_id) = MeasurementProfileId::new("gpui-rich-resvg-fontdb") else {
        return environment;
    };
    let Ok(identity) = TextMeasurementProfileIdentity::new(profile_id, "3") else {
        return environment;
    };
    environment.with_text_measurement_policy(TextMeasurementPolicy::uniform(
        TextMeasurementProfile::new(identity, measurer),
    ))
}

/// Pure-Rust [`MermaidBackend`] powered by `merman` with resvg-compatible SVG output.
///
/// Compiles Mermaid diagrams without a browser, JavaScript runtime, or external CLI, and works
/// identically on native desktop targets and WebAssembly.
#[derive(Clone, Debug, Default)]
pub struct BuiltInMermaidBackend;

impl BuiltInMermaidBackend {
    /// Creates a built-in `merman` backend instance.
    pub const fn new() -> Self {
        Self
    }
}

impl MermaidBackend for BuiltInMermaidBackend {
    fn render_svg(
        &self,
        source: &str,
        palette: &MermaidThemePalette,
    ) -> Result<MermaidSvg, MermaidRenderError> {
        let trimmed = source.trim();
        if trimmed.is_empty() {
            return Err(MermaidRenderError::new("Mermaid diagram source is empty"));
        }

        let svg_request = SvgRequest {
            environment: resvg_svg_environment(),
            pipeline: Some(SvgPipeline::resvg_safe()),
            ..SvgRequest::default()
        };

        let mut request = RenderRequest::svg(trimmed, OperationControl::new(), svg_request);

        let theme_id = if palette.dark {
            MermaidThemeId::Dark
        } else {
            MermaidThemeId::Default
        };
        let mut compatibility = MermaidThemeCompatibility::default().with_theme_id(theme_id);
        if let Ok(updated) = compatibility.clone().with_dark_mode(palette.dark) {
            compatibility = updated;
        }
        let mut theme_spec = DiagramThemeSpec::new().with_mermaid_compatibility(compatibility);
        if let Some(font_stack) = SYSTEM_FONT_MEASURER.diagram_font_stack() {
            theme_spec = theme_spec.with_typography(
                TypographySpec::default()
                    .with_default(ThemeTextStyle::default().with_font_stack(font_stack)),
            );
        }
        if let Ok(compiled_theme) = DiagramThemeCompiler::new().compile(theme_spec) {
            request = request.with_theme(compiled_theme);
        }

        let output = MERMAID_RENDERER
            .render(request)
            .map_err(|error| MermaidRenderError::new(error.to_string()))?;

        match output {
            RenderOutput::Svg(Some(svg_output)) => Ok(MermaidSvg::from_svg_with_fallback(
                svg_output.svg(),
                480.0,
                260.0,
            )),
            RenderOutput::Svg(None) => Err(MermaidRenderError::new(
                "Unrecognized or empty Mermaid diagram",
            )),
            _ => Err(MermaidRenderError::new(
                "Mermaid renderer returned an unexpected output format",
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::extensions::mermaid::extract_svg_labels;

    #[test]
    fn er_relationship_label_width_includes_real_font_metrics_and_padding() {
        let stack_css = SYSTEM_FONT_MEASURER
            .preferred_sans_family
            .as_deref()
            .unwrap_or("sans-serif");
        let style = TextStyle {
            font_family: Some(stack_css.to_owned()),
            font_size: 14.0,
            font_weight: None,
            font_style: None,
        };
        let fallback = DeterministicTextMeasurer::default();
        assert_eq!(measure_label_width_px("", &style, &fallback), 0.0);

        let measured = measure_label_width_px("references", &style, &fallback);
        if let Some(raw_font_width) =
            SYSTEM_FONT_MEASURER.measure_text_px("references", &style, &fallback)
        {
            assert!(
                measured >= raw_font_width + LABEL_HORIZONTAL_PADDING_PX,
                "expected padded width ({measured}) >= raw font width ({raw_font_width}) + padding"
            );
        }

        let source = "erDiagram\n    DOCUMENT ||--o{ FOOTNOTE : references\n";
        let svg = BuiltInMermaidBackend::new()
            .render_svg(source, &MermaidThemePalette::dark())
            .expect("compile ER diagram");
        if let Some(primary) = &SYSTEM_FONT_MEASURER.preferred_sans_family {
            assert!(
                svg.svg.contains(primary.as_str()),
                "expected compiled SVG to declare resolved sans-serif family '{primary}'"
            );
        }
        let (_, labels) = extract_svg_labels(&svg.svg, svg.intrinsic_width, svg.intrinsic_height);
        let references = labels
            .iter()
            .find(|label| label.text == "references")
            .expect("extracted references label");
        assert!(
            f64::from(references.width) >= measured - 1.0,
            "expected SVG label box width ({}) >= measured width ({measured})",
            references.width
        );
    }

    #[test]
    fn flowchart_nodes_use_classic_wrapping_width_and_allow_diagram_overrides() {
        let source = r#"flowchart TD
    A["Domain modules<br/>Views, controls, command descriptors"] --> B["Footer"]
"#;
        let svg = BuiltInMermaidBackend::new()
            .render_svg(source, &MermaidThemePalette::light())
            .expect("compile flowchart");
        assert!(
            svg.intrinsic_width > 200.0,
            "expected wider node layout at 200px wrapping width, got {}x{}",
            svg.intrinsic_width,
            svg.intrinsic_height
        );

        let narrow_override = r#"%%{init: {"flowchart": {"wrappingWidth": 100}}}%%
flowchart TD
    A["Domain modules<br/>Views, controls, command descriptors"] --> B["Footer"]
"#;
        let narrow_svg = BuiltInMermaidBackend::new()
            .render_svg(narrow_override, &MermaidThemePalette::light())
            .expect("compile flowchart with explicit wrappingWidth override");
        assert!(
            narrow_svg.intrinsic_width < svg.intrinsic_width
                && narrow_svg.intrinsic_height > svg.intrinsic_height,
            "expected explicit wrappingWidth override ({}x{}) to be narrower and taller than default ({}x{})",
            narrow_svg.intrinsic_width,
            narrow_svg.intrinsic_height,
            svg.intrinsic_width,
            svg.intrinsic_height
        );
    }
}
