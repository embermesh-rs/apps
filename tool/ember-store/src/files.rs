//! Reading and writing files that strangers may have made: every read has a limit, and no link is
//! followed.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fmt;
use std::fs::{self, File, Metadata};
use std::io::{self, BufReader, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};

/// The most files and folders of one tree that are compared.
const TREE_MAX: usize = 100_000;

/// Why a file was not read.
#[derive(Debug)]
pub enum ReadError {
    /// There is nothing with this name.
    Missing,
    /// It is a link, a folder or a device.
    NotAFile,
    /// It has more bytes than allowed.
    TooLarge(usize),
    /// Anything else.
    Io(io::Error),
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing => f.write_str("the file is missing"),
            Self::NotAFile => f.write_str("is not a regular file"),
            Self::TooLarge(max) => write!(f, "is larger than {max} bytes"),
            Self::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for ReadError {}

impl From<io::Error> for ReadError {
    fn from(e: io::Error) -> Self {
        match e.kind() {
            ErrorKind::NotFound => Self::Missing,
            _ => Self::Io(e),
        }
    }
}

/// Whether both are the same file.
#[cfg(unix)]
fn same_file(a: &Metadata, b: &Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    (a.dev(), a.ino()) == (b.dev(), b.ino())
}

/// The standard library cannot tell here.
#[cfg(not(unix))]
fn same_file(_: &Metadata, _: &Metadata) -> bool {
    true
}

/// Opens a regular file. It is looked at before it is opened, because opening a pipe would block, and
/// again afterwards, in case it was replaced by a link.
fn open(path: &Path) -> Result<File, ReadError> {
    let before = fs::symlink_metadata(path)?;
    if !before.is_file() {
        return Err(ReadError::NotAFile);
    }
    let file = File::open(path)?;
    let after = file.metadata()?;
    if !after.is_file() || !same_file(&before, &after) {
        return Err(ReadError::NotAFile);
    }
    Ok(file)
}

/// Reads a regular file of at most `max` bytes.
///
/// # Errors
///
/// See [`ReadError`].
pub fn read(path: &Path, max: usize) -> Result<Vec<u8>, ReadError> {
    let mut out = Vec::new();
    open(path)?.take(max as u64 + 1).read_to_end(&mut out)?;
    if out.len() > max {
        return Err(ReadError::TooLarge(max));
    }
    Ok(out)
}

/// The bytes a file has now, without reading it.
///
/// # Errors
///
/// See [`ReadError`].
pub fn size(path: &Path) -> Result<u64, ReadError> {
    let meta = fs::symlink_metadata(path)?;
    meta.is_file()
        .then_some(meta.len())
        .ok_or(ReadError::NotAFile)
}

/// What a folder holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[allow(missing_docs, reason = "the names say it")]
pub enum Kind {
    File,
    Folder,
    /// A link, a pipe or a device.
    Other,
}

/// The entries of the folder at `path`, by name; `None` when there are more than `max`.
///
/// # Errors
///
/// It is no folder, or cannot be read.
pub fn list(path: &Path, max: usize) -> io::Result<Option<Vec<(OsString, Kind)>>> {
    if !fs::symlink_metadata(path)?.is_dir() {
        return Err(io::Error::new(ErrorKind::NotADirectory, "is not a folder"));
    }
    let mut out = Vec::new();
    for entry in fs::read_dir(path)? {
        if out.len() == max {
            return Ok(None);
        }
        let entry = entry?;
        let kind = entry.file_type()?;
        let kind = if kind.is_file() {
            Kind::File
        } else if kind.is_dir() {
            Kind::Folder
        } else {
            Kind::Other
        };
        out.push((entry.file_name(), kind));
    }
    out.sort();
    Ok(Some(out))
}

/// Writes a file in place of whatever has this name. A link is replaced, not followed.
///
/// # Errors
///
/// When it cannot be written.
pub fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    remove(path)?;
    create(path, bytes)
}

/// Deletes the file or the link at `path`, if there is one.
///
/// # Errors
///
/// When it cannot be deleted.
pub fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Writes a new file.
///
/// # Errors
///
/// When something has this name, or it cannot be written.
pub fn create(path: &Path, bytes: &[u8]) -> io::Result<()> {
    File::create_new(path)?.write_all(bytes)
}

/// What is compared of a file or folder.
#[derive(Debug, PartialEq, Eq)]
enum Node {
    /// Its size, and whether it can be run.
    File(u64, bool),
    Link(PathBuf),
    /// Git keeps no empty folders, except in place of a submodule.
    EmptyFolder,
    Other,
}

