//! `catalog.json`: its types, its exact bytes and the rules for one catalog by itself.

use std::collections::{BTreeMap, BTreeSet};

use em_appkit::cfg::{AppId, MEMORY_MAX_KIB, MEMORY_MIN_KIB, NAME_MAX};
use em_manifest::from_hex_lower;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::app::{is_reserved, permissions_in_order};
use crate::page::{REASON_MAX, SHOTS_MAX, check_shown};
use crate::picture::PICTURE_MAX;
use crate::report::Finding;
use crate::tar::PACKAGE_MAX;
use crate::text;
use crate::version::Version;

/// The name of the catalog.
pub const CATALOG: &str = "catalog.json";
/// The name of its signature.
pub const SIGNATURE: &str = "catalog.json.sig";
/// The largest catalog, bytes.
pub const CATALOG_MAX: usize = 1024 * 1024;
/// Above this there is a notice: the catalog comes close to its limit, bytes.
pub const CATALOG_NOTICE: usize = 768 * 1024;
/// The highest number of a catalog.
pub const NUMBER_MAX: u32 = 999_999;
const FORMAT: u32 = 1;

/// The catalog. The fields of these types are in the order of the file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Catalog {
    /// 1.
    pub format: u32,
    /// One more than that of the last catalog.
    pub number: u32,
    /// When it was made, in UTC.
    pub created: String,
    /// The commit it was made from.
    pub commit: String,
    /// By id.
    pub apps: Vec<Listed>,
    /// By id and version.
    pub blocked: Vec<Blocked>,
    /// By id.
    pub retired: Vec<Retired>,
}

/// An app in the catalog.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[allow(missing_docs, reason = "docs/format.md describes these fields")]
pub struct Listed {
    pub id: String,
    pub name: String,
    pub author: String,
    pub summary: String,
    pub description: String,
    pub category: String,
    pub license: String,
    pub handhelds: Vec<String>,
    pub screenshots: Vec<FileRef>,
    pub versions: Vec<Release>,
}

/// A version of an app.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[allow(missing_docs, reason = "docs/format.md describes these fields")]
pub struct Release {
    pub version: String,
    pub api: u16,
    pub permissions: Vec<String>,
    pub memory_kib: u16,
    pub code_hash: String,
    pub published: String,
    pub package: FileRef,
}

/// A file, and the release that holds it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(missing_docs, reason = "docs/format.md describes these fields")]
pub struct FileRef {
    pub release: u32,
    pub name: String,
    pub size: u64,
    pub sha256: String,
}

/// A blocked version.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[allow(missing_docs, reason = "docs/format.md describes these fields")]
pub struct Blocked {
    pub id: String,
    pub version: String,
    pub code_hash: String,
    pub reason: String,
}

/// A retired id.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(missing_docs, reason = "docs/format.md describes these fields")]
pub struct Retired {
    pub id: String,
    pub reason: String,
}

/// The size and the hash of a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileFacts {
    /// Its bytes.
    pub size: u64,
    /// Their SHA-256, in hex.
    pub sha256: String,
}

impl FileFacts {
    /// Those of a file with these bytes.
    pub fn of(bytes: &[u8]) -> Self {
        Self {
            size: bytes.len() as u64,
            sha256: hex(&Sha256::digest(bytes)),
        }
    }

    /// Whether the catalog means this file.
    pub fn fit(&self, r: &FileRef) -> bool {
        self.size == r.size && self.sha256 == r.sha256
    }
}

/// `bytes` in lowercase hex.
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The name of an app's package.
pub fn package_name(id: &str, version: &str) -> String {
    format!("{id}-{version}.tar")
}

/// The name of an app's `k`-th screenshot, from 1.
pub fn shot_name(id: &str, k: usize) -> String {
    format!("{id}-{k}.png")
}

