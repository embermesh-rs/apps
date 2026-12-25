//! What the store files said when the last catalog was made. The catalog holds neither the owners nor
//! the steps of the screenshots nor the maintainers, but it names its commit, and the Git history has them
//! there.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};

use ember_store::catalog::Catalog;
use serde::Deserialize;

use crate::store::{STORE_FILE_MAX, STORE_TOML_MAX, text_of};

/// The part of an older store file that no catalog holds. The rules may have been others then, so it
/// is only compared and shown.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
pub struct Past {
    /// The owners.
    pub owners: Vec<String>,
    /// The steps of the screenshots.
    pub screenshots: Vec<String>,
}

/// The public key in the repository.
pub const PUBLIC_KEY: &str = "keys/catalog.pub";

/// The part of an older `store.toml` that no catalog holds.
#[derive(Deserialize)]
struct PastStore {
    maintainers: Vec<String>,
}

/// The last catalog, and what the store files said at its commit.
#[derive(Clone, Debug, Default)]
pub struct Last {
    /// The catalog; `None` before the first.
    pub catalog: Option<Catalog>,
    /// By app. An app is missing when its file could not be read.
    pub pages: BTreeMap<String, Past>,
    /// The maintainers; `None` when `store.toml` could not be read.
    pub maintainers: Option<Vec<String>>,
    /// The public key of the last catalog, if the signing key was replaced since. The next catalog is then
    /// worth publishing even when it says nothing new, so that the newest one has a signature of the new
    /// key.
    pub old_key: Option<String>,
}

impl Last {
    /// Looks into the Git history at `root` for the apps of `catalog`, whose signature was checked.
    pub fn read(root: &Path, catalog: Option<Catalog>) -> Self {
        let mut last = Self::default();
        if let Some(c) = &catalog {
            let page = |id: &str| -> Option<Past> {
                let file = format!("apps/{id}.toml");
                toml::from_str(&past(root, &c.commit, &file, STORE_FILE_MAX)?).ok()
            };
            let each = c.apps.iter();
            (last.pages).extend(each.filter_map(|a| Some((a.id.clone(), page(&a.id)?))));
            let store = past(root, &c.commit, "store.toml", STORE_TOML_MAX);
            let store = store.and_then(|s| toml::from_str::<PastStore>(&s).ok());
            last.maintainers = store.map(|s| s.maintainers);
        }
        Self { catalog, ..last }
    }

    /// Whether there is a catalog, but the maintainers of that time are not known.
    pub fn unknown_maintainers(&self) -> bool {
        self.catalog.is_some() && self.maintainers.is_none()
    }

    /// The ids in `apps` that the catalog has, but whose store file of that time is not known.
    pub fn unknown<'a>(&self, apps: impl Iterator<Item = &'a String>) -> Vec<&'a str> {
        let listed = |id: &str| self.catalog.as_ref().is_some_and(|c| c.app(id).is_some());
        apps.map(String::as_str)
            .filter(|id| listed(id) && !self.pages.contains_key(*id))
            .collect()
    }
}

/// The public key at the commit of the last catalog, as its file had it.
pub fn past_key(root: &Path, commit: &str) -> Option<String> {
    let text = past(root, commit, PUBLIC_KEY, 65)?;
    text.strip_suffix('\n').map(str::to_owned)
}

/// The text of the file at `path` as it was at `commit`. `None` when Git, the commit or the file is
/// missing, or it has more than `max` bytes. Both names have a fixed form, so neither can be an option.
/// Nothing is fetched or written.
fn past(root: &Path, commit: &str, path: &str, max: usize) -> Option<String> {
    let mut git = Command::new("git");
    // A Git hook sets some of these, and then Git would look into that repository, not at `root`.
    for name in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_COMMON_DIR",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_NAMESPACE",
        "GIT_PREFIX",
    ] {
        git.env_remove(name);
    }
    let mut git = git
        .args(["cat-file", "blob", &format!("{commit}:./{path}")])
        .current_dir(root)
        .env("GIT_NO_LAZY_FETCH", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut bytes = Vec::new();
    // The end of the pipe is closed after this, so Git ends too when it has more to say.
    let read = git
        .stdout
        .take()
        .map(|out| out.take(max as u64 + 1).read_to_end(&mut bytes));
    let done = git.wait().ok()?;
    read?.ok()?;
    let whole = done.success() && bytes.len() <= max;
    text_of(&bytes).filter(|_| whole)
}
