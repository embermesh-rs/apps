//! What the programs of the EmberMesh app store share: the rules for an app and for the catalog, the
//! package, and the check of a whole release. The formats are in `docs/format.md`.
//!
//! The signing program is built from this crate, so there is nothing in it that runs an app.
//!
//! The rules are in modules that do no I/O ([`app`], [`page`], [`catalog`], [`succession`], [`tar`]).
//! [`files`] and [`dist`] read what others wrote, with a limit on every read and without following
//! links.

#![forbid(unsafe_code)]

pub mod app;
pub mod args;
pub mod catalog;
pub(crate) mod diagnose;
pub mod dist;
pub mod files;
pub mod key;
pub mod page;
pub mod picture;
pub mod report;
pub mod succession;
pub mod tar;
pub mod text;
pub mod version;
