//! Local filesystem path autocomplete and relative path formatting for media pickers.

use std::path::Path;
#[cfg(not(target_family = "wasm"))]
use std::path::PathBuf;

/// A single filesystem completion entry shown in the picker autocomplete list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PathCandidate {
    /// Display label for the entry (directories end with `/`).
    pub display_name: String,
    /// Value inserted into the input field when selected.
    pub insert_value: String,
    /// `true` when this candidate is a directory that can be traversed further.
    pub is_directory: bool,
}

#[cfg(not(target_family = "wasm"))]
const NON_LOCAL_SCHEMES: &[&str] = &[
    "http://",
    "https://",
    "mailto:",
    "tel:",
    "data:",
    "javascript:",
    "file://",
];

/// Returns `true` when `query` looks like a local filesystem path rather than an empty string,
/// heading anchor, or URL scheme.
#[cfg(not(target_family = "wasm"))]
pub(super) fn is_local_path_query(query: &str) -> bool {
    let trimmed = query.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    !NON_LOCAL_SCHEMES
        .iter()
        .any(|scheme| lower.starts_with(scheme))
}

#[cfg(not(target_family = "wasm"))]
fn is_supported_image_file(name: &str) -> bool {
    let Some(extension) = Path::new(name).extension().and_then(|ext| ext.to_str()) else {
        return false;
    };
    matches!(
        extension.to_ascii_lowercase().as_str(),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" | "ico" | "tif" | "tiff"
    )
}

#[cfg(not(target_family = "wasm"))]
fn split_typed_path(query: &str) -> (&str, &str) {
    match query.rfind(['/', '\\']) {
        Some(index) => {
            let split_at = index + 1;
            let dir_part = query.get(..split_at).unwrap_or("");
            let name_part = query.get(split_at..).unwrap_or("");
            (dir_part, name_part)
        }
        None => ("", query),
    }
}

/// Lists local filesystem path completions matching `query` relative to `base_dir`.
///
/// When `images_only` is `true`, only directories and supported image files (including SVG) are
/// returned. Returns an empty vector on WebAssembly or when `query` is not a local path.
pub(super) fn complete_local_paths(
    query: &str,
    base_dir: Option<&Path>,
    images_only: bool,
    limit: usize,
) -> Vec<PathCandidate> {
    #[cfg(target_family = "wasm")]
    {
        let _ = (query, base_dir, images_only, limit);
        Vec::new()
    }

    #[cfg(not(target_family = "wasm"))]
    {
        if limit == 0 || !is_local_path_query(query) {
            return Vec::new();
        }
        let trimmed = query.trim();
        let (typed_dir, name_prefix) = split_typed_path(trimmed);
        let search_dir = if typed_dir.is_empty() {
            match base_dir
                .map(Path::to_path_buf)
                .or_else(|| std::env::current_dir().ok())
            {
                Some(dir) => dir,
                None => return Vec::new(),
            }
        } else {
            let typed_path = Path::new(typed_dir);
            if typed_path.is_absolute() {
                typed_path.to_path_buf()
            } else {
                let base = base_dir
                    .map(Path::to_path_buf)
                    .or_else(|| std::env::current_dir().ok())
                    .unwrap_or_else(|| PathBuf::from("."));
                base.join(typed_path)
            }
        };

        let Ok(entries) = std::fs::read_dir(&search_dir) else {
            return Vec::new();
        };

        let show_hidden = name_prefix.starts_with('.');
        let lower_prefix = name_prefix.to_ascii_lowercase();
        let mut matches: Vec<(bool, PathCandidate)> = Vec::new();

        for entry in entries.flatten() {
            let file_name = entry.file_name();
            let Some(name) = file_name.to_str() else {
                continue;
            };
            if name.starts_with('.') && !show_hidden {
                continue;
            }
            let lower_name = name.to_ascii_lowercase();
            let is_prefix_match = lower_prefix.is_empty() || lower_name.starts_with(&lower_prefix);
            if !is_prefix_match && !lower_name.contains(&lower_prefix) {
                continue;
            }

            let is_directory = entry
                .file_type()
                .map(|file_type| {
                    file_type.is_dir() || (file_type.is_symlink() && entry.path().is_dir())
                })
                .unwrap_or(false);

            if !is_directory && images_only && !is_supported_image_file(name) {
                continue;
            }

            let display_name = if is_directory {
                format!("{name}/")
            } else {
                name.to_owned()
            };
            let insert_value = format!("{typed_dir}{display_name}");

            matches.push((
                is_prefix_match,
                PathCandidate {
                    display_name,
                    insert_value,
                    is_directory,
                },
            ));
        }

        matches.sort_by(|(left_prefix, left), (right_prefix, right)| {
            right_prefix.cmp(left_prefix).then_with(|| {
                left.display_name
                    .to_ascii_lowercase()
                    .cmp(&right.display_name.to_ascii_lowercase())
            })
        });

        matches
            .into_iter()
            .take(limit)
            .map(|(_, candidate)| candidate)
            .collect()
    }
}

