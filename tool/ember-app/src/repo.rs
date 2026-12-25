//! Reads the repository.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use em_appkit::cfg::AppId;
use em_appkit::package::CODE_MAX;

use ember_store::app::{ASSETS_MAX, App, FILES_MAX, is_code};
use ember_store::files::{self, Kind, ReadError};
use ember_store::report::{Error, Finding};

use crate::plan::Repo;
use crate::store::{STORE_FILE_MAX, STORE_TOML_MAX, Store, StoreFile};

/// The most entries of `apps/`.
const APPS_MAX: usize = 20_000;

/// Whether a failed read is a broken rule; if not, it is an I/O error.
fn rule(code: &'static str, path: &str, e: ReadError) -> Result<Finding, Error> {
    match e {
        ReadError::Io(e) => Err(Error::Failed(format!("{path}: {e}"))),
        e => Ok(Finding::new(code, path, e.to_string())),
    }
}

/// Reads `store.toml` in `root`.
///
/// # Errors
///
/// It is missing or breaks a rule.
pub fn store(root: &Path) -> Result<Store, Error> {
    match files::read(&root.join("store.toml"), STORE_TOML_MAX) {
        Ok(bytes) => Store::parse(&bytes).map_err(Error::Rules),
        Err(e) => Err(Error::Rules(vec![rule("E_STORE", "store.toml", e)?])),
    }
}

/// Reads the store file of the app `id` in `root`.
///
/// # Errors
///
/// The first is an I/O error, the second all rules it breaks.
pub fn store_file(root: &Path, id: &str) -> Result<Result<StoreFile, Vec<Finding>>, Error> {
    let path = format!("apps/{id}.toml");
    Ok(match files::read(&root.join(&path), STORE_FILE_MAX) {
        Ok(bytes) => StoreFile::parse(&path, &bytes),
        Err(e) => Err(vec![rule("E_STORE", &path, e)?]),
    })
}

/// The room that some files of an app have together.
struct Room {
    max: usize,
    /// What they have, by their sizes.
    used: u64,
    /// The largest of them, and its size.
    largest: Option<(String, u64)>,
    /// What is left for those not read yet.
    left: usize,
}

impl Room {
    fn new(max: usize) -> Self {
        Self {
            max,
            used: 0,
            largest: None,
            left: max,
        }
    }

    fn add(&mut self, name: &str, size: u64) {
        self.used = self.used.saturating_add(size);
        if self.largest.as_ref().is_none_or(|l| l.1 < size) {
            self.largest = Some((name.to_owned(), size));
        }
    }

    /// The largest file, when all of them do not fit.
    fn too_large(&self) -> Option<&(String, u64)> {
        self.largest
            .as_ref()
            .filter(|_| self.used > self.max as u64)
    }
}

