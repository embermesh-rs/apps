//! The next catalog, from the apps in the repository and the last catalog.

use std::collections::{BTreeMap, BTreeSet};

use ember_store::app::App;
use ember_store::catalog::{
    Blocked, CATALOG, CATALOG_MAX, CATALOG_NOTICE, Catalog, FileFacts, FileRef, Listed, Release,
    Retired, bad, hex, package_name, shot_name,
};
use ember_store::report::Finding;
use ember_store::succession::{self, Previous};
use ember_store::version::Version;

use crate::history::Last;
use crate::store::{Block, Store, StoreFile};

const STORE: &str = "store.toml";

/// What the repository holds.
#[derive(Debug)]
pub struct Repo {
    /// The good apps, by id.
    pub apps: BTreeMap<String, (App, StoreFile)>,
    /// The ids of those that break a rule.
    pub broken: BTreeSet<String>,
    /// `store.toml`.
    pub store: Store,
}

/// The new screenshots, by app: all of an app, in their order. An app without any is not in it.
pub type Shots = BTreeMap<String, Vec<FileFacts>>;

/// The next catalog.
#[derive(Debug)]
pub struct Next {
    /// It.
    pub catalog: Catalog,
    /// The new packages, by name.
    pub packages: BTreeMap<String, Vec<u8>>,
    /// The apps that need new screenshots.
    pub renders: BTreeSet<String>,
    /// Whether it says anything new, or needs the signature of a new key.
    pub changed: bool,
    /// What is new, for people.
    pub notices: Vec<Finding>,
}

/// Whether `app` needs new screenshots: something they show or are made with is not as it was in the last
/// catalog. All others keep theirs, so a published app that has stopped working is in nobody's way.
pub fn needs_pictures(app: &App, page: &StoreFile, last: &Last) -> bool {
    let Some(old) = last.catalog.as_ref().and_then(|c| c.app(&app.id)) else {
        return true;
    };
    let package = FileFacts::of(&app.tar());
    let published = old
        .versions
        .first()
        .is_some_and(|n| package.fit(&n.package));
    let past = last.pages.get(&app.id);
    !published
        || page.handhelds != old.handhelds
        || page.shots() != old.screenshots.len()
        || past.is_some_and(|p| p.screenshots != page.screenshots)
}

/// Makes the catalog that follows the last one. Without `shots`, which only a rendering gives, there
/// are stand-ins for them: enough to check everything else.
///
/// # Errors
///
/// All rules it would break.
pub fn next(
    repo: &Repo,
    last: &Last,
    created: &str,
    commit: &str,
    shots: Option<&Shots>,
) -> Result<Next, Vec<Finding>> {
    let previous = last.catalog.as_ref();
    let number = previous.map_or(1, |p| p.number + 1);
    let mut plan = Plan {
        next: Next {
            catalog: Catalog::new(number, created, commit),
            packages: BTreeMap::new(),
            renders: BTreeSet::new(),
            changed: true,
            notices: Vec::new(),
        },
        found: same_names(repo),
    };
    for (id, (app, page)) in &repo.apps {
        if needs_pictures(app, page, last) {
            plan.next.renders.insert(id.clone());
        }
        plan.app(app, page, previous.and_then(|p| p.app(id)), shots);
    }
    // A broken app has findings of its own. It is not gone.
    for id in &repo.broken {
        let old = previous.and_then(|p| p.app(id));
        plan.next.catalog.apps.extend(old.cloned());
    }
    plan.next.catalog.apps.sort_by(|a, b| a.id.cmp(&b.id));
    plan.retired(repo, previous);
    for block in &repo.store.blocked {
        plan.block(block, previous);
    }
    plan.kept_blocks(&repo.store.blocked, previous);
    let order = |b: &Blocked| (b.id.clone(), Version::parse(&b.version));
    plan.next.catalog.blocked.sort_by_key(order);
    let Plan {
        mut next,
        mut found,
    } = plan;
    if !found.is_empty() {
        return Err(found);
    }
    if let Some(p) = previous {
        let mut same = next.catalog.clone();
        same.number = p.number;
        same.created.clone_from(&p.created);
        same.commit.clone_from(&p.commit);
        next.changed = same != *p || last.old_key.is_some();
    }
    let size = next.catalog.to_bytes().len();
    if size > CATALOG_NOTICE {
        let text = format!("has {size} bytes; more than {CATALOG_MAX} cannot be published");
        next.notices.push(Finding::new("N_SIZE", CATALOG, text));
    }
    if !next.changed {
        // Nothing will follow the last catalog.
        return Ok(next);
    }
    // The rules that signing and verifying check, on what was made here.
    if size > CATALOG_MAX {
        found.push(bad(format!("has {size} bytes, more than {CATALOG_MAX}")));
    }
    found.extend(next.catalog.check());
    let facts = |r: &FileRef| FileFacts {
        size: r.size,
        sha256: r.sha256.clone(),
    };
    let files = next.catalog.files();
    let files = files
        .iter()
        .map(|(n, w)| ((*n).to_owned(), facts(w.file())));
    let previous = previous.map_or(Previous::None, Previous::Catalog);
    found.extend(succession::check(previous, &next.catalog, &files.collect()));
    if found.is_empty() {
        Ok(next)
    } else {
        Err(found)
    }
}

