//! `ember-sign`: checks a release of the EmberMesh app store and signs its catalog. This is all that
//! runs where the signing key is, so it does nothing else, and it contains nothing that runs an app.

#![forbid(unsafe_code)]

use std::fs::File;
use std::io::{self, IsTerminal};
use std::path::PathBuf;
use std::process::ExitCode;

use ember_store::args::{Args, Before};
use ember_store::catalog::{CATALOG, Catalog, SIGNATURE, is_commit};
use ember_store::report::{Error, program};
use ember_store::succession::Previous;
use ember_store::text::visible;
use ember_store::{dist, files, key};

const USAGE: &str = "\
ember-sign: checks a release of the EmberMesh app store and signs its catalog.
The formats are in docs/format.md.

  ember-sign DIST --previous DIR|none [--previous-pubkey HEX] --pubkey HEX --commit SHA --key-stdin

DIST is the folder that `ember-app pack` wrote. --previous is a folder with the last catalog.json and
catalog.json.sig. --previous-pubkey is its key when it is not --pubkey, because the key was replaced.
--commit is the commit the catalog must be made from. The key, 64 hex digits, is read from standard
input after all checks. Exit code 1: a rule or a signature failed. 2: usage, I/O or an internal error.
";

/// What to sign.
#[derive(Debug, PartialEq, Eq)]
struct Job {
    dist: PathBuf,
    previous: Before,
    pubkey: String,
    commit: String,
}

/// Reads the arguments; `None` asks for the help text.
fn parse(args: &[String]) -> Result<Option<Job>, String> {
    if args.iter().any(|a| a == "--help" || a == "-h") {
        return Ok(None);
    }
    let valued = ["--previous", "--previous-pubkey", "--pubkey", "--commit"];
    let mut a = Args::new(args, &valued, &["--key-stdin"])?;
    a.need("--key-stdin")?;
    let job = Job {
        dist: a.word("DIST")?.into(),
        previous: a.need_previous()?,
        pubkey: a.need("--pubkey")?,
        commit: a.need("--commit")?,
    };
    a.end()?;
    if !is_commit(&job.commit) {
        return Err("--commit is not 40 lowercase hex digits".into());
    }
    Ok(Some(job))
}

fn sign(job: &Job) -> Result<(), Error> {
    let public = key::public(&job.pubkey).map_err(|e| Error::Failed(format!("--pubkey: {e}")))?;
    let last = dist::last(&job.previous, || Ok(public))?;
    let last = last.as_ref().map_or(Previous::None, Previous::Catalog);
    // These bytes are what is checked and what is signed.
    let bytes = dist::catalog_bytes(&job.dist)?;
    let catalog = Catalog::parse(&bytes).map_err(Error::Rules)?;
    if catalog.commit != job.commit {
        let text = format!("is made from commit {}, not {}", catalog.commit, job.commit);
        return Err(Error::rule("E_COMMIT", CATALOG, text));
    }
    dist::check_release(&job.dist, &catalog, false, last)?;
    let seed = key::read_seed(stdin()?).map_err(Error::Failed)?;
    let sig = key::sign(&seed, &public, &bytes)?;
    drop(seed);
    let file = job.dist.join(SIGNATURE);
    files::create(&file, sig.as_bytes())
        .map_err(|e| Error::Failed(format!("{}: {e}", file.display())))?;
    // Once more from the files, as a reader will do it.
    let catalog = dist::signed_catalog(&job.dist, &public)?;
    dist::check_release(&job.dist, &catalog, true, last)
}

/// Standard input without the buffer of the standard library, which would keep a copy of the key.
fn stdin() -> Result<File, Error> {
    let stdin = io::stdin();
    if stdin.is_terminal() {
        let text = "pipe the signing key to standard input: typed here, it would be on the screen";
        return Err(Error::Failed(text.into()));
    }
    #[cfg(unix)]
    let own = std::os::fd::AsFd::as_fd(&stdin).try_clone_to_owned();
    #[cfg(windows)]
    let own = std::os::windows::io::AsHandle::as_handle(&stdin).try_clone_to_owned();
    own.map(Into::into)
        .map_err(|e| Error::Failed(format!("standard input: {e}")))
}

fn main() -> ExitCode {
    // Lossy: an argument that is not UTF-8 names nothing this program accepts.
    let args: Vec<_> = std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    match parse(&args) {
        Ok(Some(job)) => program("ember-sign", || sign(&job)),
        Ok(None) => {
            print!("{USAGE}");
            ExitCode::SUCCESS
        }
        Err(why) => {
            eprintln!("ember-sign: {}\n\n{USAGE}", visible(&why));
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(line: &str) -> Result<Option<Job>, String> {
        parse(&line.split(' ').map(Into::into).collect::<Vec<_>>())
    }

    #[test]
    fn arguments() {
        let commit = "0a".repeat(20);
        let good = format!("d --key-stdin --previous p --pubkey 00 --commit {commit}");
        let job = Job {
            dist: "d".into(),
            previous: Before::In {
                dir: "p".into(),
                pubkey: None,
            },
            pubkey: "00".into(),
            commit: commit.clone(),
        };
        assert_eq!(read(&good), Ok(Some(job)));
        assert_eq!(read("--help"), Ok(None));
        for (from, to) in [
            ("d ", ""),
            ("d ", "d e "),
            (" --key-stdin", ""),
            ("--key-stdin", "--key-stdin=0a"),
            (" --previous p", ""),
            (" --pubkey 00", ""),
            (&*format!(" --commit {commit}"), ""),
            (&*commit, "main"),
            (&*commit, &*commit.to_uppercase()),
            ("--previous", "--before"),
        ] {
            let line = good.replacen(from, to, 1);
            assert_ne!(line, good);
            assert!(read(&line).is_err(), "{line}");
        }
        let before = |line: String| read(&line).map(|job| job.unwrap().previous);
        let replaced = Before::In {
            dir: "p".into(),
            pubkey: Some("11".into()),
        };
        assert_eq!(before(format!("{good} --previous-pubkey 11")), Ok(replaced));
        let none = good.replace("--previous p", "--previous none");
        assert!(before(format!("{none} --previous-pubkey 11")).is_err());
    }
}
