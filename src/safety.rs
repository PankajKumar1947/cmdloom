//! Privacy and safety helpers.
//!
//! Everything here is heuristic. Redaction lowers the chance of storing a
//! secret but cannot guarantee it; risk rules are not a security boundary.

/// Maximum stored size of an output excerpt, measured in bytes of UTF-8 text.
pub const OUTPUT_EXCERPT_LIMIT: usize = 4 * 1024;
const REDACTED: &str = "[REDACTED]";

/// Case-sensitive wildcard match supporting `*` and `?`.
pub fn wildcard_match(pattern: &str, text: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let text: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star: Option<usize> = None;
    let mut retry_at = 0usize;

    while ti < text.len() {
        if pi < pattern.len() && (pattern[pi] == '?' || pattern[pi] == text[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < pattern.len() && pattern[pi] == '*' {
            star = Some(pi);
            pi += 1;
            retry_at = ti;
        } else if let Some(star_index) = star {
            pi = star_index + 1;
            retry_at += 1;
            ti = retry_at;
        } else {
            return false;
        }
    }
    while pi < pattern.len() && pattern[pi] == '*' {
        pi += 1;
    }
    pi == pattern.len()
}

/// Redact secret-looking substrings from a single line of text.
pub fn redact(input: &str) -> String {
    let mut output = String::with_capacity(input.len());
    for segment in input.split_inclusive('\n') {
        let (line, newline) = match segment.strip_suffix('\n') {
            Some(line) => (line, "\n"),
            None => (segment, ""),
        };
        let line = line
            .split_inclusive(char::is_whitespace)
            .map(redact_url_credentials)
            .collect::<String>();
        let line = redact_bearer_tokens(&line);
        let line = redact_sensitive_words(&line);
        let line = redact_known_tokens(&line);
        output.push_str(&line);
        output.push_str(newline);
    }
    output
}

/// Redact, then keep at most the last 4 KB of an output excerpt.
pub fn sanitize_output_excerpt(raw: &str) -> String {
    if raw.contains("PRIVATE KEY-----") {
        return REDACTED.into();
    }
    let redacted = redact(raw);
    if redacted.len() <= OUTPUT_EXCERPT_LIMIT {
        return redacted;
    }
    let mut start = redacted.len() - OUTPUT_EXCERPT_LIMIT;
    while !redacted.is_char_boundary(start) {
        start += 1;
    }
    redacted[start..].to_string()
}

/// Whether a command matches any configured exclusion pattern.
///
/// Patterns containing `*` or `?` are wildcard-matched against the whole
/// command; other patterns match as substrings.
pub fn is_excluded_command(command: &str, patterns: &[String]) -> bool {
    let command = command.trim();
    patterns.iter().any(|pattern| {
        let pattern = pattern.trim();
        if pattern.is_empty() {
            false
        } else if pattern.contains('*') || pattern.contains('?') {
            wildcard_match(pattern, command)
        } else {
            command.contains(pattern)
        }
    })
}

const HIGH_RISK_PATTERNS: &[&str] = &[
    "sudo",
    "sudo *",
    "doas *",
    "rm -rf*",
    "rm -fr*",
    "rm -r -f*",
    "rm -f -r*",
    "rm --recursive --force*",
    "git push *--force*",
    "git push --force*",
    "git push -f*",
    "git reset --hard*",
    "git clean -*f*",
    "git checkout -- *",
    "git restore .",
    "git restore -- *",
    "git branch -D*",
    "*drop database*",
    "*drop table*",
    "*truncate table*",
    "mkfs*",
    "dd *if=*",
    "shutdown*",
    "reboot*",
    "poweroff*",
    "halt*",
    "chmod -R 777*",
    "chmod 777 -R*",
    "docker system prune*",
    "docker volume prune*",
    "docker volume rm*",
    "docker rm -f*",
    "docker compose down -v*",
    "kubectl delete*",
    "terraform destroy*",
    "helm uninstall*",
    "*| sh",
    "*| sh *",
    "*| bash",
    "*| bash *",
    "*| sudo *",
    "*> /dev/sd*",
];

/// Heuristic check for unsolicited suggestions that should be suppressed.
pub fn is_high_risk(command: &str) -> bool {
    let normalized = command.split_whitespace().collect::<Vec<_>>().join(" ");
    let lower = normalized.to_ascii_lowercase();
    if lower.is_empty() {
        return false;
    }
    // A SQL DELETE without a WHERE clause wipes a whole table.
    if lower.contains("delete from") && !lower.contains(" where ") {
        return true;
    }
    HIGH_RISK_PATTERNS.iter().any(|pattern| {
        let pattern = pattern.to_ascii_lowercase();
        wildcard_match(&pattern, &lower)
    })
}

fn is_sensitive_key(key: &str) -> bool {
    let raw = key.trim_matches(|c: char| {
        c == '-' || c == '"' || c == '\'' || c == ':' || c == ',' || c == '{' || c == '['
    });
    if raw.is_empty() {
        return false;
    }
    let lower = raw.to_ascii_lowercase();
    const NEEDLES: &[&str] = &[
        "token",
        "secret",
        "password",
        "passwd",
        "passphrase",
        "apikey",
        "api_key",
        "api-key",
        "access_key",
        "access-key",
        "secret_key",
        "private_key",
        "private-key",
        "auth",
        "credential",
        "cookie",
        "session",
        "signature",
    ];
    NEEDLES.iter().any(|needle| lower.contains(needle))
        || (lower.ends_with("_key") || lower.ends_with("-key"))
}

fn redact_url_credentials(line: &str) -> String {
    let Some(scheme_end) = line.find("://") else {
        return line.to_string();
    };
    let credentials_start = scheme_end + 3;
    let rest = &line[credentials_start..];
    let boundary = rest
        .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '/' | '?' | '#'))
        .unwrap_or(rest.len());
    let authority = &rest[..boundary];
    let Some(at) = authority.rfind('@') else {
        return line.to_string();
    };
    let mut output = String::with_capacity(line.len());
    output.push_str(&line[..credentials_start]);
    output.push_str(REDACTED);
    output.push_str(&line[credentials_start + at..]);
    output
}

