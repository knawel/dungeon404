//! Redaction for anything that may reach a log line.

/// Mask API-key-like tokens (`sk-…`) and the given secret values. Provider
/// error text can echo request data, so it passes through here before it
/// is logged.
pub fn redact(text: &str, secrets: &[&str]) -> String {
    let mut out = text.to_owned();
    for secret in secrets.iter().filter(|s| s.len() >= 8) {
        out = out.replace(secret, "[redacted]");
    }
    let mut result = String::with_capacity(out.len());
    let mut rest = out.as_str();
    while let Some(i) = rest.find("sk-") {
        let (head, tail) = rest.split_at(i);
        result.push_str(head);
        let len = tail
            .char_indices()
            .skip(3)
            .find(|(_, c)| !(c.is_ascii_alphanumeric() || *c == '-' || *c == '_'))
            .map_or(tail.len(), |(j, _)| j);
        if len >= 11 {
            result.push_str("[redacted]");
        } else {
            result.push_str(&tail[..len]);
        }
        rest = &tail[len..];
    }
    result.push_str(rest);
    result
}

/// The value of the configured key variable, for [`redact`]. Never logged.
pub fn secret_from_env(var: &str) -> Option<String> {
    std::env::var(var).ok().filter(|v| !v.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_keys_and_known_secrets() {
        let text = "auth failed for sk-proj-abcdef1234567890, token hunter2hunter2; sk-no";
        let r = redact(text, &["hunter2hunter2", "short"]);
        assert_eq!(r, "auth failed for [redacted], token [redacted]; sk-no");
        assert_eq!(redact("plain text", &[]), "plain text");
    }
}