/// Apps with the same name, ignoring case.
fn same_names(repo: &Repo) -> Vec<Finding> {
    let mut by_name: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for (app, _) in repo.apps.values() {
        let ids = by_name.entry(app.name.to_ascii_lowercase()).or_default();
        ids.push(&app.id);
    }
    let twice = by_name.values().filter(|ids| ids.len() > 1);
    let each = twice.flat_map(|ids| ids.iter().map(move |id| (*id, ids.join(", "))));
    each.map(|(id, all)| {
        let text = format!("these apps have the same name: {all}");
        Finding::new("E_NAME", format!("apps/{id}/APP.CFG"), text)
    })
    .collect()
}

struct Plan {
    next: Next,
    found: Vec<Finding>,
}

impl Plan {
    fn app(&mut self, app: &App, page: &StoreFile, old: Option<&Listed>, shots: Option<&Shots>) {
        let number = self.next.catalog.number;
        let path = format!("apps/{}", app.id);
        let mut versions = old.map_or_else(Vec::new, |o| o.versions.clone());
        let tar = app.tar();
        let facts = FileFacts::of(&tar);
        let newest = versions.first();
        let same = newest.is_some_and(|n| n.version == app.version && facts.fit(&n.package));
        if !same {
            let higher = |n: &Release| Version::parse(&app.version) > Version::parse(&n.version);
            if let Some(n) = newest.filter(|n| !higher(n)) {
                let text = format!(
                    "the package has changed, so version must be higher than {}",
                    n.version
                );
                let path = format!("{path}/APP.CFG");
                self.found.push(Finding::new("E_VERSION", path, text));
                return;
            }
            let known = newest.map_or(&[][..], |n| &n.permissions);
            let added: Vec<_> = app
                .permissions
                .iter()
                .filter(|p| !known.contains(p))
                .collect();
            let added: Vec<_> = added.into_iter().map(String::as_str).collect();
            let (code, text) = match newest {
                Some(n) => (
                    "N_VERSION",
                    format!("version {} after {}", app.version, n.version),
                ),
                None => ("N_APP", format!("a new app, version {}", app.version)),
            };
            self.next.notices.push(Finding::new(code, &path, text));
            if !added.is_empty() {
                let text = format!("asks for new permissions: {}", added.join(", "));
                self.next
                    .notices
                    .push(Finding::new("N_PERMISSIONS", &path, text));
            }
            let name = package_name(&app.id, &app.version);
            let release = Release {
                version: app.version.clone(),
                api: app.api,
                permissions: app.permissions.clone(),
                memory_kib: app.memory_kib,
                code_hash: hex(&app.code_hash),
                published: self.next.catalog.created.chars().take(10).collect(),
                package: file_ref(number, &name, facts),
            };
            versions.insert(0, release);
            self.next.packages.insert(name, tar);
        }
        let old_shots = old.map_or(&[][..], |o| &o.screenshots);
        let new = |facts: &[FileFacts]| {
            let each = facts.iter().enumerate();
            each.map(|(i, facts)| match old_shots.get(i) {
                // The same picture stays in its release.
                Some(old) if facts.fit(old) => old.clone(),
                _ => file_ref(number, &shot_name(&app.id, i + 1), facts.clone()),
            })
            .collect()
        };
        let renders = self.next.renders.contains(&app.id);
        let screenshots = match shots {
            Some(shots) => match shots.get(&app.id) {
                Some(facts) => new(facts),
                None if renders => {
                    let text = "new screenshots are needed, and there are none";
                    self.found.push(Finding::new("E_SHOTS", &path, text));
                    return;
                }
                None => old_shots.to_vec(),
            },
            None if renders => new(&vec![FileFacts::of(b"-"); page.shots()]),
            None => old_shots.to_vec(),
        };
        let listed = Listed {
            id: app.id.clone(),
            name: app.name.clone(),
            author: page.author.clone(),
            summary: page.summary.clone(),
            description: page.description.clone(),
            category: page.category.clone(),
            license: page.license.clone(),
            handhelds: page.handhelds.clone(),
            screenshots,
            versions,
        };
        if let Some(old) = old {
            if shots.is_some() && listed.screenshots != old.screenshots {
                let text = "the screenshots have changed";
                self.next.notices.push(Finding::new("N_PAGE", &path, text));
            }
            let page = |l: &Listed| Listed {
                screenshots: Vec::new(),
                versions: Vec::new(),
                ..l.clone()
            };
            if page(&listed) != page(old) {
                let text = "the text on the store page has changed";
                self.next.notices.push(Finding::new("N_PAGE", &path, text));
            }
        }
        self.next.catalog.apps.push(listed);
    }