/// Whether `s` is a date and time as `2026-12-25T10:00:00Z`.
pub fn is_time(s: &str) -> bool {
    let two = |s: &str, max| number(s, 2).is_some_and(|n| n <= max);
    let Some((date, time)) = s.strip_suffix('Z').and_then(|s| s.split_once('T')) else {
        return false;
    };
    let time: Vec<_> = time.split(':').collect();
    is_date(date) && matches!(time[..], [h, m, s] if two(h, 23) && two(m, 59) && two(s, 59))
}

/// Whether `s` is a date as `2026-12-25`.
fn is_date(s: &str) -> bool {
    let [y, m, d] = s.split('-').collect::<Vec<_>>()[..] else {
        return false;
    };
    let (Some(y), Some(m), Some(d)) = (number(y, 4), number(m, 2), number(d, 2)) else {
        return false;
    };
    let leap = y % 4 == 0 && y % 100 != 0 || y % 400 == 0;
    let days = match m {
        2 => 28 + u32::from(leap),
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => return false,
    };
    y >= 2000 && (1..=days).contains(&d)
}

fn number(s: &str, digits: usize) -> Option<u32> {
    (s.len() == digits && s.bytes().all(|b| b.is_ascii_digit()))
        .then(|| s.parse().ok())
        .flatten()
}

/// Whether `s` is a commit: 40 lowercase hex digits.
pub fn is_commit(s: &str) -> bool {
    from_hex_lower::<20>(s.as_bytes()).is_some()
}

fn is_hash(s: &str) -> bool {
    from_hex_lower::<32>(s.as_bytes()).is_some()
}

/// Whether `keys` ascend, none twice.
fn ascending<K: Ord>(keys: impl Iterator<Item = K>) -> bool {
    let keys: Vec<_> = keys.collect();
    keys.windows(2).all(|w| w[0] < w[1])
}

/// A broken rule of the catalog.
pub fn bad(text: impl Into<String>) -> Finding {
    Finding::new("E_CATALOG", CATALOG, text)
}

impl Catalog {
    /// A catalog without apps.
    pub fn new(number: u32, created: &str, commit: &str) -> Self {
        Self {
            format: FORMAT,
            number,
            created: created.into(),
            commit: commit.into(),
            apps: Vec::new(),
            blocked: Vec::new(),
            retired: Vec::new(),
        }
    }

    /// The bytes of the file.
    pub fn to_bytes(&self) -> Vec<u8> {
        // Structs of numbers, strings and lists: there is nothing JSON cannot hold.
        let mut out = serde_json::to_vec(self).expect("a catalog is always JSON");
        out.push(b'\n');
        out
    }

    /// Reads and checks a catalog. Only the exact bytes this tool writes are accepted, so there is
    /// no second reading of any key, number or text. Verify the signature first.
    ///
    /// # Errors
    ///
    /// All that is wrong with it.
    pub fn parse(bytes: &[u8]) -> Result<Self, Vec<Finding>> {
        if bytes.len() > CATALOG_MAX {
            return Err(vec![bad(format!("is larger than {CATALOG_MAX} bytes"))]);
        }
        let catalog: Self = serde_json::from_slice(bytes).map_err(|e| vec![bad(e.to_string())])?;
        if catalog.to_bytes() != bytes {
            let text = "is not in the exact form this tool writes: compact JSON and one line feed";
            return Err(vec![bad(text)]);
        }
        let found = catalog.check();
        if found.is_empty() {
            Ok(catalog)
        } else {
            Err(found)
        }
    }

