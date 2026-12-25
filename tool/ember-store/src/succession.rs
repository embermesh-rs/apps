//! Whether a catalog may follow the one before it, and whether the files of its release are there.
//! The same function is used when a catalog is packed, signed and verified.

use std::collections::BTreeMap;

use crate::catalog::{Blocked, Catalog, FileFacts, FileRef, Listed, bad};
use crate::report::Finding;

/// What is known about the catalog before.
#[derive(Clone, Copy, Debug)]
pub enum Previous<'a> {
    /// There is none: this is the first.
    None,
    /// This one, whose signature was checked.
    Catalog(&'a Catalog),
    /// Nothing: only the files of the release are checked.
    Unknown,
}

/// Checks `next`, which passed [`Catalog::check`], with the `files` of its release (without the
/// catalog and its signature).
pub fn check(
    previous: Previous<'_>,
    next: &Catalog,
    files: &BTreeMap<String, FileFacts>,
) -> Vec<Finding> {
    let mut found = check_files(next, files);
    let previous = match previous {
        Previous::Unknown => return found,
        Previous::None => None,
        Previous::Catalog(c) => Some(c),
    };
    let mut broken = |text: String| found.push(bad(text));
    let expected = previous.map_or(1, |p| p.number + 1);
    if next.number != expected {
        broken(format!("number is {}, not {expected}", next.number));
    }
    // Both have the one form a time can have, whose order is that of time.
    if let Some(p) = previous.filter(|p| next.created <= p.created) {
        broken(format!(
            "created is {}, not later than {} of the previous catalog",
            next.created, p.created
        ));
    }
    for old in previous.map_or(&[][..], |p| &p.apps) {
        if next.app(&old.id).is_none() && !next.is_retired(&old.id) {
            broken(format!("{} is neither in apps nor in retired", old.id));
        }
    }
    for old in previous.map_or(&[][..], |p| &p.retired) {
        if !next.is_retired(&old.id) {
            broken(format!("{} is not in retired any more", old.id));
        }
    }
    let blocked_before = previous.map_or(&[][..], |p| &p.blocked);
    let same = |a: &Blocked, b: &Blocked| {
        (&a.id, &a.version, &a.code_hash) == (&b.id, &b.version, &b.code_hash)
    };
    for old in blocked_before {
        if !next.blocked.iter().any(|b| same(b, old)) {
            broken(format!(
                "the block of {} {} is gone or was changed: only its reason may change",
                old.id, old.version
            ));
        }
    }
    for new in &next.blocked {
        if blocked_before.iter().any(|old| same(old, new)) || confirmed(previous, next, new) {
            continue;
        }
        if let Some(why) = unconfirmed(previous, next, new) {
            broken(format!("blocked {} {}: {why}", new.id, new.version));
        }
    }
    for app in &next.apps {
        let old = previous.and_then(|p| p.app(&app.id));
        for text in check_app(old, app, next.number) {
            broken(format!("{}: {text}", app.id));
        }
    }
    found
}

/// Whether `next` or the catalog before it has the blocked version with this very hash.
pub fn confirmed(previous: Option<&Catalog>, next: &Catalog, b: &Blocked) -> bool {
    let both = [Some(next), previous].into_iter().flatten();
    both.filter_map(|c| c.release(&b.id, &b.version))
        .any(|r| (&r.version, &r.code_hash) == (&b.version, &b.code_hash))
}

/// Why there cannot be a new block with a hash that is not [`confirmed`]. `None` is for an app that was
/// retired in an earlier catalog: its versions are in no catalog any more, so nothing can confirm it.
pub fn unconfirmed(previous: Option<&Catalog>, next: &Catalog, b: &Blocked) -> Option<String> {
    let mut both = [Some(next), previous].into_iter().flatten();
    let listed = both.clone().any(|c| c.release(&b.id, &b.version).is_some());
    if listed || !previous.is_some_and(|p| p.is_retired(&b.id)) {
        let text = "neither this nor the previous catalog has this version with this codeHash";
        return Some(text.into());
    }
    let (app, release) = both.find_map(|c| c.with_hash(&b.code_hash))?;
    Some(format!(
        "its codeHash is that of {} {}",
        app.id, release.version
    ))
}