    fn retired(&mut self, repo: &Repo, previous: Option<&Catalog>) {
        let retired: BTreeMap<_, _> = (repo.store.retired.iter())
            .map(|r| (r.id.as_str(), r))
            .collect();
        let before = previous.map_or(&[][..], |p| &p.retired);
        let was = |id: &str| before.iter().any(|r| r.id == id);
        for id in repo.apps.keys().chain(&repo.broken) {
            if retired.contains_key(id.as_str()) || was(id) {
                let text = "this id is retired and is never given out again";
                self.found
                    .push(Finding::new("E_RETIRED", format!("apps/{id}"), text));
            }
        }
        for old in before
            .iter()
            .filter(|r| !retired.contains_key(r.id.as_str()))
        {
            let text = format!("{} was retired and must stay in this list", old.id);
            self.found.push(Finding::new("E_RETIRED", STORE, text));
        }
        for old in previous.map_or(&[][..], |p| &p.apps) {
            let here = repo.apps.contains_key(&old.id) || repo.broken.contains(&old.id);
            if !here && !retired.contains_key(old.id.as_str()) {
                let text = format!("{} was published: bring it back or retire it", old.id);
                self.found.push(Finding::new("E_RETIRED", STORE, text));
            }
        }
        for r in retired.values() {
            if !was(&r.id) {
                let text = format!("{} is retired now", r.id);
                self.next
                    .notices
                    .push(Finding::new("N_RETIRED", STORE, text));
            }
            self.next.catalog.retired.push(Retired {
                id: r.id.clone(),
                reason: r.reason.clone(),
            });
        }
    }

