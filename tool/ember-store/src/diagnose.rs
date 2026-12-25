//! What is probably wrong with an `APP.CFG` that the handheld's own code has refused. That code only
//! says yes or no, and it alone decides: this is asked after a no, to help the author.

use em_appkit::cfg::{API, AppId, CFG_MAX, MEMORY_MAX_KIB, MEMORY_MIN_KIB, NAME_MAX, VERSION_MAX};

use crate::app::{PERMISSIONS, WHAT_AN_ID_IS};
use crate::version::{self, Version};

/// The keys that must be there.
const NEEDED: [&str; 4] = ["api", "id", "name", "version"];
/// The others.
const OPTIONAL: [&str; 2] = ["permissions", "memory"];
/// The most mistakes that are told at once.
const TOLD_MAX: usize = 10;

/// The likely mistakes in `text`, the `APP.CFG` of the app in `folder`, in words that begin with the
/// line where there is one. Empty when nothing was recognized.
pub fn app_cfg(text: &[u8], folder: &str) -> Vec<String> {
    if text.is_empty() {
        return vec!["the file is empty".into()];
    }
    if text.len() > CFG_MAX {
        let all = text.len();
        return vec![format!("the file has {all} bytes, more than {CFG_MAX}")];
    }
    if text.starts_with(b"\xff\xfe") || text.starts_with(b"\xfe\xff") {
        return vec!["the file is UTF-16: save it as UTF-8 without a byte order mark".into()];
    }
    let mut found = Vec::new();
    let text = match text.strip_prefix(b"\xef\xbb\xbf") {
        Some(rest) => {
            let why = "line 1: starts with an invisible byte order mark: save the file as UTF-8 \
                       without it";
            found.push(why.into());
            rest
        }
        None => text,
    };
    let text = String::from_utf8_lossy(text);
    // The keys so far, and their lines.
    let mut seen: Vec<(&str, usize)> = Vec::new();
    for (i, line) in text.split_inclusive('\n').enumerate() {
        let n = i + 1;
        // A CR is part of a line end only before an LF.
        let line = match line.strip_suffix('\n') {
            Some(line) => line.strip_suffix('\r').unwrap_or(line),
            None => line,
        };
        // A line with another mistake still has its key.
        let key = line.split('=').next().unwrap_or_default().trim();
        let first = seen.iter().find(|s| s.0 == key).map(|s| s.1);
        let known = NEEDED.contains(&key) || OPTIONAL.contains(&key);
        if known && line.contains('=') && first.is_none() {
            seen.push((key, n));
        }
        let why = match (wrong_line(line, folder), first) {
            (Some(why), _) => why,
            (None, Some(first)) if line.contains('=') => {
                format!("{key} is there already, in line {first}")
            }
            (None, _) => continue,
        };
        found.push(format!("line {n}: {why}"));
    }
    for key in NEEDED {
        if !seen.iter().any(|s| s.0 == key) {
            found.push(format!("the line {key}=... is missing"));
        }
    }
    found.truncate(TOLD_MAX);
    found
}

