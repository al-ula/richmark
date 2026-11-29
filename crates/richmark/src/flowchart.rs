//! Flowchart.js fence projection and render-time translation for the Mermaid extension.

use gpui_rich::model::{
    block::{BlockId, BlockKind, BlockNode},
    extensions::mermaid::{
        BuiltInMermaidBackend, MermaidBackend, MermaidData, MermaidRenderError, MermaidSpec,
        MermaidSvg, MermaidThemePalette,
    },
    source::{MarkdownFenceCodec, SourceBlockInteraction},
    style::BlockStyle,
};
use std::{borrow::Cow, collections::HashMap, fmt::Write as _, sync::Arc};

const LANGUAGE: &str = "flowchart";

/// Projects Flowchart.js text into a diagram card without changing the text shown or copied by it.
pub(crate) fn fence_codec() -> MarkdownFenceCodec {
    MarkdownFenceCodec {
        language: LANGUAGE.to_owned(),
        interaction: SourceBlockInteraction::Interactive,
        parse: Arc::new(|source| {
            looks_like_flowchart(source).then(|| {
                BlockNode::new(
                    BlockId(0),
                    BlockKind::leaf::<MermaidSpec>(MermaidData::new(source)),
                    BlockStyle::default().with_spacing(Some(6.0), Some(10.0)),
                )
            })
        }),
        serialize: Arc::new(|_| None),
    }
}

/// Matches the language token of a Markdown fence opener.
pub(crate) fn is_flowchart_fence(opening: &str) -> bool {
    let opening = opening.trim_start();
    let Some(fence @ ('`' | '~')) = opening.chars().next() else {
        return false;
    };
    let info = opening.trim_start_matches(fence);
    opening.len() - info.len() >= 3
        && info
            .split_whitespace()
            .next()
            .is_some_and(|language| language.eq_ignore_ascii_case(LANGUAGE))
}

/// Compiles Flowchart.js graphs through the existing Mermaid backend; Mermaid passes through.
pub(crate) struct FlowchartMermaidBackend;

impl MermaidBackend for FlowchartMermaidBackend {
    fn render_svg(
        &self,
        source: &str,
        palette: &MermaidThemePalette,
    ) -> Result<MermaidSvg, MermaidRenderError> {
        let backend = BuiltInMermaidBackend::new();
        if looks_like_flowchart(source) {
            let translated = translate(source)?;
            backend.render_svg(&translated, palette)
        } else {
            backend.render_svg(source, palette)
        }
    }
}

fn looks_like_flowchart(source: &str) -> bool {
    source
        .trim_start()
        .lines()
        .next()
        .is_some_and(|line| declaration(line).is_some())
}

fn declaration(line: &str) -> Option<(&str, &str)> {
    let (symbol, definition) = line.split_once("=>")?;
    let (name, _) = parse_symbol(symbol)?;
    Some((name, definition.trim()))
}

fn parse_symbol(symbol: &str) -> Option<(&str, &str)> {
    let symbol = symbol.trim();
    let (name, options) = match symbol.split_once('(') {
        Some((name, options)) => (name.trim_end(), options.strip_suffix(')')?),
        None => (symbol, ""),
    };
    (!name.is_empty()
        && name
            .chars()
            .all(|character| character.is_alphanumeric() || matches!(character, '_' | '-' | '.')))
    .then_some((name, options))
}

fn is_connection(line: &str, operator: &str) -> bool {
    line.split_once(operator)
        .is_some_and(|(from, _)| parse_symbol(from).is_some())
}

