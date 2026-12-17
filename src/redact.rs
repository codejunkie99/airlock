use std::borrow::Cow;
use std::collections::BTreeSet;

use aho_corasick::{AhoCorasick, MatchKind};
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct RedactionReport {
    pub text: String,
    pub count: u32,
    pub categories: Vec<String>,
}

pub fn redaction_env_disabled() -> bool {
    std::env::var("AIRLOCK_NO_REDACT")
        .ok()
        .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
        .unwrap_or(false)
}

/// Scans `input` and replaces high-confidence secrets with `[REDACTED:<CATEGORY>]`.
/// Never records or returns raw matched secret values in metadata.
pub fn redact_secrets(input: &str) -> RedactionReport {
    redact_secrets_with_vault(input, &[])
}

/// Redacts the text a reader actually sees: ANSI/OSC escape sequences are removed first,
/// so a secret that output splits with escape codes is whole while it is matched instead
/// of being reassembled afterwards. Stripping escapes again later stays harmless.
pub fn redact_visible_text(input: &str, extra_secrets: &[(String, String)]) -> RedactionReport {
    redact_secrets_with_vault(&crate::output::strip_ansi(input), extra_secrets)
}

/// Scans `input`, scrubbing exact, base64-encoded, and percent-encoded occurrences of
/// `extra_secrets` (`(name, raw_value)` pairs with `raw_value.len() >= 6`) before running
/// the standard secret-redaction passes.
pub fn redact_secrets_with_vault(
    input: &str,
    extra_secrets: &[(String, String)],
) -> RedactionReport {
    if input.is_empty() {
        return RedactionReport {
            text: String::new(),
            count: 0,
            categories: Vec::new(),
        };
    }

    let mut cats = BTreeSet::new();
    let mut count = 0u32;

    // Pass 0: Airlock Keychain Ghost Secrets (exact, base64, and percent-encoded forms)
    let after_vault = apply_vault_redaction(input, extra_secrets, &mut count, &mut cats);

    // Pass 1: PEM private key blocks (multiline)
    let after_pem = redact_pem_blocks(&after_vault, &mut count, &mut cats);

    // Pass 2: Line-by-line URL credentials, Bearer tokens, prefixed keys, JWTs, and .env secrets
    let mut out = String::with_capacity(after_pem.len());
    for chunk in after_pem.split_inclusive('\n') {
        let (line, nl) = match chunk.strip_suffix('\n') {
            Some(l) => (l, "\n"),
            None => (chunk, ""),
        };
        let (line_no_cr, cr) = match line.strip_suffix('\r') {
            Some(l) => (l, "\r"),
            None => (line, ""),
        };

        let s1 = redact_url_credentials(line_no_cr, &mut count, &mut cats);
        let s2 = redact_prefixed_tokens(&s1, &mut count, &mut cats);
        let s3 = redact_jwt_tokens(&s2, &mut count, &mut cats);
        let s4 = redact_bearer_tokens(&s3, &mut count, &mut cats);
        let s5 = redact_env_assignments(&s4, &mut count, &mut cats);

        out.push_str(&s5);
        out.push_str(cr);
        out.push_str(nl);
    }

    RedactionReport {
        text: out,
        count,
        categories: cats.into_iter().collect(),
    }
}

fn vault_slug(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut prev_underscore = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_uppercase());
            prev_underscore = false;
        } else if !prev_underscore && !out.is_empty() {
            out.push('_');
            prev_underscore = true;
        }
    }
    while out.ends_with('_') {
        out.pop();
    }
    if out.is_empty() {
        "SECRET".to_string()
    } else {
        out
    }
}

fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    let (chunks, remainder) = bytes.as_chunks::<3>();
    for c in chunks {
        let n = ((c[0] as u32) << 16) | ((c[1] as u32) << 8) | (c[2] as u32);
        out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 6) & 0x3f) as usize] as char);
        out.push(TABLE[(n & 0x3f) as usize] as char);
    }
    match remainder {
        [a] => {
            let n = (*a as u32) << 16;
            out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
            out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
            out.push('=');
            out.push('=');
        }
        [a, b] => {
            let n = ((*a as u32) << 16) | ((*b as u32) << 8);
            out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
            out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
            out.push(TABLE[((n >> 6) & 0x3f) as usize] as char);
            out.push('=');
        }
        _ => {}
    }
    out
}

