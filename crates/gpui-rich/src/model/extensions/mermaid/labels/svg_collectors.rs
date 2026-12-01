use super::*;

impl Affine2D {
    pub(super) const IDENTITY: Self = Self {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        e: 0.0,
        f: 0.0,
    };

    pub(super) fn translate(tx: f32, ty: f32) -> Self {
        Self {
            a: 1.0,
            b: 0.0,
            c: 0.0,
            d: 1.0,
            e: tx,
            f: ty,
        }
    }

    pub(super) fn scale(sx: f32, sy: f32) -> Self {
        Self {
            a: sx,
            b: 0.0,
            c: 0.0,
            d: sy,
            e: 0.0,
            f: 0.0,
        }
    }

    pub(super) fn rotate(degrees: f32) -> Self {
        let radians = degrees.to_radians();
        let cos = radians.cos();
        let sin = radians.sin();
        Self {
            a: cos,
            b: sin,
            c: -sin,
            d: cos,
            e: 0.0,
            f: 0.0,
        }
    }

    pub(super) fn multiply(self, other: Self) -> Self {
        Self {
            a: self.a * other.a + self.c * other.b,
            b: self.b * other.a + self.d * other.b,
            c: self.a * other.c + self.c * other.d,
            d: self.b * other.c + self.d * other.d,
            e: self.a * other.e + self.c * other.f + self.e,
            f: self.b * other.e + self.d * other.f + self.f,
        }
    }

    pub(super) fn transform_point(self, x: f32, y: f32) -> (f32, f32) {
        (
            self.a * x + self.c * y + self.e,
            self.b * x + self.d * y + self.f,
        )
    }

    pub(super) fn transform_rect(
        self,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    ) -> (f32, f32, f32, f32) {
        let corners = [
            self.transform_point(x, y),
            self.transform_point(x + width, y),
            self.transform_point(x, y + height),
            self.transform_point(x + width, y + height),
        ];
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for (px, py) in corners {
            min_x = min_x.min(px);
            min_y = min_y.min(py);
            max_x = max_x.max(px);
            max_y = max_y.max(py);
        }
        (
            min_x,
            min_y,
            (max_x - min_x).max(1.0),
            (max_y - min_y).max(1.0),
        )
    }
}

pub(super) struct ElementFrame {
    pub(super) tag_name: String,
    pub(super) transform: Affine2D,
    pub(super) font_size: f32,
    pub(super) skip_subtree: bool,
    pub(super) in_defs: bool,
    pub(super) is_defs_label_group: bool,
    pub(super) is_fallback_group: bool,
    pub(super) is_native_text: bool,
}

pub(super) struct DefsLabelTemplate {
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) width: f32,
    pub(super) height: f32,
    pub(super) text: String,
}

pub(super) struct DefsGroupCollector {
    pub(super) id: String,
    pub(super) rect: Option<(f32, f32, f32, f32)>,
    pub(super) lines: Vec<String>,
    pub(super) current_line: String,
    pub(super) in_text_depth: usize,
}

impl DefsGroupCollector {
    pub(super) fn finish(self) -> Option<(String, DefsLabelTemplate)> {
        let (x, y, width, height) = self.rect?;
        let text = self.lines.join("\n");
        if text.trim().is_empty()
            || !x.is_finite()
            || !y.is_finite()
            || !width.is_finite()
            || !height.is_finite()
            || width <= 0.0
            || height <= 0.0
        {
            return None;
        }
        Some((
            self.id,
            DefsLabelTemplate {
                x,
                y,
                width,
                height,
                text,
            },
        ))
    }
}

pub(super) fn find_ascii_case_insensitive(haystack: &str, needle: &str) -> Option<usize> {
    let hay = haystack.as_bytes();
    let ned = needle.as_bytes();
    if ned.is_empty() || hay.len() < ned.len() {
        return None;
    }
    for index in 0..=(hay.len() - ned.len()) {
        if haystack
            .get(index..index + ned.len())
            .is_some_and(|slice| slice.eq_ignore_ascii_case(needle))
        {
            return Some(index);
        }
    }
    None
}

#[derive(Default)]
pub(super) struct FallbackCollector {
    pub(super) rect: Option<(f32, f32, f32, f32)>,
    pub(super) lines: Vec<String>,
    pub(super) current_line: String,
    pub(super) in_text_depth: usize,
}

