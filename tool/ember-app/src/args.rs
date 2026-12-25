//! The command line.

use std::path::PathBuf;

use ember_store::args::{Args, Before};

/// The help text.
pub const USAGE: &str = "\
ember-app: checks, plays, packs and verifies the apps of the EmberMesh app store.
Run it from the root of the repository. The formats are in docs/format.md.

  check [ID]... --previous DIR|none [--previous-pubkey HEX] [--summary FILE]
      Checks all rules. With ids, shows only what is wrong with these apps and the repository.
  owners --base DIR --actor LOGIN
      Whether LOGIN may make the change from the checkout DIR to this one. Both must be clean
      checkouts: any other file, such as a build in tool/target, counts as a change.
  run ID OUT [STEP]...
      Plays an app and writes its pictures to the folder OUT; without steps, its screenshot steps.
  shots OUT --previous DIR|none [--previous-pubkey HEX]
      Renders the screenshots of the apps that need new ones since the last catalog. Older pictures
      of the apps in OUT are deleted.
  pack OUT --shots DIR --previous DIR|none [--previous-pubkey HEX] --commit SHA --created TIME
       [--summary FILE]
      Writes the files of the next release to the new or empty folder OUT. ember-sign signs it.
  verify DIST --pubkey HEX [--previous DIR|none] [--previous-pubkey HEX]
      Checks a signed release.

--previous is a folder with the last catalog.json and catalog.json.sig. --previous-pubkey is its key when
the signing key was replaced since; without it, that is keys/catalog.pub, or --pubkey for verify. Whether
maintainers, owners or the steps of the screenshots have changed is only in the Git history: it must have
the commit of that catalog. --summary adds Markdown to the end of FILE. Exit code 1: a rule or a signature
failed. 2: usage, I/O or an internal error.
";

/// What to do. The fields are named as in [`USAGE`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(missing_docs, reason = "USAGE describes these")]
pub enum Command {
    Help,
    Check {
        ids: Vec<String>,
        previous: Before,
        summary: Option<PathBuf>,
    },
    Owners {
        base: PathBuf,
        actor: String,
    },
    Run {
        id: String,
        out: PathBuf,
        steps: Vec<String>,
    },
    Shots {
        out: PathBuf,
        previous: Before,
    },
    Pack {
        out: PathBuf,
        shots: PathBuf,
        previous: Before,
        commit: String,
        created: String,
        summary: Option<PathBuf>,
    },
    Verify {
        dist: PathBuf,
        pubkey: String,
        previous: Option<Before>,
    },
}

/// Reads the arguments, without the name of the program.
///
/// # Errors
///
/// What is wrong with them, in words.
pub fn parse(args: &[String]) -> Result<Command, String> {
    let (command, rest) = args.split_first().ok_or("which command?")?;
    if args.iter().any(|a| a == "--help" || a == "-h") {
        return Ok(Command::Help);
    }
    let known: &[&str] = match command.as_str() {
        "help" => return Ok(Command::Help),
        "check" => &["--previous", "--previous-pubkey", "--summary"],
        "owners" => &["--base", "--actor"],
        "run" => &[],
        "shots" => &["--previous", "--previous-pubkey"],
        "pack" => &[
            "--shots",
            "--previous",
            "--previous-pubkey",
            "--commit",
            "--created",
            "--summary",
        ],
        "verify" => &["--previous", "--previous-pubkey", "--pubkey"],
        _ => return Err(format!("unknown command {command:?}")),
    };
    let mut a = Args::new(rest, known, &[])?;
    let parsed = match command.as_str() {
        "check" => Command::Check {
            previous: a.need_previous()?,
            summary: a.option("--summary").map(Into::into),
            ids: a.words(),
        },
        "owners" => Command::Owners {
            base: a.need("--base")?.into(),
            actor: a.need("--actor")?,
        },
        "run" => Command::Run {
            id: a.word("ID")?,
            out: a.word("OUT")?.into(),
            steps: a.words(),
        },
        "shots" => Command::Shots {
            out: a.word("OUT")?.into(),
            previous: a.need_previous()?,
        },
        "pack" => Command::Pack {
            out: a.word("OUT")?.into(),
            shots: a.need("--shots")?.into(),
            previous: a.need_previous()?,
            commit: a.need("--commit")?,
            created: a.need("--created")?,
            summary: a.option("--summary").map(Into::into),
        },
        _ => Command::Verify {
            dist: a.word("DIST")?.into(),
            pubkey: a.need("--pubkey")?,
            previous: a.previous()?,
        },
    };
    a.end()?;
    Ok(parsed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(line: &str) -> Result<Command, String> {
        parse(&line.split(' ').map(Into::into).collect::<Vec<_>>())
    }

    #[test]
    fn commands() {
        assert_eq!(
            read("check A B --previous none --summary=s"),
            Ok(Command::Check {
                ids: vec!["A".into(), "B".into()],
                previous: Before::None,
                summary: Some("s".into())
            })
        );
        assert_eq!(
            read("verify d --previous p --pubkey 00"),
            Ok(Command::Verify {
                dist: "d".into(),
                pubkey: "00".into(),
                previous: Some(Before::In {
                    dir: "p".into(),
                    pubkey: None
                })
            })
        );
        assert_eq!(
            read("shots o --previous p --previous-pubkey 11"),
            Ok(Command::Shots {
                out: "o".into(),
                previous: Before::In {
                    dir: "p".into(),
                    pubkey: Some("11".into())
                }
            })
        );
        assert_eq!(read("run A --help"), Ok(Command::Help));
        assert!(parse(&["run".into(), "A".into(), "o".into(), "wait 5".into()]).is_ok());
    }

    #[test]
    fn mistakes() {
        for line in [
            "",
            "jump",
            "check",
            "check --previous",
            "check --previous=",
            "check --previous a --previous b",
            "check --previous none --out x",
            "check --previous none --previous-pubkey 11",
            "check --previous-pubkey 11",
            "shots",
            "shots a",
            "shots a b --previous none",
            "sign d --previous none --pubkey 00 --key-stdin",
            "verify d",
            "verify d --pubkey 00 --previous-pubkey 11",
            "owners --base x",
            "pack o --previous none --commit a --created b",
        ] {
            assert!(read(line).is_err(), "{line}");
        }
        assert!(parse(&[]).is_err());
    }
}
