//! Catalogs one after the other, and what must not get into one.

use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;

use crate::common::{COMMIT, Repo, ember, ember_sign, hex, png};
use ed25519_dalek::SigningKey;
use ember_store::catalog::FileFacts;

#[test]
fn from_the_first_catalog_to_a_retirement() {
    let r = Repo::new();
    r.app("ONE", "1.0");
    r.app("TWO", "1.0");
    let ran = r.pack("d1", "none").good();
    assert_eq!(ran.out, "number=1\nchanged=true\n");
    r.sign("d1", "none").good();
    r.verify("d1", Some("none")).good();
    let all = [
        "ONE-1.0.tar",
        "ONE-1.png",
        "TWO-1.0.tar",
        "TWO-1.png",
        "catalog.json",
        "catalog.json.sig",
    ];
    assert_eq!(r.names("d1"), all);

    // The same again is the same bytes, and nothing to publish.
    r.pack("again", "none").good();
    let read = |p: &str| fs::read(r.at(p)).unwrap();
    assert_eq!(read("again/catalog.json"), read("d1/catalog.json"));
    let ran = r.pack("same", "d1").good();
    assert_eq!(ran.out, "number=1\nchanged=false\n");
    assert!(!r.at("same").exists());

    // An update with a new permission and a new picture.
    r.app("ONE", "1.1");
    r.write("shots/ONE-1.png", png(2));
    let cfg = "api=1\nid=ONE\nname=App ONE\nversion=1.1\npermissions=contacts\n";
    r.write("apps/ONE/APP.CFG", cfg);
    let ran = r.check("d1").good();
    assert!(
        ran.err
            .contains("notice[N_PERMISSIONS] apps/ONE: asks for new permissions: contacts")
    );
    let ran = r.pack("d2", "d1").good();
    assert_eq!(ran.out, "number=2\nchanged=true\n");
    r.sign("d2", "d1").good();
    r.verify("d2", Some("d1")).good();
    assert_eq!(
        r.names("d2"),
        [
            "ONE-1.1.tar",
            "ONE-1.png",
            "catalog.json",
            "catalog.json.sig"
        ]
    );

    // A block.
    let store = "maintainers = [\"boss\"]\n[[blocked]]\nid = \"ONE\"\nversion = \"1.0\"\nreason = \"Bad.\"\n";
    r.write("store.toml", store);
    r.publish("d3", "d2");
    assert_eq!(r.names("d3"), ["catalog.json", "catalog.json.sig"]);

    // A retirement. The block stays although the app is gone, also in the catalog after that.
    let store = format!("{store}[[retired]]\nid = \"ONE\"\nreason = \"Gone.\"\n");
    r.write("store.toml", store);
    fs::remove_file(r.at("apps/ONE.toml")).unwrap();
    fs::remove_dir_all(r.at("apps/ONE")).unwrap();
    r.publish("d4", "d3");
    r.app("NEW", "0.1");
    r.publish("d5", "d4");
    let last = fs::read_to_string(r.at("d5/catalog.json")).unwrap();
    let catalog = ember_store::catalog::Catalog::parse(last.as_bytes()).unwrap();
    assert_eq!((catalog.number, catalog.apps.len()), (5, 2));
    assert_eq!(
        (
            catalog.blocked[0].id.as_str(),
            catalog.retired[0].id.as_str()
        ),
        ("ONE", "ONE")
    );

    // The id does not come back, and an older catalog does not follow a newer one.
    r.app("ONE", "2.0");
    r.check("d5").bad(1, "error[E_RETIRED] apps/ONE:");
    r.verify("d2", Some("d5")).bad(1, "number is 2, not 6");
    r.verify("d3", Some("d1")).bad(1, "number is 3, not 2");
    // An app that is only deleted was forgotten.
    fs::remove_file(r.at("apps/TWO.toml")).unwrap();
    fs::remove_dir_all(r.at("apps/TWO")).unwrap();
    r.check("d1").bad(1, "TWO was published");
}

#[test]
fn a_changed_package_needs_a_new_version() {
    let r = Repo::new();
    r.app("ONE", "1.0");
    r.publish("d1", "none");
    r.write("apps/ONE/DATA.BIN", "x");
    r.check("d1").bad(1, "error[E_VERSION] apps/ONE/APP.CFG:");
    r.pack("d2", "d1").bad(1, "E_VERSION");
    assert!(!r.at("d2").exists());
    r.app("ONE", "0.9");
    r.check("d1").bad(1, "higher than 1.0");
}

