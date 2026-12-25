//! `ember-app`: see `ember-app --help`.

#![forbid(unsafe_code)]

use std::path::Path;
use std::process::ExitCode;

use ember_app::{args, commands};
use ember_store::report::program;
use ember_store::text::visible;

fn main() -> ExitCode {
    // Lossy: an argument that is not UTF-8 names nothing this tool accepts.
    let args: Vec<_> = std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let command = match args::parse(&args) {
        Ok(command) => command,
        Err(why) => {
            eprintln!("ember-app: {}\n\n{}", visible(&why), args::USAGE);
            return ExitCode::from(2);
        }
    };
    program("ember-app", || commands::run(Path::new("."), command))
}
