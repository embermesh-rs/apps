//! Edge cases from QA. Tests under `author_*` and `spec_*` describe behaviour that is missing.

use std::fs;

use crate::common::{Repo, ember};

fn repo() -> Repo {
    let repo = Repo::new();
    repo.app("A", "1.0");
    repo
}

fn cfg(repo: &Repo, name: &str, version: &str) {
    let text = format!("api=1\nid=A\nname={name}\nversion={version}\n");
    repo.write("apps/A/APP.CFG", text);
}

/// docs/format.md: each number of a version is 0 to 9999, and all of it has at most 12 characters.
#[test]
fn spec_the_highest_version_is_accepted() {
    let repo = repo();
    cfg(&repo, "App", "9999.9999.99");
    repo.check("none").good();
    cfg(&repo, "App", "9999.9999.9999");
    repo.check("none").bad(
        1,
        "apps/A/APP.CFG: line 4: version has 14 characters, more than 12",
    );
}

/// The description may have line feeds; an editor on Windows writes CR LF.
#[test]
fn spec_a_store_file_with_crlf_lines_may_have_two_lines_of_description() {
    let repo = repo();
    let page = fs::read_to_string(repo.at("apps/A.toml")).unwrap();
    let page = page.replace(
        "description = \"A test.\"",
        "description = \"\"\"\nTwo\nlines.\"\"\"",
    );
    repo.write("apps/A.toml", page.replace('\n', "\r\n"));
    repo.check("none").good();
}

#[test]
fn author_a_mistake_in_app_cfg_is_named() {
    let repo = repo();
    cfg(&repo, "Bob's game", "1.0");
    repo.check("none").bad(1, "name");
}

#[test]
fn author_the_file_that_is_too_large_is_named() {
    let repo = repo();
    repo.write("apps/A/BIG.BIN", vec![0; 1024 * 1024]);
    let ran = repo.check("none");
    assert_eq!(ran.code, 1);
    assert!(!ran.err.contains("apps/A/LICENSE"), "{}", ran.err);
}

/// The error for an unknown step says that `ember-app run` lists the steps.
#[test]
fn author_run_lists_the_steps_after_a_wrong_step_in_the_store_file() {
    let repo = repo();
    repo.edit("apps/A.toml", "wait 100", "jump");
    repo.run(&["run", "A", "out"]).bad(1, "card out");
}

#[test]
fn author_owners_says_what_is_wrong_with_the_store_file_of_a_new_app() {
    let base = Repo::new();
    let head = repo();
    head.edit("apps/A.toml", "tools", "tool");
    let path = base.root();
    let args = [
        "owners",
        "--base",
        path.to_str().unwrap(),
        "--actor",
        "owner",
    ];
    ember(&head.root(), &args, "").bad(1, "category");
}

#[test]
fn hostile_lua_ends_with_a_finding_and_no_runner_command() {
    for lua in [
        "string.rep('', math.maxinteger)",
        "local t = {} while true do t[#t + 1] = {} end",
        "error('x\\n::set-output name=a::b\\r##[error]y')",
        "print('::add-mask::x') log('a\\n::error::y') error({})",
    ] {
        let repo = repo();
        repo.write("apps/A/MAIN.LUA", lua);
        // `Repo::run` also checks that no line is a command to the runner.
        repo.run(&["shots", "out", "--previous", "none"])
            .bad(1, "E_SHOTS");
    }
}

#[test]
fn text_and_step_limits_are_exact() {
    let long = |n| "é".repeat(n);
    for (from, max) in [("Jane", 40), ("A test.", 80)] {
        for (n, code) in [(max, 0), (max + 1, 1)] {
            let repo = repo();
            repo.edit("apps/A.toml", from, &long(n));
            assert_eq!(repo.check("none").code, code, "{from} {n}");
        }
    }
    for (step, code) in [("wait 60000", 0), ("wait 60001", 1), ("right 256", 1)] {
        let repo = repo();
        repo.edit("apps/A.toml", "wait 100", step);
        assert_eq!(repo.check("none").code, code, "{step}");
    }
}

#[test]
fn every_changed_or_missing_file_of_a_release_is_found() {
    let repo = repo();
    repo.publish("one", "none");
    for name in repo.names("one") {
        for change in ["append", "remove"] {
            repo.copy("one", "t");
            let file = repo.at(&format!("t/{name}"));
            if change == "append" {
                let mut bytes = fs::read(&file).unwrap();
                bytes.push(b'\n');
                fs::write(&file, bytes).unwrap();
            } else {
                fs::remove_file(&file).unwrap();
            }
            assert_ne!(repo.verify("t", None).code, 0, "{change} {name}");
            fs::remove_dir_all(repo.at("t")).unwrap();
        }
    }
}

#[test]
fn an_asset_or_a_respelt_version_is_no_new_version() {
    let repo = repo();
    repo.commit();
    repo.publish("one", "none");
    repo.write("apps/A/LICENSE", "Other\n");
    repo.check("one").bad(1, "must be higher than 1.0");
    repo.write("apps/A/LICENSE", "MIT\n");
    cfg(&repo, "App A", "1.0.0");
    repo.check("one").bad(1, "must be higher than 1.0");
}
