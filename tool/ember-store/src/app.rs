//! An app's folder. The handheld's own code decides whether it is an app; the rules of the store
//! come on top.

use std::collections::BTreeSet;

use em_appkit::cfg::{AppId, Broken, Perms};
use em_appkit::package::{CODE_MAX, FileBuf, Package};

use crate::diagnose;
use crate::report::Finding;
use crate::tar;

/// The most files of an app.
pub const FILES_MAX: usize = 64;
/// The most bytes all assets have together.
pub const ASSETS_MAX: usize = 1024 * 1024;
const CFG: &str = "APP.CFG";
const LICENSE: &str = "LICENSE";

/// The permissions by the names `APP.CFG` has for them, in the order of their bits.
pub(crate) const PERMISSIONS: [(Perms, &str); 5] = [
    (Perms::FULLSCREEN, "fullscreen"),
    (Perms::CONTACTS, "contacts"),
    (Perms::CHANNELS, "channels"),
    (Perms::MSG_READ, "messages.read"),
    (Perms::MSG_SEND, "messages.send"),
];

/// All permissions: the store has apps for every firmware.
pub(crate) fn served() -> Perms {
    PERMISSIONS
        .iter()
        .fold(Perms::NONE, |all, (p, _)| all.with(*p))
}

/// The names of `perms`; `None` when a bit has no name here.
fn names(perms: Perms) -> Option<Vec<String>> {
    if !served().has(perms) {
        return None;
    }
    let mine = PERMISSIONS.iter().filter(|(p, _)| perms.has(*p));
    Some(mine.map(|(_, name)| (*name).to_owned()).collect())
}

/// Whether `list` has known names only, in the order of the bits and none twice.
pub fn permissions_in_order(list: &[String]) -> bool {
    let mut all = PERMISSIONS.iter();
    list.iter().all(|name| all.any(|(_, known)| name == known))
}

/// Whether the file is `APP.CFG` or a source, which the handheld's hash covers. All others are
/// assets.
pub fn is_code(name: &str) -> bool {
    name == CFG || name.ends_with(".LUA")
}

/// The rule for an id, in words.
pub(crate) const WHAT_AN_ID_IS: &str = "1 to 8 of A-Z, 0-9, _ and -, the first a letter or a digit";

/// Whether Windows keeps this name, an id or a file's without its extension, for a device. Nobody could
/// check out the repository or copy the app to a card there.
pub fn is_reserved(base: &str) -> bool {
    let port = base.strip_prefix("COM").or(base.strip_prefix("LPT"));
    matches!(base, "CON" | "PRN" | "AUX" | "NUL")
        || port.is_some_and(|n| matches!(n.as_bytes(), [b'1'..=b'9']))
}

/// Whether the handheld can have a file with this name.
fn good_name(name: &str) -> bool {
    let id = |s: &str| AppId::new(s.as_bytes()).is_some();
    match name.split_once('.') {
        None => id(name),
        Some((base, ext)) => {
            id(base)
                && (1..=3).contains(&ext.len())
                && AppId::new(format!("A{ext}").as_bytes()).is_some()
        }
    }
}

/// Why the handheld would not open the app.
fn explain(why: Broken) -> &'static str {
    match why {
        Broken::NoCfg => "there is no APP.CFG",
        Broken::BadCfg => "it breaks a rule: see docs/format.md and the guide for apps",
        Broken::NoMain => "there is no MAIN.LUA",
        Broken::IdMismatch => "id in APP.CFG is not the name of the folder",
        Broken::DuplicateFile => "two files have the same name",
        Broken::TooManyFiles => "there are more .LUA files than the handheld loads",
        Broken::TooBigCode => "APP.CFG and the .LUA files are too large together",
        Broken::TooBigMemory => "memory in APP.CFG is more than an app can have",
        Broken::CodeOverMemory => "the .LUA files leave too little of the app's memory",
        Broken::NeedsNewer => "api or a permission in APP.CFG is newer than this tool",
    }
}