fn percent_encode(raw: &str, keep_slash: bool, upper: bool) -> String {
    const HEX_UPPER: &[u8; 16] = b"0123456789ABCDEF";
    const HEX_LOWER: &[u8; 16] = b"0123456789abcdef";
    let hex = if upper { HEX_UPPER } else { HEX_LOWER };
    let mut out = String::with_capacity(raw.len());
    for &b in raw.as_bytes() {
        let unreserved = b.is_ascii_alphanumeric()
            || matches!(b, b'-' | b'_' | b'.' | b'~')
            || (keep_slash && b == b'/');
        if unreserved {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(hex[(b >> 4) as usize] as char);
            out.push(hex[(b & 0x0f) as usize] as char);
        }
    }
    out
}

fn push_b64_variants(bytes: &[u8], out: &mut Vec<String>) {
    let std_b64 = base64_encode(bytes);
    let std_nopad = std_b64.trim_end_matches('=');
    out.push(std_b64.clone());
    if std_nopad.len() != std_b64.len() && std_nopad.len() >= 8 {
        out.push(std_nopad.to_string());
    }
    if std_b64.contains('+') || std_b64.contains('/') {
        let url_b64 = std_b64.replace('+', "-").replace('/', "_");
        let url_nopad = url_b64.trim_end_matches('=');
        if url_nopad.len() != url_b64.len() && url_nopad.len() >= 8 {
            out.push(url_nopad.to_string());
        }
        out.push(url_b64);
    }
}

fn collect_vault_patterns(extra_secrets: &[(String, String)]) -> (Vec<String>, Vec<String>) {
    let mut entries: Vec<(&str, &str)> = extra_secrets
        .iter()
        .filter(|(_, val)| val.len() >= 6)
        .map(|(name, val)| (name.as_str(), val.as_str()))
        .collect();
    entries.sort_by_key(|(_, val)| std::cmp::Reverse(val.len()));

    let mut seen = BTreeSet::new();
    let mut patterns = Vec::new();
    let mut replacements = Vec::new();

    for (name, raw) in entries {
        let placeholder = format!("[REDACTED:AIRLOCK_VAULT_{}]", vault_slug(name));
        let mut candidates = vec![raw.to_string()];
        push_b64_variants(raw.as_bytes(), &mut candidates);
        let with_nl = format!("{raw}\n");
        push_b64_variants(with_nl.as_bytes(), &mut candidates);

        candidates.push(percent_encode(raw, false, true));
        candidates.push(percent_encode(raw, false, false));
        if raw.contains('/') {
            candidates.push(percent_encode(raw, true, true));
            candidates.push(percent_encode(raw, true, false));
        }
        if raw.contains(' ') {
            candidates.push(percent_encode(raw, false, true).replace("%20", "+"));
            candidates.push(percent_encode(raw, false, false).replace("%20", "+"));
        }

        for cand in candidates {
            if !cand.is_empty() && seen.insert(cand.clone()) {
                patterns.push(cand);
                replacements.push(placeholder.clone());
            }
        }
    }

    (patterns, replacements)
}