/// Translates node and edge structure, not Flowchart.js styling, links, callbacks, or routing.
fn translate(source: &str) -> Result<String, MermaidRenderError> {
    let mut mermaid = String::from("flowchart TD\n");
    let mut nodes = HashMap::new();
    let mut lines = source.lines().map(str::trim).enumerate().peekable();
    while let Some((line_index, line)) = lines.next() {
        let error =
            |message| MermaidRenderError::with_location(message, Some(line_index + 1), None);
        if let Some((name, definition)) = declaration(line) {
            let index = nodes.len();
            if nodes.insert(name, index).is_some() {
                return Err(error(format!("Duplicate Flowchart.js node: {name}")));
            }
            let (kind, label) = definition.split_once(':').unwrap_or((definition, ""));
            let label = if label.starts_with(['>', '$']) {
                ""
            } else {
                label.trim_start()
            };
            let (open, close, default_label) = match kind.trim() {
                "start" => ("([", "])", "Start"),
                "end" => ("([", "])", "End"),
                "operation" | "parallel" => ("[", "]", name),
                "subroutine" => ("[[", "]]", name),
                "input" | "output" | "inputoutput" => ("[/", "/]", name),
                "condition" => ("{", "}", name),
                _ => return Err(error(format!("Unknown Flowchart.js node type: {kind}"))),
            };
            let mut label = Cow::Borrowed(label);
            while let Some((_, continuation)) = lines.next_if(|(_, next)| {
                declaration(next).is_none()
                    && !is_connection(next, "->")
                    && !is_connection(next, "@>")
            }) {
                if continuation.is_empty() && label.is_empty() {
                    continue;
                }
                let label = label.to_mut();
                if label.ends_with('\\') {
                    label.pop();
                }
                if !label.is_empty() {
                    label.push('\n');
                }
                label.push_str(continuation);
            }
            let label = label.as_ref();
            let label = label.split_once(":$").map_or(label, |(text, _)| text);
            let label = label.split_once(":>").map_or(label, |(text, _)| text);
            let label = label
                .rsplit_once('|')
                .map_or(label, |(text, _)| text)
                .trim();
            write!(mermaid, "    node_{index}{open}\"").map_err(format_error)?;
            push_label(
                &mut mermaid,
                if label.is_empty() {
                    default_label
                } else {
                    label
                },
            );
            writeln!(mermaid, "\"{close}").map_err(format_error)?;
        } else if line.is_empty() || is_connection(line, "@>") {
            continue;
        } else {
            let Some((first, chain)) = line.split_once("->") else {
                return Err(error(
                    "Expected a Flowchart.js node or connection".to_owned(),
                ));
            };
            let resolve = |symbol| {
                let (name, options) = parse_symbol(symbol)
                    .ok_or_else(|| error(format!("Invalid Flowchart.js connection: {symbol}")))?;
                let index = nodes
                    .get(name)
                    .copied()
                    .ok_or_else(|| error(format!("Unknown Flowchart.js node: {name}")))?;
                Ok((index, options))
            };
            let (mut from, mut options) = resolve(first)?;
            for destination in chain.split("->") {
                let (to, next_options) = resolve(destination)?;
                write!(mermaid, "    node_{from} -->").map_err(format_error)?;
                if let Some(label) = branch_label(options) {
                    mermaid.push_str("|\"");
                    push_label(&mut mermaid, label);
                    mermaid.push_str("\"|");
                }
                writeln!(mermaid, " node_{to}").map_err(format_error)?;
                (from, options) = (to, next_options);
            }
        }
    }
    Ok(mermaid)
}

fn branch_label(options: &str) -> Option<&str> {
    let selector = options.split(',').next()?.trim();
    let (branch, annotation) = selector.split_once('@').unwrap_or((selector, ""));
    let branch = match branch.trim() {
        "yes" | "true" => "yes",
        "no" | "false" => "no",
        path @ ("path1" | "path2" | "path3") => path,
        _ => return None,
    };
    let annotation = annotation.trim();
    Some(if annotation.is_empty() {
        branch
    } else {
        annotation
    })
}

fn push_label(output: &mut String, label: &str) {
    for character in label.chars() {
        let escaped = match character {
            '"' => "#34;",
            '#' => "#35;",
            '&' => "#38;",
            '<' => "#60;",
            '>' => "#62;",
            '\\' => "#92;",
            '`' => "#96;",
            '|' => "#124;",
            '\n' => "<br/>",
            _ => {
                output.push(character);
                continue;
            }
        };
        output.push_str(escaped);
    }
}

fn format_error(_: std::fmt::Error) -> MermaidRenderError {
    MermaidRenderError::new("Could not build the Mermaid preview")
}
