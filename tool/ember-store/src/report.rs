//! What a command found, and how it is shown.

use std::fmt;
use std::panic::{self, AssertUnwindSafe, catch_unwind};
use std::process::ExitCode;

use crate::text::visible;

/// A broken rule, or something worth knowing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    /// `E_...` for a broken rule, `N_...` for a notice.
    pub code: &'static str,
    /// The file it is about, from the root of the repository.
    pub path: String,
    /// What is wrong, in words.
    pub text: String,
}

impl Finding {
    /// A finding about the file at `path`.
    pub fn new(code: &'static str, path: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            code,
            path: path.into(),
            text: text.into(),
        }
    }
}

impl fmt::Display for Finding {
    /// One line. The path and the text can hold what strangers wrote, so control characters are
    /// shown as escapes.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = if self.code.starts_with("N_") {
            "notice"
        } else {
            "error"
        };
        let (path, text) = (visible(&self.path), visible(&self.text));
        write!(f, "{kind}[{}] {path}: {text}", self.code)
    }
}

/// Why a command failed.
#[derive(Debug)]
pub enum Error {
    /// Rules or a signature: exit code 1.
    Rules(Vec<Finding>),
    /// Usage, I/O or an internal error: exit code 2.
    Failed(String),
}

impl Error {
    /// One broken rule.
    pub fn rule(code: &'static str, path: impl Into<String>, text: impl Into<String>) -> Self {
        Self::Rules(vec![Finding::new(code, path, text)])
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Rules(all) => {
                for (i, finding) in all.iter().enumerate() {
                    let line_end = if i == 0 { "" } else { "\n" };
                    write!(f, "{line_end}{finding}")?;
                }
                Ok(())
            }
            Self::Failed(why) => f.write_str(&visible(why)),
        }
    }
}

impl std::error::Error for Error {}

/// `Ok` when nothing was found.
///
/// # Errors
///
/// The findings.
pub fn done(findings: Vec<Finding>) -> Result<(), Error> {
    if findings.is_empty() {
        Ok(())
    } else {
        Err(Error::Rules(findings))
    }
}

/// Runs a program and gives its exit code. All that it says about its end is printed here, on lines
/// that begin with a finding or with `name`.
pub fn program(name: &'static str, run: impl FnOnce() -> Result<(), Error>) -> ExitCode {
    // The text of a panic can hold what an app wrote, on lines of its own.
    panic::set_hook(Box::new(move |info| {
        eprintln!("{name}: internal error: {}", visible(&info.to_string()));
    }));
    // A panic, which the simulator can cause, is an internal error and never "a rule failed".
    match catch_unwind(AssertUnwindSafe(run)) {
        Ok(Ok(())) => ExitCode::SUCCESS,
        Ok(Err(e @ Error::Rules(_))) => {
            eprintln!("{e}");
            ExitCode::from(1)
        }
        Ok(Err(e @ Error::Failed(_))) => {
            eprintln!("{name}: {e}");
            ExitCode::from(2)
        }
        Err(_) => ExitCode::from(2),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_finding_is_one_line() {
        let f = Finding::new("E_FOLDER", "apps/A\n::error::x", "bad\r\u{202e}text");
        let shown = f.to_string();
        assert_eq!(
            shown,
            "error[E_FOLDER] apps/A\\u{a}::error::x: bad\\u{d}\\u{202e}text"
        );
        let f = Finding::new("E_FOLDER", "a", "##[error]x");
        assert_eq!(f.to_string(), "error[E_FOLDER] a: ##\\u{5b}error]x");
        let failed = Error::Failed("a\n::error::x ##[x]".into());
        assert_eq!(failed.to_string(), "a\\u{a}::error::x ##\\u{5b}x]");
        let n = Finding::new("N_NEW", "apps/A", "new");
        assert_eq!(n.to_string(), "notice[N_NEW] apps/A: new");
    }
}