    /// The rules for one catalog by itself.
    pub fn check(&self) -> Vec<Finding> {
        let mut found = Vec::new();
        if self.format != FORMAT {
            // Nothing else is known about it.
            return vec![bad(format!("format {} is not {FORMAT}", self.format))];
        }
        if !(1..=NUMBER_MAX).contains(&self.number) {
            found.push(bad(format!("number is not 1 to {NUMBER_MAX}")));
        }
        if !is_time(&self.created) {
            found.push(bad("created is not a time such as 2026-12-25T10:00:00Z"));
        }
        if !is_commit(&self.commit) {
            found.push(bad("commit is not 40 lowercase hex digits"));
        }
        if !ascending(self.apps.iter().map(|a| &a.id)) {
            found.push(bad("apps are not sorted by id, or one is there twice"));
        }
        if !ascending(self.retired.iter().map(|r| &r.id)) {
            found.push(bad("retired is not sorted by id, or one is there twice"));
        }
        let key = |b: &Blocked| (b.id.clone(), Version::parse(&b.version));
        if !ascending(self.blocked.iter().map(key)) {
            found.push(bad(
                "blocked is not sorted by id and version, or one is there twice",
            ));
        }
        let mut names = BTreeSet::new();
        for app in &self.apps {
            if !names.insert(app.name.to_ascii_lowercase()) {
                found.push(bad(format!("{}: another app has the same name", app.id)));
            }
            let all = self.check_app(app).into_iter();
            found.extend(all.map(|t| bad(format!("{}: {t}", app.id))));
        }
        for b in &self.blocked {
            let what = format!("blocked {} {}", b.id, b.version);
            let known = self.release(&b.id, &b.version);
            if AppId::new(b.id.as_bytes()).is_none()
                || Version::parse(&b.version).is_none()
                || !is_hash(&b.code_hash)
                || known.is_some_and(|r| r.code_hash != b.code_hash)
            {
                found.push(bad(format!("{what}: id, version or codeHash is wrong")));
            }
            if let Err(why) = text::check(&b.reason, REASON_MAX, false) {
                found.push(bad(format!("{what}: reason {why}")));
            }
        }
        for r in &self.retired {
            if AppId::new(r.id.as_bytes()).is_none() {
                found.push(bad(format!("retired {}: no such id can exist", r.id)));
            }
            if self.app(&r.id).is_some() {
                found.push(bad(format!("{} is in apps and in retired", r.id)));
            }
            if let Err(why) = text::check(&r.reason, REASON_MAX, false) {
                found.push(bad(format!("retired {}: reason {why}", r.id)));
            }
        }
        found
    }

    fn check_app(&self, app: &Listed) -> Vec<String> {
        let shown = check_shown(
            &app.author,
            &app.summary,
            &app.description,
            &app.category,
            &app.handhelds,
        );
        let mut found = shown.err().unwrap_or_default();
        if AppId::new(app.id.as_bytes()).is_none() || is_reserved(&app.id) {
            found.push("no such id can exist".into());
        }
        if app.name.len() > NAME_MAX || text::check(&app.name, NAME_MAX, false).is_err() {
            found.push("no app can have this name".into());
        }
        if text::check(&app.license, 64, false).is_err() {
            found.push("license is wrong".into());
        }
        if !(1..=SHOTS_MAX).contains(&app.screenshots.len()) {
            found.push(format!("there are not 1 to {SHOTS_MAX} screenshots"));
        }
        for (i, shot) in app.screenshots.iter().enumerate() {
            if !self.good_ref(shot, &shot_name(&app.id, i + 1), PICTURE_MAX) {
                found.push(format!("screenshot {} is wrong", i + 1));
            }
        }
        if app.versions.is_empty() {
            found.push("there is no version".into());
        }
        if !ascending(
            app.versions
                .iter()
                .rev()
                .map(|r| Version::parse(&r.version)),
        ) {
            found.push("versions are not newest first, or one is there twice".into());
        }
        for r in &app.versions {
            let memory = MEMORY_MIN_KIB..=MEMORY_MAX_KIB;
            let good = Version::parse(&r.version).is_some()
                && r.api > 0
                && permissions_in_order(&r.permissions)
                && memory.contains(&r.memory_kib)
                && is_hash(&r.code_hash)
                && is_date(&r.published)
                && self.good_ref(&r.package, &package_name(&app.id, &r.version), PACKAGE_MAX);
            if !good {
                found.push(format!("a field of version {} is wrong", r.version));
            }
        }
        found
    }

