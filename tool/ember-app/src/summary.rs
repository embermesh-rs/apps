//! The Markdown for people: what the owner reads before a catalog is signed.
//!
//! What the tool knows comes first. What strangers wrote follows in a block of its own, as text in
//! which nothing can be a link, a mention or HTML, and in which every line has a mark at its start.

use std::collections::BTreeSet;
use std::fmt::Write;

use ember_store::catalog::{
    CATALOG_MAX, CATALOG_NOTICE, Catalog, FileFacts, Listed, Release, Wanted,
};
use ember_store::report::{Error, Finding};
use ember_store::succession;
use ember_store::text::{code_span, html};

use crate::history::Last;
use crate::plan::{Next, Repo};

/// The largest summary, bytes. GitHub shows none of one that is larger than 1 MiB.
pub const SUMMARY_MAX: usize = 900 * 1024;

/// The characters after which a quoted line goes on in the next one, so that nobody has to scroll to the
/// side to see all of it.
const LINE_MAX: usize = 100;

/// What is written while a text is made from its parts.
#[derive(Default)]
struct Out {
    facts: String,
    text: String,
}

/// Adds a line. Writing to a string cannot fail.
macro_rules! line {
    ($to:expr, $($arg:tt)*) => {{ let _ = writeln!($to, $($arg)*); }};
}

/// The characters outside ASCII in `s`, each once: letters that look like others are among them.
fn not_ascii(s: &str) -> Option<String> {
    let all: BTreeSet<char> = s.chars().filter(|c| !c.is_ascii()).collect();
    let all: Vec<_> = all
        .iter()
        .map(|c| format!("U+{:04X}", u32::from(*c)))
        .collect();
    (!all.is_empty()).then(|| all.join(", "))
}

/// `line` in pieces of at most [`LINE_MAX`] characters, at least one.
fn pieces(line: &str) -> impl Iterator<Item = &str> {
    let mut rest = Some(line);
    std::iter::from_fn(move || {
        let all = rest.take()?;
        let Some((at, _)) = all.char_indices().nth(LINE_MAX) else {
            return Some(all);
        };
        let (piece, more) = all.split_at(at);
        rest = Some(more);
        Some(piece)
    })
}

impl Out {
    /// Sets text of the repository apart. `what` is from the tool.
    fn quote(&mut self, what: &str, old: Option<&str>, new: &str) {
        line!(self.text, "{what}");
        for (mark, value) in [("-", old), ("+", Some(new))] {
            for part in value.iter().flat_map(|v| v.split('\n')) {
                // The second character is a space only where a line of the text begins, and no text can
                // change that.
                let mut goes_on = ' ';
                for piece in pieces(part) {
                    line!(self.text, "{mark}{goes_on}{}", html(piece));
                    goes_on = '~';
                }
            }
        }
        self.text.push('\n');
    }

    /// A fact about new text, if it needs one, and the text.
    fn changed(&mut self, id: &str, field: &str, old: Option<&str>, new: &str) {
        let state = match old {
            Some(_) => format!("the {field} has changed"),
            None => format!("the {field} is new"),
        };
        match not_ascii(new) {
            Some(all) => line!(
                self.facts,
                "- `{id}`: {state}; **characters outside ASCII**: {all}"
            ),
            None if old.is_some() => line!(self.facts, "- `{id}`: {state}"),
            None => {}
        }
        self.quote(&format!("{id}: {field}"), old, new);
    }
}

fn list(all: &[String]) -> String {
    if all.is_empty() {
        "none".into()
    } else {
        all.join(", ")
    }
}

/// What `a` has and `b` has not.
fn without(a: &[String], b: &[String]) -> Vec<String> {
    a.iter().filter(|p| !b.contains(p)).cloned().collect()
}

fn version(out: &mut Out, id: &str, new: &Release, old: Option<&Release>) {
    let after = old.map_or_else(|| "a new app".into(), |o| format!("after {}", o.version));
    line!(
        out.facts,
        "- `{id}`: version {}, {after}; api {}, memory {} KiB, permissions: {}; code hash `{}`",
        new.version,
        new.api,
        new.memory_kib,
        list(&new.permissions),
        new.code_hash
    );
    let known = old.map_or(&[][..], |o| &o.permissions);
    let (more, less) = (
        without(&new.permissions, known),
        without(known, &new.permissions),
    );
    if !more.is_empty() {
        line!(out.facts, "- `{id}`: **new permissions**: {}", list(&more));
    }
    if !less.is_empty() {
        line!(out.facts, "- `{id}`: permissions given up: {}", list(&less));
    }
    let Some(old) = old else { return };
    if old.api != new.api {
        line!(
            out.facts,
            "- `{id}`: api {} instead of {}",
            new.api,
            old.api
        );
    }
    if old.memory_kib != new.memory_kib {
        let (new, old) = (new.memory_kib, old.memory_kib);
        line!(out.facts, "- `{id}`: memory {new} KiB instead of {old} KiB");
    }
}

