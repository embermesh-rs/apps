//! The commands: what is read, checked and written, in which order.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;

use ed25519_dalek::VerifyingKey;
use em_appkit::cfg::AppId;
use em_ui::sim_app::device::Step;
use ember_store::args::Before;
use ember_store::catalog::{CATALOG, FileFacts, Wanted, is_commit, is_time, shot_name};
use ember_store::files::{self, ReadError};
use ember_store::page::SHOTS_MAX;
use ember_store::picture::{self, PICTURE_MAX};
use ember_store::report::{Error, Finding, done};
use ember_store::succession::Previous;
use ember_store::text::visible;
use ember_store::{dist, key};

use crate::args::{Command, USAGE};
use crate::history::{Last, PUBLIC_KEY, past_key};
use crate::owners::{self, Owned, Sides, app_of};
use crate::plan::{self, Repo, Shots};
use crate::{player, repo, summary};

fn failed(path: &Path) -> impl Fn(io::Error) -> Error {
    move |e| Error::Failed(format!("{}: {e}", path.display()))
}

/// Does what `command` says, in the repository at `root`.
///
/// # Errors
///
/// See [`Error`].
pub fn run(root: &Path, command: Command) -> Result<(), Error> {
    match command {
        Command::Help => {
            print!("{USAGE}");
            Ok(())
        }
        Command::Check {
            ids,
            previous,
            summary,
        } => summarized(summary.as_deref(), "Check", || check(root, &ids, &previous)),
        Command::Owners { base, actor } => check_owners(root, &base, &actor),
        Command::Run { id, out, steps } => play(root, &id, &out, &steps),
        Command::Shots { out, previous } => shots(root, &out, &previous),
        Command::Pack {
            out,
            shots,
            previous,
            commit,
            created,
            summary,
        } => summarized(summary.as_deref(), "Pack", || {
            pack(root, &out, &shots, &previous, &commit, &created)
        }),
        Command::Verify {
            dist,
            pubkey,
            previous,
        } => verify(&dist, &pubkey, previous.as_ref()),
    }
}

/// How a command went that has a summary.
struct Told {
    /// For standard error.
    notices: Vec<Finding>,
    /// Markdown for the file of `--summary`.
    summary: String,
    /// For standard output.
    out: String,
}

/// Runs `what`, adds its summary or its errors to the Markdown file at `path`, and shows the rest.
fn summarized(
    path: Option<&Path>,
    title: &str,
    what: impl FnOnce() -> Result<Told, Error>,
) -> Result<(), Error> {
    let result = what();
    if let Some(path) = path {
        let text = match &result {
            Ok(told) => &told.summary,
            Err(why) => &summary::failure(title, why),
        };
        let file = OpenOptions::new().append(true).create(true).open(path);
        let written = file.and_then(|mut f| f.write_all(text.as_bytes()));
        if let Err(e) = written {
            // The errors that were found are worth more than this one.
            result?;
            return Err(failed(path)(e));
        }
    }
    let told = result?;
    show(&told.notices);
    print!("{}", told.out);
    Ok(())
}

fn show(notices: &[Finding]) {
    for notice in notices {
        eprintln!("{notice}");
    }
}

/// The key in the repository.
fn repo_key(root: &Path) -> Result<VerifyingKey, Error> {
    let bytes = files::read(&root.join(PUBLIC_KEY), 65).map_err(|e| {
        let hint = match e {
            ReadError::Missing => "; without it only `--previous none` works",
            _ => "",
        };
        Error::Failed(format!("{PUBLIC_KEY}: {e}{hint}"))
    })?;
    let text = str::from_utf8(&bytes)
        .ok()
        .and_then(|s| s.strip_suffix('\n'));
    let key = text
        .ok_or_else(|| "is not 64 digits and a line feed".into())
        .and_then(key::public);
    key.map_err(|why| Error::Failed(format!("{PUBLIC_KEY}: {why}")))
}