/// A signed second catalog, and copies of it with one thing wrong each.
#[test]
fn a_release_is_exactly_what_was_packed() {
    let r = Repo::new();
    r.app("ONE", "1.0");
    r.publish("d1", "none");
    r.app("ONE", "1.1");
    r.write("shots/ONE-1.png", png(2));
    r.pack("packed", "d1").good();
    r.copy("packed", "signed");
    r.sign("signed", "d1").good();

    let refused = |change: &dyn Fn(&str), text: &str| {
        // By the signer, who must not trust who packed it, and by a reader.
        for (from, dist) in [("packed", "x1"), ("signed", "x2")] {
            r.copy(from, dist);
            change(dist);
            if from == "packed" {
                r.sign(dist, "d1").bad(1, text);
                assert!(!r.at(dist).join("catalog.json.sig").exists());
            } else {
                r.verify(dist, Some("d1")).bad(1, text);
            }
            fs::remove_dir_all(r.at(dist)).unwrap();
        }
    };
    refused(
        &|d| r.write(&format!("{d}/EXTRA"), ""),
        "EXTRA: the catalog has no such file",
    );
    refused(
        &|d| symlink("ONE-1.1.tar", r.at(d).join("L")).unwrap(),
        "L: is not a regular file",
    );
    refused(
        &|d| fs::create_dir(r.at(d).join("D")).unwrap(),
        "D: is not a regular file",
    );
    refused(
        &|d| fs::remove_file(r.at(d).join("ONE-1.png")).unwrap(),
        "the file is missing",
    );
    refused(
        &|d| {
            let path = r.at(d).join("ONE-1.1.tar");
            let mut tar = fs::read(&path).unwrap();
            tar[600] ^= 1;
            fs::write(path, tar).unwrap();
        },
        "another size or hash",
    );
    refused(
        &|d| {
            let path = r.at(d).join("ONE-1.1.tar");
            let elsewhere = r.at("elsewhere.tar");
            fs::rename(&path, &elsewhere).unwrap();
            symlink(elsewhere, path).unwrap();
        },
        "is not a regular file",
    );

    // Catalogs that somebody made by hand, with a good signature.
    let file = |d: &str| format!("{d}/catalog.json");
    let resigned = |from: &str, to: &str, text: &str| {
        refused(
            &|d| {
                r.edit(&file(d), from, to);
                if r.at(d).join("catalog.json.sig").exists() {
                    r.force_sign(d);
                }
            },
            text,
        );
    };
    resigned(
        "\"number\":2",
        "\"number\":2,\"number\":2",
        "duplicate field",
    );
    resigned("\"number\":2", "\"number\":4", "number is 4, not 2");
    resigned("{\"format\"", "{ \"format\"", "exact form");
    resigned(
        "ONE-1.1.tar",
        "../ONE-1.1.tar",
        "a field of version 1.1 is wrong",
    );
    resigned(
        "\"version\":\"1.0\",\"api\":1",
        "\"version\":\"1.0\",\"api\":2",
        "earlier version",
    );
    // The package itself is not what the catalog says: its hash would escape a block.
    let catalog = fs::read(r.at("packed/catalog.json")).unwrap();
    let catalog = ember_store::catalog::Catalog::parse(&catalog).unwrap();
    let hash = &catalog.apps[0].versions[0].code_hash;
    resigned(
        hash,
        &"00".repeat(32),
        "holds another app than the catalog says",
    );
    resigned(
        "\"permissions\":[]",
        "\"permissions\":[\"contacts\"]",
        "holds another app",
    );
}

#[test]
fn signatures() {
    let r = Repo::new();
    r.app("ONE", "1.0");
    r.pack("d1", "none").good();
    r.verify("d1", None)
        .bad(2, "catalog.json.sig: the file is missing");
    // Another seed than that of --pubkey.
    let args = [
        "d1",
        "--previous",
        "none",
        "--pubkey",
        &r.public,
        "--commit",
        COMMIT,
        "--key-stdin",
    ];
    ember_sign(&r.root(), &args, &"5a".repeat(32)).bad(1, "error[E_KEY]");
    ember_sign(&r.root(), &args, "short").bad(2, "does not hold a signing key");
    assert!(!r.at("d1/catalog.json.sig").exists());
    r.sign("d1", "none").good();
    r.sign("d1", "none")
        .bad(1, "error[E_FILES] catalog.json.sig");

    let other = hex(SigningKey::from_bytes(&[9; 32]).verifying_key().as_bytes());
    r.run(&["verify", "d1", "--pubkey", &other])
        .bad(1, "error[E_SIGNATURE]");
    r.run(&["verify", "d1", "--pubkey", "00"])
        .bad(2, "--pubkey");
    // The signature is checked before anything reads the catalog.
    r.copy("d1", "x");
    r.write("x/catalog.json", "not even JSON");
    r.verify("x", None).bad(1, "error[E_SIGNATURE]");
    r.check("x").bad(1, "error[E_SIGNATURE]");
    r.write("x/catalog.json", vec![b' '; 1024 * 1024 + 1]);
    r.verify("x", None).bad(1, "larger than");
    // The key in the repository decides for check and pack.
    r.write("keys/catalog.pub", format!("{other}\n"));
    r.check("d1").bad(1, "error[E_SIGNATURE]");
    r.write("keys/catalog.pub", &r.public);
    r.check("d1").bad(2, "keys/catalog.pub");
    fs::remove_file(r.at("keys/catalog.pub")).unwrap();
    r.check("d1")
        .bad(2, "keys/catalog.pub: the file is missing");
    r.pack("d2", "d1")
        .bad(2, "keys/catalog.pub: the file is missing");
    r.check("none").good();
}

