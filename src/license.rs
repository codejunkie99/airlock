//! Licence gate for the commands an AI agent drives.
//!
//! After every successful activation or validation the macOS app writes the
//! Ed25519-signed grace token to `license.token` beside the global policy. Release
//! builds on macOS refuse to start `mcp`, `proxy`, `run` and `batch` until that file
//! verifies against the public key pinned below. Every other command, and every debug
//! build, runs as before.
//!
//! Nothing here can be switched off from the environment, because an agent controls
//! its own environment. `AIRLOCK_LICENSE_TOKEN_FILE` only selects which file is read,
//! and that file still has to verify.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use ed25519_compact::{PublicKey, Signature};
use serde::Deserialize;

use crate::Commands;

/// Raw Ed25519 public key for grace tokens, base64. The same key as
/// `licensing/license-token-public.b64` and `tokenPublicKey` in LicenseStore.swift.
pub const TOKEN_PUBLIC_KEY_B64: &str = "8ByZUC/I6bOW1tHdV1wdB/c5RGrKHGn2xt4Spf+39g0=";

/// Exit status when the engine refuses to start. It differs from 1 so a caller can tell
/// "not activated" from a command that ran and failed.
pub const REFUSED_EXIT_CODE: i32 = 78;

/// Only release builds on macOS enforce the licence. Those are the builds that ship,
/// and macOS is where the app writes the token file.
pub const ENFORCED: bool = cfg!(all(not(debug_assertions), target_os = "macos"));

const TOKEN_FILE: &str = "license.token";
/// A valid token file is a few hundred bytes. Anything larger is not one of ours.
const MAX_TOKEN_FILE_BYTES: u64 = 16 * 1024;

const NOT_ACTIVATED_MESSAGE: &str =
    "tokenmaxx is not activated on this Mac. Open tokenmaxx and enter your license key.";
const EXPIRED_MESSAGE: &str =
    "tokenmaxx's license on this Mac needs renewing. Open tokenmaxx while online; it renews the license automatically.";

/// What the token file says about this Mac's licence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LicenseStatus {
    /// The token verifies and its valid-until is still ahead.
    Granted,
    /// There is no token file: this Mac never activated, or the app cleared the key.
    Missing,
    /// The token verifies but its valid-until has passed, because the app has not
    /// re-validated for seven days. Opening the app renews it.
    Expired,
    /// A file exists but is unreadable, malformed, or fails verification.
    Invalid,
}

/// The one-line reason `command` may not run, or `None` when it may.
pub fn refusal(command: &Commands) -> Option<&'static str> {
    refusal_when(ENFORCED, command, status(&token_file_path(), now_unix()))
}

/// The shape of `license.token`. The Keychain keeps the license key; the engine only
/// ever sees the signed token and the device id it was issued for.
#[derive(Deserialize)]
struct TokenFile {
    token: String,
    signature: String,
    device_id: String,
}

fn is_agent_facing(command: &Commands) -> bool {
    matches!(
        command,
        Commands::Mcp { .. }
            | Commands::Proxy { .. }
            | Commands::Run { .. }
            | Commands::Batch { .. }
    )
}

fn refusal_when(enforced: bool, command: &Commands, status: LicenseStatus) -> Option<&'static str> {
    if !enforced || !is_agent_facing(command) {
        return None;
    }
    match status {
        LicenseStatus::Granted => None,
        LicenseStatus::Expired => Some(EXPIRED_MESSAGE),
        LicenseStatus::Missing | LicenseStatus::Invalid => Some(NOT_ACTIVATED_MESSAGE),
    }
}

/// Where the app leaves the token. `AIRLOCK_LICENSE_TOKEN_FILE` redirects it for tests
/// and build scripts; it cannot make the engine accept an unverified file.
fn token_file_path() -> PathBuf {
    if let Ok(path) = std::env::var("AIRLOCK_LICENSE_TOKEN_FILE") {
        let trimmed = path.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    crate::metrics::app_support_dir().join(TOKEN_FILE)
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|since| since.as_secs())
        .unwrap_or(0)
}

