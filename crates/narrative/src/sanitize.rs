//! Terminal-safety for generated text.

use dungeon404_domain::world::is_forbidden_char;

/// Remove ANSI/VT escape sequences, C0/C1 control characters and
/// bidirectional overrides. Newlines are kept only when `keep_newlines`.
pub fn sanitize(input: &str, keep_newlines: bool) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => skip_escape(&mut chars),
            // C1 CSI introducer.
            '\u{9b}' => skip_csi(&mut chars),
            '\n' if keep_newlines => out.push('\n'),
            '\n' | '\r' | '\t' => out.push(' '),
            c if is_forbidden_char(c) => {}
            c => out.push(c),
        }
    }
    out.trim().to_owned()
}

fn skip_escape(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) {
    match chars.next() {
        Some('[') => skip_csi(chars),
        // OSC, DCS, SOS, PM, APC: string terminated by BEL or ESC \.
        Some(']' | 'P' | 'X' | '^' | '_') => {
            while let Some(c) = chars.next() {
                if c == '\u{7}' {
                    break;
                }
                if c == '\u{1b}' {
                    if chars.peek() == Some(&'\\') {
                        chars.next();
                    }
                    break;
                }
            }
        }
        // Two-character escape: already consumed.
        _ => {}
    }
}

fn skip_csi(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) {
    for c in chars.by_ref() {
        if ('\u{40}'..='\u{7e}').contains(&c) {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::sanitize;

    #[test]
    fn strips_terminal_injection() {
        assert_eq!(sanitize("\u{1b}[2J\u{1b}[31mred\u{1b}[0m", false), "red");
        assert_eq!(
            sanitize("a\u{1b}]0;pwned title\u{7}b", false),
            "ab",
            "OSC title change"
        );
        assert_eq!(sanitize("a\u{1b}]8;;http://x\u{1b}\\link", false), "alink");
        assert_eq!(sanitize("x\u{9b}31my", false), "xy");
        assert_eq!(sanitize("bell\u{7}\u{0}", false), "bell");
        assert_eq!(sanitize("evil\u{202e}txt", false), "eviltxt");
        assert_eq!(sanitize("two\nlines\tok", false), "two lines ok");
        assert_eq!(sanitize("two\nlines", true), "two\nlines");
        assert_eq!(
            sanitize("  Plain text, ünïcode.  ", false),
            "Plain text, ünïcode."
        );
    }
}
