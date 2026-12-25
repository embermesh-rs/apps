//! The store files `apps/<ID>.toml` and `store.toml`.

use std::collections::BTreeSet;

use em_appkit::cfg::AppId;
use em_ui::sim_app::device::Step;
use serde::Deserialize;

use ember_store::page::{REASON_MAX, SHOTS_MAX, check_shown};
use ember_store::report::Finding;
use ember_store::text;
use ember_store::version::Version;

/// The largest `apps/<ID>.toml` that is read, bytes.
pub const STORE_FILE_MAX: usize = 64 * 1024;
/// The largest `store.toml` that is read, bytes.
pub const STORE_TOML_MAX: usize = 1024 * 1024;
const OWNERS_MAX: usize = 5;
const STEPS_MAX: usize = 100;
const STEP_MAX: usize = 100;
const WAIT_MAX: u64 = 60_000;

/// What the store shows about an app.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
#[allow(missing_docs, reason = "docs/format.md has a table of these fields")]
pub struct StoreFile {
    pub author: String,
    pub owners: Vec<String>,
    pub summary: String,
    pub description: String,
    pub category: String,
    pub license: String,
    pub handhelds: Vec<String>,
    pub screenshots: Vec<String>,
}

/// The text of a store file. An editor on Windows ends lines with CR LF, which counts as a line feed.
pub(crate) fn text_of(bytes: &[u8]) -> Option<String> {
    Some(str::from_utf8(bytes).ok()?.replace("\r\n", "\n"))
}

/// Reads TOML; the error has the place but not the line itself.
fn parse<T: serde::de::DeserializeOwned>(path: &str, bytes: &[u8]) -> Result<T, Vec<Finding>> {
    let bad = |why: String| vec![Finding::new("E_TOML", path, why)];
    let s = text_of(bytes).ok_or_else(|| bad("the file is not UTF-8".into()))?;
    toml::from_str(&s).map_err(|e: toml::de::Error| {
        let line = e
            .span()
            .and_then(|at| s.get(..at.start))
            .map(|before| before.matches('\n').count() + 1);
        bad(match line {
            Some(n) => format!("line {n}: {}", e.message()),
            None => e.message().into(),
        })
    })
}

/// Whether `s` can be the login of a user on GitHub.
fn is_login(s: &str) -> bool {
    (1..=39).contains(&s.len())
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        && !s.starts_with('-')
        && !s.ends_with('-')
}

/// Whether the logins are valid, and none is there twice.
fn good_logins(list: &[String]) -> bool {
    let distinct: BTreeSet<_> = list.iter().map(|s| s.to_ascii_lowercase()).collect();
    distinct.len() == list.len() && list.iter().all(|s| is_login(s))
}

/// Whether `login` is in `list`, without case.
pub fn has_login(list: &[String], login: &str) -> bool {
    list.iter().any(|l| l.eq_ignore_ascii_case(login))
}

/// The steps in `lines`, and how many pictures they keep.
fn steps(lines: &[String]) -> Result<(Vec<Step>, usize), String> {
    if !(1..=STEPS_MAX).contains(&lines.len()) {
        return Err(format!("is not 1 to {STEPS_MAX} steps"));
    }
    let (mut out, mut shots) = (Vec::new(), 0);
    for (n, line) in lines.iter().enumerate() {
        let n = n + 1;
        if line.len() > STEP_MAX {
            return Err(format!("step {n} is longer than {STEP_MAX} bytes"));
        }
        // Its own error text has the whole list of steps.
        let parsed = Step::parse(line).map_err(|_| {
            format!("step {n} is unknown: {line:?}; `ember-app run` lists the steps")
        })?;
        for step in &parsed {
            match step {
                Step::Wait(ms) if *ms > WAIT_MAX => {
                    return Err(format!("step {n} waits longer than {WAIT_MAX}"));
                }
                Step::Shot(name) => {
                    shots += 1;
                    if shots > SHOTS_MAX || *name != shots.to_string() {
                        return Err(format!(
                            "step {n}: the shots are 1 to {SHOTS_MAX}, in this order"
                        ));
                    }
                }
                _ => {}
            }
        }
        out.extend(parsed);
    }
    if shots == 0 {
        return Err("has no shot".into());
    }
    Ok((out, shots))
}