/// Reads and verifies the token file at `path` against the pinned key.
fn status(path: &Path, now: u64) -> LicenseStatus {
    read_status(TOKEN_PUBLIC_KEY_B64, path, now)
}

/// `public_key_b64` is the pinned key in production. Tests pass their own, because
/// nobody has the private half of the real one outside the license server.
fn read_status(public_key_b64: &str, path: &Path, now: u64) -> LicenseStatus {
    let size = match fs::metadata(path) {
        Ok(meta) => meta.len(),
        Err(err) if err.kind() == ErrorKind::NotFound => return LicenseStatus::Missing,
        Err(_) => return LicenseStatus::Invalid,
    };
    if size > MAX_TOKEN_FILE_BYTES {
        return LicenseStatus::Invalid;
    }
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        // Removed between the two calls: the same answer as an absent file.
        Err(err) if err.kind() == ErrorKind::NotFound => return LicenseStatus::Missing,
        Err(_) => return LicenseStatus::Invalid,
    };
    let Ok(file) = serde_json::from_slice::<TokenFile>(&bytes) else {
        return LicenseStatus::Invalid;
    };
    let Some(public_key) = decode_base64(public_key_b64) else {
        return LicenseStatus::Invalid;
    };
    let Ok(public_key) = <[u8; 32]>::try_from(public_key.as_slice()) else {
        return LicenseStatus::Invalid;
    };
    verify(&public_key, &file.token, &file.signature, &file.device_id, now)
}

/// Checks a token the way the server signs it: five lines, `v1`, the device id,
/// sha256(key), valid-until and `granted`.
fn verify(public_key: &[u8; 32], token: &str, signature_b64: &str, device_id: &str, now: u64) -> LicenseStatus {
    let verified = || -> Option<u64> {
        let public_key = PublicKey::from_slice(public_key).ok()?;
        let signature = Signature::from_slice(&decode_base64(signature_b64)?).ok()?;
        public_key.verify(token, &signature).ok()?;
        let (signed_device, valid_until) = parse_token(token)?;
        // The device id beside the token must be the one the server signed.
        if signed_device.is_empty() || signed_device != device_id {
            return None;
        }
        Some(valid_until)
    }();
    match verified {
        Some(valid_until) if valid_until > now => LicenseStatus::Granted,
        Some(_) => LicenseStatus::Expired,
        None => LicenseStatus::Invalid,
    }
}

/// Returns the device id line and the valid-until of a well-formed token.
fn parse_token(token: &str) -> Option<(&str, u64)> {
    let mut lines = token.split('\n');
    let version = lines.next()?;
    let device = lines.next()?;
    let key_hash = lines.next()?;
    let valid_until = lines.next()?;
    let decision = lines.next()?;
    if lines.next().is_some() || version != "v1" || decision != "granted" {
        return None;
    }
    let is_lower_hex = |byte: u8| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte);
    if key_hash.len() != 64 || !key_hash.bytes().all(is_lower_hex) {
        return None;
    }
    if valid_until.is_empty() || !valid_until.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    Some((device, valid_until.parse().ok()?))
}

/// Strict standard base64, the alphabet Node and CryptoKit use, with padding required.
fn decode_base64(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    if bytes.is_empty() || !bytes.len().is_multiple_of(4) {
        return None;
    }
    let quads = bytes.len() / 4;
    let mut out = Vec::with_capacity(quads * 3);
    for (index, quad) in bytes.chunks(4).enumerate() {
        let padding = quad.iter().rev().take_while(|byte| **byte == b'=').count();
        // Padding only closes the input, and only one or two characters of it.
        if padding > 2 || (padding != 0 && index != quads - 1) {
            return None;
        }
        let mut buffer = 0u32;
        for (position, byte) in quad.iter().enumerate() {
            let value = if position >= 4 - padding {
                0
            } else {
                decode_base64_byte(*byte)? as u32
            };
            buffer = (buffer << 6) | value;
        }
        out.extend_from_slice(&buffer.to_be_bytes()[1..4 - padding]);
    }
    Some(out)
}