/// Converts a chosen filesystem path into a Markdown-friendly forward-slash path relative to
/// `base_dir` when within `base_dir` or up to two parent directories above it.
#[cfg(not(target_family = "wasm"))]
pub(super) fn relative_path_for_document(selected: &Path, base_dir: Option<&Path>) -> String {
    if let Some(base) = base_dir {
        if let Ok(relative) = selected.strip_prefix(base) {
            return path_to_forward_slashes(relative);
        }
        let mut ancestor = base;
        for depth in 1..=2 {
            let Some(parent) = ancestor.parent() else {
                break;
            };
            ancestor = parent;
            if let Ok(relative) = selected.strip_prefix(ancestor) {
                let prefix = "../".repeat(depth);
                return format!("{prefix}{}", path_to_forward_slashes(relative));
            }
        }
    }
    path_to_forward_slashes(selected)
}

#[cfg(not(target_family = "wasm"))]
fn path_to_forward_slashes(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;

    #[test]
    fn detects_local_path_queries_and_ignores_urls_and_anchors() {
        assert!(!is_local_path_query(""));
        assert!(!is_local_path_query("   "));
        assert!(!is_local_path_query("#section"));
        assert!(!is_local_path_query("https://example.com/a.png"));
        assert!(!is_local_path_query("HTTP://example.com/a.png"));
        assert!(!is_local_path_query("data:image/png;base64,AAA"));
        assert!(!is_local_path_query("mailto:user@example.com"));

        assert!(is_local_path_query("./"));
        assert!(is_local_path_query("./assets/"));
        assert!(is_local_path_query("../images/logo"));
        assert!(is_local_path_query("arch"));
    }

    #[test]
    fn completes_image_files_svg_and_subdirectories() {
        let temp_dir = tempfile::tempdir().expect("temp dir");
        let assets_dir = temp_dir.path().join("assets");
        let nested_dir = assets_dir.join("diagrams");
        std::fs::create_dir_all(&nested_dir).expect("create nested dir");
        std::fs::write(assets_dir.join("architecture.png"), b"png").expect("write png");
        std::fs::write(assets_dir.join("diagram.svg"), b"<svg/>").expect("write svg");
        std::fs::write(assets_dir.join("notes.md"), b"# Notes").expect("write md");
        std::fs::write(assets_dir.join(".hidden.png"), b"png").expect("write hidden png");

        let image_hits = complete_local_paths("./assets/", Some(temp_dir.path()), true, 8);
        let image_names: Vec<&str> = image_hits
            .iter()
            .map(|item| item.display_name.as_str())
            .collect();
        assert_eq!(
            image_names,
            vec!["architecture.png", "diagram.svg", "diagrams/"]
        );
        assert_eq!(image_hits[0].insert_value, "./assets/architecture.png");
        assert!(image_hits[2].is_directory);

        let all_hits = complete_local_paths("./assets/", Some(temp_dir.path()), false, 8);
        let all_names: Vec<&str> = all_hits
            .iter()
            .map(|item| item.display_name.as_str())
            .collect();
        assert!(all_names.contains(&"notes.md"));
        assert!(!all_names.contains(&".hidden.png"));
    }

    #[test]
    fn formats_relative_paths_against_document_directory() {
        let temp_dir = tempfile::tempdir().expect("temp dir");
        let docs_dir = temp_dir.path().join("docs");
        let assets_dir = temp_dir.path().join("assets");
        let nested = docs_dir.join("img").join("chart.svg");
        let sibling = assets_dir.join("banner.png");

        assert_eq!(
            relative_path_for_document(&nested, Some(&docs_dir)),
            "img/chart.svg"
        );
        assert_eq!(
            relative_path_for_document(&sibling, Some(&docs_dir)),
            "../assets/banner.png"
        );
    }
}