impl StoreFile {
    /// Reads and checks the store file at `path`.
    ///
    /// # Errors
    ///
    /// All that is wrong with it.
    pub fn parse(path: &str, bytes: &[u8]) -> Result<Self, Vec<Finding>> {
        let file: Self = parse(path, bytes)?;
        let shown = check_shown(
            &file.author,
            &file.summary,
            &file.description,
            &file.category,
            &file.handhelds,
        );
        let mut found = shown.err().unwrap_or_default();
        if !(1..=OWNERS_MAX).contains(&file.owners.len()) || !good_logins(&file.owners) {
            found.push(format!(
                "owners is not 1 to {OWNERS_MAX} different GitHub logins"
            ));
        }
        // The lookup leaves out a `+` at the end, so compare the name.
        let id = spdx::license_id(&file.license).filter(|l| l.name == file.license);
        if !id.is_some_and(|l| l.is_osi_approved()) {
            found.push("license is not one SPDX id of an OSI approved licence".into());
        }
        if let Err(why) = steps(&file.screenshots) {
            found.push(format!("screenshots {why}"));
        }
        if found.is_empty() {
            return Ok(file);
        }
        let all = found.into_iter();
        Err(all.map(|t| Finding::new("E_STORE", path, t)).collect())
    }

    /// What the simulator does for the screenshots.
    pub fn steps(&self) -> Vec<Step> {
        steps(&self.screenshots).map_or_else(|_| Vec::new(), |s| s.0)
    }

    /// How many screenshots there are.
    pub fn shots(&self) -> usize {
        steps(&self.screenshots).map_or(0, |s| s.1)
    }
}

/// `store.toml`.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Store {
    /// Who may change everything.
    pub maintainers: Vec<String>,
    /// Versions that lose their approval.
    #[serde(default)]
    pub blocked: Vec<Block>,
    /// Ids that are never given out again.
    #[serde(default)]
    pub retired: Vec<Retire>,
}

/// A blocked version.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Block {
    /// The app.
    pub id: String,
    /// Its version.
    pub version: String,
    /// Why, for the user.
    pub reason: String,
    /// The version's hash. It is needed when an earlier catalog has retired the app already.
    pub code_hash: Option<String>,
}

/// A retired id.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Retire {
    /// The app.
    pub id: String,
    /// Why, for the user.
    pub reason: String,
}

impl Store {
    /// Reads and checks `store.toml`.
    ///
    /// # Errors
    ///
    /// All that is wrong with it.
    pub fn parse(bytes: &[u8]) -> Result<Self, Vec<Finding>> {
        let path = "store.toml";
        let store: Self = parse(path, bytes)?;
        let mut found = Vec::new();
        if store.maintainers.is_empty() || !good_logins(&store.maintainers) {
            found.push("maintainers is not a list of different GitHub logins".to_owned());
        }
        let mut seen = BTreeSet::new();
        for b in &store.blocked {
            let what = format!("blocked {} {}", b.id, b.version);
            let version = Version::parse(&b.version);
            if AppId::new(b.id.as_bytes()).is_none() || version.is_none() {
                found.push(format!("{what}: no such id or version can exist"));
            }
            if !seen.insert((&b.id, version)) {
                found.push(format!("{what}: is there twice"));
            }
            if let Err(why) = text::check(&b.reason, REASON_MAX, false) {
                found.push(format!("{what}: reason {why}"));
            }
            let hash = b.code_hash.as_ref();
            if hash.is_some_and(|h| em_manifest::from_hex_lower::<32>(h.as_bytes()).is_none()) {
                found.push(format!("{what}: code_hash is not 64 lowercase hex digits"));
            }
        }
        let mut seen = BTreeSet::new();
        for r in &store.retired {
            let what = format!("retired {}", r.id);
            if AppId::new(r.id.as_bytes()).is_none() {
                found.push(format!("{what}: no such id can exist"));
            }
            if !seen.insert(&r.id) {
                found.push(format!("{what}: is there twice"));
            }
            if let Err(why) = text::check(&r.reason, REASON_MAX, false) {
                found.push(format!("{what}: reason {why}"));
            }
        }
        if found.is_empty() {
            return Ok(store);
        }
        let all = found.into_iter();
        Err(all.map(|t| Finding::new("E_STORE", path, t)).collect())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) const GOOD: &str = r#"author = "Jane Doe"
owners = ["janedoe"]
summary = "A test."
description = """
Two
lines."""
category = "games"
license = "MIT"
handhelds = ["lilygo-tdeck"]
screenshots = ["wait 500", "shot 1", "right 2", "shot 2"]
"#;

    fn bad(from: &str, to: &str) -> String {
        let text = GOOD.replace(from, to);
        assert_ne!(text, GOOD, "{from}");
        let found = StoreFile::parse("apps/T.toml", text.as_bytes()).unwrap_err();
        assert_eq!(found.len(), 1, "{found:?}");
        found[0].to_string()
    }

