use super::*;

const PREFERRED_SANS_FONTS: &[&str] = &[
    "IBM Plex Sans",
    "Inter",
    "Noto Sans",
    "Liberation Sans",
    "DejaVu Sans",
    "Ubuntu",
    "Roboto",
    "Helvetica",
    "Segoe UI",
    "Arial",
];

const PREFERRED_SERIF_FONTS: &[&str] = &[
    "Georgia",
    "Noto Serif",
    "Liberation Serif",
    "DejaVu Serif",
    "Times New Roman",
    "Times",
    "PT Serif",
    "Merriweather",
];

const PREFERRED_MONOSPACE_FONTS: &[&str] = &[
    "JetBrains Mono",
    "Fira Code",
    "Liberation Mono",
    "DejaVu Sans Mono",
    "Noto Sans Mono",
    "Ubuntu Mono",
    "Hack",
    "Source Code Pro",
    "Menlo",
    "Consolas",
    "Courier New",
];

static FONT_RESOLUTION_CACHE: OnceLock<RwLock<HashMap<String, SharedString>>> = OnceLock::new();

thread_local! {
    static LOCAL_FONT_CACHE: std::cell::RefCell<HashMap<String, SharedString>> =
        std::cell::RefCell::new(HashMap::new());
}

fn font_cache() -> &'static RwLock<HashMap<String, SharedString>> {
    FONT_RESOLUTION_CACHE.get_or_init(|| RwLock::new(HashMap::new()))
}

/// Clears the cached font-family resolution table (call after registering custom fonts via
/// `text_system().add_fonts(...)`).
pub fn clear_font_resolution_cache() {
    LOCAL_FONT_CACHE.with(|cache| cache.borrow_mut().clear());
    if let Ok(mut guard) = font_cache().write() {
        guard.clear();
    }
}

/// Scores how completely `family` resolves distinct Regular, Bold, Italic, and Bold-Italic faces.
///
/// GPUI falls back to a static Regular/Normal font stack when a requested family (such as Linux's
/// default `.SystemUIFont` -> `IBM Plex Sans`) is not installed, silently dropping bold and italic.
fn font_variant_score(family: &SharedString, window: &Window) -> u8 {
    let text_system = window.text_system();
    let probe = |weight: GpuiFontWeight, style: FontStyle| {
        text_system.resolve_font(&Font {
            family: family.clone(),
            features: FontFeatures::default(),
            fallbacks: Some(FontFallbacks::default()),
            weight,
            style,
        })
    };
    let regular = probe(GpuiFontWeight::NORMAL, FontStyle::Normal);
    let bold = probe(GpuiFontWeight::BOLD, FontStyle::Normal);
    let italic = probe(GpuiFontWeight::NORMAL, FontStyle::Italic);
    let bold_italic = probe(GpuiFontWeight::BOLD, FontStyle::Italic);

    let has_bold = bold != regular;
    let has_italic = italic != regular;
    let has_bold_italic = bold_italic != regular && bold_italic != bold && bold_italic != italic;

    match (has_bold, has_italic, has_bold_italic) {
        (true, true, true) => 3,
        (true, true, false) => 2,
        (false, true, _) => 1,
        _ => 0,
    }
}

fn find_best_installed(
    preferred: &[&str],
    installed: &[String],
    substring_filter: impl Fn(&str) -> bool,
    window: &Window,
) -> Option<SharedString> {
    let mut best: Option<(u8, SharedString)> = None;

    for target in preferred {
        if let Some(found) = installed
            .iter()
            .find(|name| name.eq_ignore_ascii_case(target))
        {
            let candidate = SharedString::from(found.clone());
            let score = font_variant_score(&candidate, window);
            if score >= 3 {
                return Some(candidate);
            }
            if best
                .as_ref()
                .is_none_or(|(best_score, _)| score > *best_score)
            {
                best = Some((score, candidate));
            }
        }
    }

    if best.as_ref().is_none_or(|(score, _)| *score < 2) {
        for found in installed {
            let lower = found.to_ascii_lowercase();
            if substring_filter(&lower) {
                let candidate = SharedString::from(found.clone());
                let score = font_variant_score(&candidate, window);
                if score >= 3 {
                    return Some(candidate);
                }
                if best
                    .as_ref()
                    .is_none_or(|(best_score, _)| score > *best_score)
                {
                    best = Some((score, candidate));
                }
            }
        }
    }

    best.map(|(_, family)| family)
}