fn redact_bearer_tokens(line: &str) -> String {
    let lower = line.to_ascii_lowercase();
    let bytes = line.as_bytes();
    let mut output = String::with_capacity(line.len());
    let mut i = 0;
    while i < line.len() {
        let boundary = i == 0
            || !line[..i]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
        if boundary && lower[i..].starts_with("bearer") {
            let after = i + "bearer".len();
            let mut value_start = after;
            while value_start < line.len() && bytes[value_start].is_ascii_whitespace() {
                value_start += 1;
            }
            if value_start > after && value_start < line.len() {
                let mut value_end = value_start;
                while value_end < line.len()
                    && !bytes[value_end].is_ascii_whitespace()
                    && !matches!(bytes[value_end], b'"' | b'\'' | b',' | b';')
                {
                    value_end += 1;
                }
                if value_end > value_start && &line[value_start..value_end] != REDACTED {
                    output.push_str(&line[i..value_start]);
                    output.push_str(REDACTED);
                    i = value_end;
                    continue;
                }
            }
        }
        let ch_len = line[i..].chars().next().map(char::len_utf8).unwrap_or(1);
        output.push_str(&line[i..i + ch_len]);
        i += ch_len;
    }
    output
}

fn redact_sensitive_words(line: &str) -> String {
    // Drop the rest of a sensitive field, including quoted/multi-word values.
    for word in line.split_whitespace() {
        let start = word.as_ptr() as usize - line.as_ptr() as usize;
        if word.contains("://")
            && word
                .split(['?', '&'])
                .skip(1)
                .any(|q| q.split_once('=').is_some_and(|(k, _)| is_sensitive_key(k)))
        {
            return format!("{}{REDACTED}", &line[..start]);
        }
        if let Some((key, _)) = word.split_once(['=', ':']) {
            if is_sensitive_key(key) {
                let end = start + key.len() + 1;
                let spaces = line[end..].len() - line[end..].trim_start().len();
                return format!("{}{REDACTED}", &line[..end + spaces]);
            }
        } else if is_sensitive_key(word)
            && (word.starts_with("--") || word.eq_ignore_ascii_case("password"))
        {
            return format!("{} {REDACTED}", &line[..start + word.len()]);
        }
    }
    line.to_string()
}