/// Reads the folder of the app `id` in `root`.
///
/// # Errors
///
/// As [`store_file`].
pub fn app(root: &Path, id: AppId) -> Result<Result<App, Vec<Finding>>, Error> {
    let path = format!("apps/{}", id.as_str());
    let folder = root.join(&path);
    let io = |e: std::io::Error| Error::Failed(format!("{path}: {e}"));
    let Some(entries) = files::list(&folder, FILES_MAX).map_err(io)? else {
        let text = format!("more than {FILES_MAX} files");
        return Ok(Err(vec![Finding::new("E_FOLDER", path, text)]));
    };
    let (mut found, mut all) = (Vec::new(), Vec::new());
    let (mut code, mut assets) = (Room::new(CODE_MAX), Room::new(ASSETS_MAX));
    // The sizes come first: only with all of them it is clear which file is the one too large.
    for (name, kind) in &entries {
        let Some(name) = name.to_str().filter(|_| *kind == Kind::File) else {
            continue;
        };
        let size = match files::size(&folder.join(name)) {
            Ok(size) => size,
            // Reading it finds that too.
            Err(_) => continue,
        };
        let room = if is_code(name) {
            &mut code
        } else {
            &mut assets
        };
        room.add(name, size);
    }
    for (room, what) in [
        (&code, "APP.CFG and the .LUA files"),
        (&assets, "all other files"),
    ] {
        if let Some((name, size)) = room.too_large() {
            let text = format!(
                "too large: it has {size} bytes, and {what} have {} together, more than {}",
                room.used, room.max
            );
            found.push(Finding::new("E_SIZE", format!("{path}/{name}"), text));
        }
    }
    for (name, kind) in entries {
        let shown = format!("{path}/{}", name.to_string_lossy());
        if kind != Kind::File {
            let text = "only regular files are allowed: no folders and no links";
            found.push(Finding::new("E_FOLDER", shown, text));
            continue;
        }
        let Some(name) = name.to_str() else {
            found.push(Finding::new("E_NAME", shown, "the name is not UTF-8"));
            continue;
        };
        let room = if is_code(name) {
            &mut code
        } else {
            &mut assets
        };
        if room.too_large().is_some() {
            continue;
        }
        // What is left for all files together also limits this one, in case it has grown since.
        match files::read(&folder.join(name), room.left) {
            Ok(bytes) => {
                room.left -= bytes.len();
                all.push((name.to_owned(), bytes));
            }
            Err(e @ ReadError::TooLarge(_)) => {
                found.push(Finding::new("E_SIZE", shown, e.to_string()));
            }
            Err(e) => found.push(rule("E_FOLDER", &shown, e)?),
        }
    }
    if !found.is_empty() {
        return Ok(Err(found));
    }
    Ok(App::new(id, all))
}

/// Reads all of it. What is wrong goes to `found`.
///
/// # Errors
///
/// I/O errors, and a `store.toml` that cannot be used.
pub fn load(root: &Path, found: &mut Vec<Finding>) -> Result<Repo, Error> {
    let store = store(root)?;
    let io = |e: std::io::Error| Error::Failed(format!("apps: {e}"));
    let entries = files::list(&root.join("apps"), APPS_MAX).map_err(io)?;
    let entries = entries.ok_or_else(|| Error::Failed("apps: too many entries".into()))?;
    let mut parts: BTreeMap<String, (bool, bool)> = BTreeMap::new();
    for (name, kind) in entries {
        let name = name.to_string_lossy();
        let (id, page) = match name.strip_suffix(".toml") {
            Some(id) => (id, true),
            None => (&*name, false),
        };
        let expected = if page { Kind::File } else { Kind::Folder };
        if AppId::new(id.as_bytes()).is_none() || kind != expected {
            let text = "only the folder <ID> and the file <ID>.toml of an app may be here; an id is \
                        1 to 8 of A-Z, 0-9, _ and -, the first a letter or a digit";
            found.push(Finding::new("E_FOLDER", format!("apps/{name}"), text));
            continue;
        }
        let part = parts.entry(id.to_owned()).or_default();
        if page { part.1 = true } else { part.0 = true }
    }
    let mut repo = Repo {
        apps: BTreeMap::new(),
        broken: BTreeSet::new(),
        store,
    };
    for (id, (folder, page)) in parts {
        let mut missing = |path: String, text| found.push(Finding::new("E_FOLDER", path, text));
        if !folder {
            missing(format!("apps/{id}"), "the app's folder is missing");
        }
        if !page {
            missing(format!("apps/{id}.toml"), "the store file is missing");
        }
        let app = match AppId::new(id.as_bytes()).filter(|_| folder) {
            Some(id) => Some(app(root, id)?),
            None => None,
        };
        let page = if page {
            Some(store_file(root, &id)?)
        } else {
            None
        };
        match (app, page) {
            (Some(Ok(app)), Some(Ok(page))) => {
                repo.apps.insert(id, (app, page));
            }
            (app, page) => {
                found.extend(app.and_then(Result::err).into_iter().flatten());
                found.extend(page.and_then(Result::err).into_iter().flatten());
                repo.broken.insert(id);
            }
        }
    }
    Ok(repo)
}