    fn block(&mut self, b: &Block, previous: Option<&Catalog>) {
        let what = format!("blocked {} {}", b.id, b.version);
        let mut bad = |text: &str| {
            self.found
                .push(Finding::new("E_BLOCKED", STORE, format!("{what}: {text}")))
        };
        // A block stays as it was made. The version of a new one is in this catalog or, when its app is
        // retired in this one, in the last. When the last has its app as retired already, no catalog at
        // hand has the version, and the hash comes from the maintainer.
        let version = Version::parse(&b.version);
        let mut before = previous.map_or(&[][..], |p| &p.blocked).iter();
        let before = before
            .find(|o| o.id == b.id && Version::parse(&o.version) == version)
            .map(|o| (&o.version, &o.code_hash));
        let known = before.or_else(|| {
            (self.next.catalog.release(&b.id, &b.version))
                .or_else(|| previous?.release(&b.id, &b.version))
                .map(|r| (&r.version, &r.code_hash))
        });
        let retired = previous.is_some_and(|p| p.is_retired(&b.id));
        let (version, code_hash) = match (known, &b.code_hash) {
            (Some((_, known)), Some(given)) if known != given => {
                return bad("code_hash is not the hash of the published version");
            }
            (Some((version, hash)), _) => (version.clone(), hash.clone()),
            (None, Some(given)) if retired => (b.version.clone(), given.clone()),
            (None, None) if retired => {
                return bad(
                    "the app was retired in an earlier catalog, so the version's code_hash is needed",
                );
            }
            (None, _) => return bad("neither this catalog nor the last one has this version"),
        };
        let new = Blocked {
            id: b.id.clone(),
            version,
            code_hash,
            reason: b.reason.clone(),
        };
        if before.is_none() {
            let mut text = format!("{} {} is blocked now", new.id, new.version);
            if !succession::confirmed(previous, &self.next.catalog, &new) {
                if let Some(why) = succession::unconfirmed(previous, &self.next.catalog, &new) {
                    return bad(&why);
                }
                text += "; no catalog confirmed its code_hash";
            }
            self.next
                .notices
                .push(Finding::new("N_BLOCKED", STORE, text));
        }
        self.next.catalog.blocked.push(new);
    }

    /// Finds the blocks of the last catalog that `store.toml` does not have any more.
    fn kept_blocks(&mut self, blocks: &[Block], previous: Option<&Catalog>) {
        for old in previous.map_or(&[][..], |p| &p.blocked) {
            let version = Version::parse(&old.version);
            let same = |b: &Block| b.id == old.id && Version::parse(&b.version) == version;
            if !blocks.iter().any(same) {
                let text = format!(
                    "{0} {1} is blocked for good and must stay in this list; to make up for a wrong \
                     block, publish {0} with a version higher than {1}",
                    old.id, old.version
                );
                self.found.push(Finding::new("E_BLOCKED", STORE, text));
            }
        }
    }
}