fn check_app(old: Option<&Listed>, app: &Listed, number: u32) -> Vec<String> {
    let mut found = Vec::new();
    // They are newest first, and `Catalog::check` has compared them with each other: a new one is
    // higher when it comes before all old ones.
    let versions = old.map_or(&[][..], |o| &o.versions);
    if !app.versions.ends_with(versions) {
        found.push("an earlier version was changed, or a new one is not higher".into());
    } else if app.versions.len() > versions.len() + 1 {
        found.push("more than one version was added".into());
    }
    let shots = old.map_or(&[][..], |o| &o.screenshots);
    let known = |r: &FileRef| shots.contains(r) || versions.iter().any(|v| v.package == *r);
    let packages = app.versions.iter().map(|v| &v.package);
    for r in packages.chain(&app.screenshots) {
        if r.release != number && !known(r) {
            found.push(format!(
                "{} of release {} is not in the previous catalog",
                r.name, r.release
            ));
        }
    }
    found
}

fn check_files(next: &Catalog, files: &BTreeMap<String, FileFacts>) -> Vec<Finding> {
    let mut found = Vec::new();
    let wanted = next.files();
    for (name, w) in &wanted {
        let text = match files.get(*name) {
            None => "the file is missing",
            Some(f) if !f.fit(w.file()) => "the file has another size or hash than in the catalog",
            Some(_) => continue,
        };
        found.push(Finding::new("E_FILES", *name, text));
    }
    for name in files.keys().filter(|n| !wanted.contains_key(n.as_str())) {
        let text = "the catalog has no such file in this release";
        found.push(Finding::new("E_FILES", name, text));
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::Retired;
    use crate::catalog::tests::{catalog, file, listed, release};

    fn files(c: &Catalog) -> BTreeMap<String, FileFacts> {
        let facts = |r: &FileRef| FileFacts {
            size: r.size,
            sha256: r.sha256.clone(),
        };
        let all = c.files();
        all.iter()
            .map(|(n, w)| ((*n).to_owned(), facts(w.file())))
            .collect()
    }

    fn follow(change: impl Fn(&mut Catalog)) -> Vec<Finding> {
        let first = catalog(1);
        let mut next = catalog(2);
        change(&mut next);
        assert_eq!(next.check(), [], "the catalog itself is fine");
        check(Previous::Catalog(&first), &next, &files(&next))
    }

    fn retire(c: &mut Catalog, id: &str) {
        c.apps.retain(|a| a.id != id);
        c.retired.push(Retired {
            id: id.into(),
            reason: "x".into(),
        });
    }

    #[test]
    fn what_may_follow() {
        assert_eq!(follow(|_| ()), []);
        assert_eq!(
            follow(|c| c.apps[0].versions.insert(0, release("A", "1.1", 2))),
            []
        );
        assert_eq!(follow(|c| c.apps[0].screenshots[0].release = 2), []);
        assert_eq!(follow(|c| retire(c, "B")), []);
        assert_eq!(follow(|c| c.apps.push(listed("C", "3.0", 2))), []);
        assert_eq!(follow(|c| c.apps[0].summary = "Other".into()), []);
        let first = catalog(1);
        assert_eq!(check(Previous::None, &first, &files(&first)), []);
    }

    #[test]
    fn what_may_not_follow() {
        type Change = fn(&mut Catalog);
        let changes: [(&str, Change); 10] = [
            ("number is 3", |c| c.number = 3),
            ("number is 1", |c| c.number = 1),
            ("neither", |c| drop(c.apps.pop())),
            ("earlier version", |c| {
                c.apps[0].versions[0].code_hash = "ee".repeat(32)
            }),
            ("earlier version", |c| {
                c.apps[0].versions[0] = release("A", "1.1", 2)
            }),
            ("earlier version", |c| {
                c.apps[0].versions.push(release("A", "0.9", 2))
            }),
            ("more than one", |c| {
                c.apps[0].versions.insert(0, release("A", "1.1", 2));
                c.apps[0].versions.insert(0, release("A", "1.2", 2));
            }),
            ("not in the previous", |c| {
                c.apps[0].versions.insert(0, release("A", "1.1", 1));
            }),
            ("not in the previous", |c| {
                c.apps[0].screenshots[0].size = 10
            }),
            ("not in the previous", |c| {
                c.apps[0].screenshots.push(file(1, "A-2.png"))
            }),
        ];
        for (says, change) in changes {
            let found = follow(change);
            assert!(
                found.iter().any(|f| f.text.contains(says)),
                "{says}: {found:?}"
            );
        }
        let second = catalog(2);
        assert!(!check(Previous::None, &second, &files(&second)).is_empty());
    }

    #[test]
    fn retired_ids_stay_and_are_not_given_again() {
        let mut first = catalog(1);
        retire(&mut first, "B");
        for change in [
            (|c: &mut Catalog| c.retired.clear()) as fn(&mut Catalog),
            |c| {
                c.retired.clear();
                c.apps.push(listed("B", "2.0", 2));
            },
        ] {
            let mut next = first.clone();
            (next.number, next.created) = (2, catalog(2).created);
            change(&mut next);
            let found = check(Previous::Catalog(&first), &next, &files(&next));
            assert!(
                found[0].text.contains("not in retired any more"),
                "{found:?}"
            );
        }
    }

    fn blocked(id: &str, version: &str) -> Blocked {
        Blocked {
            id: id.into(),
            version: version.into(),
            code_hash: "cd".repeat(32),
            reason: "x".into(),
        }
    }

    #[test]
    fn created_is_later() {
        for (created, good) in [
            ("2026-01-02T03:04:00Z", false),
            ("2026-01-02T03:04:01Z", false),
            ("2025-12-31T23:59:59Z", false),
            ("2026-01-02T03:04:02Z", true),
            ("2027-01-01T00:00:00Z", true),
        ] {
            let found = follow(|c| c.created = created.into());
            assert_eq!(found.is_empty(), good, "{created}: {found:?}");
            assert!(found.iter().all(|f| f.text.contains("not later than")));
        }
    }

    #[test]
    fn blocks_are_permanent() {
        let mut first = catalog(1);
        first.blocked.push(blocked("A", "1.0"));
        // The app of this block is gone already.
        first.blocked.push(blocked("GONE", "2.0"));
        let after = |change: fn(&mut Catalog)| {
            let mut next = catalog(2);
            next.blocked.clone_from(&first.blocked);
            change(&mut next);
            assert_eq!(next.check(), [], "the catalog itself is fine");
            check(Previous::Catalog(&first), &next, &files(&next))
        };
        assert_eq!(after(|_| ()), []);
        assert_eq!(after(|c| c.blocked[0].reason = "Other.".into()), []);
        assert_eq!(after(|c| retire(c, "A")), []);
        for change in [
            (|c| drop(c.blocked.remove(0))) as fn(&mut Catalog),
            |c| c.blocked.clear(),
            |c| c.blocked[0].version = "1.0.0".into(),
            |c| c.blocked[1].version = "2.1".into(),
            |c| c.blocked[1].code_hash = "ee".repeat(32),
        ] {
            let found = after(change);
            let gone = |f: &Finding| f.text.contains("is gone or was changed");
            assert!(found.iter().any(gone), "{found:?}");
        }
    }

    #[test]
    fn a_new_block_is_of_a_published_version() {
        assert_eq!(follow(|c| c.blocked.push(blocked("A", "1.0"))), []);
        // A version of this catalog, and one that only the previous catalog has.
        let new = |c: &mut Catalog| {
            c.apps[0].versions.insert(0, release("A", "1.1", 2));
            c.blocked.push(blocked("A", "1.1"));
        };
        assert_eq!(follow(new), []);
        let gone = |c: &mut Catalog| {
            retire(c, "B");
            c.blocked.push(blocked("B", "1.0"));
        };
        assert_eq!(follow(gone), []);
        let wrong = |c: &mut Catalog| {
            gone(c);
            c.blocked[0].code_hash = "ee".repeat(32);
        };
        for change in [
            &wrong as &dyn Fn(&mut Catalog),
            &|c| c.blocked.push(blocked("A", "1.1")),
            &|c| c.blocked.push(blocked("A", "1.0.0")),
            &|c| c.blocked.push(blocked("C", "1.0")),
        ] {
            let found = follow(change);
            assert_eq!(found.len(), 1, "{found:?}");
            assert!(found[0].text.contains("neither this nor the previous"));
        }
        // The first catalog has only itself.
        let mut first = catalog(1);
        first.blocked.push(blocked("A", "1.0"));
        assert_eq!(check(Previous::None, &first, &files(&first)), []);
        first.blocked.push(blocked("C", "1.0"));
        assert_eq!(check(Previous::None, &first, &files(&first)).len(), 1);
    }

    #[test]
    fn a_new_block_of_an_app_that_was_retired_before() {
        let mut first = catalog(1);
        retire(&mut first, "B");
        first.blocked.push(blocked("B", "1.0"));
        let after = |change: &dyn Fn(&mut Catalog)| {
            let mut next = first.clone();
            (next.number, next.created) = (2, catalog(2).created);
            change(&mut next);
            assert_eq!(next.check(), [], "the catalog itself is fine");
            check(Previous::Catalog(&first), &next, &files(&next))
        };
        let new = |id: &str, version: &str, hash: &str| Blocked {
            code_hash: hash.repeat(32),
            ..blocked(id, version)
        };
        assert_eq!(after(&|c| c.blocked.push(new("B", "1.1", "ee"))), []);
        for (b, says) in [
            (new("B", "1.1", "cd"), "its codeHash is that of A 1.0"),
            // The app of this id was never there, or only its retirement is new.
            (new("C", "1.0", "ee"), "neither this nor the previous"),
            (new("A", "1.1", "ee"), "neither this nor the previous"),
        ] {
            let found = after(&|c| {
                c.blocked.push(b.clone());
                c.blocked.sort_by(|a, b| a.id.cmp(&b.id));
            });
            assert_eq!(found.len(), 1, "{found:?}");
            assert!(found[0].text.contains(says), "{found:?}");
        }
        let found = after(&|c| {
            retire(c, "C");
            c.blocked.push(new("C", "1.0", "ee"));
        });
        assert!(found[0].text.contains("neither this nor the previous"));
        // A block that was there keeps its hash.
        let found = after(&|c| c.blocked[0] = new("B", "1.0", "ee"));
        assert!(found[0].text.contains("is gone or was changed"));
    }

    #[test]
    fn exactly_the_files_of_this_release() {
        let c = catalog(1);
        let good = files(&c);
        assert_eq!(good.len(), 4);
        let count = |f: &BTreeMap<_, _>| check(Previous::Unknown, &c, f).len();
        assert_eq!(count(&good), 0);
        let mut less = good.clone();
        less.pop_first();
        assert_eq!(count(&less), 1);
        let mut more = good.clone();
        more.insert("x".into(), FileFacts::of(b""));
        assert_eq!(count(&more), 1);
        let mut other = good.clone();
        other.insert("A-1.0.tar".into(), FileFacts::of(b"123456789"));
        assert_eq!(count(&other), 1);
        // Files of older releases are not there.
        assert_eq!(check(Previous::Unknown, &catalog(2), &BTreeMap::new()), []);
    }
}
