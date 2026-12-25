//! An app's version: `major.minor` or `major.minor.patch`.

use em_appkit::cfg::VERSION_MAX;

/// The numbers of a version. They are compared as numbers; a missing patch is 0, so `1.0` and
/// `1.0.0` are the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version([u16; 3]);

/// The highest number.
const MAX: u16 = 9999;
/// The rule, in words.
pub(crate) const FORM: &str = "major.minor or major.minor.patch, each a number from 0 to 9999 without \
                              leading zeros, and at most 12 characters in all";
const _: () = assert!(VERSION_MAX == 12);

impl Version {
    /// Reads a version; `None` when it breaks the rule.
    pub fn parse(s: &str) -> Option<Self> {
        if s.len() > VERSION_MAX {
            return None;
        }
        let mut out = [0; 3];
        let mut count = 0;
        for part in s.split('.') {
            let digits = part.bytes().all(|b| b.is_ascii_digit());
            if !digits || part.is_empty() || part.len() > 1 && part.starts_with('0') {
                return None;
            }
            *out.get_mut(count)? = part.parse().ok().filter(|n| *n <= MAX)?;
            count += 1;
        }
        (count >= 2).then_some(Self(out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_numbers() {
        let v = |s| Version::parse(s).unwrap();
        assert!(v("1.10") > v("1.9"));
        assert!(v("1.0.1") > v("1.0"));
        assert_eq!(v("1.0"), v("1.0.0"));
        assert!(v("0.0") < v("9999.9999.99"));
    }

    #[test]
    fn other_forms_are_refused() {
        for bad in [
            "",
            "1",
            "1.",
            ".1",
            "1.0.0.0",
            "01.0",
            "1.00",
            "1.10000",
            "1.-1",
            "1.+1",
            "1.0a",
            "1 .0",
            "1.٣",
            "1.65536",
            "9999.9999.100",
        ] {
            assert_eq!(Version::parse(bad), None, "{bad:?}");
        }
    }
}
