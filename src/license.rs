//! Licence gate for the commands an AI agent drives.
//!
//! After every successful activation or validation the macOS app writes two signed
//! statements to `license.token` in the user's Application Support directory: the
//! grace token, and a binding of that grant to one Mac's hardware id. Release builds
//! on macOS refuse to start `mcp`, `proxy`, `run` and `batch` until both verify against
//! the public key pinned below and the binding names the Mac the engine runs on. Every
//! other command, and every debug build, runs as before.
//!
//! Nothing here can be switched off from the environment, because an agent controls
//! its own environment. `AIRLOCK_LICENSE_TOKEN_FILE` only selects which file is read,
//! and that file still has to verify on this Mac.

use std::fs;
use std::io::{ErrorKind, Read};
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
/// A valid token file is about a kilobyte. Anything larger is not one of ours.
const MAX_TOKEN_FILE_BYTES: u64 = 16 * 1024;
/// Prefix of the hardware id, shared with `HardwareId` in LicenseStore.swift.
#[cfg(any(test, target_os = "macos"))]
const HARDWARE_PREFIX: &str = "tokenmaxx-device-v1:";

/// `O_NONBLOCK` where it matters. Without it, opening a named pipe passed as the token
/// file would wait for a writer that never comes.
#[cfg(all(unix, target_os = "macos"))]
const OPEN_NONBLOCK: i32 = 0x0000_0004;
#[cfg(all(unix, not(target_os = "macos")))]
const OPEN_NONBLOCK: i32 = 0;

const NOT_ACTIVATED_MESSAGE: &str =
    "tokenmaxx is not activated on this Mac. Open tokenmaxx and enter your license key.";
const EXPIRED_MESSAGE: &str =
    "tokenmaxx's license on this Mac needs renewing. Open tokenmaxx while online; it renews the license automatically.";

/// What the token file says about this Mac's licence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LicenseStatus {
    /// Both signatures verify, the binding names this Mac, and valid-until is still ahead.
    Granted,
    /// There is no token file: this Mac never activated, or the app cleared the key.
    Missing,
    /// Everything verifies but valid-until has passed, because the app has not
    /// re-validated for seven days. Opening the app renews it.
    Expired,
    /// A file exists but is unreadable, malformed, not activated on this Mac, or fails verification.
    Invalid,
}

/// The one-line reason `command` may not run, or `None` when it may.
pub fn refusal(command: &Commands) -> Option<&'static str> {
    // Commands that never wait for a licence must not touch the file at all.
    if !ENFORCED || !is_agent_facing(command) {
        return None;
    }
    let path = token_file_path();
    let local = local_hardware_id();
    refusal_when(ENFORCED, command, read_status(TOKEN_PUBLIC_KEY_B64, &path, now_unix(), local.as_deref()))
}

/// The shape of `license.token`. The Keychain keeps the license key; the engine only
/// ever sees the signed statements and the device id they were issued for.
#[derive(Deserialize)]
struct TokenFile {
    token: String,
    signature: String,
    device_id: String,
    binding: Option<String>,
    binding_signature: Option<String>,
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
/// and build scripts; it cannot make the engine accept a file that does not verify.
fn token_file_path() -> PathBuf {
    if let Ok(path) = std::env::var("AIRLOCK_LICENSE_TOKEN_FILE") {
        let trimmed = path.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    // The licence belongs to the Mac's user, not to the data directory a policy may
    // redirect with `AIRLOCK_HOME`, so it is not looked up through that directory.
    std::env::home_dir()
        .unwrap_or_else(|| PathBuf::from(""))
        .join("Library")
        .join("Application Support")
        .join("Airlock")
        .join(TOKEN_FILE)
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|since| since.as_secs())
        .unwrap_or(0)
}

/// Reads and verifies the token file at `path` against the pinned key and this Mac.
#[cfg(test)]
fn status(path: &Path, now: u64) -> LicenseStatus {
    let local = local_hardware_id();
    read_status(TOKEN_PUBLIC_KEY_B64, path, now, local.as_deref())
}

enum FileContents {
    Missing,
    Unusable,
    Contents(Vec<u8>),
}

/// Reads a regular file of at most `MAX_TOKEN_FILE_BYTES`, without ever waiting on one.
fn read_small_regular_file(path: &Path) -> FileContents {
    let metadata = match fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(err) if err.kind() == ErrorKind::NotFound => return FileContents::Missing,
        Err(_) => return FileContents::Unusable,
    };
    if !metadata.is_file() || metadata.len() > MAX_TOKEN_FILE_BYTES {
        return FileContents::Unusable;
    }
    let opened = {
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            fs::OpenOptions::new().read(true).custom_flags(OPEN_NONBLOCK).open(path)
        }
        #[cfg(not(unix))]
        {
            fs::File::open(path)
        }
    };
    let file = match opened {
        Ok(file) => file,
        // Replaced or removed since the lookup above: the same answer as an absent file.
        Err(err) if err.kind() == ErrorKind::NotFound => return FileContents::Missing,
        Err(_) => return FileContents::Unusable,
    };
    // Checked on the open file, so nothing swapped in after the lookup gets through.
    match file.metadata() {
        Ok(opened_metadata) if opened_metadata.is_file() => {}
        _ => return FileContents::Unusable,
    }
    let mut bytes = Vec::new();
    if file
        .take(MAX_TOKEN_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .is_err()
        || bytes.len() as u64 > MAX_TOKEN_FILE_BYTES
    {
        return FileContents::Unusable;
    }
    FileContents::Contents(bytes)
}