#[test]
fn folders_of_apps_are_not_trusted() {
    let bad = |change: &dyn Fn(&Repo), text: &str| {
        let r = Repo::new();
        r.app("ONE", "1.0");
        change(&r);
        r.check("none").bad(1, text);
        r.run(&["shots", "out", "--previous", "none"]).bad(1, text);
        r.pack("d", "none").bad(1, text);
        assert!(!r.at("d").exists() && !r.at("out").exists());
    };
    let secret = |r: &Repo| {
        r.write("secret", "do not read");
        r.at("secret")
    };
    let link = |name: &'static str| {
        move |r: &Repo| {
            let _ = fs::remove_file(r.at(name));
            symlink(secret(r), r.at(name)).unwrap();
        }
    };
    bad(
        &link("apps/ONE/DATA.BIN"),
        "error[E_FOLDER] apps/ONE/DATA.BIN",
    );
    bad(
        &link("apps/ONE/LICENSE"),
        "error[E_FOLDER] apps/ONE/LICENSE",
    );
    bad(&link("apps/ONE.toml"), "error[E_FOLDER] apps/ONE.toml");
    bad(&link("store.toml"), "store.toml: is not a regular file");
    bad(
        &|r| {
            fs::rename(r.at("apps/ONE"), r.at("elsewhere")).unwrap();
            symlink(r.at("elsewhere"), r.at("apps/ONE")).unwrap();
        },
        "error[E_FOLDER] apps/ONE",
    );
    bad(
        &|r| r.write("apps/ONE/SUB/X", ""),
        "apps/ONE/SUB: only regular files",
    );
    bad(
        &|r| r.write("apps/ONE/main.lua", ""),
        "error[E_NAME] apps/ONE/main.lua",
    );
    bad(
        &|r| r.write("apps/ONE/A\n::error::B", ""),
        "apps/ONE/A\\u{a}::error::B",
    );
    bad(&|r| r.write("apps/ONE/..\\UP", ""), "error[E_NAME]");
    bad(
        &|r| r.write("apps/ONE/BIG.BIN", vec![0; 1024 * 1024 + 1]),
        "error[E_SIZE] apps/ONE/BIG.BIN",
    );
    bad(
        &|r| r.write("apps/ONE/BIG.LUA", vec![b' '; 256 * 1024]),
        "error[E_SIZE]",
    );
    bad(
        &|r| r.write("apps/ONE.toml", vec![b' '; 64 * 1024 + 1]),
        "larger than 65536 bytes",
    );
    bad(
        &|r| r.write("apps/README.md", ""),
        "error[E_FOLDER] apps/README.md",
    );
    bad(
        &|r| r.write("apps/one/APP.CFG", ""),
        "error[E_FOLDER] apps/one",
    );
    bad(
        &|r| r.write("apps/TWO/APP.CFG", ""),
        "apps/TWO.toml: the store file is missing",
    );
    bad(
        &|r| fs::remove_dir_all(r.at("apps/ONE")).unwrap(),
        "the app's folder is missing",
    );
}

#[test]
fn screenshots_are_not_trusted() {
    let r = Repo::new();
    r.app("ONE", "1.0");
    let good = png(1);
    for (data, text) in [
        (&good[..good.len() - 30], "not a PNG"),
        (&b"GIF89a"[..], "not a PNG"),
        (&vec![0; 256 * 1024 + 1], "larger than 262144"),
        (&[&good[..], b"PK"].concat(), "behind its end"),
    ] {
        r.write("shots/ONE-1.png", data);
        r.pack("d", "none").bad(1, text);
    }
    fs::remove_file(r.at("shots/ONE-1.png")).unwrap();
    r.pack("d", "none")
        .bad(1, "error[E_SHOTS] ONE-1.png: the file is missing");
    symlink(r.at("store.toml"), r.at("shots/ONE-1.png")).unwrap();
    r.pack("d", "none").bad(1, "not a regular file");
    fs::remove_file(r.at("shots/ONE-1.png")).unwrap();
    r.write("shots/ONE-1.png", good);
    r.write("full/x", "");
    r.pack("full", "none").bad(2, "is not empty");
}

#[test]
fn only_the_asked_apps_are_shown() {
    let r = Repo::new();
    r.app("ONE", "1.0");
    r.app("TWO", "1");
    r.check("none").bad(1, "apps/TWO");
    r.run(&["check", "ONE", "--previous", "none"]).good();
    r.run(&["check", "TWO", "--previous", "none"])
        .bad(1, "apps/TWO");
    r.run(&["check", "THREE", "--previous", "none"])
        .bad(1, "no such app");
    r.run(&["check"]).bad(2, "--previous is missing");
}

#[test]
fn the_summary_is_only_text() {
    let r = Repo::new();
    r.app("ONE", "1.0");
    r.write("summary.md", "before\n");
    // The text of the error repeats the unknown step.
    let page = fs::read_to_string(r.at("apps/ONE.toml")).unwrap();
    let evil = "`](http://x) <img src=x> @all\\n# Heading";
    r.write("apps/ONE.toml", page.replace("wait 100", evil));
    let args = ["check", "--previous", "none", "--summary", "summary.md"];
    r.run(&args).bad(1, "screenshots");
    let text = fs::read_to_string(r.at("summary.md")).unwrap();
    assert!(text.starts_with("before\n### Check: failed\n"));
    let line = text.lines().find(|l| l.contains("<img")).unwrap();
    assert!(
        line.starts_with("- E_STORE ` apps/ONE.toml `: `` "),
        "{line}"
    );
    assert!(line.ends_with(" ``"), "{line}");
    assert!(!text.lines().any(|l| l.starts_with("# ")));
}