/// A checked app.
#[derive(Clone, Debug)]
pub struct App {
    /// Its id, the name of the folder.
    pub id: String,
    /// `name` in `APP.CFG`.
    pub name: String,
    /// `version` in `APP.CFG`, as it is written there.
    pub version: String,
    /// `api` in `APP.CFG`.
    pub api: u16,
    /// The names of what it asks for, in the order of the bits.
    pub permissions: Vec<String>,
    /// `memory` in `APP.CFG`, or the least.
    pub memory_kib: u16,
    /// The hash an approval on the handheld holds for.
    pub code_hash: [u8; 32],
    files: Vec<(String, Vec<u8>)>,
}

impl App {
    /// Checks the files of the folder `apps/<id>`.
    ///
    /// # Errors
    ///
    /// All that is wrong with them.
    pub fn new(id: AppId, files: Vec<(String, Vec<u8>)>) -> Result<Self, Vec<Finding>> {
        let folder = format!("apps/{}", id.as_str());
        let mut found = Vec::new();
        let mut bad = |code, file: &str, text: String| {
            let path = if file.is_empty() {
                folder.clone()
            } else {
                format!("{folder}/{file}")
            };
            found.push(Finding::new(code, path, text));
        };
        if files.len() > FILES_MAX {
            bad("E_FOLDER", "", format!("more than {FILES_MAX} files"));
        }
        for (name, _) in files.iter().filter(|f| !good_name(&f.0)) {
            let text = "a name is 1 to 8 of A-Z, 0-9, _ and -, the first a letter or a digit, and \
                        perhaps a dot and 1 to 3 of them";
            bad("E_NAME", name, text.into());
        }
        // A folder cannot have two, but a package can.
        let mut seen = BTreeSet::new();
        for (name, _) in files.iter().filter(|f| !seen.insert(&f.0)) {
            bad("E_NAME", name, "two files have this name".into());
        }
        let reserved = "Windows reserves this name, so the app could not be copied there";
        if is_reserved(id.as_str()) {
            bad("E_NAME", "", reserved.into());
        }
        let base = |name: &str| is_reserved(name.split('.').next().unwrap_or_default());
        for (name, _) in files.iter().filter(|f| base(&f.0)) {
            bad("E_NAME", name, reserved.into());
        }
        let assets = files.iter().filter(|f| !is_code(&f.0));
        if assets.map(|f| f.1.len()).sum::<usize>() > ASSETS_MAX {
            let text = format!("the assets have more than {ASSETS_MAX} bytes together");
            bad("E_SIZE", "", text);
        }
        match files
            .iter()
            .find(|f| f.0 == LICENSE)
            .map(|f| str::from_utf8(&f.1))
        {
            None => bad("E_LICENSE", LICENSE, "the file is missing".into()),
            Some(Err(_)) => bad("E_LICENSE", LICENSE, "the file is not UTF-8".into()),
            Some(Ok(s)) if s.trim().is_empty() => {
                bad("E_LICENSE", LICENSE, "the file is empty".into());
            }
            Some(Ok(_)) => {}
        }
        // A name that does not fit has been reported above.
        let code = files
            .iter()
            .filter(|f| is_code(&f.0))
            .filter_map(|(name, data)| {
                Some(FileBuf {
                    name: name.as_str().try_into().ok()?,
                    data: data.clone(),
                })
            });
        let package = match Package::build(id, code.collect(), served()) {
            Ok(p) => Some(p),
            Err(why) => {
                // Of these, the lines of APP.CFG can say more.
                let cfg = match why {
                    Broken::BadCfg | Broken::IdMismatch | Broken::TooBigMemory => {
                        files.iter().find(|f| f.0 == CFG)
                    }
                    _ => None,
                };
                let more = cfg.map_or_else(Vec::new, |f| diagnose::app_cfg(&f.1, id.as_str()));
                if more.is_empty() {
                    let file = if cfg.is_some() { CFG } else { "" };
                    bad("E_APP", file, explain(why).into());
                }
                for text in more {
                    bad("E_APP", CFG, text);
                }
                None
            }
        };
        let version = package.as_ref().map(|p| p.cfg().version.as_str());
        if let Some(why) = version.and_then(diagnose::version_text) {
            bad("E_VERSION", CFG, why);
        }
        let permissions = package.as_ref().and_then(|p| names(p.cfg().perms));
        if package.is_some() && permissions.is_none() {
            bad("E_APP", CFG, "this tool does not know a permission".into());
        }
        let api = files.iter().find(|f| f.0 == CFG).and_then(|f| api(&f.1));
        if package.is_some() && api.is_none() {
            bad("E_APP", CFG, "api cannot be read".into());
        }
        match (package, permissions, api) {
            (Some(p), Some(permissions), Some(api)) if found.is_empty() => Ok(Self {
                id: id.as_str().into(),
                name: p.cfg().name.as_str().into(),
                version: p.cfg().version.as_str().into(),
                api,
                permissions,
                memory_kib: p.cfg().memory_kib,
                code_hash: *p.hash(),
                files,
            }),
            _ => Err(found),
        }
    }

