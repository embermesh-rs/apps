//! `ember-keygen` from the outside. The keys it makes here are thrown away with their folders.

#![cfg(unix)]

use std::ffi::OsStr;
use std::fs::{self, File, Permissions};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{PermissionsExt, chown, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;

use ember_store::key;
use tempfile::TempDir;

const PROGRAM: &str = env!("CARGO_BIN_EXE_ember-keygen");
const KEY_FILE: &str = "em-apps-catalog-key.hex";

/// The exit code, standard output and standard error of a command.
fn output(command: &mut Command) -> (Option<i32>, String, String) {
    let done = command.output().unwrap();
    let text = |bytes| String::from_utf8(bytes).unwrap();
    (done.status.code(), text(done.stdout), text(done.stderr))
}

/// Makes a key in `dir`: its file and what was printed.
fn make(dir: &Path) -> (PathBuf, String) {
    let (code, out, err) = output(Command::new(PROGRAM).arg(dir));
    assert_eq!((code, err.as_str()), (Some(0), ""));
    (fs::canonicalize(dir).unwrap().join(KEY_FILE), out)
}

/// Checks that `dir` is refused with `why`, and nothing is printed to standard output.
fn refused(dir: &Path, why: &str) {
    let (code, out, err) = output(Command::new(PROGRAM).arg(dir));
    assert_eq!((code, out.as_str()), (Some(2), ""), "{err}");
    assert!(err.starts_with("ember-keygen: "), "{err}");
    assert!(err.contains(why), "{err}");
}

fn mode(path: &Path) -> u32 {
    fs::symlink_metadata(path).unwrap().permissions().mode() & 0o7777
}

fn set_mode(path: &Path, mode: u32) {
    fs::set_permissions(path, Permissions::from_mode(mode)).unwrap();
}

/// The public key in what was printed.
fn public(out: &str) -> &str {
    let mut lines = out.lines();
    lines.find_map(|l| l.strip_prefix("Public key: ")).unwrap()
}

/// The only line that begins with `start`.
fn line<'a>(out: &'a str, start: &str) -> &'a str {
    let mut lines = out.lines().filter(|l| l.starts_with(start));
    let line = lines.next().unwrap();
    assert_eq!(lines.next(), None);
    line
}