    fn good_ref(&self, r: &FileRef, name: &str, max: usize) -> bool {
        (1..=self.number).contains(&r.release)
            && r.name == name
            && (1..=max as u64).contains(&r.size)
            && is_hash(&r.sha256)
    }

    /// The app with this id.
    pub fn app(&self, id: &str) -> Option<&Listed> {
        self.apps.iter().find(|a| a.id == id)
    }

    /// This version of an app, compared as numbers.
    pub fn release(&self, id: &str, version: &str) -> Option<&Release> {
        let version = Version::parse(version)?;
        let all = &self.app(id)?.versions;
        all.iter()
            .find(|r| Version::parse(&r.version) == Some(version))
    }

    /// The version that has this hash, and its app.
    pub fn with_hash(&self, code_hash: &str) -> Option<(&Listed, &Release)> {
        let all = self.apps.iter();
        all.flat_map(|a| a.versions.iter().map(move |r| (a, r)))
            .find(|(_, r)| r.code_hash == code_hash)
    }

    /// Whether this id is retired.
    pub fn is_retired(&self, id: &str) -> bool {
        self.retired.iter().any(|r| r.id == id)
    }

    /// The files of this catalog's own release, by name.
    pub fn files(&self) -> BTreeMap<&str, Wanted<'_>> {
        let mut out = BTreeMap::new();
        for app in &self.apps {
            for release in &app.versions {
                out.insert(&*release.package.name, Wanted::Package { app, release });
            }
            for shot in &app.screenshots {
                out.insert(&*shot.name, Wanted::Picture(shot));
            }
        }
        out.retain(|_, w| w.file().release == self.number);
        out
    }
}

/// What a file of a release is for.
#[derive(Clone, Copy, Debug)]
#[allow(missing_docs, reason = "the names say it")]
pub enum Wanted<'a> {
    Package {
        app: &'a Listed,
        release: &'a Release,
    },
    Picture(&'a FileRef),
}

