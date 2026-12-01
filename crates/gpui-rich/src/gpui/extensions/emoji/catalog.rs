use super::*;

fn map_unicode_group(group: emojis::Group) -> EmojiCategory {
    match group {
        emojis::Group::SmileysAndEmotion => EmojiCategory::Smileys,
        emojis::Group::PeopleAndBody => EmojiCategory::People,
        emojis::Group::AnimalsAndNature => EmojiCategory::Nature,
        emojis::Group::FoodAndDrink => EmojiCategory::Food,
        emojis::Group::TravelAndPlaces => EmojiCategory::Travel,
        emojis::Group::Activities => EmojiCategory::Activities,
        emojis::Group::Objects => EmojiCategory::Objects,
        emojis::Group::Symbols => EmojiCategory::Symbols,
        emojis::Group::Flags => EmojiCategory::Flags,
    }
}

fn slugify_name(name: &str) -> String {
    let mut slug = String::with_capacity(name.len());
    let mut last_was_sep = false;
    for character in name.chars() {
        if character.is_ascii_alphanumeric() {
            slug.push(character.to_ascii_lowercase());
            last_was_sep = false;
        } else if !last_was_sep && !slug.is_empty() {
            slug.push('_');
            last_was_sep = true;
        }
    }
    while slug.ends_with('_') {
        slug.pop();
    }
    slug
}

static DEFAULT_CATALOG_CACHE: OnceLock<Vec<EmojiEntry>> = OnceLock::new();

/// Returns the full official Unicode UTF-8 emoji catalog (~1,850+ emojis) with GitHub shortcodes,
/// CLDR display names, aliases, and categories.
pub fn default_emoji_catalog() -> Vec<EmojiEntry> {
    DEFAULT_CATALOG_CACHE
        .get_or_init(|| {
            emojis::iter()
                .map(|emoji| {
                    let mut shortcodes = emoji.shortcodes();
                    let primary_shortcode = shortcodes
                        .next()
                        .map(str::to_owned)
                        .unwrap_or_else(|| slugify_name(emoji.name()));
                    let aliases: Vec<SharedStr> = shortcodes.map(SharedStr::from).collect();
                    EmojiEntry::new(
                        emoji.as_str(),
                        primary_shortcode,
                        emoji.name(),
                        map_unicode_group(emoji.group()),
                    )
                    .with_aliases(aliases)
                })
                .collect()
        })
        .clone()
}