fn apply_vault_redaction<'a>(
    input: &'a str,
    extra_secrets: &[(String, String)],
    count: &mut u32,
    cats: &mut BTreeSet<String>,
) -> Cow<'a, str> {
    if extra_secrets.is_empty() {
        return Cow::Borrowed(input);
    }
    let (patterns, replacements) = collect_vault_patterns(extra_secrets);
    if patterns.is_empty() {
        return Cow::Borrowed(input);
    }

    if let Ok(ac) = AhoCorasick::builder()
        .match_kind(MatchKind::LeftmostLongest)
        .build(&patterns)
    {
        let mut out = String::with_capacity(input.len());
        let mut last = 0usize;
        let mut matches = 0u32;
        for mat in ac.find_iter(input) {
            out.push_str(&input[last..mat.start()]);
            out.push_str(&replacements[mat.pattern().as_usize()]);
            last = mat.end();
            matches += 1;
        }
        if matches == 0 {
            return Cow::Borrowed(input);
        }
        out.push_str(&input[last..]);
        *count += matches;
        cats.insert("AIRLOCK_VAULT".to_string());
        return Cow::Owned(out);
    }

    let mut out = input.to_string();
    let mut matches = 0u32;
    for (pat, rep) in patterns.iter().zip(replacements.iter()) {
        if out.contains(pat.as_str()) {
            let hits = out.matches(pat.as_str()).count() as u32;
            out = out.replace(pat.as_str(), rep);
            matches += hits;
        }
    }
    if matches == 0 {
        Cow::Borrowed(input)
    } else {
        *count += matches;
        cats.insert("AIRLOCK_VAULT".to_string());
        Cow::Owned(out)
    }
}

fn redact_pem_blocks(input: &str, count: &mut u32, cats: &mut BTreeSet<String>) -> String {
    if !input.contains("PRIVATE KEY-----") {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(begin_pos) = rest.find("-----BEGIN ") {
        let after_begin = &rest[begin_pos..];
        let prefix_len = "-----BEGIN ".len();
        let after_prefix = &after_begin[prefix_len..];
        let Some(label_end_rel) = after_prefix.find("-----") else {
            out.push_str(rest);
            return out;
        };
        let label = &after_prefix[..label_end_rel];
        if !label.contains("PRIVATE KEY") {
            let advance = begin_pos + prefix_len + label_end_rel + 5;
            out.push_str(&rest[..advance]);
            rest = &rest[advance..];
            continue;
        }

        out.push_str(&rest[..begin_pos]);
        let end_marker = format!("-----END {label}-----");
        if let Some(end_rel) = after_begin.find(&end_marker) {
            let block_end = end_rel + end_marker.len();
            out.push_str("[REDACTED:PRIVATE_KEY]");
            *count += 1;
            cats.insert("PRIVATE_KEY".to_string());
            rest = &after_begin[block_end..];
        } else {
            // Unclosed PEM private key (e.g. truncated output): redact to end of snippet
            out.push_str("[REDACTED:PRIVATE_KEY]");
            *count += 1;
            cats.insert("PRIVATE_KEY".to_string());
            return out;
        }
    }
    out.push_str(rest);
    out
}

fn is_token_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.')
}

fn is_boundary_before(bytes: &[u8], idx: usize) -> bool {
    if idx == 0 {
        return true;
    }
    !bytes[idx - 1].is_ascii_alphanumeric() && bytes[idx - 1] != b'_'
}

fn is_placeholder_value(val: &str) -> bool {
    let low = val.trim().to_ascii_lowercase();
    if low.is_empty()
        || low.contains("[redacted:")
        || low.starts_with('$')
        || low.starts_with('<')
        || low.starts_with('{')
    {
        return true;
    }
    let exact_bad = [
        "changeme",
        "change_me",
        "example",
        "placeholder",
        "dummy",
        "replace_me",
        "xxxxxxxx",
        "00000000",
        "12345678",
        "undefined",
        "null",
        "none",
        "false",
        "true",
    ];
    if exact_bad.contains(&low.as_str()) {
        return true;
    }
    let prefix_bad = ["your_", "your-", "insert_", "example_", "placeholder_"];
    if prefix_bad.iter().any(|b| low.starts_with(b)) {
        return true;
    }
    // Reject all-repeated-char strings like "********" or "aaaaaaaa"
    let first = low.as_bytes()[0];
    low.bytes().all(|b| b == first)
}

