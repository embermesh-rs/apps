//! The program from the outside, on the release in `tool/tests/vectors`. The key there is a throwaway
//! key for tests, and its seed is no secret. More tests of this program are in `ember-app/tests`, where
//! releases can be packed.

use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use ember_store::catalog::{CATALOG, Catalog, SIGNATURE, hex};
use ember_store::key;

const SEED: &[u8; 32] = b"throwaway test key, never use it";

/// The exit code and the standard error of a run.
fn run(args: &[&str], stdin: &str) -> (Option<i32>, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_ember-sign"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // A run that fails early may be over before this is written.
    let _ = child.stdin.take().unwrap().write_all(stdin.as_bytes());
    let done = child.wait_with_output().unwrap();
    let err = String::from_utf8(done.stderr).unwrap();
    assert!(
        !err.contains(stdin.trim()) || stdin.is_empty(),
        "the key is never shown"
    );
    (done.status.code(), err)
}

#[test]
fn the_golden_signature() {
    let vectors = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/vectors/dist");
    let temp = tempfile::tempdir().unwrap();
    for entry in fs::read_dir(&vectors).unwrap() {
        let entry = entry.unwrap();
        if entry.file_name() != SIGNATURE {
            fs::copy(entry.path(), temp.path().join(entry.file_name())).unwrap();
        }
    }
    let seed = hex(SEED);
    let public = key::read_seed(seed.as_bytes()).unwrap().verifying_key();
    let public = hex(public.as_bytes());
    let catalog = fs::read(vectors.join(CATALOG)).unwrap();
    let commit = Catalog::parse(&catalog).unwrap().commit;
    let dist = temp.path().to_str().unwrap();
    let args = |commit| {
        [
            dist,
            "--previous",
            "none",
            "--pubkey",
            &public,
            "--commit",
            commit,
            "--key-stdin",
        ]
    };
    let other = "0".repeat(40);
    let (code, err) = run(&args(&other), &seed);
    assert!(
        code == Some(1) && err.starts_with("error[E_COMMIT]"),
        "{err}"
    );
    let (code, err) = run(&args(&commit), "");
    assert!(code == Some(2) && err.starts_with("ember-sign: "), "{err}");
    assert!(!temp.path().join(SIGNATURE).exists());
    let (code, err) = run(&args(&commit), &seed);
    assert_eq!((code, err.as_str()), (Some(0), ""));
    let read = |dir: &Path| fs::read(dir.join(SIGNATURE)).unwrap();
    assert!(read(temp.path()) == read(&vectors));
}