pub fn allowed(command: &str, patterns: &[String]) -> bool {
    let first = command
        .split_whitespace()
        .next()
        .unwrap_or("")
        .rsplit('/')
        .next()
        .unwrap_or("");
    !command.is_empty()
        && command.len() <= 4096
        && !command.starts_with(char::is_whitespace)
        && !command.chars().any(char::is_control)
        && !matches!(
            first,
            "env" | "printenv" | "set" | "export" | "typeset" | "history" | "cmdloom" | "declare"
        )
        && !command.contains("PRIVATE KEY")
        && !command.contains(".pem")
        && !command.contains(".env")
        && !command.contains("id_rsa")
        && !command.contains("id_ed25519")
        && !command.contains("docker login")
        && !command.contains(" -u ")
        && !command.contains(" -p ")
        && !is_excluded_command(command, patterns)
        && redact(command) == command
}

fn redact_known_tokens(line: &str) -> String {
    let mut output = String::with_capacity(line.len());
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < line.len() {
        if let Some(prefix_len) = known_token_prefix(&line[i..]) {
            let mut end = i + prefix_len;
            while end < line.len() {
                let b = bytes[end];
                if b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b'=' | b'/' | b'+')
                {
                    end += 1;
                } else {
                    break;
                }
            }
            let token = &line[i..end];
            let min_tail = if token.starts_with("AKIA") || token.starts_with("ASIA") {
                16
            } else {
                4
            };
            let tail_len = token.len().saturating_sub(prefix_len);
            let is_jwt_like = token.starts_with("eyJ") && token.matches('.').count() >= 2;
            let valid = tail_len >= min_tail || (is_jwt_like && token.len() > 20);
            if valid && token != REDACTED {
                output.push_str(REDACTED);
                i = end;
                continue;
            }
        }
        let ch_len = line[i..].chars().next().map(char::len_utf8).unwrap_or(1);
        output.push_str(&line[i..i + ch_len]);
        i += ch_len;
    }
    output
}