/// The first mistake in a line by itself.
fn wrong_line(line: &str, folder: &str) -> Option<String> {
    if let Some(c) = line.chars().find(|c| !matches!(c, ' '..='~')) {
        return Some(match c {
            '\t' => "has a tab: use spaces in a name or a comment, and none anywhere else".into(),
            c => format!(
                "has the character U+{:04X}: only plain ASCII is allowed, also in comments",
                u32::from(c)
            ),
        });
    }
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    if line.trim().is_empty() {
        return Some("has only spaces: leave it empty".into());
    }
    if line.trim_start().starts_with('#') {
        return Some("has a space before the #".into());
    }
    let Some((key, value)) = line.split_once('=') else {
        return Some("is not key=value, and no comment, which starts with #".into());
    };
    if key != key.trim() || value.starts_with(' ') {
        return Some("has spaces before the key or around the =: write key=value".into());
    }
    if value.ends_with(' ') {
        return Some("has a space at its end".into());
    }
    match key {
        "api" => (decimal(value) != Some(API.into()))
            .then(|| format!("api is not {API}, the only one there is")),
        "id" if AppId::new(value.as_bytes()).is_none() => {
            Some(format!("id is not {WHAT_AN_ID_IS}"))
        }
        "id" => (value != folder)
            .then(|| format!("id is {value}, but the name of the folder is {folder}")),
        "name" => wrong_name(value),
        "version" => version_text(value),
        "permissions" => wrong_permissions(value),
        "memory" => {
            let range = u32::from(MEMORY_MIN_KIB)..=u32::from(MEMORY_MAX_KIB);
            (!decimal(value).is_some_and(|n| range.contains(&n))).then(|| {
                format!(
                    "memory is not a number from {MEMORY_MIN_KIB} to {MEMORY_MAX_KIB}: it is in KiB, \
                     without a unit"
                )
            })
        }
        _ => {
            let all = [&NEEDED[..], &OPTIONAL[..]].concat();
            let lower = key.to_ascii_lowercase();
            Some(match all.contains(&lower.as_str()) {
                true => format!("the key is written {lower}, in lower case"),
                false => format!("unknown key {key:?}; the keys are {}", all.join(", ")),
            })
        }
    }
}

/// A number as `APP.CFG` has it.
fn decimal(s: &str) -> Option<u32> {
    let digits = s.bytes().all(|b| b.is_ascii_digit()) && !s.starts_with('0');
    s.parse().ok().filter(|_| digits)
}

fn wrong_name(name: &str) -> Option<String> {
    let good = |c: char| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.');
    if name.is_empty() {
        return Some("name is empty".into());
    }
    if let Some(c) = name.chars().find(|c| !good(*c)) {
        return Some(format!(
            "name has the character {c} in it: only A-Z, a-z, 0-9, space, -, _ and . are allowed"
        ));
    }
    if name.len() > NAME_MAX {
        let all = name.len();
        return Some(format!("name has {all} characters, more than {NAME_MAX}"));
    }
    name.contains("  ")
        .then(|| "name has two spaces in a row".into())
}

/// What is wrong with a version, for the store or already for the handheld.
pub fn version_text(s: &str) -> Option<String> {
    if s.len() > VERSION_MAX {
        let all = s.len();
        return Some(format!(
            "version has {all} characters, more than {VERSION_MAX}"
        ));
    }
    (Version::parse(s).is_none()).then(|| format!("version is not {}", version::FORM))
}

