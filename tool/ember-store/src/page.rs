//! The rules for what the store shows about an app.

use std::collections::BTreeSet;

use crate::text;

/// The most characters of the reason for a block or a retirement.
pub const REASON_MAX: usize = 200;
/// The categories.
pub const CATEGORIES: [&str; 4] = ["games", "messages", "tools", "other"];
/// The handhelds.
pub const HANDHELDS: [&str; 1] = ["lilygo-tdeck"];
/// The most screenshots of an app.
pub const SHOTS_MAX: usize = 3;

/// Checks the text of the author, the summary, the description and the category.
///
/// # Errors
///
/// What is wrong, in words that begin with the field.
pub fn check_shown(
    author: &str,
    summary: &str,
    description: &str,
    category: &str,
    handhelds: &[String],
) -> Result<(), Vec<String>> {
    let mut found = Vec::new();
    for (field, s, max, lines) in [
        ("author", author, 40, false),
        ("summary", summary, 80, false),
        ("description", description, 1000, true),
    ] {
        if let Err(why) = text::check(s, max, lines) {
            found.push(format!("{field} {why}"));
        }
    }
    if !CATEGORIES.contains(&category) {
        found.push(format!("category is not one of {}", CATEGORIES.join(", ")));
    }
    let distinct: BTreeSet<_> = handhelds.iter().collect();
    let known = handhelds.iter().all(|h| HANDHELDS.contains(&h.as_str()));
    if handhelds.is_empty() || !known || distinct.len() != handhelds.len() {
        found.push(format!(
            "handhelds is not a list of {}",
            HANDHELDS.join(", ")
        ));
    }
    if found.is_empty() { Ok(()) } else { Err(found) }
}