#[test]
fn pictures_come_from_the_app() {
    let r = Repo::new();
    r.app("ONE", "1.0");
    fs::remove_dir_all(r.at("shots")).unwrap();
    r.run(&["shots", "shots", "--previous", "none"]).good();
    assert_eq!(r.names("shots"), ["ONE-1.png"]);
    r.publish("d1", "none");
    let ran = r.run(&["run", "ONE", "out", "wait 5", "shot a"]).good();
    assert!(ran.out.contains("a.png"));
    assert_eq!(r.names("out"), ["a.png", "end.png"]);
    r.run(&["run", "ONE", "out", "jump"]).bad(2, "no such step");
    r.run(&["run", "../ONE", "out"]).bad(2, "no such app");
    // An app that fails or ends has no good pictures.
    r.write("apps/ONE/MAIN.LUA", "error('\\27[31m no')");
    r.run(&["shots", "shots", "--previous", "none"])
        .bad(1, "the app ended with an error");
    r.write("apps/ONE/MAIN.LUA", "log(1)");
    r.run(&["shots", "shots", "--previous", "none"])
        .bad(1, "the app ended before shot 1");
}

const BLOCK: &str =
    "maintainers = [\"boss\"]\n[[blocked]]\nid = \"ONE\"\nversion = \"1.0\"\nreason = \"Bad.\"\n";

#[test]
fn a_block_cannot_be_dropped() {
    let r = Repo::new();
    r.app("ONE", "1.0");
    r.publish("d1", "none");
    r.write("store.toml", BLOCK);
    r.publish("d2", "d1");
    // The reason may change, the block may not go, not even with a new version.
    r.write("store.toml", BLOCK.replace("Bad.", "Very bad."));
    r.publish("d3", "d2");
    r.write("store.toml", "maintainers = [\"boss\"]\n");
    r.app("ONE", "1.1");
    let says = "store.toml: ONE 1.0 is blocked for good and must stay in this list; to make up for a \
                wrong block, publish ONE with a version higher than 1.0";
    r.check("d3").bad(1, says);
    r.pack("d4", "d3").bad(1, says);
    assert!(!r.at("d4").exists());
    // A catalog without it is not signed either, whoever made it.
    r.write("store.toml", BLOCK.replace("Bad.", "Very bad."));
    r.pack("d4", "d3").good();
    let text = fs::read_to_string(r.at("d4/catalog.json")).unwrap();
    let (from, to) = (
        text.find("\"blocked\":[").unwrap(),
        text.find("\"retired\"").unwrap(),
    );
    let without = format!("{}\"blocked\":[],{}", &text[..from], &text[to..]);
    r.write("d4/catalog.json", without);
    r.sign("d4", "d3").bad(1, "the block of ONE 1.0 is gone");
    // Only what was published can be blocked.
    let never = BLOCK.replace("1.0", "7.0") + &format!("code_hash = \"{}\"\n", "ab".repeat(32));
    r.write(
        "store.toml",
        BLOCK.replace("Bad.", "Very bad.") + &never[23..],
    );
    r.check("d3")
        .bad(1, "blocked ONE 7.0: neither this catalog nor the last one");
}

#[test]
fn time_and_commit() {
    let r = Repo::new();
    r.app("ONE", "1.0");
    r.publish("d1", "none");
    r.app("ONE", "1.1");
    for created in ["2026-01-02T03:04:05Z", "2026-01-02T03:04:04Z"] {
        r.pack_at("d2", "d1", created, &[]).bad(1, "not later than");
    }
    r.pack("d2", "d1").good();
    r.edit("d2/catalog.json", "T03:04:06Z", "T03:04:05Z");
    r.sign("d2", "d1").bad(1, "not later than");
    r.edit("d2/catalog.json", "T03:04:05Z", "T03:04:06Z");
    let other = "f".repeat(40);
    r.sign_as("d2", "d1", &other).bad(
        1,
        &format!("error[E_COMMIT] catalog.json: is made from commit {COMMIT}, not {other}"),
    );
    r.sign_as("d2", "d1", "main").bad(2, "--commit is not 40");
    assert!(!r.at("d2/catalog.json.sig").exists());
    r.sign("d2", "d1").good();
}