fn decode_base64_byte(byte: u8) -> Option<u8> {
    match byte {
        b'A'..=b'Z' => Some(byte - b'A'),
        b'a'..=b'z' => Some(byte - b'a' + 26),
        b'0'..=b'9' => Some(byte - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Cli;
    use clap::Parser;
    use ed25519_compact::{KeyPair, Seed};

    /// Throwaway keys for these tests only. The real public key is pinned above.
    const TEST_SEED: [u8; 32] = *b"tokenmaxx-license-test-seed-0000";
    const OTHER_SEED: [u8; 32] = *b"tokenmaxx-license-test-seed-1111";

    const NOW: u64 = 1_800_000_000;

    fn key_pair(seed: &[u8; 32]) -> KeyPair {
        KeyPair::from_seed(Seed::new(*seed))
    }

    fn public_key(seed: &[u8; 32]) -> [u8; 32] {
        let pair = key_pair(seed);
        <[u8; 32]>::try_from(&pair.pk[..]).unwrap()
    }

    fn sign(seed: &[u8; 32], message: &str) -> String {
        encode_base64(&key_pair(seed).sk.sign(message.as_bytes(), None)[..])
    }

    /// An independent encoder, so the decoder is not checked against itself.
    fn encode_base64(bytes: &[u8]) -> String {
        const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let at = |index: u32| ALPHABET[(index & 63) as usize] as char;
        let mut out = String::new();
        for chunk in bytes.chunks(3) {
            let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
            let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
            out.push(at(n >> 18));
            out.push(at(n >> 12));
            out.push(if chunk.len() > 1 { at(n >> 6) } else { '=' });
            out.push(if chunk.len() > 2 { at(n) } else { '=' });
        }
        out
    }

    fn token(device: &str, valid_until: u64) -> String {
        format!("v1\n{device}\n{}\n{valid_until}\ngranted", "0".repeat(64))
    }

    /// A token file as the app writes it, signed with the test key.
    fn signed_file(device_in_file: &str, token_device: &str, valid_until: u64) -> String {
        let token = token(token_device, valid_until);
        let signature = sign(&TEST_SEED, &token);
        serde_json::json!({ "token": token, "signature": signature, "device_id": device_in_file }).to_string()
    }

    fn command(argv: &[&str]) -> Commands {
        Cli::try_parse_from(argv.iter().copied()).unwrap().command.unwrap()
    }

    #[test]
    fn public_key_is_the_one_published_in_the_repository() {
        assert_eq!(TOKEN_PUBLIC_KEY_B64, include_str!("../licensing/license-token-public.b64").trim());
        let public_key = decode_base64(TOKEN_PUBLIC_KEY_B64).unwrap();
        let public_key = <[u8; 32]>::try_from(public_key.as_slice()).unwrap();
        assert!(PublicKey::from_slice(&public_key).unwrap().validate().is_ok());
    }

    #[test]
    fn base64_decoder_accepts_standard_vectors_and_rejects_everything_else() {
        assert_eq!(decode_base64(""), None);
        assert_eq!(decode_base64("AA==").as_deref(), Some(&[0][..]));
        assert_eq!(decode_base64("AAA=").as_deref(), Some(&[0, 0][..]));
        assert_eq!(decode_base64("AAAA").as_deref(), Some(&[0, 0, 0][..]));
        assert_eq!(decode_base64("aGVsbG8=").as_deref(), Some(b"hello".as_slice()));
        assert_eq!(decode_base64("Zm9vYmFy").as_deref(), Some(b"foobar".as_slice()));
        assert_eq!(decode_base64("+/8=").as_deref(), Some(&[0xfb, 0xff][..]));
        for bad in ["A", "AAAAA", "A===", "====", "AA=A", "=AAA", "AA==AAAA", "AA =", "AA\n", "AA-_"] {
            assert_eq!(decode_base64(bad), None, "accepted {bad:?}");
        }
    }

    #[test]
    fn a_signed_token_is_granted_until_it_expires() {
        let key = public_key(&TEST_SEED);
        let token = token("dev-a", NOW + 60);
        let signature = sign(&TEST_SEED, &token);
        assert_eq!(verify(&key, &token, &signature, "dev-a", NOW), LicenseStatus::Granted);
        // The server's own boundary: the token is valid while valid-until is still ahead.
        assert_eq!(verify(&key, &token, &signature, "dev-a", NOW + 60), LicenseStatus::Expired);
        assert_eq!(verify(&key, &token, &signature, "dev-a", NOW + 600), LicenseStatus::Expired);
    }

    #[test]
    fn an_edited_forged_or_moved_token_is_refused() {
        let key = public_key(&TEST_SEED);
        let token = token("dev-a", NOW + 60);
        let signature = sign(&TEST_SEED, &token);
        // Editing the expiry or any other signed line.
        let far_future = token.replace(&format!("{}", NOW + 60), &format!("{}", NOW + 604_800));
        assert_eq!(verify(&key, &far_future, &signature, "dev-a", NOW), LicenseStatus::Invalid);
        assert_eq!(verify(&key, &token.replace("dev-a", "dev-b"), &signature, "dev-b", NOW), LicenseStatus::Invalid);
        assert_eq!(verify(&key, &token.replace("granted", "denied"), &signature, "dev-a", NOW), LicenseStatus::Invalid);
        // A valid token filed under another device id.
        assert_eq!(verify(&key, &token, &signature, "dev-b", NOW), LicenseStatus::Invalid);
        assert_eq!(verify(&key, &token, &signature, "", NOW), LicenseStatus::Invalid);
        // Signed by another key, or not a signature at all.
        assert_eq!(verify(&public_key(&OTHER_SEED), &token, &signature, "dev-a", NOW), LicenseStatus::Invalid);
        assert_eq!(verify(&key, &token, &encode_base64(&[0; 64]), "dev-a", NOW), LicenseStatus::Invalid);
        assert_eq!(verify(&key, &token, "not base64", "dev-a", NOW), LicenseStatus::Invalid);
        assert_eq!(verify(&key, &token, "", "dev-a", NOW), LicenseStatus::Invalid);
    }

    #[test]
    fn token_lines_must_match_what_the_server_signs() {
        let key = public_key(&TEST_SEED);
        let hash = "0".repeat(64);
        let good = format!("v1\ndev-a\n{hash}\n{}\ngranted", NOW + 60);
        assert_eq!(verify(&key, &good, &sign(&TEST_SEED, &good), "dev-a", NOW), LicenseStatus::Granted);
        // Each of these is signed correctly, so only the shape can make it fail.
        let malformed = [
            format!("v2\ndev-a\n{hash}\n{}\ngranted", NOW + 60),
            format!("v1\ndev-a\n{hash}\n{}\ngranted\n", NOW + 60),
            format!("v1\ndev-a\n{hash}\n{}", NOW + 60),
            format!("v1\ndev-a\n{hash}\n{}\ngranted\nextra", NOW + 60),
            format!("v1\ndev-a\n{}\n{}\ngranted", "F".repeat(64), NOW + 60),
            format!("v1\ndev-a\n{}\n{}\ngranted", "0".repeat(63), NOW + 60),
            format!("v1\ndev-a\n{hash}\n+{}\ngranted", NOW + 60),
            format!("v1\ndev-a\n{hash}\n{} \ngranted", NOW + 60),
            format!("v1\ndev-a\n{hash}\n\ngranted"),
            format!("v1\n\n{hash}\n{}\ngranted", NOW + 60),
        ];
        for bad in malformed {
            let signature = sign(&TEST_SEED, &bad);
            assert_eq!(verify(&key, &bad, &signature, "dev-a", NOW), LicenseStatus::Invalid, "accepted {bad:?}");
        }
    }

    #[test]
    fn missing_junk_and_oversized_files_do_not_pass() {
        let dir = std::env::temp_dir().join(format!("airlock-license-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join(TOKEN_FILE);
        assert_eq!(status(&path, NOW), LicenseStatus::Missing);
        for junk in ["", "not json", "{}", "{\"token\":\"v1\"}", "[]"] {
            fs::write(&path, junk).unwrap();
            assert_eq!(status(&path, NOW), LicenseStatus::Invalid, "accepted {junk:?}");
        }
        fs::write(&path, vec![b' '; MAX_TOKEN_FILE_BYTES as usize + 1]).unwrap();
        assert_eq!(status(&path, NOW), LicenseStatus::Invalid);
        assert_eq!(status(&dir, NOW), LicenseStatus::Invalid);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_pinned_key_refuses_a_token_signed_by_any_other_key() {
        let dir = std::env::temp_dir().join(format!("airlock-license-test-pinned-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        // Well-formed, correctly signed, unexpired. Only the signing key is wrong.
        fs::write(dir.join(TOKEN_FILE), signed_file("dev-a", "dev-a", u64::MAX)).unwrap();
        assert_eq!(status(&dir.join(TOKEN_FILE), 0), LicenseStatus::Invalid);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_agent_facing_commands_wait_for_a_licence() {
        let gated: &[&[&str]] = &[
            &["airlock", "mcp"],
            &["airlock", "mcp", "--root", "/tmp/r"],
            &["airlock", "proxy", "--name", "postgres", "--", "npx", "server"],
            &["airlock", "run", "ls"],
            &["airlock", "batch", "ls", "pwd"],
            &["airlock", "batch", "--stdin"],
        ];
        // The app calls these while activating and recovering, so they must always run.
        let open: &[&[&str]] = &[
            &["airlock", "status"],
            &["airlock", "status", "--json"],
            &["airlock", "doctor", "--json"],
            &["airlock", "policy", "get"],
            &["airlock", "policy", "init-repo", "--cwd", "/tmp/r"],
            &["airlock", "pricing", "sync", "--json"],
            &["airlock", "checkpoint", "list", "--json"],
            &["airlock", "checkpoint", "rewind", "cp_1", "--json"],
            &["airlock", "vault", "list", "--json"],
            &["airlock", "install", "--dry-run"],
            &["airlock", "uninstall", "--dry-run"],
            &["airlock", "agent", "list", "--json"],
            &["airlock", "agent", "enable", "claude-code"],
            &["airlock", "agent", "disable", "claude-code"],
            &["airlock", "mcp-servers", "list", "--json"],
            &["airlock", "usage-scan"],
            &["airlock", "stats", "--json"],
            &["airlock", "audit", "--json"],
            &["airlock", "redact", "--stdin", "--json"],
            &["airlock", "test-approval", "ls"],
            &["airlock", "hook", "claude-code"],
            &["airlock", "licenses"],
        ];
        let dir = std::env::temp_dir().join(format!("airlock-license-test-cli-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join(TOKEN_FILE);
        // What the engine concludes from the token file, read with a key the test can sign for.
        let key = encode_base64(&public_key(&TEST_SEED));
        let refusal_at = |command: &Commands| refusal_when(true, command, read_status(&key, &path, NOW));
        for argv in gated {
            let command = command(argv);
            assert!(is_agent_facing(&command), "{argv:?} must wait for a licence");
            assert_eq!(refusal_at(&command), Some(NOT_ACTIVATED_MESSAGE));
            // Debug builds and other platforms never gate anything.
            assert_eq!(refusal_when(false, &command, LicenseStatus::Missing), None);
        }
        for argv in open {
            let command = command(argv);
            assert!(!is_agent_facing(&command), "{argv:?} must stay available");
            assert_eq!(refusal_when(true, &command, LicenseStatus::Missing), None);
        }
        // An expired token, a valid one, and one filed under the wrong device id.
        let mcp = command(&["airlock", "mcp"]);
        fs::write(&path, signed_file("dev-a", "dev-a", NOW)).unwrap();
        assert_eq!(refusal_at(&mcp), Some(EXPIRED_MESSAGE));
        fs::write(&path, signed_file("dev-a", "dev-a", NOW + 1)).unwrap();
        assert_eq!(refusal_at(&mcp), None);
        fs::write(&path, signed_file("dev-b", "dev-a", NOW + 1)).unwrap();
        assert_eq!(refusal_at(&mcp), Some(NOT_ACTIVATED_MESSAGE));
        fs::remove_dir_all(&dir).unwrap();
    }
}
