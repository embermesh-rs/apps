//! `ember-keygen`: makes the key that signs the catalog of the EmberMesh app store. It writes the
//! private key to a new file and prints only the public one, with the commands that install both.

#![forbid(unsafe_code)]

use std::process::ExitCode;

use ember_store::args::Args;
use ember_store::report::{Error, program};
use ember_store::text::visible;

const USAGE: &str = "\
ember-keygen: makes the key that signs the catalog of the EmberMesh app store.
The setup is in docs/maintaining.md.

  ember-keygen DIR

Writes the private key to the new file DIR/em-apps-catalog-key.hex and prints the public key and the
next steps. DIR is made if it is missing. It must be yours, closed to group and others, and outside any
Git work tree. A key that is there is never overwritten. Exit code 2: usage, I/O or an internal error.
";

/// Reads the arguments; `None` asks for the help text.
fn parse(args: Vec<std::ffi::OsString>) -> Result<Option<String>, String> {
    // A changed name would put the key in another folder than the one that was asked for.
    let args = args.into_iter().map(|a| a.into_string());
    let args = args
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| "an argument is not UTF-8")?;
    if args.iter().any(|a| a == "--help" || a == "-h") {
        return Ok(None);
    }
    let mut a = Args::new(&args, &[], &[])?;
    let dir = a.word("DIR")?;
    a.end()?;
    Ok(Some(dir))
}

#[cfg(unix)]
mod unix {
    use std::fs::{self, DirBuilder, File, OpenOptions};
    use std::io::{self, ErrorKind, Write};
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
    use std::path::{Path, PathBuf};

    use ember_store::catalog::hex;
    use ember_store::key;
    use ember_store::text::visible;

    const KEY_FILE: &str = "em-apps-catalog-key.hex";

    /// Makes the key in `dir` and prints what to do with it.
    pub fn run(dir: &str) -> Result<(), String> {
        let dir = key_dir(Path::new(dir))?;
        let path = dir.join(KEY_FILE);
        let shown = plain(&path)?;
        let public = write_key(&dir, &path)?;
        let text = next_steps(shown, &public);
        let mut out = io::stdout().lock();
        out.write_all(text.as_bytes())
            .and_then(|()| out.flush())
            .map_err(|e| {
                format!("cannot print the public key: {e}. Delete {shown} and run this again")
            })
    }

    /// `path` as text, if it can be printed as it is: it becomes part of a command to copy.
    fn plain(path: &Path) -> Result<&str, String> {
        path.to_str()
            .filter(|p| visible(p) == *p)
            .ok_or_else(|| format!("{path:?}: use a folder without special characters in its path"))
    }

    /// Refuses a folder in a Git work tree, where a key is easily committed. `dir` is a path without
    /// links. A work tree has a folder `.git`, or a file when it is a submodule or a linked one.
    fn outside_git(dir: &Path) -> Result<(), String> {
        for folder in dir.ancestors() {
            let git = folder.join(".git");
            match fs::symlink_metadata(&git) {
                Err(e) if e.kind() == ErrorKind::NotFound => {}
                Err(e) => return Err(format!("{}: {e}", git.display())),
                Ok(_) => {
                    let (dir, folder) = (dir.display(), folder.display());
                    return Err(format!("{dir} is inside the Git work tree {folder}"));
                }
            }
        }
        Ok(())
    }

    /// Makes or checks the private folder for the key. Returns its path without links.
    fn key_dir(dir: &Path) -> Result<PathBuf, String> {
        // Without a slash at the end, which would make the system follow a link.
        let dir: PathBuf = dir.components().collect();
        let failed = |e: io::Error| format!("{}: {e}", dir.display());
        match fs::symlink_metadata(&dir) {
            Ok(_) => {}
            Err(e) if e.kind() == ErrorKind::NotFound => {
                let parent = match dir.parent() {
                    Some(p) if !p.as_os_str().is_empty() => p,
                    _ => Path::new("."),
                };
                let real = fs::canonicalize(parent)
                    .map_err(|e| format!("the parent folder {}: {e}", parent.display()))?;
                // Checked before anything is made, so that a refusal leaves nothing behind.
                outside_git(&real)?;
                plain(&real.join(dir.file_name().unwrap_or_default()))?;
                DirBuilder::new().mode(0o700).create(&dir).map_err(failed)?;
            }
            Err(e) => return Err(failed(e)),
        }
        let meta = fs::symlink_metadata(&dir).map_err(failed)?;
        if !meta.is_dir() {
            return Err(format!("{} is a link or not a folder", dir.display()));
        }
        if meta.mode() & 0o077 != 0 {
            let dir = dir.display();
            return Err(format!("{dir} is open to group or others: `chmod 700` it"));
        }
        let real = fs::canonicalize(&dir).map_err(failed)?;
        outside_git(&real)?;
        Ok(real)
    }