/// `public_key_b64` is the pinned key in production. Tests pass their own, because
/// nobody has the private half of the real one outside the license server.
/// `local_hardware` is this Mac's hardware id, or `None` when it cannot be determined.
fn read_status(public_key_b64: &str, path: &Path, now: u64, local_hardware: Option<&str>) -> LicenseStatus {
    let bytes = match read_small_regular_file(path) {
        FileContents::Missing => return LicenseStatus::Missing,
        FileContents::Unusable => return LicenseStatus::Invalid,
        FileContents::Contents(bytes) => bytes,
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
    verify(&public_key, &file, now, local_hardware)
}

/// Checks the two signed statements the server issues with a grant.
///
/// The grace token is five lines: `v1`, the device id, sha256(key), valid-until, `granted`.
/// Its format cannot change, because older app versions parse it, so the hardware id
/// travels in a second statement: `v1`, the device id, the hardware id, the same
/// valid-until, `hardware`. A file without a valid binding is refused: otherwise
/// deleting two fields would turn any copied file into one accepted on every Mac.
fn verify(public_key: &[u8; 32], file: &TokenFile, now: u64, local_hardware: Option<&str>) -> LicenseStatus {
    let verified = || -> Option<u64> {
        let public_key = PublicKey::from_slice(public_key).ok()?;
        let signature = Signature::from_slice(&decode_base64(&file.signature)?).ok()?;
        public_key.verify(&file.token, &signature).ok()?;
        let (signed_device, valid_until) = parse_token(&file.token)?;
        // The device id beside the token must be the one the server signed.
        if signed_device.is_empty() || signed_device != file.device_id {
            return None;
        }
        let binding = file.binding.as_deref()?;
        let binding_signature = Signature::from_slice(&decode_base64(file.binding_signature.as_deref()?)?).ok()?;
        public_key.verify(binding, &binding_signature).ok()?;
        let (binding_device, binding_hardware, binding_valid_until) = parse_binding(binding)?;
        if binding_device != signed_device || binding_valid_until != valid_until {
            return None;
        }
        // The binding has to name the Mac this engine is running on.
        if binding_hardware != local_hardware? {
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

/// Returns the device id line and the valid-until of a well-formed grace token.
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
    if key_hash.len() != 64 || !key_hash.bytes().all(is_lower_hex) {
        return None;
    }
    let valid_until = parse_valid_until(valid_until)?;
    Some((device, valid_until))
}

/// Returns the device id, hardware id and valid-until of a well-formed binding.
fn parse_binding(binding: &str) -> Option<(&str, &str, u64)> {
    let mut lines = binding.split('\n');
    let version = lines.next()?;
    let device = lines.next()?;
    let hardware = lines.next()?;
    let valid_until = lines.next()?;
    let kind = lines.next()?;
    if lines.next().is_some() || version != "v1" || kind != "hardware" || device.is_empty() {
        return None;
    }
    if hardware.len() != 64 || !hardware.bytes().all(is_lower_hex) {
        return None;
    }
    Some((device, hardware, parse_valid_until(valid_until)?))
}

fn is_lower_hex(byte: u8) -> bool {
    byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)
}

fn parse_valid_until(valid_until: &str) -> Option<u64> {
    if valid_until.is_empty() || !valid_until.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    valid_until.parse().ok()
}

/// The hardware id for a platform UUID: SHA-256 of a fixed prefix and the UUID, so the
/// UUID itself never leaves the Mac. The same construction as `HardwareId` in LicenseStore.swift.
#[cfg(any(test, target_os = "macos"))]
fn hardware_id_for(platform_uuid: &str) -> String {
    use sha2::Digest;

    let digest = sha2::Sha256::digest(format!("{HARDWARE_PREFIX}{platform_uuid}").as_bytes());
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// This Mac's hardware id, or `None` when the platform UUID cannot be read.
#[cfg(target_os = "macos")]
fn local_hardware_id() -> Option<String> {
    Some(hardware_id_for(&platform_uuid()?))
}

#[cfg(not(target_os = "macos"))]
fn local_hardware_id() -> Option<String> {
    None
}

/// The `IOPlatformUUID` of this Mac. It changes only with the logic board.
#[cfg(target_os = "macos")]
fn platform_uuid() -> Option<String> {
    use core_foundation::base::{CFType, TCFType};
    use core_foundation::string::CFString;
    use std::ffi::CString;

    #[link(name = "IOKit", kind = "framework")]
    extern "C" {
        /// Takes ownership of `matching`.
        fn IOServiceGetMatchingService(main_port: u32, matching: *mut std::ffi::c_void) -> u32;
        fn IOServiceMatching(name: *const std::ffi::c_char) -> *mut std::ffi::c_void;
        fn IORegistryEntryCreateCFProperty(
            entry: u32,
            key: *const std::ffi::c_void,
            allocator: *const std::ffi::c_void,
            options: u32,
        ) -> *const std::ffi::c_void;
        fn IOObjectRelease(object: u32) -> i32;
    }

    // `IOServiceMatching` takes the class name as a C string and hands its dictionary to
    // `IOServiceGetMatchingService`, whose first argument is kIOMainPortDefault, a null port.
    let class_name = CString::new("IOPlatformExpertDevice").expect("a class name without NUL bytes");
    let service = unsafe {
        let matching = IOServiceMatching(class_name.as_ptr().cast());
        IOServiceGetMatchingService(0, matching)
    };
    if service == 0 {
        return None;
    }
    let key = CFString::new("IOPlatformUUID");
    let value = unsafe {
        IORegistryEntryCreateCFProperty(service, key.as_CFTypeRef(), std::ptr::null(), 0)
    };
    unsafe { IOObjectRelease(service) };
    if value.is_null() {
        return None;
    }
    let value = unsafe { CFType::wrap_under_create_rule(value) };
    value.downcast::<CFString>().map(|uuid| uuid.to_string()).filter(|uuid| !uuid.is_empty())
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
    #[cfg(unix)]
    use std::process::Command;

    /// Throwaway keys for these tests only. The real public key is pinned above.
    const TEST_SEED: [u8; 32] = *b"tokenmaxx-license-test-seed-0000";
    const OTHER_SEED: [u8; 32] = *b"tokenmaxx-license-test-seed-1111";

    const NOW: u64 = 1_800_000_000;

    /// The hardware id of a made-up Mac: `hardware_id_for` of the UUID in the test below.
    const HW: &str = "2c2618140a94f47856141c56992f7e78913b210a57badf90dd2bb570ab401fff";
    const OTHER_HW: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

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

    /// What the server signs for the same grant: the same device and valid-until, plus the hardware id.
    fn binding(device: &str, hardware: &str, valid_until: u64) -> String {
        format!("v1\n{device}\n{hardware}\n{valid_until}\nhardware")
    }

    fn file(
        token: &str,
        signature: &str,
        device_id: &str,
        binding: Option<(&str, &str)>,
    ) -> TokenFile {
        TokenFile {
            token: token.to_string(),
            signature: signature.to_string(),
            device_id: device_id.to_string(),
            binding: binding.map(|(body, _)| body.to_string()),
            binding_signature: binding.map(|(_, signature)| signature.to_string()),
        }
    }

    /// A grant signed with the test key, bound to `HW`, as the app files it.
    fn granted_file(device_in_file: &str, token_device: &str, valid_until: u64) -> TokenFile {
        let token = token(token_device, valid_until);
        let binding = binding(token_device, HW, valid_until);
        let binding_signature = sign(&TEST_SEED, &binding);
        file(&token, &sign(&TEST_SEED, &token), device_in_file, Some((&binding, &binding_signature)))
    }

    /// A statement and its signature, as the server issues them.
    fn signed_pair(seed: &[u8; 32], body: String) -> (String, String) {
        let signature = sign(seed, &body);
        (body, signature)
    }

    /// A token file as the app writes it, signed with the test key.
    fn signed_file(device_in_file: &str, token_device: &str, valid_until: u64) -> String {
        let token = token(token_device, valid_until);
        let binding = binding(token_device, HW, valid_until);
        let binding_signature = sign(&TEST_SEED, &binding);
        let signature = sign(&TEST_SEED, &token);
        serde_json::json!({
            "token": token,
            "signature": signature,
            "device_id": device_in_file,
            "binding": binding,
            "binding_signature": binding_signature,
        })
        .to_string()
    }

    fn command(argv: &[&str]) -> Commands {
        Cli::try_parse_from(argv.iter().copied()).unwrap().command.unwrap()
    }

    fn test_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("airlock-license-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn public_key_is_the_one_published_in_the_repository() {
        assert_eq!(TOKEN_PUBLIC_KEY_B64, include_str!("../licensing/license-token-public.b64").trim());
        let public_key = decode_base64(TOKEN_PUBLIC_KEY_B64).unwrap();
        let public_key = <[u8; 32]>::try_from(public_key.as_slice()).unwrap();
        assert!(PublicKey::from_slice(&public_key).unwrap().validate().is_ok());
    }

    #[test]
    fn hardware_id_matches_the_app() {
        // LicenseStoreTests.swift checks the same UUID against the same value.
        assert_eq!(
            hardware_id_for("01234567-89AB-CDEF-FEDC-BA98-76543210"),
            "2c2618140a94f47856141c56992f7e78913b210a57badf90dd2bb570ab401fff",
        );
        assert_eq!(HW.len(), 64);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn this_macs_hardware_id_is_read_from_iokit() {
        use std::io::Write;

        let local = local_hardware_id().expect("IOKit did not provide a platform UUID");
        assert_eq!(local.len(), 64);
        assert!(local.bytes().all(is_lower_hex));
        // The same value computed without this module: the UUID as `ioreg` prints it, hashed by `shasum`.
        let registry = Command::new("ioreg").args(["-rd1", "-c", "IOPlatformExpertDevice"]).output().unwrap();
        let registry = String::from_utf8_lossy(&registry.stdout).into_owned();
        let uuid = registry
            .lines()
            .find_map(|line| {
                line.split_once("\"IOPlatformUUID\" = \"").map(|(_, rest)| rest.split('"').next().unwrap_or("").to_string())
            })
            .expect("ioreg reports the platform UUID");
        let mut shasum = Command::new("shasum").args(["-a", "256"]).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).spawn().unwrap();
        shasum.stdin.take().unwrap().write_all(format!("{HARDWARE_PREFIX}{uuid}").as_bytes()).unwrap();
        let sum = String::from_utf8(shasum.wait_with_output().unwrap().stdout).unwrap();
        assert_eq!(local, sum.split_whitespace().next().unwrap());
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
    fn a_signed_grant_is_valid_on_its_mac_until_it_expires() {
        let key = public_key(&TEST_SEED);
        let granted = granted_file("dev-a", "dev-a", NOW + 60);
        assert_eq!(verify(&key, &granted, NOW, Some(HW)), LicenseStatus::Granted);
        // The server's own boundary: the grant is valid while valid-until is still ahead.
        assert_eq!(verify(&key, &granted, NOW + 60, Some(HW)), LicenseStatus::Expired);
        assert_eq!(verify(&key, &granted, NOW + 600, Some(HW)), LicenseStatus::Expired);
    }

    #[test]
    fn an_edited_forged_or_moved_grant_is_refused() {
        let key = public_key(&TEST_SEED);
        let token = token("dev-a", NOW + 60);
        let signature = sign(&TEST_SEED, &token);
        let pair = signed_pair(&TEST_SEED, binding("dev-a", HW, NOW + 60));
        let grant = |token: &str, signature: &str, device_id: &str| {
            file(token, signature, device_id, Some((&pair.0, &pair.1)))
        };
        assert_eq!(verify(&key, &grant(&token, &signature, "dev-a"), NOW, Some(HW)), LicenseStatus::Granted);

        // Editing the expiry or any other signed line of the token.
        let far_future = token.replace(&format!("{}", NOW + 60), &format!("{}", NOW + 604_800));
        assert_eq!(verify(&key, &grant(&far_future, &signature, "dev-a"), NOW, Some(HW)), LicenseStatus::Invalid);
        assert_eq!(verify(&key, &grant(&token.replace("granted", "denied"), &signature, "dev-a"), NOW, Some(HW)), LicenseStatus::Invalid);
        // A valid grant filed under another device id.
        assert_eq!(verify(&key, &grant(&token, &signature, "dev-b"), NOW, Some(HW)), LicenseStatus::Invalid);
        assert_eq!(verify(&key, &grant(&token, &signature, ""), NOW, Some(HW)), LicenseStatus::Invalid);
        // Signed by another key, or not a signature at all.
        assert_eq!(verify(&public_key(&OTHER_SEED), &grant(&token, &signature, "dev-a"), NOW, Some(HW)), LicenseStatus::Invalid);
        assert_eq!(verify(&key, &grant(&token, &encode_base64(&[0; 64]), "dev-a"), NOW, Some(HW)), LicenseStatus::Invalid);
        assert_eq!(verify(&key, &grant(&token, "not base64", "dev-a"), NOW, Some(HW)), LicenseStatus::Invalid);
        assert_eq!(verify(&key, &grant(&token, "", "dev-a"), NOW, Some(HW)), LicenseStatus::Invalid);
    }

    #[test]
    fn a_grant_for_another_mac_is_refused_even_when_its_file_is_copied() {
        let key = public_key(&TEST_SEED);
        // A grant for the same device on another Mac, correctly signed, with the app's file format.
        let token = token("dev-a", NOW + 60);
        let signature = sign(&TEST_SEED, &token);
        let pair = signed_pair(&TEST_SEED, binding("dev-a", OTHER_HW, NOW + 60));
        let copied = file(&token, &signature, "dev-a", Some((&pair.0, &pair.1)));
        // Refused here; valid only on the Mac it names.
        assert_eq!(verify(&key, &copied, NOW, Some(HW)), LicenseStatus::Invalid);
        assert_eq!(verify(&key, &copied, NOW, Some(OTHER_HW)), LicenseStatus::Granted);
        // This Mac's own grant is refused where the hardware id cannot be determined.
        assert_eq!(verify(&key, &granted_file("dev-a", "dev-a", NOW + 60), NOW, None), LicenseStatus::Invalid);
    }

    #[test]
    fn a_file_without_its_binding_is_refused() {
        let key = public_key(&TEST_SEED);
        let token = token("dev-a", NOW + 60);
        let signature = sign(&TEST_SEED, &token);
        // Correctly signed token, but the binding deleted: a copied file must not become
        // acceptable on every Mac by removing two fields.
        assert_eq!(verify(&key, &file(&token, &signature, "dev-a", None), NOW, Some(HW)), LicenseStatus::Invalid);
        // A binding that is not signed, or is signed by another key.
        let unsigned = (binding("dev-a", HW, NOW + 60), String::new());
        assert_eq!(verify(&key, &file(&token, &signature, "dev-a", Some((&unsigned.0, &unsigned.1))), NOW, Some(HW)), LicenseStatus::Invalid);
        let foreign = signed_pair(&OTHER_SEED, binding("dev-a", HW, NOW + 60));
        assert_eq!(verify(&key, &file(&token, &signature, "dev-a", Some((&foreign.0, &foreign.1))), NOW, Some(HW)), LicenseStatus::Invalid);
        // A binding that belongs to another grant: another device, or another expiry.
        let other_device = signed_pair(&TEST_SEED, binding("dev-b", HW, NOW + 60));
        assert_eq!(verify(&key, &file(&token, &signature, "dev-a", Some((&other_device.0, &other_device.1))), NOW, Some(HW)), LicenseStatus::Invalid);
        let later = signed_pair(&TEST_SEED, binding("dev-a", HW, NOW + 61));
        assert_eq!(verify(&key, &file(&token, &signature, "dev-a", Some((&later.0, &later.1))), NOW, Some(HW)), LicenseStatus::Invalid);
        // A binding whose lines are not what the server signs.
        for bad in [
            format!("v2\ndev-a\n{HW}\n{}\nhardware", NOW + 60),
            format!("v1\ndev-a\n{HW}\n{}\ngranted", NOW + 60),
            format!("v1\ndev-a\n{}\n{}\nhardware", "F".repeat(64), NOW + 60),
            format!("v1\ndev-a\n{HW}\n+{}\nhardware", NOW + 60),
            format!("v1\ndev-a\n{HW}\n{}\nhardware\n", NOW + 60),
        ] {
            let pair = signed_pair(&TEST_SEED, bad.clone());
            assert_eq!(verify(&key, &file(&token, &signature, "dev-a", Some((&pair.0, &pair.1))), NOW, Some(HW)), LicenseStatus::Invalid, "accepted {bad:?}");
        }
    }

    #[test]
    fn token_lines_must_match_what_the_server_signs() {
        let key = public_key(&TEST_SEED);
        let hash = "0".repeat(64);
        let pair = signed_pair(&TEST_SEED, binding("dev-a", HW, NOW + 60));
        let with_binding = |token: &str| file(token, &sign(&TEST_SEED, token), "dev-a", Some((&pair.0, &pair.1)));
        let good = format!("v1\ndev-a\n{hash}\n{}\ngranted", NOW + 60);
        assert_eq!(verify(&key, &with_binding(&good), NOW, Some(HW)), LicenseStatus::Granted);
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
            assert_eq!(verify(&key, &with_binding(&bad), NOW, Some(HW)), LicenseStatus::Invalid, "accepted {bad:?}");
        }
    }

    #[test]
    fn missing_junk_oversized_and_special_files_do_not_pass() {
        let dir = test_dir("files");
        let path = dir.join(TOKEN_FILE);
        assert_eq!(status(&path, NOW), LicenseStatus::Missing);
        for junk in ["", "not json", "{}", "{\"token\":\"v1\"}", "[]", "{\"token\":\"v1\",\"signature\":\"AAAA\",\"device_id\":\"dev-a\",\"binding\":null,\"binding_signature\":null}"] {
            fs::write(&path, junk).unwrap();
            assert_eq!(status(&path, NOW), LicenseStatus::Invalid, "accepted {junk:?}");
        }
        fs::write(&path, vec![b' '; MAX_TOKEN_FILE_BYTES as usize + 1]).unwrap();
        assert_eq!(status(&path, NOW), LicenseStatus::Invalid);
        assert_eq!(status(&dir, NOW), LicenseStatus::Invalid);
        // A named pipe in place of the file must be refused, not waited on.
        fs::remove_file(&path).unwrap();
        #[cfg(unix)]
        {
            assert!(Command::new("mkfifo").arg(&path).status().unwrap().success());
            assert_eq!(status(&path, NOW), LicenseStatus::Invalid);
            fs::remove_file(&path).unwrap();
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_pinned_key_refuses_a_grant_signed_by_any_other_key() {
        let dir = test_dir("pinned");
        // Well-formed, correctly signed, unexpired, bound. Only the signing key is wrong.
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
        let dir = test_dir("cli");
        let path = dir.join(TOKEN_FILE);
        // What the engine concludes from the token file, read with a key the test can sign for.
        let key = encode_base64(&public_key(&TEST_SEED));
        let refusal_at = |command: &Commands| refusal_when(true, command, read_status(&key, &path, NOW, Some(HW)));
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
        let mcp = command(&["airlock", "mcp"]);
        fs::write(&path, signed_file("dev-a", "dev-a", NOW)).unwrap();
        assert_eq!(refusal_at(&mcp), Some(EXPIRED_MESSAGE));
        fs::write(&path, signed_file("dev-a", "dev-a", NOW + 1)).unwrap();
        assert_eq!(refusal_at(&mcp), None);
        // A grant filed under the wrong device id, or bound to another Mac.
        fs::write(&path, signed_file("dev-b", "dev-a", NOW + 1)).unwrap();
        assert_eq!(refusal_at(&mcp), Some(NOT_ACTIVATED_MESSAGE));
        fs::write(&path, signed_file("dev-a", "dev-a", NOW + 1).replace(HW, OTHER_HW)).unwrap();
        assert_eq!(refusal_at(&mcp), Some(NOT_ACTIVATED_MESSAGE));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_token_file_is_the_users_regardless_of_the_data_directory() {
        // `AIRLOCK_HOME` moves the policy directory; it must not move the licence.
        let dir = test_dir("home");
        let token = dir.join(TOKEN_FILE);
        fs::write(&token, signed_file("dev-a", "dev-a", NOW + 1)).unwrap();
        let key = encode_base64(&public_key(&TEST_SEED));
        // The safety and environment variables are read by `token_file_path`, not by this check.
        assert_eq!(read_status(&key, &token, NOW, Some(HW)), LicenseStatus::Granted);
        fs::remove_dir_all(&dir).unwrap();
    }
}