impl FallbackCollector {
    pub(super) fn finish(self) -> Option<MermaidSvgLabel> {
        let (x, y, width, height) = self.rect?;
        let text = self.lines.join("\n");
        if text.trim().is_empty()
            || !x.is_finite()
            || !y.is_finite()
            || !width.is_finite()
            || !height.is_finite()
            || width <= 0.0
            || height <= 0.0
        {
            return None;
        }
        Some(MermaidSvgLabel {
            text,
            occurrence: 0,
            x,
            y,
            width,
            height,
        })
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) enum TextAnchor {
    Start,
    Middle,
    End,
}

impl TextAnchor {
    pub(super) fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "middle" => Self::Middle,
            "end" => Self::End,
            _ => Self::Start,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) enum DominantBaseline {
    Alphabetic,
    Central,
    Hanging,
}

impl DominantBaseline {
    pub(super) fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "central" | "middle" => Self::Central,
            "hanging" | "text-before-edge" | "before-edge" => Self::Hanging,
            _ => Self::Alphabetic,
        }
    }
}

pub(super) struct NativeTextCollector {
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) font_size: f32,
    pub(super) anchor: TextAnchor,
    pub(super) baseline: DominantBaseline,
    pub(super) transform: Affine2D,
    pub(super) lines: Vec<String>,
    pub(super) current_line: String,
    pub(super) last_tspan_y: Option<f32>,
}

impl NativeTextCollector {
    pub(super) fn new(
        x: f32,
        y: f32,
        font_size: f32,
        anchor: TextAnchor,
        baseline: DominantBaseline,
        transform: Affine2D,
    ) -> Self {
        Self {
            x,
            y,
            font_size: font_size.clamp(6.0, 96.0),
            anchor,
            baseline,
            transform,
            lines: Vec::new(),
            current_line: String::new(),
            last_tspan_y: None,
        }
    }

    pub(super) fn start_tspan(
        &mut self,
        x: Option<f32>,
        y: Option<f32>,
        dy: Option<f32>,
        self_closing: bool,
    ) {
        let starts_new_line = match (y, dy) {
            (Some(new_y), _)
                if self
                    .last_tspan_y
                    .is_some_and(|prev| (new_y - prev).abs() > 1.0) =>
            {
                true
            }
            (_, Some(delta_y)) if delta_y.abs() > 0.5 && !self.current_line.trim().is_empty() => {
                true
            }
            _ => false,
        };
        if starts_new_line {
            let line = std::mem::take(&mut self.current_line);
            let trimmed = line.trim();
            if !trimmed.is_empty() {
                self.lines.push(trimmed.to_owned());
            }
        }
        if let Some(new_x) = x
            && self.lines.is_empty()
            && self.current_line.is_empty()
        {
            self.x = new_x;
        }
        if let Some(new_y) = y {
            if self.lines.is_empty() && self.current_line.is_empty() && self.last_tspan_y.is_none()
            {
                self.y = new_y;
            }
            self.last_tspan_y = Some(new_y);
        }
        if self_closing {
            self.finish_tspan();
        }
    }

    pub(super) fn push_chunk(&mut self, chunk: &str) {
        self.current_line.push_str(chunk);
    }

    pub(super) fn finish_tspan(&mut self) {}

    pub(super) fn finish(mut self) -> Option<MermaidSvgLabel> {
        let trailing = self.current_line.trim();
        if !trailing.is_empty() {
            self.lines.push(trailing.to_owned());
        }
        if self.lines.is_empty() {
            return None;
        }
        let max_chars = self
            .lines
            .iter()
            .map(|line| line.chars().count())
            .max()
            .unwrap_or(1)
            .max(1) as f32;
        let line_height = self.font_size * 1.25;
        let width = (max_chars * self.font_size * 0.60).max(self.font_size);
        let height = (self.lines.len() as f32 * line_height).max(line_height);
        let local_x = match self.anchor {
            TextAnchor::Start => self.x,
            TextAnchor::Middle => self.x - width * 0.5,
            TextAnchor::End => self.x - width,
        };
        let local_y = match self.baseline {
            DominantBaseline::Alphabetic => self.y - self.font_size * 0.85,
            DominantBaseline::Central => self.y - line_height * 0.5,
            DominantBaseline::Hanging => self.y,
        };
        let (x, y, rect_w, rect_h) = self
            .transform
            .transform_rect(local_x, local_y, width, height);
        if !x.is_finite()
            || !y.is_finite()
            || !rect_w.is_finite()
            || !rect_h.is_finite()
            || rect_w <= 0.0
            || rect_h <= 0.0
        {
            return None;
        }
        Some(MermaidSvgLabel {
            text: self.lines.join("\n"),
            occurrence: 0,
            x,
            y,
            width: rect_w,
            height: rect_h,
        })
    }
}