    /// Writes a new key to the new file `path` in `dir`. Returns the public key in hex.
    fn write_key(dir: &Path, path: &Path) -> Result<String, String> {
        let shown = path.display();
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)
            .map_err(|e| match e.kind() {
                ErrorKind::AlreadyExists => {
                    format!("{shown} exists already, and a key is never overwritten")
                }
                _ => format!("{shown}: {e}"),
            })?;
        // A file that did not get its key is of no use and would be in the way of the next run.
        fill(&mut file, dir, path).map_err(|why| match fs::remove_file(path) {
            Ok(()) => why,
            Err(e) => format!("{why}. Delete {shown}, which holds no good key: {e}"),
        })
    }

    /// Puts a new key in the empty `file` at `path`, and reads it back.
    fn fill(file: &mut File, dir: &Path, path: &Path) -> Result<String, String> {
        let failed = |e: io::Error| format!("{}: {e}", path.display());
        // The standard library does not tell who runs this, but a new file belongs to that user.
        let owner = fs::symlink_metadata(dir).map_err(failed)?.uid();
        if file.metadata().map_err(failed)?.uid() != owner {
            return Err(format!("{} belongs to another user", dir.display()));
        }
        let random = File::open("/dev/urandom").map_err(|e| format!("/dev/urandom: {e}"))?;
        let text = key::new_seed(random)?;
        file.write_all(text.as_bytes()).map_err(failed)?;
        file.sync_all().map_err(failed)?;
        let public = key::read_seed(text.as_bytes())?.verifying_key();
        let back = key::read_seed(File::open(path).map_err(failed)?);
        if back.map(|key| key.verifying_key()) != Ok(public) {
            let path = path.display();
            return Err(format!("{path} does not read back as it was written"));
        }
        Ok(hex(public.as_bytes()))
    }

    /// `text` as one word of a shell command.
    fn quoted(text: &str) -> String {
        format!("'{}'", text.replace('\'', r"'\''"))
    }

    /// What is printed. Each command names the repository, so none can change the settings of
    /// another one, whatever folder it is run in.
    fn next_steps(path: &str, public: &str) -> String {
        let secret = quoted(path);
        format!(
            "\
The private key is in {path}
Keep it private, and make an offline backup now.

Public key: {public}

Next steps, as in docs/maintaining.md:

1. In the root of this repository, write the public key to keys/catalog.pub, then commit it:

mkdir -p keys
printf '%s\\n' {public} > keys/catalog.pub

2. Set the variable of the repository:

gh variable set EM_APPS_PUBKEY --repo embermesh-rs/apps --body {public}

3. Make the environment `catalog` with its rules first (docs/maintaining.md). Only then add the secret:

gh secret set EM_APPS_SIGNING_KEY --repo embermesh-rs/apps --env catalog < {secret}
"
        )
    }
}

#[cfg(unix)]
fn run(dir: &str) -> Result<(), Error> {
    unix::run(dir).map_err(Error::Failed)
}

/// Without the modes of Unix, nothing here could keep the file private.
#[cfg(not(unix))]
fn run(_: &str) -> Result<(), Error> {
    let text = "this program runs only on Unix, where it can close the key file to others";
    Err(Error::Failed(text.into()))
}

fn main() -> ExitCode {
    match parse(std::env::args_os().skip(1).collect()) {
        Ok(Some(dir)) => program("ember-keygen", || run(&dir)),
        Ok(None) => {
            print!("{USAGE}");
            ExitCode::SUCCESS
        }
        Err(why) => {
            eprintln!("ember-keygen: {}\n\n{USAGE}", visible(&why));
            ExitCode::from(2)
        }
    }
}