/// The last catalog, checked against its key, and the store files of that time.
fn last(root: &Path, previous: &Before) -> Result<Last, Error> {
    let catalog = dist::last(previous, || repo_key(root))?;
    let mut last = Last::read(root, catalog);
    if let (
        Before::In {
            pubkey: Some(old), ..
        },
        Some(catalog),
    ) = (previous, &last.catalog)
    {
        // Otherwise a catalog that somebody signed with a key of their own could be the last one.
        if past_key(root, &catalog.commit).as_ref() != Some(old) {
            return Err(Error::Failed(format!(
                "--previous-pubkey: is not the key in {PUBLIC_KEY} at the commit of the last catalog, {}, \
                 or the Git history here does not have that commit",
                catalog.commit
            )));
        }
        let same = key::public(old).ok() == Some(repo_key(root)?);
        last.old_key = (!same).then(|| old.clone());
    }
    Ok(last)
}

/// A notice when changes of the store files cannot be seen.
fn unseen(repo: &Repo, last: &Last) -> Option<Finding> {
    let unknown = last.unknown(repo.apps.keys());
    let mut missed = Vec::new();
    if last.unknown_maintainers() {
        missed.push("changed maintainers are not noticed".to_owned());
    }
    if !unknown.is_empty() {
        missed.push(format!(
            "changed owners and changed steps of screenshots are not noticed for: {}",
            unknown.join(", ")
        ));
    }
    let path = if unknown.is_empty() {
        "store.toml"
    } else {
        "apps"
    };
    let text = format!(
        "the commit of the last catalog, or its store files, cannot be read from the Git history here, \
         so {}",
        missed.join(", and ")
    );
    (!missed.is_empty()).then(|| Finding::new("N_HISTORY", path, text))
}

/// All rules, on all apps. With `ids`, findings about other apps are left out.
fn check(root: &Path, ids: &[String], previous: &Before) -> Result<Told, Error> {
    let last = last(root, previous)?;
    let mut found = Vec::new();
    let repo = repo::load(root, &mut found)?;
    for id in ids {
        if !repo.apps.contains_key(id) && !repo.broken.contains(id) {
            return Err(Error::rule(
                "E_FOLDER",
                format!("apps/{id}"),
                "there is no such app",
            ));
        }
    }
    // Stand-ins of the right form, which are in no output. The time is later than any other.
    let (created, commit) = ("9999-12-31T23:59:59Z", "0".repeat(40));
    let next = plan::next(&repo, &last, created, &commit, None);
    let next = next.map_err(|more| found.extend(more)).ok();
    let mut summary = String::from("### Check: no errors\n\n");
    let mut notices = Vec::new();
    match &next {
        Some(next) if found.is_empty() => {
            summary = summary::changes(&repo, &last, next, false)?;
        }
        _ => summary += "Another app breaks a rule, so the changes are not listed.\n",
    }
    if let Some(next) = next {
        notices = next.notices;
        notices.extend(unseen(&repo, &last));
    }
    let asked = |f: &Finding| {
        ids.is_empty() || app_of(&f.path).is_none_or(|id| ids.iter().any(|i| i == id))
    };
    found.retain(asked);
    notices.retain(asked);
    done(found)?;
    Ok(Told {
        notices,
        summary,
        out: String::new(),
    })
}

fn check_owners(head: &Path, base: &Path, actor: &str) -> Result<(), Error> {
    let store = repo::store(base)?;
    let changed = files::changed(base, head).map_err(Error::Failed)?;
    let owned = |root: &Path, id: &str| -> Result<Owned, Error> {
        let there = |path: String| match fs::symlink_metadata(root.join(path)) {
            Ok(_) => Ok(true),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(failed(root)(e)),
        };
        if !there(format!("apps/{id}.toml"))? && !there(format!("apps/{id}"))? {
            return Ok(Owned::Absent);
        }
        let page = repo::store_file(root, id)?;
        Ok(page.map_or_else(Owned::Unclear, |p| Owned::By(p.owners)))
    };
    let mut apps = BTreeMap::new();
    for id in changed
        .iter()
        .filter_map(|p| app_of(p))
        .collect::<BTreeSet<_>>()
    {
        apps.insert(id.to_owned(), (owned(base, id)?, owned(head, id)?));
    }
    let sides = Sides {
        maintainers: store.maintainers,
        retired: store.retired.into_iter().map(|r| r.id).collect(),
        apps,
    };
    done(owners::decide(actor, &changed, &sides))
}