#[test]
fn only_what_changed_is_rendered() {
    let r = Repo::new();
    r.app("ONE", "1.0");
    r.app("TWO", "1.0");
    r.commit();
    fs::remove_dir_all(r.at("shots")).unwrap();
    let shots = |previous: &str| r.run(&["shots", "shots", "--previous", previous]);
    shots("none").good();
    r.publish("d1", "none");
    let catalog = |d: &str| {
        let bytes = fs::read(r.at(d).join("catalog.json")).unwrap();
        ember_store::catalog::Catalog::parse(&bytes).unwrap()
    };

    // Nothing is new. What an earlier run has left is not taken for a new picture.
    r.write("shots/TWO-1.png", png(9));
    r.write("shots/other", "");
    assert_eq!(shots("d1").good().err, "");
    assert_eq!(r.names("shots"), ["other"]);
    let page = |id: &str, from: &str, to: &str| r.edit(&format!("apps/{id}.toml"), from, to);

    // Other text on the page needs no pictures: the old ones stay.
    page("TWO", "A test.", "Another test.");
    shots("d1").good();
    assert_eq!(r.names("shots"), ["other"]);
    r.pack("d2", "d1").good();
    assert_eq!(r.names("d2"), ["catalog.json"]);
    assert_eq!(
        catalog("d2").apps[1].screenshots,
        catalog("d1").apps[1].screenshots
    );

    // New steps do, although the catalog has no steps.
    page("TWO", "wait 100", "wait 200");
    shots("d1").good();
    assert_eq!(r.names("shots"), ["TWO-1.png", "other"]);
    fs::remove_file(r.at("shots/TWO-1.png")).unwrap();
    r.pack("d3", "d1")
        .bad(1, "error[E_SHOTS] TWO-1.png: the file is missing");
    page("TWO", "wait 200", "wait 100");
    page("TWO", "\"shot 1\"", "\"shot 1\", \"shot 2\"");
    shots("d1").good();
    assert_eq!(r.names("shots"), ["TWO-1.png", "TWO-2.png", "other"]);
    r.write("shots/TWO-2.png", png(8));
    r.pack("d3", "d1").good();
    let releases: Vec<_> = catalog("d3").apps[1]
        .screenshots
        .iter()
        .map(|s| s.release)
        .collect();
    assert_eq!(releases, [1, 2], "the first picture is still the same");
    page("TWO", "\"shot 1\", \"shot 2\"", "\"shot 1\"");

    // Some pictures of an app are not enough.
    page("ONE", "\"shot 1\"", "\"shot 1\", \"shot 2\"");
    shots("d1").good();
    fs::remove_file(r.at("shots/ONE-1.png")).unwrap();
    r.pack("d4", "d1").bad(1, "error[E_SHOTS] ONE-1.png");
    page("ONE", "\"shot 1\", \"shot 2\"", "\"shot 1\"");
    r.app("ONE", "1.1");
    shots("d1").good();
    assert_eq!(r.names("shots"), ["ONE-1.png", "other"]);
    r.app("NEW", "1.0");
    shots("d1").good();
    assert_eq!(r.names("shots"), ["NEW-1.png", "ONE-1.png", "other"]);
    // The signature of the last catalog is checked first.
    r.copy("d1", "x");
    r.edit("x/catalog.json", "\"number\":1", "\"number\":2");
    shots("x").bad(1, "error[E_SIGNATURE]");
}

/// The published app runs no more, for example because the simulator is another one now.
#[test]
fn a_failing_app_does_not_hold_up_a_block() {
    let r = Repo::new();
    r.app("ONE", "1.0");
    r.app("TWO", "1.0");
    r.write("apps/TWO/MAIN.LUA", "error('no')");
    r.publish("d1", "none");
    r.write("store.toml", BLOCK);
    let shots = |previous: &str| r.run(&["shots", "shots", "--previous", previous]);
    // Without a history this is said, and it holds up nothing.
    let ran = shots("d1").good();
    assert!(
        ran.err.starts_with("notice[N_HISTORY] apps:"),
        "{}",
        ran.err
    );
    assert!(ran.err.ends_with("noticed for: ONE, TWO\n"), "{}", ran.err);
    assert_eq!(r.names("shots"), [""; 0]);
    r.publish("d2", "d1");
    shots("none").bad(1, "error[E_SHOTS] apps/TWO: the app ended with an error");
}

fn summary(r: &Repo) -> String {
    let text = fs::read_to_string(r.at("s.md")).unwrap();
    fs::remove_file(r.at("s.md")).unwrap();
    crate::common::no_commands(&text);
    text
}