#[test]
fn the_file_is_private_and_well_formed() {
    let temp = TempDir::new().unwrap();
    let dir = temp.path().join("keys");
    // The modes do not depend on what the user allows for new files.
    let (code, out, err) = output(
        Command::new("sh")
            .args(["-c", "umask 0; exec \"$0\" \"$1\"", PROGRAM])
            .arg(&dir),
    );
    assert_eq!(code, Some(0), "{err}");
    let path = dir.join(KEY_FILE);
    assert_eq!((mode(&dir), mode(&path)), (0o700, 0o600));
    let text = fs::read_to_string(&path).unwrap();
    let seed = text.strip_suffix('\n').unwrap();
    assert_eq!(seed.len(), 64);
    assert!(seed.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
    assert!(!format!("{out}{err}").to_lowercase().contains(seed));
}

#[test]
fn the_commands_are_only_for_this_repository() {
    let temp = TempDir::new().unwrap();
    let (path, out) = make(&temp.path().join("keys"));
    let shown = path.to_str().unwrap();
    assert!(out.contains(shown));
    assert!(out.contains("Keep it private, and make an offline backup now."));
    // The name of the temporary folder is random and may hold any letters.
    let out = out.replace(shown, "PATH");
    assert!(!out.to_lowercase().contains("ota"), "{out}");
    let commands: Vec<_> = out.lines().filter(|l| l.contains("gh ")).collect();
    assert_eq!(commands.len(), 2);
    for command in commands {
        assert!(command.contains(" --repo embermesh-rs/apps "), "{command}");
    }
}

#[test]
fn the_commands_work_as_printed() {
    let temp = TempDir::new().unwrap();
    // A name that the shell would take apart.
    let (path, out) = make(&temp.path().join("it's $HOME; my `key`"));
    let shell = |script: &str| {
        let mut sh = Command::new("sh");
        let (code, out, err) = output(sh.args(["-ec", script]).current_dir(temp.path()));
        assert_eq!((code, err.as_str()), (Some(0), ""), "{script}");
        out
    };
    let public = public(&out);
    shell(&format!(
        "{}\n{}",
        line(&out, "mkdir "),
        line(&out, "printf ")
    ));
    let written = fs::read_to_string(temp.path().join("keys/catalog.pub")).unwrap();
    assert_eq!(written, format!("{public}\n"));
    // In place of the real program, one that shows its arguments and what it is given to read.
    let gh = |rest: &str| shell(&format!("gh() {{ echo \"$*\"; cat; }}\n{rest}"));
    let variable = gh(&format!("{} < /dev/null", line(&out, "gh variable ")));
    let wanted = format!("variable set EM_APPS_PUBKEY --repo embermesh-rs/apps --body {public}\n");
    assert_eq!(variable, wanted);
    let secret = gh(line(&out, "gh secret "));
    let wanted = "secret set EM_APPS_SIGNING_KEY --repo embermesh-rs/apps --env catalog\n";
    let seed = fs::read_to_string(path).unwrap();
    assert!(secret == format!("{wanted}{seed}"), "the secret is the key");
}

#[test]
fn the_key_signs_for_the_printed_public_key() {
    let temp = TempDir::new().unwrap();
    let (path, out) = make(&temp.path().join("a"));
    let public_key = key::public(public(&out)).unwrap();
    let seed = key::read_seed(File::open(path).unwrap()).unwrap();
    let sig = key::sign(&seed, &public_key, b"{}\n").unwrap();
    assert!(key::verify(&public_key, b"{}\n", sig.as_bytes()).is_ok());
    // Another key is another key.
    let (_, other) = make(&temp.path().join("b"));
    assert_ne!(public(&out), public(&other));
    let other = key::public(public(&other)).unwrap();
    assert!(key::verify(&other, b"{}\n", sig.as_bytes()).is_err());
}

#[test]
fn a_key_is_never_overwritten() {
    let temp = TempDir::new().unwrap();
    let dir = temp.path().join("keys");
    let (path, _) = make(&dir);
    let before = fs::read(&path).unwrap();
    refused(&dir, "never overwritten");
    assert!(fs::read(&path).unwrap() == before);
    // Nor is a link with that name followed.
    fs::remove_file(&path).unwrap();
    symlink(temp.path().join("elsewhere"), &path).unwrap();
    refused(&dir, "never overwritten");
    assert!(!temp.path().join("elsewhere").exists());
}

#[test]
fn only_a_private_folder_is_used() {
    let temp = TempDir::new().unwrap();
    let dir = temp.path().join("keys");
    fs::create_dir(&dir).unwrap();
    for open in [0o755, 0o750, 0o720, 0o701] {
        set_mode(&dir, open);
        refused(&dir, "chmod 700");
        assert_eq!(mode(&dir), open, "it is not changed");
    }
    set_mode(&dir, 0o700);
    let link = temp.path().join("link");
    symlink(&dir, &link).unwrap();
    refused(&link, "is a link");
    refused(&link.join(""), "is a link");
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
    let file = temp.path().join("file");
    fs::write(&file, "").unwrap();
    refused(&file, "not a folder");
    refused(&temp.path().join("none/keys"), "the parent folder");
    assert!(!temp.path().join("none").exists());
    // Only root can give a folder away, and only root could then write to it.
    if chown(&dir, Some(1), None).is_ok() {
        refused(&dir, "another user");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
        chown(&dir, Some(0), None).unwrap();
    }
    make(&dir);
}

#[test]
fn no_key_in_a_git_work_tree() {
    let temp = TempDir::new().unwrap();
    let at = |name: &str| temp.path().join(name);
    fs::create_dir_all(at("clone/.git")).unwrap();
    fs::create_dir_all(at("clone/deep")).unwrap();
    fs::create_dir(at("linked")).unwrap();
    fs::write(at("linked/.git"), "gitdir: elsewhere\n").unwrap();
    symlink(at("clone/deep"), at("way-in")).unwrap();
    for name in [
        "clone/keys",
        "clone/deep/keys",
        "linked/keys",
        "way-in/keys",
    ] {
        refused(&at(name), "Git work tree");
        assert!(!at(name).exists(), "nothing is made");
    }
    set_mode(&at("clone"), 0o700);
    refused(&at("clone"), "Git work tree");
    assert!(!at("clone").join(KEY_FILE).exists());
}

#[test]
fn names_that_cannot_be_printed() {
    let temp = TempDir::new().unwrap();
    for name in [&b"a\nb"[..], b"a\xffb"] {
        let dir = temp.path().join(OsStr::from_bytes(name));
        let (code, out, _) = output(Command::new(PROGRAM).arg(&dir));
        assert_eq!((code, out.as_str()), (Some(2), ""));
    }
    assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 0);
}

#[test]
fn usage() {
    for args in [&[][..], &[""], &["a", "b"], &["--force", "a"]] {
        let temp = TempDir::new().unwrap();
        let mut command = Command::new(PROGRAM);
        let (code, out, err) = output(command.args(args).current_dir(temp.path()));
        assert_eq!((code, out.as_str()), (Some(2), ""), "{args:?}");
        assert!(err.contains("ember-keygen DIR"), "{err}");
        assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 0);
    }
    let (code, out, _) = output(Command::new(PROGRAM).arg("--help"));
    assert!(code == Some(0) && out.contains("ember-keygen DIR"));
}