    #[test]
    fn a_good_file() {
        let f = StoreFile::parse("apps/T.toml", GOOD.as_bytes()).unwrap();
        assert_eq!((f.shots(), f.steps().len()), (2, 5));
        assert_eq!(f.description, "Two\nlines.");
        let crlf = GOOD.replace('\n', "\r\n");
        assert_eq!(StoreFile::parse("x", crlf.as_bytes()), Ok(f));
        assert!(bad("Two\n", "Two\\r\n").contains("U+000D"));
        assert!(bad("A test.", "A   test.").contains("spaces in a row"));
    }

    #[test]
    fn fields_have_limits() {
        for (from, to, says) in [
            ("Jane Doe", "", "author"),
            ("Jane Doe", "a\\u202eb", "U+202E"),
            ("A test.", "a\\nb", "summary"),
            ("lines.", &"x".repeat(1000), "description"),
            ("\"janedoe\"", "", "owners"),
            ("janedoe", "jane doe", "owners"),
            ("janedoe", "-jane", "owners"),
            ("\"janedoe\"", "\"a\", \"A\"", "owners"),
            (
                "\"janedoe\"",
                "\"a\",\"b\",\"c\",\"d\",\"e\",\"f\"",
                "owners",
            ),
            ("games", "Games", "category"),
            ("MIT", "MIT+", "license"),
            ("MIT", "MIT OR Apache-2.0", "license"),
            ("MIT", "mit", "license"),
            ("MIT", "CC-BY-4.0", "license"),
            ("lilygo-tdeck", "other", "handhelds"),
            ("\"lilygo-tdeck\"", "", "handhelds"),
            ("author", "x = 1\nauthor", "unknown field"),
            ("category = \"games\"\n", "", "missing field"),
            ("category", "author = \"x\"\ncategory", "line 7"),
        ] {
            let shown = bad(from, to);
            assert!(shown.contains(says), "{to}: {shown}");
        }
        assert!(StoreFile::parse("x", b"\xff").is_err());
    }

    #[test]
    fn steps_have_limits() {
        let long = format!("type {}", "x".repeat(96));
        for (from, to) in [
            ("wait 500", "wait 60001"),
            ("wait 500", "jump"),
            ("wait 500", long.as_str()),
            ("shot 1", "shot 2"),
            ("shot 2", "shot 1"),
            ("shot 2", "shot ../2"),
        ] {
            assert!(bad(from, to).contains("screenshots"), "{to}");
        }
        let lines = |l: &[&str]| l.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert!(steps(&[]).is_err());
        assert!(steps(&lines(&["click"])).is_err());
        assert!(steps(&lines(&["shot 1", "shot 2", "shot 3", "shot 4"])).is_err());
        let mut many = lines(&["click"; 99]);
        many.push("shot 1".into());
        assert!(steps(&many).is_ok());
        many.push("click".into());
        assert!(steps(&many).is_err());
    }

    #[test]
    fn the_store_file_of_the_maintainers() {
        let hash = "0a".repeat(32);
        let good = format!(
            "maintainers = [\"Boss\"]\n[[blocked]]\nid = \"A\"\nversion = \"1.0\"\nreason = \"x\"\n\
             code_hash = \"{hash}\"\n[[retired]]\nid = \"B\"\nreason = \"y\"\n"
        );
        let store = Store::parse(good.as_bytes()).unwrap();
        assert!(has_login(&store.maintainers, "boSS") && !has_login(&store.maintainers, "bos"));
        let twice = "\n[[blocked]]\nid = \"A\"\nversion = \"1.0.0\"\nreason = \"x\"\n";
        assert!(Store::parse((good.clone() + twice).as_bytes()).is_err());
        let twice = "\n[[retired]]\nid = \"B\"\nreason = \"x\"\n";
        assert!(Store::parse((good.clone() + twice).as_bytes()).is_err());
        for (from, to) in [
            ("\"Boss\"", ""),
            ("\"A\"", "\"../A\""),
            ("\"1.0\"", "\"1\""),
            ("\"x\"", "\"\""),
            ("\"y\"", "\"a\\nb\""),
            ("0a0a", "0A0A"),
            ("reason = \"y\"", "why = \"y\""),
        ] {
            let text = good.replacen(from, to, 1);
            assert_ne!(text, good);
            assert!(Store::parse(text.as_bytes()).is_err(), "{to}");
        }
    }
}