#[test]
fn the_summary_has_every_difference() {
    let r = Repo::new();
    for id in ["ONE", "TWO", "OLD"] {
        r.app(id, "1.0");
    }
    r.commit();
    let pack = |out: &str, previous: &str, second: u8| {
        let created = format!("2026-01-02T03:04:{second:02}Z");
        r.pack_at(out, previous, &created, &["--summary", "s.md"])
    };
    let ends = |text: &str, d: &str| {
        let bytes = fs::read(r.at(d).join("catalog.json")).unwrap();
        let hash = ember_store::catalog::FileFacts::of(&bytes).sha256;
        assert!(text.ends_with(&format!(": `{hash}`\n")), "{text}");
    };
    pack("d1", "none", 5).good();
    let text = summary(&r);
    assert!(
        text.starts_with("### Pack: no errors\n\nFrom the tool:\n"),
        "{text}"
    );
    assert!(text.contains("- `ONE`: version 1.0, a new app; api 1, memory "));
    assert!(text.contains("\nONE: owners\n+ owner\n"));
    ends(&text, "d1");
    r.sign("d1", "none").good();

    // Nothing new still says which catalog stays.
    assert_eq!(
        pack("same", "d1", 6).good().out,
        "number=1\nchanged=false\n"
    );
    let text = summary(&r);
    assert!(
        text.contains("nothing is published") && !text.contains("<pre>"),
        "{text}"
    );
    ends(&text, "d1");

    let evil = "</pre><img src=x> @all\\n::error::x\\n##[error]x\\n# Hеading";
    r.app("ONE", "1.1");
    let cfg = "api=1\nid=ONE\nname=App 1\nversion=1.1\npermissions=contacts\nmemory=512\n";
    r.write("apps/ONE/APP.CFG", cfg);
    r.edit(
        "apps/ONE.toml",
        "description = \"A test.\"",
        &format!("description = \"{evil}\""),
    );
    r.edit("apps/ONE.toml", "\"owner\"", "\"owner\", \"eve\"");
    r.edit("apps/ONE.toml", "wait 100", "wait 200");
    r.write("shots/ONE-1.png", png(5));
    r.edit("apps/TWO.toml", "\"Jane\"", "\"John\"");
    fs::remove_file(r.at("apps/OLD.toml")).unwrap();
    fs::remove_dir_all(r.at("apps/OLD")).unwrap();
    let retired = "[[retired]]\nid = \"OLD\"\nreason = \"<b>Gone.\"\n";
    r.write("store.toml", format!("{BLOCK}{retired}"));
    let commit = r.commit.borrow().clone();
    pack("d2", "d1", 6).good();
    let text = summary(&r);
    let (facts, rest) = text.split_once("\n<pre>\n").unwrap();
    let (quoted, end) = rest.split_once("</pre>\n").unwrap();
    for fact in [
        &*format!("- catalog 2, created 2026-01-02T03:04:06Z, from commit `{commit}`"),
        "- the last catalog is 1, created 2026-01-02T03:04:05Z, from commit `",
        "- `ONE`: version 1.1, after 1.0; api 1, memory 512 KiB, permissions: contacts; code hash `",
        "- `ONE`: **new permissions**: contacts",
        "- `ONE`: memory 512 KiB instead of ",
        "- `ONE`: the name has changed",
        "- `ONE`: the description has changed; **characters outside ASCII**: U+0435",
        "- `ONE`: **the owners have changed**",
        "- `ONE`: the steps of the screenshots have changed",
        "- `ONE`: screenshot 1 is new",
        "- `TWO`: the author has changed",
        "- `ONE 1.0`: **blocked now, for good**; code hash `",
        "- `OLD`: **retired now, for good**; it is not in the store any more",
        "- new file `ONE-1.1.tar`: ",
        "- new file `ONE-1.png`: ",
    ] {
        assert!(facts.lines().any(|l| l.starts_with(fact)), "{fact}\n{text}");
    }
    assert!(!facts.contains("Jane") && !facts.contains("img") && !facts.contains("Bad."));
    assert_eq!(facts.matches("`TWO`").count(), 1);
    for part in [
        "ONE: name\n- App ONE\n+ App 1\n",
        "ONE: description\n- A test.\n+ &lt;/pre&gt;&lt;img src=x&gt; @all\n+ \\u{3a}:error::x\n\
         + ##\\u{5b}error]x\n+ # Hеading\n",
        "ONE: owners\n- owner\n+ owner, eve\n",
        "TWO: author\n- Jane\n+ John\n",
        "ONE 1.0: reason of the block\n+ Bad.\n",
        "OLD: reason of the retirement\n+ &lt;b&gt;Gone.\n",
    ] {
        assert!(quoted.contains(part), "{part}\n{text}");
    }
    assert!(!quoted.contains('<'));
    assert!(end.starts_with("\nSHA-256 of `catalog.json`: `"));
    ends(&text, "d2");
    r.sign("d2", "d1").good();

    // `check` tells the same before there are pictures, but has no catalog.
    let args = ["check", "--previous", "d1", "--summary", "s.md"];
    r.run(&args).good();
    let text = summary(&r);
    assert!(text.starts_with("### Check: no errors\n"));
    assert!(text.contains("- `ONE`: new screenshots will be made\n"));
    assert!(text.contains("- new file `ONE-1.1.tar`") && !text.contains("ONE-1.png"));
    assert!(text.contains(quoted) && !text.contains("9999") && !text.contains("SHA-256 of"));

    // A changed reason, and a permission given up. The history is not there.
    *r.commit.borrow_mut() = COMMIT.into();
    r.write(
        "store.toml",
        format!("{BLOCK}{retired}").replace("Bad.", "Worse."),
    );
    r.write(
        "apps/ONE/APP.CFG",
        cfg.replace("permissions=contacts\n", "")
            .replace("1.1", "1.2"),
    );
    pack("d3", "d2", 7).good();
    let text = summary(&r);
    assert!(text.contains("- `ONE`: permissions given up: contacts\n"));
    assert!(text.contains("ONE 1.0: reason of the block\n- Bad.\n+ Worse.\n"));
    assert!(!text.contains("OLD"), "{text}");
    r.sign("d3", "d2").good();
    pack("d4", "d3", 8).good();
    let text = summary(&r);
    assert!(text.contains("- **Not compared**: ") && text.contains("noticed for: ONE, TWO."));
    assert!(text.contains("\nTWO: owners\n+ owner\n"), "{text}");
}

#[test]
fn a_summary_that_is_too_large_stops_the_catalog() {
    let r = Repo::new();
    // Every character of these texts takes 6 bytes in HTML.
    let text = "\\\"".repeat(1000);
    for n in 0..160 {
        let id = format!("A{n}");
        r.app(&id, "1.0");
        r.edit(
            &format!("apps/{id}.toml"),
            "description = \"A test.\"",
            &format!("description = \"{text}\""),
        );
    }
    r.pack("d", "none").bad(1, "error[E_SUMMARY]");
    assert!(!r.at("d").exists());
    r.check("none").bad(1, "error[E_SUMMARY]");
}