fn redact_prefixed_tokens(line: &str, count: &mut u32, cats: &mut BTreeSet<String>) -> String {
    const PREFIXES: &[(&str, &str, usize)] = &[
        ("sk-ant-", "ANTHROPIC_KEY", 20),
        ("sk-proj-", "OPENAI_KEY", 20),
        ("sk-svcacct-", "OPENAI_KEY", 20),
        ("sk-admin-", "OPENAI_KEY", 20),
        ("sk_live_", "STRIPE_KEY", 20),
        ("rk_live_", "STRIPE_KEY", 20),
        ("whsec_", "STRIPE_WEBHOOK", 20),
        ("github_pat_", "GITHUB_TOKEN", 24),
        ("ghp_", "GITHUB_TOKEN", 24),
        ("gho_", "GITHUB_TOKEN", 24),
        ("ghu_", "GITHUB_TOKEN", 24),
        ("ghs_", "GITHUB_TOKEN", 24),
        ("ghr_", "GITHUB_TOKEN", 24),
        ("glpat-", "GITLAB_TOKEN", 20),
        ("xoxb-", "SLACK_TOKEN", 20),
        ("xoxp-", "SLACK_TOKEN", 20),
        ("xoxa-", "SLACK_TOKEN", 20),
        ("xoxr-", "SLACK_TOKEN", 20),
        ("xoxs-", "SLACK_TOKEN", 20),
        ("AIza", "GOOGLE_API_KEY", 35),
        ("hf_", "HF_TOKEN", 24),
        ("npm_", "NPM_TOKEN", 28),
        ("SG.", "SENDGRID_KEY", 30),
        ("AKIA", "AWS_KEY", 20),
        ("ASIA", "AWS_KEY", 20),
        ("sk-", "API_KEY", 36),
    ];

    let bytes = line.as_bytes();
    let mut out = String::with_capacity(line.len());
    let mut i = 0;

    while i < bytes.len() {
        let mut matched: Option<(&str, usize)> = None;
        if is_boundary_before(bytes, i) {
            let tail = &line[i..];
            for &(prefix, cat, min_len) in PREFIXES {
                if tail.starts_with(prefix) {
                    let mut end = i + prefix.len();
                    while end < bytes.len() && is_token_char(bytes[end]) {
                        end += 1;
                    }
                    // Trim trailing punctuation like `.`
                    while end > i + prefix.len() && bytes[end - 1] == b'.' {
                        end -= 1;
                    }
                    let tok = &line[i..end];
                    let valid = if prefix == "AKIA" || prefix == "ASIA" {
                        tok.len() == 20
                            && tok[4..]
                                .bytes()
                                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
                    } else if prefix == "AIza" {
                        tok.len() >= 35
                            && tok
                                .bytes()
                                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
                    } else if prefix == "SG." {
                        tok.len() >= min_len && tok[3..].contains('.')
                    } else {
                        tok.len() >= min_len && !is_placeholder_value(tok)
                    };
                    if valid {
                        matched = Some((cat, end));
                        break;
                    }
                }
            }
        }

        if let Some((cat, end)) = matched {
            out.push_str(&format!("[REDACTED:{cat}]"));
            *count += 1;
            cats.insert(cat.to_string());
            i = end;
        } else {
            let ch = line[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

fn is_jwt_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')
}

fn redact_jwt_tokens(line: &str, count: &mut u32, cats: &mut BTreeSet<String>) -> String {
    if !line.contains("eyJ") {
        return line.to_string();
    }
    let bytes = line.as_bytes();
    let mut out = String::with_capacity(line.len());
    let mut i = 0;

    while i < bytes.len() {
        if is_boundary_before(bytes, i) && line[i..].starts_with("eyJ") {
            let mut p1 = i;
            while p1 < bytes.len() && is_jwt_char(bytes[p1]) {
                p1 += 1;
            }
            if p1 - i >= 10 && p1 < bytes.len() && bytes[p1] == b'.' && line[p1 + 1..].starts_with("eyJ") {
                let mut p2 = p1 + 1;
                while p2 < bytes.len() && is_jwt_char(bytes[p2]) {
                    p2 += 1;
                }
                if p2 - (p1 + 1) >= 10 && p2 < bytes.len() && bytes[p2] == b'.' {
                    let mut p3 = p2 + 1;
                    while p3 < bytes.len() && is_jwt_char(bytes[p3]) {
                        p3 += 1;
                    }
                    if p3 - (p2 + 1) >= 10 {
                        out.push_str("[REDACTED:JWT]");
                        *count += 1;
                        cats.insert("JWT".to_string());
                        i = p3;
                        continue;
                    }
                }
            }
        }
        let ch = line[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn redact_url_credentials(line: &str, count: &mut u32, cats: &mut BTreeSet<String>) -> String {
    if !line.contains("://") || !line.contains('@') {
        return line.to_string();
    }
    const SCHEMES: &[&str] = &[
        "postgresql://",
        "postgres://",
        "mongodb+srv://",
        "mongodb://",
        "mysql://",
        "rediss://",
        "redis://",
        "amqps://",
        "amqp://",
        "https://",
        "http://",
    ];

    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    let bytes = line.as_bytes();
    while i < bytes.len() {
        let mut found_scheme = None;
        for &sch in SCHEMES {
            if line[i..].len() >= sch.len()
                && line[i..i + sch.len()].eq_ignore_ascii_case(sch)
            {
                found_scheme = Some(sch.len());
                break;
            }
        }
        if let Some(slen) = found_scheme {
            let auth_start = i + slen;
            // Find end of authority (first whitespace, quote, or `/`)
            let mut url_end = auth_start;
            while url_end < bytes.len()
                && !bytes[url_end].is_ascii_whitespace()
                && !matches!(bytes[url_end], b'"' | b'\'' | b')' | b'>' | b',' | b';')
            {
                url_end += 1;
            }
            let auth_slice = &line[auth_start..url_end];
            let authority = auth_slice.split('/').next().unwrap_or("");
            if let Some(at_rel) = authority.rfind('@') {
                let userinfo = &authority[..at_rel];
                if let Some(colon_rel) = userinfo.find(':') {
                    let pass = &userinfo[colon_rel + 1..];
                    if !pass.is_empty() && !is_placeholder_value(pass) {
                        out.push_str(&line[i..auth_start + colon_rel + 1]);
                        out.push_str("[REDACTED:URL_SECRET]");
                        out.push_str(&line[auth_start + at_rel..url_end]);
                        *count += 1;
                        cats.insert("URL_SECRET".to_string());
                        i = url_end;
                        continue;
                    }
                }
            }
        }
        let ch = line[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn redact_bearer_tokens(line: &str, count: &mut u32, cats: &mut BTreeSet<String>) -> String {
    let lower = line.to_ascii_lowercase();
    if !lower.contains("bearer ") {
        return line.to_string();
    }
    let bytes = line.as_bytes();
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    while i < bytes.len() {
        if i + 7 <= bytes.len()
            && is_boundary_before(bytes, i)
            && line[i..i + 7].eq_ignore_ascii_case("bearer ")
        {
            let tok_start = i + 7;
            let mut tok_end = tok_start;
            while tok_end < bytes.len()
                && !bytes[tok_end].is_ascii_whitespace()
                && !matches!(bytes[tok_end], b'"' | b'\'' | b',' | b';' | b')' | b'}')
            {
                tok_end += 1;
            }
            let tok = &line[tok_start..tok_end];
            if tok.len() >= 16 && !is_placeholder_value(tok) {
                out.push_str(&line[i..tok_start]);
                out.push_str("[REDACTED:BEARER_TOKEN]");
                *count += 1;
                cats.insert("BEARER_TOKEN".to_string());
                i = tok_end;
                continue;
            }
        }
        let ch = line[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn is_sensitive_env_key(key: &str) -> bool {
    let up = key.trim().to_ascii_uppercase();
    if up.len() < 4
        || !up
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
    {
        return false;
    }
    const SUFFIXES: &[&str] = &[
        "_API_KEY",
        "_SECRET_KEY",
        "_SECRET",
        "_ACCESS_KEY",
        "_PRIVATE_KEY",
        "_AUTH_TOKEN",
        "_ACCESS_TOKEN",
        "_REFRESH_TOKEN",
        "_TOKEN",
        "_PASSWORD",
        "_PASSWD",
        "_WEBHOOK_SECRET",
        "_SIGNING_SECRET",
        "API_KEY",
        "SECRET_KEY",
        "DATABASE_URL",
        "PRIVATE_KEY",
        "AWS_SECRET_ACCESS_KEY",
    ];
    SUFFIXES.iter().any(|s| up == *s || up.ends_with(s))
}

fn redact_env_assignments(line: &str, count: &mut u32, cats: &mut BTreeSet<String>) -> String {
    let trimmed = line.trim_start();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return line.to_string();
    }
    let leading_ws = line.len() - trimmed.len();
    let (prefix_export, body) = if let Some(rest) = trimmed.strip_prefix("export ") {
        ("export ", rest)
    } else {
        ("", trimmed)
    };
    let Some(eq_idx) = body.find('=') else {
        return line.to_string();
    };
    let key = &body[..eq_idx];
    if !is_sensitive_env_key(key) {
        return line.to_string();
    }
    let raw_val = body[eq_idx + 1..].trim();
    if raw_val.is_empty() {
        return line.to_string();
    }
    let (quote, unquoted) = if (raw_val.starts_with('"') && raw_val.ends_with('"') && raw_val.len() >= 2)
        || (raw_val.starts_with('\'') && raw_val.ends_with('\'') && raw_val.len() >= 2)
    {
        (Some(&raw_val[..1]), &raw_val[1..raw_val.len() - 1])
    } else {
        (None, raw_val.split_whitespace().next().unwrap_or(""))
    };

    if unquoted.len() < 8 || is_placeholder_value(unquoted) {
        return line.to_string();
    }
    // Skip obvious Rust/JS code expressions like `foo_token = bar.baz()`
    if unquoted.contains('(') || unquoted.contains(')') {
        return line.to_string();
    }

    *count += 1;
    cats.insert("ENV_SECRET".to_string());
    let redacted_val = match quote {
        Some(q) => format!("{q}[REDACTED:ENV_SECRET]{q}"),
        None => "[REDACTED:ENV_SECRET]".to_string(),
    };
    format!(
        "{}{prefix_export}{key}={redacted_val}",
        &line[..leading_ws]
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_provider_keys_jwts_urls_pem_and_env_without_touching_code() {
        let sample = concat!(
            "ANTHROPIC_API_KEY=sk-ant-api03-1234567890abcdefghijklmnop\n",
            "AWS_KEY=AKIAIOSFODNN7EXAMPLE\n",
            "GH=ghp_1234567890abcdefghijklmnopqrstuvwx\n",
            "DATABASE_URL=postgres://admin:SuperSecretPass99@db.prod.internal:5432/app\n",
            "Authorization: Bearer tok_super_secret_bearer_token_987654321\n",
            "JWT=eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.SflKxwRJSMeKKF2QT4fwpMeJf36POk6yJV_adQssw5c\n",
            "-----BEGIN OPENSSH PRIVATE KEY-----\n",
            "b3BlbnNzaC1rZXktdjEAAAAABG5vbmU=\n",
            "-----END OPENSSH PRIVATE KEY-----\n",
            "STRIPE_WEBHOOK_SECRET=my_live_secret_value_8821\n",
            "fn normal_code(path: &str) -> bool { path.starts_with(\"/Users/dev\") }\n"
        );
        let rep = redact_secrets(sample);
        assert!(rep.count >= 8, "expected >= 8 redactions, got {}", rep.count);
        assert!(!rep.text.contains("1234567890abcdefghijklmnop"));
        assert!(!rep.text.contains("AKIAIOSFODNN7EXAMPLE"));
        assert!(!rep.text.contains("ghp_1234567890"));
        assert!(!rep.text.contains("SuperSecretPass99"));
        assert!(!rep.text.contains("tok_super_secret_bearer_token"));
        assert!(!rep.text.contains("SflKxwRJSMeKKF2QT4fwpMeJf36POk6yJV"));
        assert!(!rep.text.contains("b3BlbnNzaC1rZXktdjE"));
        assert!(!rep.text.contains("my_live_secret_value_8821"));
        assert!(rep.text.contains("[REDACTED:ANTHROPIC_KEY]"));
        assert!(rep.text.contains("[REDACTED:AWS_KEY]"));
        assert!(rep.text.contains("[REDACTED:GITHUB_TOKEN]"));
        assert!(rep.text.contains("postgres://admin:[REDACTED:URL_SECRET]@db.prod.internal:5432/app"));
        assert!(rep.text.contains("Bearer [REDACTED:BEARER_TOKEN]"));
        assert!(rep.text.contains("[REDACTED:JWT]"));
        assert!(rep.text.contains("[REDACTED:PRIVATE_KEY]"));
        assert!(rep.text.contains("STRIPE_WEBHOOK_SECRET=[REDACTED:ENV_SECRET]"));
        assert!(rep.text.contains("fn normal_code(path: &str) -> bool { path.starts_with(\"/Users/dev\") }"));
    }

    #[test]
    fn skips_placeholders_and_normal_config() {
        let sample = "API_KEY=your_api_key_here\nSECRET_KEY=$MY_SECRET\nPORT=8080\n";
        let rep = redact_secrets(sample);
        assert_eq!(rep.count, 0);
        assert_eq!(rep.text, sample);
    }

    #[test]
    fn redacts_vault_secrets_exact_base64_and_url_encoded() {
        let raw = "ghost+secret/42=!";
        let b64 = base64_encode(raw.as_bytes());
        let b64_nl = base64_encode(format!("{raw}\n").as_bytes());
        let url_upper = percent_encode(raw, false, true);
        let url_lower = percent_encode(raw, false, false);
        assert_eq!(b64, "Z2hvc3Qrc2VjcmV0LzQyPSE=");
        assert_eq!(url_upper, "ghost%2Bsecret%2F42%3D%21");
        assert_eq!(url_lower, "ghost%2bsecret%2f42%3d%21");

        let secrets = [
            ("stripe-prod".to_string(), raw.to_string()),
            ("too_short".to_string(), "12345".to_string()),
        ];

        let input = format!(
            "exact={raw}\nb64={b64}\nb64_nl={b64_nl}\nurl_u={url_upper}\nurl_l={url_lower}\nshort=12345\naws=AKIAIOSFODNN7EXAMPLE\n"
        );
        let rep = redact_secrets_with_vault(&input, &secrets);

        assert!(!rep.text.contains(raw));
        assert!(!rep.text.contains(&b64));
        assert!(!rep.text.contains(&b64_nl));
        assert!(!rep.text.contains(&url_upper));
        assert!(!rep.text.contains(&url_lower));
        assert!(!rep.text.contains("AKIAIOSFODNN7EXAMPLE"));
        // Short (< 6 chars) vault values are ignored to prevent false positives.
        assert!(rep.text.contains("short=12345"));
        assert_eq!(
            rep.text.matches("[REDACTED:AIRLOCK_VAULT_STRIPE_PROD]").count(),
            5
        );
        assert!(rep.text.contains("aws=[REDACTED:AWS_KEY]"));
        assert_eq!(rep.count, 6);
        assert_eq!(rep.categories, ["AIRLOCK_VAULT", "AWS_KEY"]);
    }

    #[test]
    fn vault_redaction_handles_overlapping_values_and_env_lines_cleanly() {
        let secrets = [
            ("short_tok".to_string(), "my_vault_tok".to_string()),
            ("long_tok".to_string(), "my_vault_tok_extended".to_string()),
        ];
        let input = "MY_API_KEY=my_vault_tok_extended\nother=my_vault_tok\n";
        let rep = redact_secrets_with_vault(input, &secrets);
        assert_eq!(
            rep.text,
            "MY_API_KEY=[REDACTED:AIRLOCK_VAULT_LONG_TOK]\nother=[REDACTED:AIRLOCK_VAULT_SHORT_TOK]\n"
        );
        assert_eq!(rep.count, 2);
        assert_eq!(rep.categories, ["AIRLOCK_VAULT"]);
    }
}