/// Shows the list of all steps, which has line ends of its own.
fn list_steps() {
    eprintln!("The steps are:\n{}", Step::HELP);
}

/// Names the app that runs now: one that ignores its stop ends the program, and nothing more is said.
fn starting(id: &str) {
    eprintln!("ember-app: starting {}", visible(id));
}

/// Plays one app for its author.
fn play(root: &Path, id: &str, out: &Path, steps: &[String]) -> Result<(), Error> {
    let app = AppId::new(id.as_bytes()).filter(|_| root.join("apps").join(id).is_dir());
    let Some(app) = app else {
        return Err(Error::Failed(format!("apps/{id}: there is no such app")));
    };
    let steps = if steps.is_empty() {
        let page = repo::store_file(root, id)?.map_err(|found| {
            // Each text begins with the field it is about.
            if found.iter().any(|f| f.text.starts_with("screenshots ")) {
                list_steps();
            }
            Error::Rules(found)
        })?;
        page.steps()
    } else {
        let parsed: Result<Vec<_>, _> = steps.iter().map(|s| parse_step(s)).collect();
        parsed
            .map_err(|e| {
                list_steps();
                Error::Failed(e)
            })?
            .concat()
    };
    let app = repo::app(root, app)?.map_err(Error::Rules)?;
    starting(id);
    let run =
        player::run(&app, steps).map_err(|e| Error::rule("E_RUN", format!("apps/{id}"), e))?;
    fs::create_dir_all(out).map_err(failed(out))?;
    for (name, png) in &run.shots {
        let file = out.join(format!("{name}.png"));
        files::replace(&file, png).map_err(failed(&file))?;
        println!("{}", visible(&file.display().to_string()));
    }
    for line in run.log.lines() {
        println!("log: {}", visible(line));
    }
    for chat in &run.sent {
        println!("a message went to {}", visible(chat));
    }
    match run.problem {
        Some(why) => Err(Error::rule("E_RUN", format!("apps/{id}"), why)),
        None => Ok(()),
    }
}

fn parse_step(s: &str) -> Result<Vec<Step>, String> {
    if s.contains(char::is_control) {
        return Err(format!("no such step: {s:?}"));
    }
    Step::parse(s).map_err(|_| format!("no such step: {s:?}"))
}

/// Reads the repository; any broken rule is an error.
fn load(root: &Path) -> Result<Repo, Error> {
    let mut found = Vec::new();
    let repo = repo::load(root, &mut found)?;
    done(found)?;
    Ok(repo)
}

fn shots(root: &Path, out: &Path, previous: &Before) -> Result<(), Error> {
    // All of this is read before any app runs.
    let last = last(root, previous)?;
    let repo = load(root)?;
    show(unseen(&repo, &last).as_slice());
    fs::create_dir_all(out).map_err(failed(out))?;
    // What an earlier run has left could be taken for new pictures.
    for id in repo.apps.keys() {
        for file in (1..=SHOTS_MAX).map(|k| out.join(shot_name(id, k))) {
            files::remove(&file).map_err(failed(&file))?;
        }
    }
    let mut found = Vec::new();
    for (id, (app, page)) in &repo.apps {
        if !plan::needs_pictures(app, page, &last) {
            continue;
        }
        let mut bad =
            |text: String| found.push(Finding::new("E_SHOTS", format!("apps/{id}"), text));
        starting(id);
        let run = match player::run(app, page.steps()) {
            Ok(run) => run,
            Err(why) => {
                bad(why);
                continue;
            }
        };
        if let Some(why) = run.problem {
            bad(why);
        }
        for k in 1..=page.shots() {
            let Some((_, png)) = run.shots.iter().find(|(name, _)| *name == k.to_string()) else {
                bad(format!("the app ended before shot {k}"));
                continue;
            };
            if let Err(why) = picture::check(png) {
                bad(format!("shot {k} {why}"));
            }
            let file = out.join(shot_name(id, k));
            files::replace(&file, png).map_err(failed(&file))?;
        }
    }
    done(found)
}