fn file_ref(release: u32, name: &str, facts: FileFacts) -> FileRef {
    FileRef {
        release,
        name: name.into(),
        size: facts.size,
        sha256: facts.sha256,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::Past;
    use crate::samples::{id, sample};
    use crate::store::Retire;
    use crate::store::tests::GOOD;

    /// The last catalog, and store files at its commit that were as they are now.
    fn last(previous: Option<&Catalog>) -> Last {
        let page = StoreFile::parse("x", GOOD.as_bytes()).unwrap();
        let past = Past {
            owners: page.owners,
            screenshots: page.screenshots,
        };
        let apps = previous.iter().flat_map(|c| &c.apps);
        Last {
            catalog: previous.cloned(),
            pages: apps.map(|a| (a.id.clone(), past.clone())).collect(),
            maintainers: Some(vec!["boss".into()]),
            old_key: None,
        }
    }

    fn make_with(repo: &Repo, last: &Last, shots: Option<&Shots>) -> Result<Next, Vec<Finding>> {
        let second = last.catalog.as_ref().map_or(1, |c| c.number + 1);
        let created = format!("2026-01-02T03:04:{second:02}Z");
        next(repo, last, &created, &"1".repeat(40), shots)
    }

    fn repo(apps: &[(&str, &str, &str)]) -> Repo {
        let app = |(i, version, extra): &(&str, &str, &str)| {
            let app = App::new(id(i), sample(i, version, extra)).unwrap();
            let page = StoreFile::parse("x", GOOD.as_bytes()).unwrap();
            ((*i).to_owned(), (app, page))
        };
        Repo {
            apps: apps.iter().map(app).collect(),
            broken: BTreeSet::new(),
            store: Store {
                maintainers: vec!["boss".into()],
                blocked: vec![],
                retired: vec![],
            },
        }
    }

    fn make(repo: &Repo, previous: Option<&Catalog>) -> Result<Next, Vec<Finding>> {
        make_with(repo, &last(previous), None)
    }

    fn codes(found: &[Finding]) -> Vec<&'static str> {
        found.iter().map(|f| f.code).collect()
    }

    fn errors(repo: &Repo, previous: Option<&Catalog>) -> Vec<&'static str> {
        codes(&make(repo, previous).map(|_| ()).unwrap_err())
    }

    fn block(version: &str, code_hash: Option<String>) -> Block {
        Block {
            id: "A".into(),
            version: version.into(),
            reason: "x".into(),
            code_hash,
        }
    }

    #[test]
    fn first_same_and_next() {
        let one = make(&repo(&[("B", "1.0", ""), ("A", "1.0", "")]), None).unwrap();
        assert!(one.changed && one.catalog.number == 1);
        assert_eq!(
            one.packages.keys().collect::<Vec<_>>(),
            ["A-1.0.tar", "B-1.0.tar"]
        );
        let first = one.catalog;
        let same = make(&repo(&[("A", "1.0", ""), ("B", "1.0", "")]), Some(&first)).unwrap();
        assert!(!same.changed && same.packages.is_empty() && same.notices.is_empty());
        let extra = "permissions=contacts\n";
        let two = make(
            &repo(&[("A", "1.1", extra), ("B", "1.0", "")]),
            Some(&first),
        )
        .unwrap();
        assert_eq!(codes(&two.notices), ["N_VERSION", "N_PERMISSIONS"]);
        assert_eq!(two.packages.len(), 1);
        let versions = &two.catalog.apps[0].versions;
        assert_eq!(
            (versions[0].package.release, &versions[1]),
            (2, &first.apps[0].versions[0])
        );
    }

    #[test]
    fn a_changed_package_needs_a_higher_version() {
        let first = make(&repo(&[("A", "1.1", "")]), None).unwrap().catalog;
        for (version, extra) in [("1.1", "#\n"), ("1.0", ""), ("1.1.0", "")] {
            assert_eq!(
                errors(&repo(&[("A", version, extra)]), Some(&first)),
                ["E_VERSION"]
            );
        }
        // An asset is not in the hash of the handheld, but it is in the package.
        let mut r = repo(&[]);
        let mut files = sample("A", "1.1", "");
        files.push(("X.BIN".into(), vec![1]));
        let page = StoreFile::parse("x", GOOD.as_bytes()).unwrap();
        r.apps
            .insert("A".into(), (App::new(id("A"), files).unwrap(), page));
        assert_eq!(errors(&r, Some(&first)), ["E_VERSION"]);
    }

    #[test]
    fn screenshots_stay_where_they_are() {
        let r = repo(&[("A", "1.0", "")]);
        let shots = |second: &[u8]| -> Shots {
            [(
                "A".into(),
                vec![FileFacts::of(b"one"), FileFacts::of(second)],
            )]
            .into()
        };
        let first = make_with(&r, &last(None), Some(&shots(b"two"))).unwrap();
        let after = last(Some(&first.catalog));
        let same = make_with(&r, &after, Some(&shots(b"two"))).unwrap();
        assert!(!same.changed);
        let two = make_with(&r, &after, Some(&shots(b"new"))).unwrap();
        let releases: Vec<_> = two.catalog.apps[0]
            .screenshots
            .iter()
            .map(|s| s.release)
            .collect();
        assert_eq!((two.changed, releases), (true, vec![1, 2]));
        // Without new pictures, all stay.
        let mut other = repo(&[("A", "1.0", "")]);
        other.apps.get_mut("A").unwrap().1.summary = "Other.".into();
        let three = make_with(&other, &after, Some(&Shots::new())).unwrap();
        assert!(three.changed);
        assert_eq!(
            three.catalog.apps[0].screenshots,
            first.catalog.apps[0].screenshots
        );
        // An app that needs new ones does not keep the old.
        let update = repo(&[("A", "1.1", "")]);
        let found = make_with(&update, &after, Some(&Shots::new())).unwrap_err();
        assert_eq!(codes(&found), ["E_SHOTS"]);
        let found = make_with(&update, &last(None), Some(&Shots::new())).unwrap_err();
        assert_eq!(codes(&found), ["E_SHOTS"]);
    }

    #[test]
    fn who_needs_new_pictures() {
        let first = make(&repo(&[("A", "1.0", "")]), None).unwrap();
        let after = last(Some(&first.catalog));
        let needs = |last: &Last, change: &dyn Fn(&mut App, &mut StoreFile)| {
            let mut r = repo(&[("A", "1.0", "")]);
            let (app, page) = r.apps.get_mut("A").unwrap();
            change(app, page);
            needs_pictures(app, page, last)
        };
        assert!(needs(&last(None), &|_, _| ()));
        assert!(!needs(&after, &|_, _| ()));
        assert!(!needs(&after, &|_, p| p.summary = "Other.".into()));
        assert!(needs(&after, &|a, _| {
            *a = App::new(id("A"), sample("A", "1.1", "")).unwrap();
        }));
        assert!(needs(&after, &|_, p| p.handhelds.push("other".into())));
        assert!(needs(&after, &|_, p| p.screenshots[0] = "wait 501".into()));
        assert!(needs(&after, &|_, p| p.screenshots.push("shot 3".into())));
        // Without the history, only the number of pictures can be compared.
        let blind = Last {
            pages: BTreeMap::new(),
            ..after
        };
        assert_eq!(blind.unknown(["A".to_owned(), "B".into()].iter()), ["A"]);
        assert!(!needs(&blind, &|_, p| p.screenshots[0] = "wait 501".into()));
        assert!(needs(&blind, &|_, p| p.screenshots.push("shot 3".into())));
    }

    #[test]
    fn names_are_unique() {
        let mut r = repo(&[("A", "1.0", ""), ("B", "1.0", "")]);
        r.apps.get_mut("B").unwrap().0.name = "aPP a".into();
        assert_eq!(errors(&r, None), ["E_NAME", "E_NAME"]);
    }

    #[test]
    fn retirement() {
        let first = make(&repo(&[("A", "1.0", ""), ("B", "1.0", "")]), None)
            .unwrap()
            .catalog;
        let mut r = repo(&[("A", "1.0", "")]);
        assert_eq!(errors(&r, Some(&first)), ["E_RETIRED"]);
        r.store.retired.push(Retire {
            id: "B".into(),
            reason: "x".into(),
        });
        let two = make(&r, Some(&first)).unwrap();
        assert_eq!(codes(&two.notices), ["N_RETIRED"]);
        // It stays retired, whoever wants it back.
        let mut back = repo(&[("A", "1.0", ""), ("B", "2.0", "")]);
        assert_eq!(
            errors(&back, Some(&two.catalog)),
            ["E_RETIRED", "E_RETIRED"]
        );
        back.store.retired = r.store.retired.clone();
        assert_eq!(errors(&back, Some(&two.catalog)), ["E_RETIRED"]);
        assert_eq!(errors(&back, None), ["E_RETIRED"]);
    }

    #[test]
    fn a_broken_app_is_not_gone() {
        let first = make(&repo(&[("A", "1.0", ""), ("B", "1.0", "")]), None)
            .unwrap()
            .catalog;
        let mut r = repo(&[("A", "1.0", "")]);
        r.broken.insert("B".into());
        assert!(make(&r, Some(&first)).is_ok());
    }

    #[test]
    fn blocks_keep_their_hash_when_the_app_is_gone() {
        let first = make(&repo(&[("A", "1.0", ""), ("B", "1.0", "")]), None)
            .unwrap()
            .catalog;
        let hash = first.apps[0].versions[0].code_hash.clone();
        let mut r = repo(&[("B", "1.0", "")]);
        r.store.retired.push(Retire {
            id: "A".into(),
            reason: "x".into(),
        });
        r.store.blocked.push(block("1.0.0", None));
        let two = make(&r, Some(&first)).unwrap().catalog;
        assert_eq!(
            (&two.blocked[0].code_hash, two.blocked[0].version.as_str()),
            (&hash, "1.0")
        );
        let three = make(&r, Some(&two)).unwrap();
        assert!(!three.changed && three.catalog.blocked[0].code_hash == hash);
        // The hash can be given, but a version that no catalog has cannot be blocked with it.
        r.store.blocked = vec![block("1.0", Some(hash))];
        assert!(!make(&r, Some(&two)).unwrap().changed);
        assert_eq!(errors(&r, None), ["E_BLOCKED"]);
        r.store.blocked = vec![block("1.0", Some("00".repeat(32)))];
        assert_eq!(errors(&r, Some(&first)), ["E_BLOCKED"]);
    }

    #[test]
    fn a_version_of_an_app_that_was_retired_before() {
        let first = make(&repo(&[("A", "1.0", ""), ("B", "1.0", "")]), None)
            .unwrap()
            .catalog;
        let hash = |id: &str| first.app(id).unwrap().versions[0].code_hash.clone();
        let mut r = repo(&[("B", "1.0", "")]);
        r.store.retired.push(Retire {
            id: "A".into(),
            reason: "x".into(),
        });
        let two = make(&r, Some(&first)).unwrap().catalog;
        r.store.blocked = vec![block("1.0", Some(hash("A")))];
        let three = make(&r, Some(&two)).unwrap();
        assert_eq!(three.catalog.blocked[0].code_hash, hash("A"));
        assert_eq!(codes(&three.notices), ["N_BLOCKED"]);
        assert!(three.notices[0].text.contains("no catalog confirmed"));
        // From then on it is a block like any other, and its hash is known.
        r.store.blocked = vec![block("1.0", None)];
        assert!(!make(&r, Some(&three.catalog)).unwrap().changed);
        r.store.blocked = vec![block("1.0", Some("00".repeat(32)))];
        assert_eq!(errors(&r, Some(&three.catalog)), ["E_BLOCKED"]);

        let refused = |r: &Repo, previous: &Catalog, says: &str| {
            let found = make(r, Some(previous)).unwrap_err();
            assert_eq!(codes(&found), ["E_BLOCKED"], "{found:?}");
            assert!(found[0].text.contains(says), "{found:?}");
        };
        r.store.blocked = vec![block("1.0", None)];
        refused(&r, &two, "code_hash is needed");
        r.store.blocked = vec![block("1.0", Some(hash("B")))];
        refused(&r, &two, "its codeHash is that of B 1.0");
        // An app that is only retired now is in the last catalog, which knows its versions.
        r.store.blocked = vec![block("1.1", Some("00".repeat(32)))];
        refused(&r, &first, "neither this catalog nor the last one");
        r.store.blocked[0].id = "NEVER".into();
        refused(&r, &two, "neither this catalog nor the last one");
    }

    #[test]
    fn a_large_catalog_is_noticed() {
        let names: Vec<_> = (0..200).map(|n| format!("A{n}")).collect();
        let mut r = repo(&names.iter().map(|n| (&**n, "1.0", "")).collect::<Vec<_>>());
        assert!(!codes(&make(&r, None).unwrap().notices).contains(&"N_SIZE"));
        for (_, page) in r.apps.values_mut() {
            page.description = "\u{1f600}".repeat(1000);
        }
        let first = make(&r, None).unwrap();
        assert!(codes(&first.notices).contains(&"N_SIZE"));
        // Also when nothing is new.
        let same = make(&r, Some(&first.catalog)).unwrap();
        assert!(!same.changed);
        assert_eq!(codes(&same.notices), ["N_SIZE"]);
    }

    #[test]
    fn a_block_is_permanent() {
        let mut r = repo(&[("A", "1.0", "")]);
        r.store.blocked.push(block("1.0", None));
        let first = make(&r, None).unwrap();
        assert!(codes(&first.notices).contains(&"N_BLOCKED"));
        let first = first.catalog;
        r.store.blocked[0].reason = "Other.".into();
        let two = make(&r, Some(&first)).unwrap();
        assert_eq!(codes(&two.notices), [""; 0]);
        assert_eq!(two.catalog.blocked[0].reason, "Other.");
        // Neither without the entry nor with one of another version, not even in a new version.
        r = repo(&[("A", "1.1", "")]);
        let found = make(&r, Some(&first)).unwrap_err();
        assert_eq!(codes(&found), ["E_BLOCKED"]);
        assert!(
            found[0]
                .text
                .contains("publish A with a version higher than 1.0")
        );
        r.store.blocked.push(block("1.1", None));
        assert_eq!(errors(&r, Some(&first)), ["E_BLOCKED"]);
        r.store.blocked.push(block("1.0.0", None));
        let two = make(&r, Some(&first)).unwrap();
        assert_eq!(codes(&two.notices), ["N_VERSION", "N_BLOCKED"]);
        assert_eq!(two.catalog.blocked[0], first.blocked[0]);
    }
}
