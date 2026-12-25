//! The folder with the files of one release, and the last catalog.

use std::collections::BTreeMap;
use std::path::Path;

use ed25519_dalek::VerifyingKey;
use em_appkit::cfg::AppId;

use crate::app::App;
use crate::args::Before;
use crate::catalog::{
    CATALOG, CATALOG_MAX, Catalog, FileFacts, Listed, Release, SIGNATURE, Wanted, hex,
};
use crate::files::{self, Kind, ReadError};
use crate::key::{self, SIGNATURE_MAX};
use crate::picture;
use crate::report::{Error, Finding, done};
use crate::succession::{self, Previous};
use crate::tar::{self, PACKAGE_MAX};

/// The most files of a release.
const FILES_MAX: usize = 20_000;

fn read(dir: &Path, name: &str, max: usize) -> Result<Vec<u8>, Error> {
    files::read(&dir.join(name), max).map_err(|e| match e {
        ReadError::Io(_) | ReadError::Missing => {
            Error::Failed(format!("{}: {e}", dir.join(name).display()))
        }
        e => Error::rule("E_FILES", name, e.to_string()),
    })
}

/// The bytes of the catalog in `dir`. Nothing about them is checked.
///
/// # Errors
///
/// It is missing, too large or no regular file.
pub fn catalog_bytes(dir: &Path) -> Result<Vec<u8>, Error> {
    read(dir, CATALOG, CATALOG_MAX)
}

/// The catalog in `dir`. Its signature is checked before anything reads it.
///
/// # Errors
///
/// A file is missing, the signature does not match, or the catalog breaks a rule.
pub fn signed_catalog(dir: &Path, key: &VerifyingKey) -> Result<Catalog, Error> {
    let bytes = catalog_bytes(dir)?;
    key::verify(key, &bytes, &read(dir, SIGNATURE, SIGNATURE_MAX)?)?;
    Catalog::parse(&bytes).map_err(Error::Rules)
}

/// The last catalog, checked against the key that was given for it, or else against the one `current`
/// gives.
///
/// # Errors
///
/// As [`signed_catalog`], and when there is no usable key.
pub fn last(
    previous: &Before,
    current: impl FnOnce() -> Result<VerifyingKey, Error>,
) -> Result<Option<Catalog>, Error> {
    let Before::In { dir, pubkey } = previous else {
        return Ok(None);
    };
    let key = match pubkey {
        Some(hex) => {
            key::public(hex).map_err(|e| Error::Failed(format!("--previous-pubkey: {e}")))?
        }
        None => current()?,
    };
    signed_catalog(dir, &key).map(Some)
}

/// Checks a whole release: its files in `dir`, and that `catalog`, which was read from there, may
/// follow `previous`. When it is not `signed`, a signature is a file too many.
///
/// # Errors
///
/// I/O errors, or all rules it breaks.
pub fn check_release(
    dir: &Path,
    catalog: &Catalog,
    signed: bool,
    previous: Previous<'_>,
) -> Result<(), Error> {
    let mut found = Vec::new();
    let files = files(dir, catalog, signed, &mut found)?;
    found.extend(succession::check(previous, catalog, &files));
    done(found)
}

/// Reads all files in `dir` besides the catalog and, when it is `signed`, its signature. Packages and
/// pictures must also be what the catalog says about them; what is not goes to `found`.
///
/// # Errors
///
/// I/O errors.
pub fn files(
    dir: &Path,
    catalog: &Catalog,
    signed: bool,
    found: &mut Vec<Finding>,
) -> Result<BTreeMap<String, FileFacts>, Error> {
    let failed = |e: std::io::Error| Error::Failed(format!("{}: {e}", dir.display()));
    let entries = files::list(dir, FILES_MAX).map_err(failed)?;
    let entries = entries.ok_or_else(|| Error::rule("E_FILES", ".", "too many files"))?;
    let wanted = catalog.files();
    let mut out = BTreeMap::new();
    for (name, kind) in entries {
        let name = name.to_string_lossy().into_owned();
        if name == CATALOG || signed && name == SIGNATURE {
            continue;
        }
        if kind != Kind::File {
            found.push(Finding::new("E_FILES", name, "is not a regular file"));
            continue;
        }
        let bytes = match files::read(&dir.join(&name), PACKAGE_MAX) {
            Ok(bytes) => bytes,
            Err(ReadError::Io(e)) => return Err(failed(e)),
            Err(e) => {
                found.push(Finding::new("E_FILES", name, e.to_string()));
                continue;
            }
        };
        let facts = FileFacts::of(&bytes);
        let content = match wanted.get(name.as_str()).filter(|w| facts.fit(w.file())) {
            Some(Wanted::Package { app, release }) => package(app, release, &bytes),
            Some(Wanted::Picture(_)) => picture::check(&bytes),
            // The rules of succession have their own words for these.
            None => Ok(()),
        };
        if let Err(why) = content {
            found.push(Finding::new("E_FILES", &name, why));
        }
        out.insert(name, facts);
    }
    Ok(out)
}

/// Whether a package is the app the catalog describes. A wrong `codeHash` would let a version escape
/// its block, and wrong permissions would mislead the user.
fn package(listed: &Listed, release: &Release, tar: &[u8]) -> Result<(), String> {
    let id = AppId::new(listed.id.as_bytes()).ok_or("no such id can exist")?;
    let files = tar::read(&listed.id, tar).ok_or("is not in the exact form this tool writes")?;
    let app = App::new(id, files).map_err(|found| {
        let all: Vec<_> = found.into_iter().map(|f| f.text).collect();
        format!("holds a broken app: {}", all.join("; "))
    })?;
    let same = app.name == listed.name
        && app.version == release.version
        && app.api == release.api
        && app.permissions == release.permissions
        && app.memory_kib == release.memory_kib
        && hex(&app.code_hash) == release.code_hash;
    if same {
        Ok(())
    } else {
        Err("holds another app than the catalog says".into())
    }
}