fn app(out: &mut Out, new: &Listed, old: Option<&Listed>, last: &Last, repo: &Repo) {
    let id = &new.id;
    let known = old.map_or(&[][..], |o| &o.versions);
    // Newest first: the version that one comes after is the next in the list.
    for (i, v) in new.versions.iter().enumerate() {
        if !known.contains(v) {
            version(out, id, v, new.versions.get(i + 1));
        }
    }
    type Field = fn(&Listed) -> String;
    let fields: [(&str, Field); 7] = [
        ("name", |a| a.name.clone()),
        ("author", |a| a.author.clone()),
        ("summary", |a| a.summary.clone()),
        ("description", |a| a.description.clone()),
        ("category", |a| a.category.clone()),
        ("license", |a| a.license.clone()),
        ("handhelds", |a| a.handhelds.join(", ")),
    ];
    for (field, of) in fields {
        let (new, old) = (of(new), old.map(of));
        if old.as_ref() != Some(&new) {
            out.changed(id, field, old.as_deref(), &new);
        }
    }
    // A broken app has no store file to look at.
    let Some((_, page)) = repo.apps.get(id) else {
        return;
    };
    let past = last.pages.get(id);
    let owners = page.owners.join(", ");
    match past {
        Some(past) if past.owners != page.owners => {
            line!(out.facts, "- `{id}`: **the owners have changed**");
            let old = past.owners.join(", ");
            out.quote(&format!("{id}: owners"), Some(&old), &owners);
        }
        Some(_) => {}
        None => out.quote(&format!("{id}: owners"), None, &owners),
    }
    if past.is_some_and(|p| p.screenshots != page.screenshots) {
        line!(
            out.facts,
            "- `{id}`: the steps of the screenshots have changed"
        );
    }
}

fn pictures(out: &mut Out, new: &Listed, old: Option<&Listed>, next: &Next, packed: bool) {
    let id = &new.id;
    if !packed {
        if next.renders.contains(id) {
            line!(out.facts, "- `{id}`: new screenshots will be made");
        }
        return;
    }
    let known = old.map_or(&[][..], |o| &o.screenshots);
    if known == new.screenshots {
        return;
    }
    for (i, shot) in new.screenshots.iter().enumerate() {
        if known.get(i) != Some(shot) {
            line!(out.facts, "- `{id}`: screenshot {} is new", i + 1);
        }
    }
    for i in new.screenshots.len()..known.len() {
        line!(out.facts, "- `{id}`: screenshot {} is gone", i + 1);
    }
}

fn blocks_and_retirements(out: &mut Out, new: &Catalog, old: Option<&Catalog>) {
    for b in &new.blocked {
        let mut before = old.map_or(&[][..], |o| &o.blocked).iter();
        let before = before.find(|o| (&o.id, &o.version) == (&b.id, &b.version));
        let what = format!("{} {}", b.id, b.version);
        if before.is_none() {
            let hash = &b.code_hash;
            let source = if succession::confirmed(old, new, b) {
                ""
            } else {
                "; **no catalog confirmed this hash**: the app was retired before, and the hash is \
                 from `code_hash` in `store.toml`"
            };
            line!(
                out.facts,
                "- `{what}`: **blocked now, for good**; code hash `{hash}`{source}"
            );
        }
        if before.is_none_or(|o| o.reason != b.reason) {
            let old = before.map(|o| &*o.reason);
            out.changed(&what, "reason of the block", old, &b.reason);
        }
    }
    for r in &new.retired {
        let mut before = old.map_or(&[][..], |o| &o.retired).iter();
        let before = before.find(|o| o.id == r.id);
        if before.is_none() {
            let gone = match old.and_then(|o| o.app(&r.id)) {
                Some(_) => "it is not in the store any more",
                None => "it was not in the last catalog",
            };
            line!(out.facts, "- `{}`: **retired now, for good**; {gone}", r.id);
        }
        if before.is_none_or(|o| o.reason != r.reason) {
            let old = before.map(|o| &*o.reason);
            out.changed(&r.id, "reason of the retirement", old, &r.reason);
        }
    }
}

fn maintainers(out: &mut Out, repo: &Repo, last: &Last) {
    let now = &repo.store.maintainers;
    if last.maintainers.as_ref() == Some(now) {
        return;
    }
    let old = last.maintainers.as_ref().map(|m| m.join(", "));
    if old.is_some() {
        line!(
            out.facts,
            "- `store.toml`: **the maintainers have changed**"
        );
    }
    let what = "store.toml: maintainers";
    out.quote(what, old.as_deref(), &now.join(", "));
    if last.unknown_maintainers() {
        line!(
            out.facts,
            "- **Not compared**: `store.toml` at the commit of the last catalog cannot be read here, so \
             changed maintainers are not noticed. The maintainers now are below."
        );
    }
}