fn resolve_sans_uncached(installed: &[String], window: &Window) -> SharedString {
    let system_default = SharedString::from(".SystemUIFont");
    let default_score = font_variant_score(&system_default, window);
    if default_score >= 3 {
        return system_default;
    }
    find_best_installed(
        PREFERRED_SANS_FONTS,
        installed,
        |lower| lower.contains("sans") && !lower.contains("mono"),
        window,
    )
    .or_else(|| find_best_installed(&[], installed, |_| true, window))
    .unwrap_or(system_default)
}

fn resolve_serif_uncached(installed: &[String], window: &Window) -> SharedString {
    find_best_installed(
        PREFERRED_SERIF_FONTS,
        installed,
        |lower| lower.contains("serif") && !lower.contains("sans"),
        window,
    )
    .unwrap_or_else(|| resolve_sans_uncached(installed, window))
}

fn resolve_monospace_uncached(installed: &[String], window: &Window) -> SharedString {
    find_best_installed(
        PREFERRED_MONOSPACE_FONTS,
        installed,
        |lower| lower.contains("mono"),
        window,
    )
    .unwrap_or_else(|| resolve_sans_uncached(installed, window))
}

fn metric_compatible_substitutes(lower_name: &str) -> Option<&'static [&'static str]> {
    match lower_name {
        "arial" | "helvetica" | "helvetica neue" => {
            Some(&["Liberation Sans", "Arimo", "Noto Sans", "DejaVu Sans"])
        }
        "calibri" | "carlito" | "segoe ui" | "san francisco" | "-apple-system" | "system-ui"
        | "inter" | "roboto" | "open sans" => {
            Some(&["Carlito", "Noto Sans", "Liberation Sans", "DejaVu Sans"])
        }
        "times new roman" | "times" => {
            Some(&["Liberation Serif", "Tinos", "Noto Serif", "DejaVu Serif"])
        }
        "georgia" | "cambria" | "garamond" | "palatino" | "baskerville" => Some(&[
            "Gelasio",
            "Caladea",
            "Noto Serif",
            "Liberation Serif",
            "DejaVu Serif",
        ]),
        "courier new" | "courier" => Some(&[
            "Liberation Mono",
            "Cousine",
            "DejaVu Sans Mono",
            "Noto Sans Mono",
        ]),
        "consolas" | "menlo" | "monaco" | "sf mono" | "fira code" | "jetbrains mono"
        | "source code pro" => Some(&[
            "JetBrains Mono",
            "Liberation Mono",
            "DejaVu Sans Mono",
            "Noto Sans Mono",
        ]),
        _ => None,
    }
}

/// Resolves a model font family name (generic aliases or concrete families) to an installed GPUI
/// font family with metric-compatible cross-OS substitution and bold/italic preservation.
pub fn resolve_font_family(requested: &str, window: &Window) -> SharedString {
    let trimmed = requested.trim();
    if let Some(cached) = LOCAL_FONT_CACHE.with(|cache| cache.borrow().get(trimmed).cloned()) {
        return cached;
    }

    let cache_key = trimmed.to_ascii_lowercase();

    if let Ok(guard) = font_cache().read()
        && let Some(cached) = guard.get(&cache_key)
    {
        let resolved = cached.clone();
        LOCAL_FONT_CACHE.with(|cache| {
            let mut map = cache.borrow_mut();
            if map.len() < 128 {
                map.insert(trimmed.to_owned(), resolved.clone());
            }
        });
        return resolved;
    }

    let installed = window.text_system().all_font_names();
    let resolved = if trimmed.is_empty()
        || trimmed == ".SystemUIFont"
        || cache_key == "sans-serif"
        || cache_key == "sans"
    {
        resolve_sans_uncached(&installed, window)
    } else if cache_key == "serif" {
        resolve_serif_uncached(&installed, window)
    } else if cache_key == "monospace" || cache_key == "mono" {
        resolve_monospace_uncached(&installed, window)
    } else if let Some(exact) = installed
        .iter()
        .find(|name| name.eq_ignore_ascii_case(trimmed))
    {
        SharedString::from(exact.clone())
    } else if let Some(substitutes) = metric_compatible_substitutes(&cache_key) {
        find_best_installed(substitutes, &installed, |_| false, window)
            .unwrap_or_else(|| resolve_sans_uncached(&installed, window))
    } else {
        resolve_sans_uncached(&installed, window)
    };

    // Skip caching when the font database is empty (for example, on WebAssembly before
    // bundled fonts are registered via `text_system().add_fonts(...)`).
    if !installed.is_empty()
        && let Ok(mut guard) = font_cache().write()
    {
        guard.insert(cache_key, resolved.clone());
    }
    resolved
}
