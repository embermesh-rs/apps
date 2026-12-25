//! A repository in a temporary folder, and the program run in it.

use std::cell::RefCell;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use ed25519_dalek::SigningKey;
use tempfile::TempDir;

pub const COMMIT: &str = "0123456789012345678901234567890123456789";

/// How a run of the program went.
#[derive(Debug)]
pub struct Ran {
    pub code: i32,
    pub out: String,
    pub err: String,
}

impl Ran {
    #[track_caller]
    pub fn good(self) -> Self {
        assert_eq!(self.code, 0, "{}", self.err);
        self
    }

    /// It ended with `code` and said `text`.
    #[track_caller]
    pub fn bad(self, code: i32, text: &str) {
        assert_eq!(self.code, code, "{}", self.err);
        assert!(self.err.contains(text), "{text:?} is not in {}", self.err);
    }
}

/// Runs `ember-app` in `root`.
pub fn ember(root: &Path, args: &[&str], stdin: &str) -> Ran {
    start(
        Path::new(env!("CARGO_BIN_EXE_ember-app")),
        root,
        args,
        stdin,
    )
}

/// Runs `ember-sign` in `root`. It must have been built already: Cargo builds only the programs of the
/// package under test, so run these tests with `cargo test --workspace`, which puts `ember-sign` beside
/// `ember-app`. With `-p ember-app` it is missing, or an old one is used.
pub fn ember_sign(root: &Path, args: &[&str], stdin: &str) -> Ran {
    let program = Path::new(env!("CARGO_BIN_EXE_ember-app"))
        .with_file_name(format!("ember-sign{}", std::env::consts::EXE_SUFFIX));
    assert!(program.exists(), "test with `cargo test --workspace`");
    start(&program, root, args, stdin)
}

/// Runs a program. No line it prints may be a command to the runner of GitHub Actions.
fn start(program: &Path, root: &Path, args: &[&str], stdin: &str) -> Ran {
    let mut child = Command::new(program)
        .args(args)
        .current_dir(root)
        // As in a Git hook of another repository: it must not matter.
        .env("GIT_DIR", "/nowhere")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // A command that needs no input may be over before this is written.
    let _ = child.stdin.take().unwrap().write_all(stdin.as_bytes());
    let done = child.wait_with_output().unwrap();
    let ran = Ran {
        code: done.status.code().expect("not killed"),
        out: String::from_utf8(done.stdout).unwrap(),
        err: String::from_utf8(done.stderr).unwrap(),
    };
    no_commands(&ran.out);
    no_commands(&ran.err);
    ran
}

#[track_caller]
pub fn no_commands(text: &str) {
    for line in text.split(['\n', '\r']) {
        let command = line.trim_start().starts_with("::") || line.contains("##[");
        assert!(!command, "{line:?}");
    }
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A picture as a screenshot has it, in one shade of grey.
pub fn png(shade: u8) -> Vec<u8> {
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, 320, 240);
    enc.set_color(png::ColorType::Rgb);
    let mut writer = enc.write_header().unwrap();
    writer
        .write_image_data(&vec![shade; 320 * 240 * 3])
        .unwrap();
    writer.finish().unwrap();
    out
}

/// A random seed and its public key, in hex.
fn new_key() -> (String, String) {
    let mut seed = [0; 32];
    let mut random = fs::File::open("/dev/urandom").unwrap();
    std::io::Read::read_exact(&mut random, &mut seed).unwrap();
    let public = hex(SigningKey::from_bytes(&seed).verifying_key().as_bytes());
    (hex(&seed), public)
}

/// A repository with a key that was made for this test only.
pub struct Repo {
    temp: TempDir,
    pub seed: String,
    pub public: String,
    /// What the next catalog is made from.
    pub commit: RefCell<String>,
}

impl Repo {
    pub fn new() -> Self {
        let (seed, public) = new_key();
        let repo = Self {
            temp: tempfile::tempdir().unwrap(),
            seed,
            public,
            commit: RefCell::new(COMMIT.into()),
        };
        repo.write("store.toml", "maintainers = [\"boss\"]\n");
        repo.write("keys/catalog.pub", format!("{}\n", repo.public));
        fs::create_dir(repo.at("shots")).unwrap();
        repo
    }

    /// Replaces the signing key, and gives the old public key.
    pub fn replace_key(&mut self) -> String {
        let (seed, public) = new_key();
        self.seed = seed;
        self.write("keys/catalog.pub", format!("{public}\n"));
        std::mem::replace(&mut self.public, public)
    }

    pub fn root(&self) -> PathBuf {
        self.temp.path().join("repo")
    }

    pub fn at(&self, path: &str) -> PathBuf {
        self.root().join(path)
    }

    pub fn write(&self, path: &str, data: impl AsRef<[u8]>) {
        let path = self.at(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, data).unwrap();
    }

    /// An app with one screenshot in `shots/`.
    pub fn app(&self, id: &str, version: &str) {
        let cfg = format!("api=1\nid={id}\nname=App {id}\nversion={version}\n");
        self.write(&format!("apps/{id}/APP.CFG"), cfg);
        self.write(&format!("apps/{id}/LICENSE"), "MIT\n");
        let lua = "ui.page{items = {ui.label{text = \"Hello\"}}}\n";
        self.write(&format!("apps/{id}/MAIN.LUA"), lua);
        self.page(id, "owner", "A test.");
        self.write(&format!("shots/{id}-1.png"), png(1));
    }