#[cfg(unix)]
fn runs(meta: &Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    meta.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn runs(_: &Metadata) -> bool {
    false
}

/// All below `root` by path, without git's own folder at the top.
fn tree(root: &Path) -> io::Result<BTreeMap<PathBuf, Node>> {
    let mut out = BTreeMap::new();
    let mut folders = vec![PathBuf::new()];
    let mut count = 0;
    while let Some(folder) = folders.pop() {
        let mut empty = true;
        for entry in fs::read_dir(root.join(&folder))? {
            let name = entry?.file_name();
            empty = false;
            count += 1;
            if count > TREE_MAX {
                return Err(io::Error::other(format!("has more than {TREE_MAX} files")));
            }
            let path = folder.join(name);
            if path.as_os_str() == ".git" {
                continue;
            }
            let full = root.join(&path);
            let meta = fs::symlink_metadata(&full)?;
            let node = if meta.is_dir() {
                folders.push(path);
                continue;
            } else if meta.is_file() {
                Node::File(meta.len(), runs(&meta))
            } else if meta.is_symlink() {
                Node::Link(fs::read_link(full)?)
            } else {
                Node::Other
            };
            out.insert(path, node);
        }
        if empty && !folder.as_os_str().is_empty() {
            out.insert(folder, Node::EmptyFolder);
        }
    }
    Ok(out)
}

/// Whether two files have the same bytes. Never holds more than a piece of them.
fn same_bytes(a: &Path, b: &Path) -> Result<bool, ReadError> {
    let (mut a, mut b) = (BufReader::new(open(a)?), BufReader::new(open(b)?));
    loop {
        let (x, y) = (
            io::BufRead::fill_buf(&mut a)?,
            io::BufRead::fill_buf(&mut b)?,
        );
        let n = x.len().min(y.len());
        if n == 0 {
            return Ok(x.len() == y.len());
        }
        if x[..n] != y[..n] {
            return Ok(false);
        }
        io::BufRead::consume(&mut a, n);
        io::BufRead::consume(&mut b, n);
    }
}

/// The paths, with `/`, of all files that are not the same in both trees: changed, added or deleted.
/// A renamed file is there with both paths.
///
/// # Errors
///
/// When a tree cannot be read or is too large.
pub fn changed(base: &Path, head: &Path) -> Result<Vec<String>, String> {
    let read = |root: &Path| tree(root).map_err(|e| format!("{}: {e}", root.display()));
    let (old, new) = (read(base)?, read(head)?);
    let mut out = Vec::new();
    for (path, node) in &old {
        let same = match (node, new.get(path)) {
            (Node::File(..), Some(other)) if node == other => {
                same_bytes(&base.join(path), &head.join(path))
                    .map_err(|e| format!("{}: {e}", path.display()))?
            }
            // A pipe or a device says nothing about itself.
            (Node::Other, _) => false,
            (node, other) => Some(node) == other,
        };
        if !same {
            out.push(slashes(path));
        }
    }
    out.extend(
        new.keys()
            .filter(|p| !old.contains_key(*p))
            .map(|p| slashes(p)),
    );
    Ok(out)
}

fn slashes(path: &Path) -> String {
    let parts = path.iter().map(|p| p.to_string_lossy());
    parts.collect::<Vec<_>>().join("/")
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    #[test]
    fn reads_are_limited_and_follow_nothing() {
        let d = tempfile::tempdir().unwrap();
        let at = |n: &str| d.path().join(n);
        fs::write(at("f"), b"12345").unwrap();
        symlink(at("f"), at("link")).unwrap();
        assert_eq!(read(&at("f"), 5).unwrap(), b"12345");
        assert!(matches!(read(&at("f"), 4), Err(ReadError::TooLarge(4))));
        assert!(matches!(read(&at("link"), 9), Err(ReadError::NotAFile)));
        assert_eq!(size(&at("f")).unwrap(), 5);
        assert!(matches!(size(&at("link")), Err(ReadError::NotAFile)));
        assert!(matches!(size(&at("none")), Err(ReadError::Missing)));
        assert!(matches!(read(d.path(), 9), Err(ReadError::NotAFile)));
        assert!(matches!(read(&at("none"), 9), Err(ReadError::Missing)));
        let kinds = list(d.path(), 2).unwrap().unwrap();
        assert_eq!(
            kinds,
            [("f".into(), Kind::File), ("link".into(), Kind::Other)]
        );
        assert!(list(d.path(), 1).unwrap().is_none());
        assert!(list(&at("f"), 9).is_err());
        // Writing replaces the link, not what it points to.
        replace(&at("link"), b"new").unwrap();
        assert_eq!(fs::read(at("f")).unwrap(), b"12345");
        assert_eq!(read(&at("link"), 9).unwrap(), b"new");
        assert!(create(&at("f"), b"").is_err());
    }

    #[test]
    fn every_difference_is_found() {
        let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        for d in [&a, &b] {
            let at = |n: &str| d.path().join(n);
            fs::create_dir_all(at(".git")).unwrap();
            fs::create_dir_all(at("x/.git")).unwrap();
            for f in ["same", "size", "bytes", "mode", "kind", "x/.git/f"] {
                fs::write(at(f), b"abc").unwrap();
            }
            symlink("same", at("link")).unwrap();
        }
        fs::write(a.path().join(".git/x"), b"1").unwrap();
        assert_eq!(changed(a.path(), b.path()).unwrap(), Vec::<String>::new());
        let at = |n: &str| b.path().join(n);
        fs::write(at("size"), b"abcd").unwrap();
        fs::write(at("bytes"), b"abd").unwrap();
        fs::write(at("x/.git/f"), b"abd").unwrap();
        fs::set_permissions(at("mode"), fs::Permissions::from_mode(0o755)).unwrap();
        fs::remove_file(at("kind")).unwrap();
        symlink("same", at("kind")).unwrap();
        replace(&at("link"), b"abc").unwrap();
        fs::rename(at("same"), at("x/moved")).unwrap();
        fs::create_dir(at("sub")).unwrap();
        let mut found = changed(a.path(), b.path()).unwrap();
        found.sort();
        let all = [
            "bytes", "kind", "link", "mode", "same", "size", "sub", "x/.git/f", "x/moved",
        ];
        assert_eq!(found, all);
    }
}
