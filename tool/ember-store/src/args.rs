//! Taking a command line apart.

use std::path::PathBuf;

/// The last catalog, as `--previous` gives it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Before {
    /// `none`: there is none.
    None,
    /// The folder it is in.
    In(PathBuf),
}

impl From<String> for Before {
    fn from(s: String) -> Self {
        if s == "none" {
            Self::None
        } else {
            Self::In(s.into())
        }
    }
}

/// The arguments of one command, taken out one by one.
#[derive(Debug)]
pub struct Args {
    options: Vec<(String, String)>,
    words: std::vec::IntoIter<String>,
}

impl Args {
    /// Sorts `args`. The options in `valued` have a value, those in `flags` have none.
    ///
    /// # Errors
    ///
    /// What is wrong with them, in words.
    pub fn new(args: &[String], valued: &[&str], flags: &[&str]) -> Result<Self, String> {
        let (mut options, mut words) = (Vec::<(String, String)>::new(), Vec::new());
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            if !arg.starts_with('-') {
                words.push(arg.clone());
                continue;
            }
            let (name, value) = match arg.split_once('=') {
                Some((name, value)) => (name, Some(value.to_owned())),
                None => (arg.as_str(), None),
            };
            let flag = flags.contains(&name);
            if !flag && !valued.contains(&name) {
                return Err(format!("unknown option {name}"));
            }
            if options.iter().any(|o| o.0 == name) {
                return Err(format!("{name} is there twice"));
            }
            let value = match (flag, value) {
                (true, None) => String::new(),
                (true, Some(_)) => return Err(format!("{name} has no value")),
                (false, value) => value
                    .or_else(|| args.next().cloned())
                    .filter(|v| !v.is_empty())
                    .ok_or_else(|| format!("{name} needs a value"))?,
            };
            options.push((name.into(), value));
        }
        Ok(Self {
            options,
            words: words.into_iter(),
        })
    }

    /// The value of an option.
    pub fn option(&mut self, name: &str) -> Option<String> {
        let at = self.options.iter().position(|o| o.0 == name)?;
        Some(self.options.swap_remove(at).1)
    }

    /// The value of an option that must be there.
    ///
    /// # Errors
    ///
    /// It is not.
    pub fn need(&mut self, name: &str) -> Result<String, String> {
        self.option(name)
            .ok_or_else(|| format!("{name} is missing"))
    }

    /// The next argument that is no option; `name` is what the help text calls it.
    ///
    /// # Errors
    ///
    /// There is none.
    pub fn word(&mut self, name: &str) -> Result<String, String> {
        let word = self.words.next().filter(|w| !w.is_empty());
        word.ok_or_else(|| format!("{name} is missing"))
    }

    /// All other arguments that are no options.
    pub fn words(&mut self) -> Vec<String> {
        self.words.by_ref().collect()
    }

    /// Checks that nothing is left.
    ///
    /// # Errors
    ///
    /// Something is.
    pub fn end(mut self) -> Result<(), String> {
        match self.words.next() {
            Some(more) => Err(format!("unexpected argument {more:?}")),
            None => Ok(()),
        }
    }
}
