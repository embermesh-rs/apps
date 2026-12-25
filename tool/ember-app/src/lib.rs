//! `ember-app`, the program for authors and for the checks of the EmberMesh app store: it checks the
//! apps of this repository, plays them, renders their screenshots, and packs and verifies releases.
//! `ember-sign` signs them. The formats are in `docs/format.md`.
//!
//! The decisions are in modules that do no I/O ([`store`], [`plan`], [`owners`], [`summary`]). The rules
//! both programs share are in the crate `ember-store`. [`commands`] puts them together.

#![forbid(unsafe_code)]

pub mod args;
pub mod commands;
pub mod history;
pub mod owners;
pub mod plan;
pub mod player;
pub mod repo;
pub mod store;
pub mod summary;

/// Apps for tests.
#[cfg(test)]
mod samples {
    use em_appkit::cfg::AppId;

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
}