#[test]
fn what_an_app_says_is_no_command_to_the_runner() {
    let r = Repo::new();
    r.app("ONE", "1.0");
    let page = "ui.page{items = {ui.label{text = \"x\"}}}\n";
    let says =
        "print('::error::a') log('##[error]b') log('x\\n  ::add-mask::c\\r::stop-commands::d')\n";
    r.write("apps/ONE/MAIN.LUA", format!("{says}{page}"));
    // Every run in these tests is checked for such lines.
    let ran = r
        .run(&["run", "ONE", "out", "shot ::a", "shot ##[b]"])
        .good();
    assert!(ran.out.contains("log: \\u{3a}:error::a\n"), "{}", ran.out);
    assert!(ran.out.contains("log: ##\\u{5b}error]b\n"), "{}", ran.out);
    r.run(&["run", "ONE", "::out"]).good();
    r.write("apps/ONE/MAIN.LUA", "error('\\n::error::a ##[error]b', 0)");
    r.run(&["run", "ONE", "out"]).bad(1, "##\\u{5b}error]b");
    r.run(&["shots", "shots", "--previous", "none"])
        .bad(1, "##\\u{5b}error]b");
    r.write("apps/ONE/##[error]", "");
    r.check("none").bad(1, "##\\u{5b}error]");
    r.run(&["::error::x"]).bad(2, "unknown command");
    r.run(&["check", "\n::x", "--previous", "##[error]x"])
        .bad(2, "ember-app: ");
    // An error in the TOML can repeat what is there.
    r.write("apps/ONE.toml", "\"\\n::error::x ##[error]\" = 1\n");
    r.check("none").bad(1, "E_TOML");
}

/// The bytes in `tests/vectors`, which another program made. The key there is a throwaway key for
/// tests, and its seed is no secret.
#[test]
fn golden_vectors() {
    const SEED: &[u8; 32] = b"throwaway test key, never use it";
    let vectors = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/vectors");
    let temp = tempfile::tempdir().unwrap();
    let out = temp.path().join("out");
    let (dist, out_text) = (vectors.join("dist"), out.to_str().unwrap());
    let args = [
        "pack",
        out_text,
        "--shots",
        "../dist",
        "--previous",
        "none",
        "--commit",
        COMMIT,
        "--created",
        "2026-01-02T03:04:05Z",
    ];
    ember(&vectors.join("repo"), &args, "").good();
    let public = hex(SigningKey::from_bytes(SEED).verifying_key().as_bytes());
    let args = [
        out_text,
        "--previous",
        "none",
        "--pubkey",
        &public,
        "--commit",
        COMMIT,
        "--key-stdin",
    ];
    ember_sign(&vectors, &args, &hex(SEED)).good();
    for name in [
        "TINY-1.0.tar",
        "TINY-1.png",
        "catalog.json",
        "catalog.json.sig",
    ] {
        let read = |dir: &Path| fs::read(dir.join(name)).unwrap();
        assert!(read(&out) == read(&dist), "{name} has changed");
    }
    ember(&vectors, &["verify", "dist", "--pubkey", &public], "").good();
}

#[test]
fn a_block_after_the_retirement() {
    let r = Repo::new();
    r.app("ONE", "1.0");
    r.app("TWO", "1.0");
    r.commit();
    r.publish("d1", "none");
    let catalog = fs::read(r.at("d1/catalog.json")).unwrap();
    let catalog = ember_store::catalog::Catalog::parse(&catalog).unwrap();
    let hash = |id: &str| catalog.app(id).unwrap().versions[0].code_hash.clone();
    let retired = "[[retired]]\nid = \"ONE\"\nreason = \"Gone.\"\n";
    r.write("store.toml", format!("maintainers = [\"boss\"]\n{retired}"));
    fs::remove_file(r.at("apps/ONE.toml")).unwrap();
    fs::remove_dir_all(r.at("apps/ONE")).unwrap();
    r.publish("d2", "d1");
    r.app("TWO", "1.1");
    r.publish("d3", "d2");

    let block = |hash: &str| {
        let hash = format!("code_hash = \"{hash}\"\n");
        r.write("store.toml", format!("{BLOCK}{hash}{retired}"));
    };
    r.write("store.toml", format!("{BLOCK}{retired}"));
    r.check("d3").bad(1, "code_hash is needed");
    block(&hash("TWO"));
    r.check("d3").bad(1, "its codeHash is that of TWO 1.0");
    block(&hash("ONE"));
    let created = "2026-01-02T03:05:00Z";
    let ran = r
        .pack_at("d4", "d3", created, &["--summary", "s.md"])
        .good();
    assert!(ran.err.contains("no catalog confirmed its code_hash"));
    let text = summary(&r);
    let fact = format!(
        "- `ONE 1.0`: **blocked now, for good**; code hash `{}`; **no catalog confirmed this hash**",
        hash("ONE")
    );
    assert!(text.contains(&fact), "{text}");
    // The signer does not take the hash of another app either.
    r.copy("d4", "x");
    r.edit("x/catalog.json", &hash("ONE"), &hash("TWO"));
    r.sign("x", "d3").bad(1, "its codeHash is that of TWO 1.0");
    r.sign("d4", "d3").good();
    r.verify("d4", Some("d3")).good();
}