    pub fn page(&self, id: &str, owner: &str, summary: &str) {
        let page = format!(
            "author = \"Jane\"\nowners = [\"{owner}\"]\nsummary = \"{summary}\"\n\
             description = \"A test.\"\ncategory = \"tools\"\nlicense = \"MIT\"\n\
             handhelds = [\"lilygo-tdeck\"]\nscreenshots = [\"wait 100\", \"shot 1\"]\n"
        );
        self.write(&format!("apps/{id}.toml"), page);
    }

    pub fn run(&self, args: &[&str]) -> Ran {
        ember(&self.root(), args, "")
    }

    pub fn check(&self, previous: &str) -> Ran {
        self.run(&["check", "--previous", previous])
    }

    /// Packs, one second later than the previous catalog.
    pub fn pack(&self, out: &str, previous: &str) -> Ran {
        let last = fs::read(self.at(&format!("{previous}/catalog.json"))).ok();
        let last = last.and_then(|b| ember_store::catalog::Catalog::parse(&b).ok());
        let created = format!("2026-01-02T03:04:{:02}Z", 5 + last.map_or(0, |c| c.number));
        self.pack_at(out, previous, &created, &[])
    }

    pub fn pack_at(&self, out: &str, previous: &str, created: &str, more: &[&str]) -> Ran {
        let commit = self.commit.borrow();
        let args = [
            "pack",
            out,
            "--shots",
            "shots",
            "--previous",
            previous,
            "--commit",
            &commit,
            "--created",
            created,
        ];
        self.run(&[&args[..], more].concat())
    }

    /// Commits the apps to a Git history of the test's own; the next catalogs are made from this.
    pub fn commit(&self) {
        let git = |args: &[&str]| {
            let done = Command::new("git")
                .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
                .args(["-c", "commit.gpgsign=false"])
                .args(args)
                .current_dir(self.root())
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .output()
                .unwrap();
            assert!(done.status.success(), "{done:?}");
            String::from_utf8(done.stdout).unwrap().trim().to_owned()
        };
        git(&["init", "-q"]);
        git(&["add", "apps", "keys", "store.toml"]);
        git(&["commit", "-q", "-m", "x"]);
        *self.commit.borrow_mut() = git(&["rev-parse", "HEAD"]);
    }

    pub fn sign(&self, dist: &str, previous: &str) -> Ran {
        let commit = self.commit.borrow().clone();
        self.sign_as(dist, previous, &commit)
    }

    pub fn sign_as(&self, dist: &str, previous: &str, commit: &str) -> Ran {
        self.sign_with(dist, previous, commit, &[])
    }

    pub fn sign_with(&self, dist: &str, previous: &str, commit: &str, more: &[&str]) -> Ran {
        let args = [
            dist,
            "--previous",
            previous,
            "--pubkey",
            &self.public,
            "--commit",
            commit,
            "--key-stdin",
        ];
        let args = [&args[..], more].concat();
        let ran = ember_sign(&self.root(), &args, &format!("{}\n", self.seed));
        assert!(
            !format!("{ran:?}").contains(&self.seed),
            "the key is never shown"
        );
        ran
    }

    pub fn verify(&self, dist: &str, previous: Option<&str>) -> Ran {
        let mut args = vec!["verify", dist, "--pubkey", &self.public];
        args.extend(previous.iter().flat_map(|p| ["--previous", *p]));
        self.run(&args)
    }

    /// Packs, signs and verifies.
    #[track_caller]
    pub fn publish(&self, out: &str, previous: &str) {
        self.pack(out, previous).good();
        self.sign(out, previous).good();
        self.verify(out, Some(previous)).good();
        self.verify(out, None).good();
    }

    /// Signs whatever is in the catalog of `dist`, as somebody with the key could.
    pub fn force_sign(&self, dist: &str) {
        let catalog = fs::read(self.at(&format!("{dist}/catalog.json"))).unwrap();
        let key = ember_store::key::read_seed(self.seed.as_bytes()).unwrap();
        let sig = ember_store::key::sign(&key, &key.verifying_key(), &catalog).unwrap();
        self.write(&format!("{dist}/catalog.json.sig"), sig);
    }

    /// Changes the text of a catalog.
    #[track_caller]
    pub fn edit(&self, path: &str, from: &str, to: &str) {
        let old = fs::read_to_string(self.at(path)).unwrap();
        let new = old.replacen(from, to, 1);
        assert_ne!(old, new, "{from:?} is in {path}");
        self.write(path, new);
    }

    /// Copies a folder of files.
    pub fn copy(&self, from: &str, to: &str) {
        copy(&self.at(from), &self.at(to));
    }

    pub fn names(&self, dir: &str) -> Vec<String> {
        let all = fs::read_dir(self.at(dir)).unwrap();
        let mut all: Vec<_> = all
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        all.sort();
        all
    }
}

pub fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let to = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &to);
        } else {
            fs::copy(entry.path(), to).unwrap();
        }
    }
}
