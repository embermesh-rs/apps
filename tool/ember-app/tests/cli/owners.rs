//! Who may change what, on two checkouts.

use std::fs;

use crate::common::{Repo, copy};

/// A base, and a copy of it with `change`; then `actor` asks.
fn ask(actor: &str, change: impl Fn(&Repo)) -> crate::common::Ran {
    let (base, head) = (Repo::new(), Repo::new());
    base.app("ONE", "1.0");
    base.app("TWO", "1.0");
    base.page("TWO", "other", "A test.");
    let store = "maintainers = [\"boss\"]\n[[retired]]\nid = \"OLD\"\nreason = \"x\"\n";
    base.write("store.toml", store);
    fs::remove_dir_all(head.root()).unwrap();
    copy(&base.root(), &head.root());
    change(&head);
    let base = base.root();
    head.run(&["owners", "--base", base.to_str().unwrap(), "--actor", actor])
}

#[test]
fn owners_change_their_own_apps() {
    ask("nobody", |_| ()).good();
    ask("OWNER", |r| r.app("ONE", "1.1")).good();
    ask("other", |r| r.app("ONE", "1.1")).bad(1, "error[E_OWNER] apps/ONE:");
    ask("boss", |r| r.app("ONE", "1.1")).good();
    // Who adds himself is not yet an owner.
    ask("eve", |r| r.page("ONE", "eve", "A test.")).bad(1, "E_OWNER");
    ask("owner", |r| r.page("ONE", "eve", "A test.")).good();
}

#[test]
fn new_deleted_and_renamed_files() {
    let new = |r: &Repo| {
        r.app("NEW", "1.0");
        fs::remove_file(r.at("shots/NEW-1.png")).unwrap();
    };
    ask("owner", new).good();
    ask("eve", new).bad(1, "must be in its owners");
    ask("other", |r| {
        fs::remove_file(r.at("apps/ONE/LICENSE")).unwrap()
    })
    .bad(1, "apps/ONE");
    ask("other", |r| r.write("apps/ONE/NEW.LUA", "")).bad(1, "apps/ONE");
    // A file that moves to another app changes both.
    let moved = |r: &Repo| fs::rename(r.at("apps/ONE/LICENSE"), r.at("apps/TWO/L")).unwrap();
    ask("owner", moved).bad(1, "error[E_OWNER] apps/TWO:");
    ask("other", moved).bad(1, "error[E_OWNER] apps/ONE:");
    // An app that gets a new id does not take its owners along.
    let renamed = |r: &Repo| {
        fs::rename(r.at("apps/TWO"), r.at("apps/THREE")).unwrap();
        fs::rename(r.at("apps/TWO.toml"), r.at("apps/THREE.toml")).unwrap();
        r.page("THREE", "owner", "A test.");
    };
    ask("owner", renamed).bad(1, "error[E_OWNER] apps/TWO:");
}

#[test]
fn everything_else_is_for_maintainers() {
    let changes: [&dyn Fn(&Repo); 4] = [
        &|r| r.write("store.toml", "maintainers = [\"owner\"]\n"),
        &|r| r.write(".github/workflows/x.yml", ""),
        &|r| r.write("apps/readme", ""),
        &|r| r.write("tool/target/x", ""),
    ];
    for change in changes {
        ask("owner", change).bad(1, "only a maintainer may change this");
        ask("Boss", change).good();
    }
    ask("owner", |r| {
        r.app("OLD", "1.0");
        fs::remove_file(r.at("shots/OLD-1.png")).unwrap();
    })
    .bad(1, "error[E_RETIRED] apps/OLD:");
}

#[test]
fn a_base_without_rules_allows_nothing() {
    let r = Repo::new();
    let empty = tempfile::tempdir().unwrap();
    let base = empty.path().to_str().unwrap();
    r.run(&["owners", "--base", base, "--actor", "boss"])
        .bad(1, "store.toml: the file is missing");
}