#[test]
fn the_signing_key_is_replaced() {
    let mut r = Repo::new();
    r.app("ONE", "1.0");
    r.commit();
    r.publish("d1", "none");
    let old = r.replace_key();
    r.app("ONE", "1.1");
    let more = ["--previous-pubkey", old.as_str()];
    let created = "2026-01-02T03:04:06Z";
    let commit = r.commit.borrow().clone();
    let public = r.public.clone();
    let commands = [
        vec!["check", "--previous", "d1"],
        vec!["shots", "shots", "--previous", "d1"],
        vec!["verify", "d2", "--pubkey", &public, "--previous", "d1"],
    ];
    let with = |args: &[&str], more: &[&str]| r.run(&[args, more].concat());

    // Without the old key, the last catalog has the wrong signature for every command.
    for args in &commands[..2] {
        with(args, &[]).bad(1, "error[E_SIGNATURE]");
        with(args, &more).good();
        with(args, &["--previous-pubkey", &public]).bad(1, "error[E_SIGNATURE]");
        with(args, &["--previous-pubkey", "00"]).bad(2, "--previous-pubkey: ");
    }
    r.pack_at("d2", "d1", created, &[])
        .bad(1, "error[E_SIGNATURE]");
    r.pack_at("d2", "d1", created, &more).good();
    r.sign("d2", "d1").bad(1, "error[E_SIGNATURE]");
    r.sign_with("d2", "d1", &commit, &["--previous-pubkey", "00"])
        .bad(2, "--previous-pubkey: ");
    r.sign_with("d2", "d1", &commit, &more).good();
    with(&commands[2], &[]).bad(1, "error[E_SIGNATURE]");
    with(&commands[2], &more).good();
    with(&commands[0], &[&more[..], &["--summary", "s.md"]].concat()).good();
    let text = summary(&r);
    assert!(text.contains("**the signing key was replaced**"), "{text}");
    assert!(text.contains(&format!("old key `{old}`")), "{text}");
    let hash = FileFacts::of(&fs::read(r.at("d1/catalog.json")).unwrap()).sha256;
    assert!(text.contains(&hash), "{text}");
    // The new catalog is signed with the new key only, and the next one needs nothing special.
    r.run(&["verify", "d2", "--pubkey", &old])
        .bad(1, "error[E_SIGNATURE]");
    r.app("ONE", "1.2");
    r.publish("d3", "d2");
}

#[test]
fn the_old_key_is_the_one_of_the_last_catalogs_commit() {
    let mut r = Repo::new();
    r.app("ONE", "1.0");
    r.commit();
    // Somebody signs a last catalog with a key of their own, and names a real commit.
    let owners = r.replace_key();
    let theirs = r.public.clone();
    r.publish("d1", "none");
    r.write("keys/catalog.pub", format!("{owners}\n"));
    let args = ["check", "--previous", "d1", "--previous-pubkey", &theirs];
    r.run(&args)
        .bad(2, "is not the key in keys/catalog.pub at the commit");
}

#[test]
fn a_new_key_alone_makes_a_catalog() {
    let mut r = Repo::new();
    r.app("ONE", "1.0");
    r.commit();
    r.publish("d1", "none");
    let same = r.public.clone();
    let created = "2026-01-02T03:04:06Z";
    let commit = r.commit.borrow().clone();
    // The key of now, given as the old one, is no new key.
    r.run(&["shots", "shots", "--previous", "d1"]).good();
    let told = r.pack_at("x", "d1", created, &["--previous-pubkey", &same]);
    assert!(told.good().out.contains("changed=false"));

    let old = r.replace_key();
    let more = ["--previous-pubkey", old.as_str()];
    let told = r.pack_at("d2", "d1", created, &more).good();
    assert_eq!(told.out, "number=2\nchanged=true\n");
    r.sign_with("d2", "d1", &commit, &more).good();
    r.run(&["verify", "d2", "--pubkey", &r.public]).good();
}

#[test]
fn changed_maintainers_are_in_the_summary() {
    let r = Repo::new();
    r.app("ONE", "1.0");
    r.commit();
    r.publish("d1", "none");
    let check = || {
        let args = ["check", "--previous", "d1", "--summary", "s.md"];
        (r.run(&args).good().err, summary(&r))
    };
    assert!(!check().1.contains("maintainers"));
    r.write("store.toml", "maintainers = [\"boss\", \"eve\"]\n");
    let (err, text) = check();
    assert_eq!(err, "");
    assert!(text.contains("- `store.toml`: **the maintainers have changed**\n"));
    assert!(text.contains("\nstore.toml: maintainers\n- boss\n+ boss, eve\n"));
    // Without the history this is said.
    fs::remove_dir_all(r.at(".git")).unwrap();
    let (err, text) = check();
    assert!(err.contains("changed maintainers are not noticed"), "{err}");
    assert!(text.contains("so changed maintainers are not noticed"));
    assert!(text.contains("\nstore.toml: maintainers\n+ boss, eve\n"));
}

#[test]
fn apps_are_named_before_they_start() {
    let r = Repo::new();
    r.app("ONE", "1.0");
    r.write("apps/ONE/MAIN.LUA", "error('no')");
    for args in [
        &["run", "ONE", "out"][..],
        &["shots", "out", "--previous", "none"],
    ] {
        let ran = r.run(args);
        assert_eq!(ran.code, 1);
        assert!(
            ran.err.starts_with("ember-app: starting ONE\n"),
            "{}",
            ran.err
        );
    }
}

#[test]
fn a_name_that_windows_reserves() {
    let r = Repo::new();
    r.app("AUX", "1.0");
    r.check("none")
        .bad(1, "error[E_NAME] apps/AUX: Windows reserves");
    let r = Repo::new();
    r.app("ONE", "1.0");
    r.write("apps/ONE/NUL.LUA", "");
    r.check("none")
        .bad(1, "error[E_NAME] apps/ONE/NUL.LUA: Windows reserves");
}
