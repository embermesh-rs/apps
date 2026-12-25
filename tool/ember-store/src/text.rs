//! Rules for text that strangers write, and how to show it safely.

/// Whether `c` could change how the text around it looks, or is no visible character: control
/// characters and the invisible and direction-changing ones the format refuses.
fn deceptive(c: char) -> bool {
    c.is_control()
        || matches!(c,
            '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
}

/// The most white space in a row. More could push the rest of a line out of view.
const SPACES_MAX: usize = 2;

/// Checks a text of 1 to `max` characters. `lines` allows line feeds, which are not counted as white
/// space.
///
/// # Errors
///
/// What is wrong, in words.
pub fn check(s: &str, max: usize, lines: bool) -> Result<(), String> {
    if s.trim().is_empty() {
        return Err("is empty".into());
    }
    let count = s.chars().count();
    if count > max {
        return Err(format!("has {count} characters, more than {max}"));
    }
    if let Some(c) = s.chars().find(|&c| deceptive(c) && !(lines && c == '\n')) {
        return Err(format!(
            "has the character U+{:04X}, which is not allowed here",
            u32::from(c)
        ));
    }
    let mut run = 0;
    for c in s.chars() {
        run = if c.is_whitespace() && c != '\n' {
            run + 1
        } else {
            0
        };
        if run > SPACES_MAX {
            return Err(format!("has more than {SPACES_MAX} spaces in a row"));
        }
    }
    Ok(())
}

/// `s` on one line, with escapes such as `\u{a}` in place of what cannot be seen.
///
/// The runner of GitHub Actions takes `::name::` at the start of a line, after any white space, and
/// `##[name]` anywhere in it as a command to itself. These get an escape too, so what this returns can
/// be printed wherever a line may begin.
pub fn visible(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if deceptive(c) || c == '[' && out.ends_with("##") {
            out.extend(c.escape_unicode());
        } else {
            out.push(c);
        }
    }
    let start = out.len() - out.trim_start().len();
    if out[start..].starts_with("::") {
        out.replace_range(start..=start, "\\u{3a}");
    }
    out
}

/// `s` on one line as [`visible`] shows it, for the inside of an HTML element.
pub fn html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in visible(s).chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// `s` as a Markdown code span. Nothing in it can be a link, a mention, HTML or a heading: it has no
/// line end, and its fence is longer than any run of backticks in it.
pub fn code_span(s: &str) -> String {
    let s = visible(s);
    let run = s.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat(run + 1);
    // The spaces keep a backtick at an end apart from the fence. Markdown takes them away again.
    format!("{fence} {s} {fence}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_count_characters() {
        assert!(check(&"é".repeat(40), 40, false).is_ok());
        assert!(check(&"é".repeat(41), 40, false).is_err());
        assert!(check("", 40, false).is_err());
        assert!(check(" \n ", 40, true).is_err());
    }

    #[test]
    fn invisible_characters_are_refused() {
        for c in [
            '\0', '\t', '\r', '\u{7f}', '\u{85}', '\u{200b}', '\u{200f}', '\u{2028}', '\u{202e}',
            '\u{2060}', '\u{206f}', '\u{feff}',
        ] {
            assert!(check(&format!("a{c}b"), 40, true).is_err(), "{c:?}");
        }
        for c in [
            '\u{200a}', '\u{2010}', '\u{2027}', '\u{202f}', '\u{205f}', '\u{2070}',
        ] {
            assert!(check(&format!("a{c}b"), 40, false).is_ok(), "{c:?}");
        }
        assert!(check("a\nb", 40, true).is_ok());
        assert!(check("a\nb", 40, false).is_err());
    }

    #[test]
    fn white_space_in_a_row_is_limited() {
        for good in ["a  b", "a \u{3000}b  c", "a\n\n\n\nb", "a  \n  b"] {
            assert_eq!(check(good, 40, true), Ok(()), "{good:?}");
        }
        for bad in ["a   b", "   a", "a   ", "a \u{a0}\u{2003}b", "a\n   b"] {
            assert!(check(bad, 40, true).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn no_line_is_a_command_to_the_runner() {
        for (text, shown) in [
            ("::error::x", "\\u{3a}:error::x"),
            (" \u{a0}::error::x", " \u{a0}\\u{3a}:error::x"),
            (":::x", "\\u{3a}::x"),
            ("a ##[error]x", "a ##\\u{5b}error]x"),
            ("###[a]##[b]", "###\\u{5b}a]##\\u{5b}b]"),
            ("a\n::x", "a\\u{a}::x"),
            ("a::b #[c] : :", "a::b #[c] : :"),
        ] {
            assert_eq!(visible(text), shown);
            assert_eq!(visible(shown), shown, "it stays as it is");
        }
        assert_eq!(code_span("##[x]"), "` ##\\u{5b}x] `");
    }

    #[test]
    fn html_is_only_text() {
        assert_eq!(
            html("</pre><img src='x' a=\"&lt;\">\n::é"),
            "&lt;/pre&gt;&lt;img src=&#39;x&#39; a=&quot;&amp;lt;&quot;&gt;\\u{a}::é"
        );
    }

    #[test]
    fn a_code_span_cannot_be_left() {
        assert_eq!(code_span("plain"), "` plain `");
        assert_eq!(
            code_span("`](http://x) ``<img>"),
            "``` `](http://x) ``<img> ```"
        );
        assert_eq!(code_span("a\n# b"), "` a\\u{a}# b `");
        assert_eq!(code_span("```"), "```` ``` ````");
    }
}
