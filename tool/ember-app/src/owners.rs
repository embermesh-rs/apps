//! Who may make a change: the decision, from the store files of both sides.

use std::collections::{BTreeMap, BTreeSet};

use em_appkit::cfg::AppId;

use ember_store::report::Finding;

use crate::store::has_login;

/// The app that the file at `path` belongs to: a file in `apps/<ID>/`, or `apps/<ID>.toml`. `None` is
/// for everything else, which only maintainers may change.
pub fn app_of(path: &str) -> Option<&str> {
    let rest = path.strip_prefix("apps/")?;
    let id = match rest.split_once('/') {
        Some((id, _)) => id,
        None => rest.strip_suffix(".toml").unwrap_or(rest),
    };
    AppId::new(id.as_bytes()).map(|_| id)
}

/// Who owns an app on one side of the change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Owned {
    /// There is nothing with this id.
    Absent,
    /// There is something, but no valid store file, for these reasons: nobody owns it.
    Unclear(Vec<Finding>),
    /// These logins.
    By(Vec<String>),
}

/// The two sides of a change.
#[derive(Debug, Default)]
pub struct Sides {
    /// The maintainers in the base.
    pub maintainers: Vec<String>,
    /// The ids that are retired in the base.
    pub retired: BTreeSet<String>,
    /// The changed apps: the owners in the base, and after the change.
    pub apps: BTreeMap<String, (Owned, Owned)>,
}

/// Checks whether `actor` may change the files at `changed`. A renamed file is there twice, with its
/// old and its new path.
pub fn decide(actor: &str, changed: &[String], sides: &Sides) -> Vec<Finding> {
    let mut found = Vec::new();
    let maintainer = has_login(&sides.maintainers, actor);
    if !maintainer {
        for path in changed.iter().filter(|p| app_of(p).is_none()) {
            found.push(Finding::new(
                "E_OWNER",
                path,
                "only a maintainer may change this",
            ));
        }
    }
    for id in changed
        .iter()
        .filter_map(|p| app_of(p))
        .collect::<BTreeSet<_>>()
    {
        let path = format!("apps/{id}");
        let unclear = Owned::Unclear(Vec::new());
        let (base, head) = match sides.apps.get(id) {
            Some((base, head)) => (base, head),
            None => (&unclear, &unclear),
        };
        let new = *base == Owned::Absent;
        if new && sides.retired.contains(id) {
            let text = "this id is retired and is never given out again";
            found.push(Finding::new("E_RETIRED", &path, text));
        }
        let owners = if new { head } else { base };
        if maintainer || matches!(owners, Owned::By(list) if has_login(list, actor)) {
            continue;
        }
        let text = match (new, owners) {
            (true, Owned::Unclear(_)) => {
                "the store file of this new app is missing or breaks a rule, so its owners are not known"
            }
            (true, _) => "the author of a new app must be in its owners",
            (false, Owned::Unclear(_)) => {
                "the store file before this change is missing or breaks a rule, so only a maintainer \
                 may change this app"
            }
            (false, _) => {
                "only its owners before this change, or a maintainer, may change this app"
            }
        };
        found.push(Finding::new("E_OWNER", path, text));
        // What is wrong before the change is not for its author to mend.
        if let (true, Owned::Unclear(why)) = (new, owners) {
            found.extend(why.iter().cloned());
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_of_apps() {
        for (path, id) in [
            ("apps/A/MAIN.LUA", Some("A")),
            ("apps/A/x/y", Some("A")),
            ("apps/A.toml", Some("A")),
            ("apps/A", Some("A")),
            ("apps/A.toml.toml", None),
            ("apps/a/MAIN.LUA", None),
            ("apps/README", Some("README")),
            ("apps/README.md", None),
            ("apps", None),
            ("Apps/A/X", None),
            ("tool/apps/A/X", None),
            ("store.toml", None),
        ] {
            assert_eq!(app_of(path), id, "{path}");
        }
    }

    fn by(login: &str) -> Owned {
        Owned::By(vec![login.into()])
    }

    fn codes(actor: &str, changed: &[&str]) -> Vec<&'static str> {
        let apps = [
            ("A", by("ann"), by("eve")),
            ("GONE", by("ann"), Owned::Absent),
            ("NEW", Owned::Absent, by("bob")),
            ("OLD", Owned::Absent, by("bob")),
            ("HALF", Owned::Unclear(vec![]), by("bob")),
            (
                "WRONG",
                Owned::Absent,
                Owned::Unclear(vec![Finding::new("E_STORE", "x", "y")]),
            ),
        ];
        let sides = Sides {
            maintainers: vec!["Boss".into()],
            retired: ["OLD".to_owned()].into(),
            apps: apps.map(|(id, b, h)| (id.to_owned(), (b, h))).into(),
        };
        let changed: Vec<_> = changed.iter().map(|s| (*s).to_owned()).collect();
        decide(actor, &changed, &sides)
            .iter()
            .map(|f| f.code)
            .collect()
    }

    #[test]
    fn decisions() {
        let (yes, no): ([&str; 0], _) = ([], ["E_OWNER"]);
        assert_eq!(codes("ANN", &["apps/A/X", "apps/A.toml"]), yes);
        // The owners after the change do not count.
        assert_eq!(codes("eve", &["apps/A.toml"]), no);
        assert_eq!(codes("ann", &["apps/GONE/X"]), yes);
        assert_eq!(codes("bob", &["apps/GONE/X"]), no);
        assert_eq!(codes("bob", &["apps/NEW/X"]), yes);
        assert_eq!(codes("ann", &["apps/NEW/X"]), no);
        // A file that moves from one app to another needs both.
        assert_eq!(codes("ann", &["apps/A/X", "apps/NEW/X"]), no);
        assert_eq!(codes("bob", &["apps/HALF/X"]), no);
        assert_eq!(codes("bob", &["apps/WRONG/X"]), ["E_OWNER", "E_STORE"]);
        assert_eq!(codes("boss", &["apps/WRONG/X"]), yes);
        assert_eq!(codes("ann", &["apps/A/X", "store.toml"]), no);
        assert_eq!(codes("ann", &["apps/a/X"]), no);
        assert_eq!(codes("ann", &["apps/UNKNOWN/X"]), no);
        assert_eq!(
            codes("boss", &["apps/A/X", "apps/NEW/X", "apps/HALF/X", "tool/x"]),
            yes
        );
        assert_eq!(codes("boss", &["apps/OLD/X"]), ["E_RETIRED"]);
        assert_eq!(codes("bob", &["apps/OLD/X"]), ["E_RETIRED"]);
        assert_eq!(codes("ann", &[]), yes);
    }
}