/// Makes the folder `out`, or takes it when it is empty.
fn new_folder(out: &Path) -> Result<(), Error> {
    fs::create_dir_all(out).map_err(failed(out))?;
    match files::list(out, 0).map_err(failed(out))? {
        Some(_) => Ok(()),
        None => Err(Error::Failed(format!("{}: is not empty", out.display()))),
    }
}

/// Reads the pictures in `dir`. An app that needs new ones must have all of them there. Another app may
/// have none, but not only some.
fn pictures(
    dir: &Path,
    repo: &Repo,
    last: &Last,
) -> Result<(Shots, BTreeMap<String, Vec<u8>>), Error> {
    let (mut shots, mut pictures, mut found) = (Shots::new(), BTreeMap::new(), Vec::new());
    for (id, (app, page)) in &repo.apps {
        let (mut facts, mut missing) = (Vec::new(), Vec::new());
        for name in (1..=page.shots()).map(|k| shot_name(id, k)) {
            let png = match files::read(&dir.join(&name), PICTURE_MAX) {
                Ok(png) => png,
                Err(ReadError::Io(e)) => return Err(failed(&dir.join(name))(e)),
                Err(e @ ReadError::Missing) => {
                    missing.push(Finding::new("E_SHOTS", name, e.to_string()));
                    continue;
                }
                Err(e) => {
                    found.push(Finding::new("E_SHOTS", name, e.to_string()));
                    continue;
                }
            };
            if let Err(why) = picture::check(&png) {
                found.push(Finding::new("E_SHOTS", &name, why));
            }
            facts.push(FileFacts::of(&png));
            pictures.insert(name, png);
        }
        if missing.len() == page.shots() && !plan::needs_pictures(app, page, last) {
            continue;
        }
        found.append(&mut missing);
        shots.insert(id.clone(), facts);
    }
    done(found)?;
    Ok((shots, pictures))
}

/// Writes the files of the next release, when there is anything new.
fn pack(
    root: &Path,
    out: &Path,
    shots: &Path,
    previous: &Before,
    commit: &str,
    created: &str,
) -> Result<Told, Error> {
    if !is_commit(commit) {
        return Err(Error::Failed(
            "--commit is not 40 lowercase hex digits".into(),
        ));
    }
    if !is_time(created) {
        let text = "--created is not a time such as 2026-12-25T10:00:00Z";
        return Err(Error::Failed(text.into()));
    }
    let last = last(root, previous)?;
    let repo = load(root)?;
    let (shots, pictures) = pictures(shots, &repo, &last)?;
    let next = plan::next(&repo, &last, created, commit, Some(&shots)).map_err(Error::Rules)?;
    let summary = summary::changes(&repo, &last, &next, true)?;
    // Nothing is published without a change: then this is the catalog there is.
    let number = next.catalog.number - u32::from(!next.changed);
    let mut told = Told {
        notices: next.notices,
        summary,
        out: format!("number={number}\nchanged={}\n", next.changed),
    };
    told.notices.extend(unseen(&repo, &last));
    if !next.changed {
        return Ok(told);
    }
    new_folder(out)?;
    let write = |name: &str, bytes: &[u8]| {
        let file = out.join(name);
        files::create(&file, bytes).map_err(failed(&file))
    };
    for (name, wanted) in next.catalog.files() {
        let from = match wanted {
            Wanted::Package { .. } => &next.packages,
            Wanted::Picture(_) => &pictures,
        };
        let bytes = from.get(name);
        write(
            name,
            bytes.ok_or_else(|| Error::Failed(format!("{name} was not made")))?,
        )?;
    }
    write(CATALOG, &next.catalog.to_bytes())?;
    Ok(told)
}

fn verify(dist: &Path, pubkey: &str, previous: Option<&Before>) -> Result<(), Error> {
    let public = key::public(pubkey).map_err(|e| Error::Failed(format!("--pubkey: {e}")))?;
    let catalog = dist::signed_catalog(dist, &public)?;
    let last = previous.map(|p| dist::last(p, || Ok(public))).transpose()?;
    let last = match &last {
        None => Previous::Unknown,
        Some(None) => Previous::None,
        Some(Some(c)) => Previous::Catalog(c),
    };
    dist::check_release(dist, &catalog, true, last)
}