    /// Its files, to put them somewhere else.
    pub fn files(&self) -> &[(String, Vec<u8>)] {
        &self.files
    }

    /// Its package.
    pub fn tar(&self) -> Vec<u8> {
        tar::write(&self.id, &self.files)
    }
}

/// The interface an `APP.CFG` asks for. `Package::build` has found that there is exactly one such
/// line, with a number in it.
fn api(cfg: &[u8]) -> Option<u16> {
    let text = str::from_utf8(cfg).ok()?;
    text.lines()
        .find_map(|l| l.strip_prefix("api="))?
        .parse()
        .ok()
}

// All files that fit the limits fit into a package: a header and the padding are less than 1 KiB.
const _: () = assert!(CODE_MAX + ASSETS_MAX + (FILES_MAX + 1) * 1024 <= tar::PACKAGE_MAX);

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn sample(id: &str, version: &str, extra: &str) -> Vec<(String, Vec<u8>)> {
        let cfg = format!("api=1\nid={id}\nname=App {id}\nversion={version}\n{extra}");
        [
            ("APP.CFG", cfg.as_str()),
            ("LICENSE", "MIT"),
            ("MAIN.LUA", "log(1)\n"),
        ]
        .map(|(n, d)| (n.to_owned(), d.as_bytes().to_vec()))
        .into()
    }

    pub(crate) fn id(s: &str) -> AppId {
        AppId::new(s.as_bytes()).unwrap()
    }

    fn codes(files: Vec<(String, Vec<u8>)>) -> Vec<&'static str> {
        let found = App::new(id("T"), files).map(|_| ()).unwrap_err();
        found.into_iter().map(|f| f.code).collect()
    }

    fn with(name: &str, data: &[u8]) -> Vec<(String, Vec<u8>)> {
        let mut files = sample("T", "1.0", "");
        files.retain(|f| f.0 != name);
        files.push((name.into(), data.into()));
        files
    }

    #[test]
    fn permission_names_are_those_of_the_handheld() {
        for bit in 0..16 {
            let Some(p) = Perms::from_bits(1 << bit) else {
                continue;
            };
            let name = names(p).expect("every permission has a name here").concat();
            let cfg = format!("api=1\nid=T\nname=T\nversion=1.0\npermissions={name}\n");
            let read = em_appkit::cfg::parse(cfg.as_bytes(), &id("T"), served()).unwrap();
            assert_eq!(read.perms, p, "{name}");
        }
        assert_eq!(names(Perms::NONE), Some(vec![]));
        assert!(
            PERMISSIONS
                .windows(2)
                .all(|w| w[0].0.bits() < w[1].0.bits())
        );
    }

    #[test]
    fn two_files_with_one_name() {
        for (name, data) in [("LICENSE", &b"\xff"[..]), ("A.BIN", b"1")] {
            let mut files = with(name, b"MIT");
            files.push((name.into(), data.into()));
            assert_eq!(codes(files), ["E_NAME"], "{name}");
        }
    }

    #[test]
    fn order_of_permissions() {
        let list =
            |l: &[&str]| permissions_in_order(&l.iter().map(|s| (*s).into()).collect::<Vec<_>>());
        assert!(list(&[]) && list(&["fullscreen", "messages.send"]));
        assert!(!list(&["messages.send", "fullscreen"]));
        assert!(!list(&["contacts", "contacts"]) && !list(&["root"]));
    }

    #[test]
    fn a_good_app_is_read() {
        let extra = "permissions=messages.send,fullscreen\nmemory=512\n";
        let app = App::new(id("T"), sample("T", "1.2", extra)).unwrap();
        assert_eq!(
            (app.name.as_str(), app.version.as_str(), app.api),
            ("App T", "1.2", 1)
        );
        assert_eq!(app.permissions, ["fullscreen", "messages.send"]);
        assert_eq!(app.memory_kib, 512);
        let crlf = b"#api=9\r\nid=T\r\napi=1\r\nname=T\r\nversion=1.0";
        assert_eq!(App::new(id("T"), with("APP.CFG", crlf)).unwrap().api, 1);
    }

    #[test]
    fn names_of_files() {
        for good in ["A", "ABCDEFGH.TXT", "0-_.A", "LICENSE", "A._-_"] {
            assert!(good_name(good), "{good}");
        }
        for bad in [
            "",
            ".",
            "..",
            ".A",
            "A.",
            "ABCDEFGHI",
            "A.TEXT",
            "A.B.C",
            "a",
            "A.txt",
            "_A",
            "A B",
            "../A",
            "A/B",
            "A\\B",
            "A\n",
            "Ä",
        ] {
            assert!(!good_name(bad), "{bad:?}");
        }
        // The handheld would leave out this source without a word.
        assert_eq!(codes(with("_X.LUA", b"")), ["E_NAME"]);
        assert_eq!(codes(with("main.lua", b"")), ["E_NAME"]);
    }

    #[test]
    fn names_that_windows_reserves() {
        for name in ["CON", "PRN", "AUX", "NUL", "COM1", "COM9", "LPT1", "LPT9"] {
            assert!(is_reserved(name), "{name}");
            for file in [
                name.to_owned(),
                format!("{name}.TXT"),
                format!("{name}.LUA"),
            ] {
                assert_eq!(codes(with(&file, b"")), ["E_NAME"], "{file}");
            }
            let found = App::new(id(name), sample(name, "1.0", "")).unwrap_err();
            assert_eq!((found.len(), found[0].code), (1, "E_NAME"), "{name}");
        }
        for name in [
            "CONS", "ICON", "COM", "COM0", "COM10", "LPT", "LPTX", "AUX-1",
        ] {
            assert!(!is_reserved(name), "{name}");
            assert!(App::new(id("T"), with(name, b"")).is_ok(), "{name}");
        }
    }

    #[test]
    fn rules_of_the_store() {
        assert_eq!(codes(with("LICENSE", b" \n")), ["E_LICENSE"]);
        assert_eq!(codes(with("LICENSE", b"\xff")), ["E_LICENSE"]);
        let mut none = sample("T", "1.0", "");
        none.remove(1);
        assert_eq!(codes(none), ["E_LICENSE"]);
        assert_eq!(codes(sample("T", "1.0-rc", "")), ["E_VERSION"]);
        assert_eq!(codes(sample("U", "1.0", "")), ["E_APP"]);
        assert_eq!(codes(sample("T", "1.0", "permissions=root\n")), ["E_APP"]);
        assert_eq!(codes(sample("T", "9999.9999.9999", "")), ["E_APP"]);
        assert!(App::new(id("T"), sample("T", "9999.9999.99", "")).is_ok());
        let room = ASSETS_MAX - "MIT".len();
        assert!(App::new(id("T"), with("A.BIN", &vec![0; room])).is_ok());
        assert_eq!(codes(with("A.BIN", &vec![0; room + 1])), ["E_SIZE"]);
        let mut many = sample("T", "1.0", "");
        many.extend((3..FILES_MAX).map(|n| (format!("F{n}"), vec![])));
        assert!(App::new(id("T"), many.clone()).is_ok());
        many.push(("ONEMORE".into(), vec![]));
        assert_eq!(codes(many), ["E_FOLDER"]);
    }

    #[test]
    fn the_largest_app_fits_into_a_package() {
        let mut files = with("A.BIN", &vec![1; ASSETS_MAX - 3]);
        files.push(("BIG.LUA".into(), vec![b' '; CODE_MAX - 200]));
        files[0].1.extend_from_slice(b"memory=1024\n");
        assert!(App::new(id("T"), files).unwrap().tar().len() <= tar::PACKAGE_MAX);
    }
}