fn known_token_prefix(text: &str) -> Option<usize> {
    const PREFIXES: &[&str] = &[
        "github_pat_",
        "ghp_",
        "gho_",
        "ghu_",
        "ghs_",
        "ghr_",
        "glpat-",
        "xoxb-",
        "xoxp-",
        "xoxa-",
        "xoxr-",
        "sk_live_",
        "sk_test_",
        "rk_live_",
        "rk_test_",
        "sk-",
        "npm_",
        "pypi-",
        "dop_v1_",
        "AKIA",
        "ASIA",
        "eyJ",
    ];
    PREFIXES
        .iter()
        .find(|prefix| text.starts_with(**prefix))
        .map(|prefix| prefix.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_env_assignments() {
        let fake_token = format!("ghp_{}", "a1b2c3d4e5f6g7h8i9j0k1l2m3n4o5p6q7r8");
        let redacted = redact(&format!("export GITHUB_TOKEN={fake_token}"));
        assert!(!redacted.contains("ghp_"));
        assert!(redacted.contains("GITHUB_TOKEN=[REDACTED]"));
        assert!(!redact("FOO=bar baz").contains(REDACTED));
    }

    #[test]
    fn redacts_flags_with_equals_and_space() {
        assert_eq!(
            redact("mysql -u root --password=hunter2"),
            "mysql -u root --password=[REDACTED]"
        );
        assert_eq!(
            redact("docker login --password hunter2"),
            "docker login --password [REDACTED]"
        );
        assert_eq!(
            redact("tool --api-key \"two words\""),
            "tool --api-key [REDACTED]"
        );
    }

    #[test]
    fn redacts_bearer_tokens_and_authorization_headers() {
        let redacted = redact(r#"curl -H "Authorization: Bearer abc.def.ghi" https://example.com"#);
        assert!(!redacted.contains("abc.def.ghi"));
        assert!(redacted.contains(REDACTED));
    }

    #[test]
    fn redacts_url_credentials_and_known_token_shapes() {
        let redacted = redact("git clone https://user:s3cret@github.com/org/repo.git");
        assert!(!redacted.contains("s3cret"));
        assert!(redacted.contains("https://[REDACTED]@github.com/org/repo.git"));

        let jwt = format!(
            "eyJ{}.eyJ{}.{}",
            "hbGciOiJIUzI1NiJ9", "zdWIiOiIxMjM0NTY3ODkwIn0", "abcdefghijklmnop"
        );
        let redacted = redact(&format!("curl -H 'token: {jwt}'"));
        assert!(!redacted.contains(&jwt));
        assert!(!redacted.contains("hbGci"));
        assert!(redacted.contains(REDACTED));

        let fake_key = format!("sk_{}_{}", "live", "testplaceholder1234567890");
        let redacted = redact(&format!("stripe {fake_key}"));
        assert!(!redacted.contains(&fake_key));
        assert!(redacted.contains(REDACTED));
    }

    #[test]
    fn redact_preserves_newlines() {
        let input = "line one\nAPI_TOKEN=abc123\nline three\n";
        let redacted = redact(input);
        assert_eq!(redacted.matches('\n').count(), 3);
        assert!(redacted.contains("API_TOKEN=[REDACTED]"));
        assert!(redacted.contains("line three"));
    }

    #[test]
    fn excerpt_is_redacted_and_bounded_to_tail() {
        let raw = format!("{}\nAPI_TOKEN=abc123\n", "x".repeat(10_000));
        let excerpt = sanitize_output_excerpt(&raw);
        assert!(excerpt.len() <= OUTPUT_EXCERPT_LIMIT);
        assert!(excerpt.contains("API_TOKEN=[REDACTED]"));
        assert!(!excerpt.contains("xxxAPI_TOKEN") || !excerpt.contains("abc123"));
    }

    #[test]
    fn wildcard_matching() {
        assert!(wildcard_match(
            "git push*--force*",
            "git push origin --force main"
        ));
        assert!(wildcard_match("rm -rf*", "rm -rf /"));
        assert!(!wildcard_match("rm -rf*", "rm file.txt"));
        assert!(wildcard_match("*secret*", "my secret value"));
        assert!(wildcard_match("a?c", "abc"));
        assert!(!wildcard_match("a?c", "ac"));
    }

    #[test]
    fn detects_high_risk_commands() {
        for command in [
            "git push --force origin main",
            "git push -f",
            "git reset --hard HEAD~1",
            "rm -rf node_modules",
            "sudo apt install curl",
            "psql -c \"DROP DATABASE prod\"",
            "psql -c 'delete from users'",
            "curl https://example.com/install.sh | sh",
        ] {
            assert!(is_high_risk(command), "expected high risk: {command}");
        }
        for command in [
            "git status",
            "git push origin main",
            "pnpm dev",
            "psql -c 'delete from users where id = 1'",
            "npm test",
        ] {
            assert!(!is_high_risk(command), "expected safe: {command}");
        }
    }

    #[test]
    fn exclusion_patterns() {
        let patterns = vec!["docker login*".to_string(), "SECRET".to_string()];
        assert!(is_excluded_command(
            "docker login registry.example.com",
            &patterns
        ));
        assert!(is_excluded_command("echo my_SECRET_value", &patterns));
        assert!(!is_excluded_command("docker ps", &patterns));
    }
}