fn wrong_permissions(list: &str) -> Option<String> {
    if list.is_empty() {
        return Some("permissions is empty: leave the line out when the app needs none".into());
    }
    let names: Vec<_> = list.split(',').collect();
    for (i, name) in names.iter().enumerate() {
        if name.contains(' ') || name.is_empty() {
            return Some("permissions are separated by one comma each, without spaces".into());
        }
        if !PERMISSIONS.iter().any(|(_, known)| known == name) {
            let all: Vec<_> = PERMISSIONS.iter().map(|p| p.1).collect();
            return Some(format!(
                "unknown permission {name:?}; they are {}",
                all.join(", ")
            ));
        }
        if names[..i].contains(name) {
            return Some(format!("the permission {name} is there twice"));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use em_appkit::cfg::{Broken, parse};

    use super::*;
    use crate::app::served;
    use crate::app::tests::id;

    const GOOD: &str =
        "# x\napi=1\nid=T\nname=A name\nversion=1.0\npermissions=contacts\nmemory=300\n";

    fn judge(text: &[u8]) -> Option<Broken> {
        parse(text, &id("T"), served()).err()
    }

    #[test]
    fn mistakes_are_named_with_their_line() {
        assert_eq!(app_cfg(GOOD.as_bytes(), "T"), [""; 0]);
        for (from, to, says) in [
            ("# x", "\u{feff}# x", "line 1: starts with an invisible"),
            ("# x", "# é", "line 1: has the character U+00E9"),
            ("# x", "  ", "line 1: has only spaces"),
            ("# x", " # x", "line 1: has a space before the #"),
            ("# x", "x", "line 1: is not key=value"),
            ("api=1", "api = 1", "line 2: has spaces"),
            ("api=1", "api= 1", "line 2: has spaces"),
            ("api=1", " api=1", "line 2: has spaces"),
            ("api=1", "api=1 ", "line 2: has a space at its end"),
            ("api=1", "api=\t1", "line 2: has a tab"),
            ("api=1", "api=01", "line 2: api is not 1"),
            ("api=1\n", "", "the line api=... is missing"),
            ("id=T\n", "", "the line id=... is missing"),
            ("name=A name\n", "", "the line name=... is missing"),
            ("version=1.0\n", "", "the line version=... is missing"),
            ("id=T", "id=t", "line 3: id is not 1 to 8"),
            ("id=T", "id=U", "line 3: id is U, but"),
            ("id=T", "ID=T", "line 3: the key is written id"),
            ("A name", "Bob's", "line 4: name has the character '"),
            ("A name", "", "line 4: name is empty"),
            ("A name", "A  name", "line 4: name has two spaces"),
            (
                "A name",
                &"x".repeat(25),
                "line 4: name has 25 characters, more than 24",
            ),
            ("=1.0", "=1.0 beta", "line 5: version is not major.minor"),
            (
                "=1.0",
                "=9999.9999.9999",
                "line 5: version has 14 characters, more than 12",
            ),
            ("contacts", "root", "line 6: unknown permission \"root\""),
            ("contacts", "", "line 6: permissions is empty"),
            (
                "contacts",
                "contacts, channels",
                "line 6: permissions are separated",
            ),
            (
                "contacts",
                "contacts,contacts",
                "line 6: the permission contacts is there twice",
            ),
            (
                "=300",
                "=255",
                "line 7: memory is not a number from 256 to 1024",
            ),
            ("=300", "=1025", "line 7: memory is not"),
            ("=300", "=300K", "line 7: memory is not"),
            ("memory", "author", "line 7: unknown key \"author\""),
            (
                "memory=300",
                "name=B",
                "line 7: name is there already, in line 4",
            ),
        ] {
            let text = GOOD.replacen(from, to, 1);
            assert_ne!(text, GOOD, "{from}");
            assert!(judge(text.as_bytes()).is_some(), "{text}");
            let found = app_cfg(text.as_bytes(), "T");
            assert!(
                found.iter().any(|f| f.starts_with(says)),
                "{says}: {found:?}"
            );
        }
        for (text, says) in [
            (&b""[..], "the file is empty"),
            (b"\xff\xfea\0", "the file is UTF-16"),
            (&[b'#'; CFG_MAX + 1], "the file has 1025 bytes"),
        ] {
            assert!(judge(text).is_some());
            let found = app_cfg(text, "T");
            assert!(found.len() == 1 && found[0].starts_with(says), "{found:?}");
        }
        assert_eq!(app_cfg(&b"x\n".repeat(500), "T").len(), TOLD_MAX);
    }

    /// With every byte replaced by others: what is refused has an explanation, and what is not
    /// refused has none.
    #[test]
    fn it_agrees_with_the_handheld() {
        for at in 0..GOOD.len() {
            for new in *b"\0\t\n\r #=,.0129AZaz'\x7f\xc3\xff" {
                let mut text = GOOD.as_bytes().to_vec();
                text[at] = new;
                let found = app_cfg(&text, "T");
                match judge(&text) {
                    None => {
                        // The store allows fewer versions.
                        let more = found.iter().filter(|f| !f.contains("version is not"));
                        assert_eq!(more.count(), 0, "{found:?}");
                    }
                    Some(_) => assert!(!found.is_empty(), "{:?}", String::from_utf8_lossy(&text)),
                }
            }
        }
    }
}