impl<'a> Wanted<'a> {
    /// The reference to it.
    pub fn file(&self) -> &'a FileRef {
        match self {
            Self::Package { release, .. } => &release.package,
            Self::Picture(r) => r,
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn file(release: u32, name: &str) -> FileRef {
        FileRef {
            release,
            name: name.into(),
            size: 9,
            sha256: "ab".repeat(32),
        }
    }

    pub(crate) fn release(id: &str, version: &str, number: u32) -> Release {
        Release {
            version: version.into(),
            api: 1,
            permissions: vec!["fullscreen".into()],
            memory_kib: 256,
            code_hash: "cd".repeat(32),
            published: "2026-01-02".into(),
            package: file(number, &package_name(id, version)),
        }
    }

    pub(crate) fn listed(id: &str, version: &str, number: u32) -> Listed {
        Listed {
            id: id.into(),
            name: format!("App {id}"),
            author: "Jane".into(),
            summary: "A test.".into(),
            description: "A\ntest.".into(),
            category: "tools".into(),
            license: "MIT".into(),
            handhelds: vec!["lilygo-tdeck".into()],
            screenshots: vec![file(number, &shot_name(id, 1))],
            versions: vec![release(id, version, number)],
        }
    }

    pub(crate) fn catalog(number: u32) -> Catalog {
        let created = format!("2026-01-02T03:04:{number:02}Z");
        let mut c = Catalog::new(number, &created, &"1".repeat(40));
        c.apps = vec![listed("A", "1.0", 1), listed("B", "1.0", 1)];
        c
    }

    #[test]
    fn bytes_round_trip() {
        let mut c = catalog(3);
        c.blocked.push(Blocked {
            id: "A".into(),
            version: "1.0".into(),
            code_hash: "cd".repeat(32),
            reason: "bad \"é\"".into(),
        });
        c.retired.push(Retired {
            id: "OLD".into(),
            reason: "gone".into(),
        });
        assert_eq!(Catalog::parse(&c.to_bytes()).unwrap(), c);
    }

    #[test]
    fn only_the_exact_form_is_read() {
        let good = String::from_utf8(catalog(1).to_bytes()).unwrap();
        for (from, to) in [
            ("{\"format\":1,", "{\"format\":1,\"format\":1,"),
            ("{\"format\":1,", "{ \"format\":1,"),
            ("{\"format\":1,", "{\"format\":1.0,"),
            ("{\"format\":1,", "{\"format\":1,\"extra\":2,"),
            ("{\"format\":1,", "{"),
            ("\"number\":1", "\"number\":null"),
            ("\"api\":1", "\"api\":-1"),
            ("\"api\":1", "\"api\":70000"),
            ("Jane", "\\u004aane"),
            ("\"summary\"", "\"author\":\"x\",\"summary\""),
            ("\n", ""),
            ("\n", "\n\n"),
        ] {
            let text = good.replacen(from, to, 1);
            assert_ne!(text, good);
            assert!(Catalog::parse(text.as_bytes()).is_err(), "{to}");
        }
        assert!(Catalog::parse(&vec![b' '; CATALOG_MAX + 1]).is_err());
    }

    #[test]
    fn schema() {
        assert_eq!(catalog(1).check(), []);
        type Change = fn(&mut Catalog);
        let changes: [Change; 27] = [
            |c| c.format = 2,
            |c| c.number = 0,
            |c| c.number = NUMBER_MAX + 1,
            |c| c.created = "2026-02-29T00:00:00Z".into(),
            |c| c.commit = "A".repeat(40),
            |c| c.apps.swap(0, 1),
            |c| c.apps[1] = c.apps[0].clone(),
            |c| c.apps[1].name = "aPP a".into(),
            |c| c.apps[0].name = "a\nb".into(),
            |c| c.apps[0].author = String::new(),
            |c| c.apps[0].handhelds.clear(),
            |c| c.apps[0].screenshots.clear(),
            |c| c.apps[0].screenshots[0].name = "A-2.png".into(),
            |c| c.apps[0].screenshots[0].release = 2,
            |c| c.apps[0].screenshots[0].size = 1 << 20,
            |c| c.apps[0].versions.clear(),
            |c| c.apps[0].versions[0].version = "1".into(),
            |c| c.apps[0].versions[0].package.name = "../A-1.0.tar".into(),
            |c| c.apps[0].versions[0].package.release = 0,
            |c| c.apps[0].versions[0].package.sha256 = "AB".repeat(32),
            |c| c.apps[0].versions[0].permissions = vec!["root".into()],
            |c| c.apps[0].versions[0].published = "2026-13-01".into(),
            |c| c.apps[0].versions[0].memory_kib = 1,
            |c| c.apps[0].versions.push(release("A", "1.1", 1)),
            |c| c.apps[0].versions.push(release("A", "1.0.0", 1)),
            |c| {
                c.retired.push(Retired {
                    id: "A".into(),
                    reason: "x".into(),
                })
            },
            |c| {
                c.blocked.push(Blocked {
                    id: "A".into(),
                    version: "1.0".into(),
                    code_hash: "ee".repeat(32),
                    reason: "x".into(),
                });
            },
        ];
        for (i, change) in changes.iter().enumerate() {
            let mut c = catalog(1);
            change(&mut c);
            assert!(!c.check().is_empty(), "change {i}");
        }
    }

    #[test]
    fn times() {
        for good in ["2026-12-25T10:00:00Z", "2028-02-29T23:59:59Z"] {
            assert!(is_time(good), "{good}");
        }
        for bad in [
            "",
            "2026-12-25",
            "2026-12-25T10:00:00",
            "2026-12-25T10:00:00+00:00",
            "2026-12-25T24:00:00Z",
            "2026-12-25T10:00Z",
            "2026-00-25T10:00:00Z",
            "2026-04-31T10:00:00Z",
            "2026-1-25T10:00:00Z",
            "2100-02-29T10:00:00Z",
            "2026-12-25T10:00:60Z",
            "2026-12-25T10:00:00.0Z",
        ] {
            assert!(!is_time(bad), "{bad}");
        }
    }
}