/// Every difference between the last catalog and `next`. `packed` is whether the pictures, the time and
/// the commit in `next` are real; `check` has stand-ins for them.
///
/// # Errors
///
/// It is larger than [`SUMMARY_MAX`].
pub fn changes(repo: &Repo, last: &Last, next: &Next, packed: bool) -> Result<String, Error> {
    let old = last.catalog.as_ref();
    let new = &next.catalog;
    let mut out = Out::default();
    if let (Some(key), Some(old)) = (&last.old_key, old) {
        line!(
            out.facts,
            "- `keys/catalog.pub`: **the signing key was replaced**; the last catalog is signed with the \
             old key `{key}`, and its `catalog.json` has the SHA-256 `{}`: **compare it with the last \
             run that you approved**",
            FileFacts::of(&old.to_bytes()).sha256
        );
    }
    maintainers(&mut out, repo, last);
    for a in &new.apps {
        let old = old.and_then(|o| o.app(&a.id));
        app(&mut out, a, old, last, repo);
        pictures(&mut out, a, old, next, packed);
    }
    blocks_and_retirements(&mut out, new, old);
    let unknown = last.unknown(repo.apps.keys());
    if !unknown.is_empty() {
        line!(
            out.facts,
            "- **Not compared**: the store files at the commit of the last catalog cannot be read \
             here, so changed owners and changed steps of screenshots are not noticed for: {}. Their \
             owners now are below.",
            unknown.join(", ")
        );
    }

    let title = if packed { "Pack" } else { "Check" };
    let state = match next.changed {
        true => "no errors",
        false => "nothing new, no errors",
    };
    let mut all = format!("### {title}: {state}\n\nFrom the tool:\n\n");
    if packed && next.changed {
        let (number, created, commit) = (new.number, &new.created, &new.commit);
        line!(
            all,
            "- catalog {number}, created {created}, from commit `{commit}`"
        );
    }
    match old {
        Some(o) => line!(
            all,
            "- the last catalog is {}, created {}, from commit `{}`",
            o.number,
            o.created,
            o.commit
        ),
        None => line!(all, "- there is no catalog before this one"),
    }
    if !next.changed {
        line!(
            all,
            "- the catalog would say nothing new, so nothing is published"
        );
    }
    let size = new.to_bytes().len();
    if size > CATALOG_NOTICE {
        line!(
            all,
            "- **`catalog.json` has {size} bytes**; more than {CATALOG_MAX} cannot be published"
        );
    }
    all += &out.facts;
    let files = new.files();
    let files = files
        .iter()
        .filter(|(_, w)| packed || matches!(w, Wanted::Package { .. }));
    for (name, w) in files {
        let (size, hash) = (w.file().size, &w.file().sha256);
        line!(all, "- new file `{name}`: {size} bytes, SHA-256 `{hash}`");
    }
    if !out.text.is_empty() {
        all += "\nFrom the repository, written by the authors and not by the tool; `-` is before, `+` is \
                now, and a line with `~` after that goes on from the one above:\n\n<pre>\n";
        all += &out.text;
        all += "</pre>\n";
    }
    let sha256 = |c: &Catalog| FileFacts::of(&c.to_bytes()).sha256;
    match old.filter(|_| !next.changed) {
        _ if !packed => line!(all, "\n`catalog.json` is only made when this is packed."),
        Some(o) => line!(
            all,
            "\nSHA-256 of the `catalog.json` that stays: `{}`",
            sha256(o)
        ),
        None => line!(all, "\nSHA-256 of `catalog.json`: `{}`", sha256(new)),
    }
    if all.len() > SUMMARY_MAX {
        let text = format!(
            "the summary of the changes would have {} bytes, more than {SUMMARY_MAX}: publish fewer \
             changes at once",
            all.len()
        );
        return Err(Error::rule("E_SUMMARY", "summary", text));
    }
    Ok(all)
}

/// Why it failed. Everything that comes from an app is in a code span.
pub fn failure(title: &str, why: &Error) -> String {
    let (state, all) = match why {
        Error::Rules(found) => ("failed", &found[..]),
        Error::Failed(_) => ("could not be done; see the log", &[][..]),
    };
    let mut out = format!("### {title}: {state}\n\n");
    for (i, f) in all.iter().enumerate() {
        let line = finding(f);
        // There must be room for the last line.
        if out.len() + line.len() > SUMMARY_MAX - 100 {
            line!(out, "- and {} more; see the log", all.len() - i);
            break;
        }
        out += &line;
    }
    out + "\n"
}

fn finding(f: &Finding) -> String {
    let (path, text) = (code_span(&f.path), code_span(&f.text));
    format!("- {} {path}: {text}\n", f.code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_lines_go_on_in_the_next() {
        let count = |n: usize| {
            pieces(&"\u{e9}".repeat(n))
                .map(|p| p.chars().count())
                .collect::<Vec<_>>()
        };
        assert_eq!(count(0), [0]);
        assert_eq!(count(LINE_MAX), [LINE_MAX]);
        assert_eq!(count(LINE_MAX + 1), [LINE_MAX, 1]);
        let mut out = Out::default();
        // The break comes before the escapes, so none of them is cut.
        let text = format!("{}<b>\n~ b", "a".repeat(LINE_MAX - 1));
        out.quote("x", Some(""), &text);
        let first = format!("{}&lt;", "a".repeat(LINE_MAX - 1));
        assert_eq!(out.text, format!("x\n- \n+ {first}\n+~b&gt;\n+ ~ b\n\n"));
    }
}