pub(super) fn pop_matching_frame(
    stack: &mut Vec<ElementFrame>,
    closing_name: &str,
) -> Option<ElementFrame> {
    let position = stack
        .iter()
        .rposition(|frame| frame.tag_name.eq_ignore_ascii_case(closing_name))?;
    let frame = stack.remove(position);
    stack.truncate(position);
    Some(frame)
}

pub(super) fn parse_element_transform(
    header: &str,
    tag_name: &str,
    root_svg_seen: bool,
) -> Affine2D {
    let mut matrix = Affine2D::IDENTITY;

    if root_svg_seen && tag_name.eq_ignore_ascii_case("svg") {
        let x = extract_xml_attribute(header, "x")
            .and_then(parse_svg_number)
            .unwrap_or(0.0);
        let y = extract_xml_attribute(header, "y")
            .and_then(parse_svg_number)
            .unwrap_or(0.0);
        if x != 0.0 || y != 0.0 {
            matrix = matrix.multiply(Affine2D::translate(x, y));
        }
    }

    // CSS `transform` overrides the SVG `transform` attribute rather than composing with it.
    let style_transform = extract_css_property(header, "transform")
        .filter(|value| !value.trim().eq_ignore_ascii_case("none"));
    let transform_source = style_transform
        .as_deref()
        .or_else(|| extract_xml_attribute(header, "transform"));

    if let Some(raw_transform) = transform_source {
        matrix = matrix.multiply(parse_svg_transform(raw_transform));
    }

    matrix
}

fn parse_svg_transform(raw: &str) -> Affine2D {
    let mut result = Affine2D::IDENTITY;
    let mut cursor = 0usize;
    let bytes = raw.as_bytes();
    while cursor < bytes.len() {
        let rest = raw.get(cursor..).unwrap_or_default();
        let Some(open_paren) = rest.find('(') else {
            break;
        };
        let Some(close_paren) = rest.get(open_paren + 1..).and_then(|slice| slice.find(')')) else {
            break;
        };
        let fn_name = rest
            .get(..open_paren)
            .unwrap_or_default()
            .trim()
            .trim_start_matches(',');
        let args_str = rest
            .get(open_paren + 1..open_paren + 1 + close_paren)
            .unwrap_or_default();
        let args: Vec<f32> = args_str
            .split(|ch: char| ch.is_ascii_whitespace() || ch == ',')
            .filter(|part| !part.is_empty())
            .filter_map(parse_svg_number)
            .collect();

        let next = match fn_name.to_ascii_lowercase().as_str() {
            "translate" => match args.as_slice() {
                [tx] => Some(Affine2D::translate(*tx, 0.0)),
                [tx, ty, ..] => Some(Affine2D::translate(*tx, *ty)),
                _ => None,
            },
            "translatex" => args.first().map(|tx| Affine2D::translate(*tx, 0.0)),
            "translatey" => args.first().map(|ty| Affine2D::translate(0.0, *ty)),
            "scale" => match args.as_slice() {
                [s] => Some(Affine2D::scale(*s, *s)),
                [sx, sy, ..] => Some(Affine2D::scale(*sx, *sy)),
                _ => None,
            },
            "rotate" => match args.as_slice() {
                [deg] => Some(Affine2D::rotate(*deg)),
                [deg, cx, cy, ..] => Some(
                    Affine2D::translate(*cx, *cy)
                        .multiply(Affine2D::rotate(*deg))
                        .multiply(Affine2D::translate(-*cx, -*cy)),
                ),
                _ => None,
            },
            "matrix" => match args.as_slice() {
                [a, b, c, d, e, f, ..] => Some(Affine2D {
                    a: *a,
                    b: *b,
                    c: *c,
                    d: *d,
                    e: *e,
                    f: *f,
                }),
                _ => None,
            },
            _ => None,
        };
        if let Some(local) = next {
            result = result.multiply(local);
        }
        cursor += open_paren + 1 + close_paren + 1;
    }
    result
}

pub(super) fn parse_element_font_size(header: &str) -> Option<f32> {
    extract_style_or_attr(header, "font-size").and_then(|value| parse_svg_length_px(&value))
}

pub(super) fn extract_style_or_attr(header: &str, name: &str) -> Option<String> {
    if let Some(style_value) = extract_css_property(header, name) {
        return Some(style_value);
    }
    extract_xml_attribute(header, name).map(str::to_owned)
}
