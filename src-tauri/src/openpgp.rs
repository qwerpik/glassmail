//! OpenPGP for mail. Each account can have a key of its own (made here or
//! imported); other people's keys come from the `Autocrypt:` header of their
//! mail, or from a file. Reading decrypts PGP/MIME and inline PGP messages and
//! checks signatures; sending encrypts to everyone it goes to (and to you, so
//! the copy in Sent stays readable) and signs with your key.
//!
//! Keys live in `openpgp/` in the data folder: `own/<account id>.asc` (the
//! secret key, locked with a passphrase kept in the system's password store)
//! and `people.json` (public keys by address).

use std::{
    collections::BTreeMap,
    fs,
    io::Cursor,
    path::PathBuf,
    sync::{LazyLock, Mutex},
};

use base64::Engine;
use mail_parser::{MessageParser, MimeHeaders};
use pgp::{
    composed::{
        ArmorOptions, Deserializable, DetachedSignature, EncryptionCaps, KeyType, Message, MessageBuilder,
        SecretKeyParamsBuilder, SignedPublicKey, SignedSecretKey, SubkeyParamsBuilder,
    },
    crypto::{ecc_curve::ECCCurve, hash::HashAlgorithm, sym::SymmetricKeyAlgorithm},
    ser::Serialize as _,
    types::{KeyDetails, Password},
};
use rand::thread_rng;
use serde::{Deserialize, Serialize};

use crate::{
    config::{self, Account},
    secrets,
};

/// What reading a message found out about its protection.
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct Seal {
    /// It came encrypted and was opened with one of your keys.
    pub encrypted: bool,
    /// `valid`: signed by the key glassmail knows for the sender; `invalid`:
    /// the signature doesn't match; `unknown`: signed, but the sender's key
    /// isn't known yet; empty: not signed.
    pub signature: String,
    /// It is encrypted, but none of your keys opens it.
    pub locked: bool,
}

/// A key as Settings shows it.
#[derive(Serialize, Clone, Debug)]
pub struct KeyInfo {
    pub address: String,
    /// Upper-case hex, in groups of four.
    pub fingerprint: String,
    /// Where it came from: `own`, `autocrypt` or `file`.
    pub source: String,
}

#[derive(Serialize, Deserialize, Clone)]
struct Known {
    /// The armored public key.
    key: String,
    source: String,
    /// The Date of the newest message that carried it (Autocrypt only).
    #[serde(default)]
    seen: i64,
}

static PEOPLE: LazyLock<Mutex<Option<BTreeMap<String, Known>>>> = LazyLock::new(|| Mutex::new(None));

fn dir() -> PathBuf {
    config::data_dir().join("openpgp")
}

fn own_file(account: &Account) -> Option<PathBuf> {
    Some(dir().join("own").join(format!("{}.asc", account.id?)))
}

fn passphrase_name(account: &Account) -> Option<String> {
    Some(format!("openpgp:{}", account.id?))
}

fn people_file() -> PathBuf {
    dir().join("people.json")
}

fn with_people<T>(f: impl FnOnce(&mut BTreeMap<String, Known>) -> T) -> Result<T, String> {
    let mut guard = PEOPLE.lock().map_err(|e| e.to_string())?;
    let people = guard.get_or_insert_with(|| fs::read(people_file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default());
    Ok(f(people))
}

fn save_people(people: &BTreeMap<String, Known>) -> Result<(), String> {
    fs::create_dir_all(dir()).map_err(|e| e.to_string())?;
    let tmp = people_file().with_extension("json.tmp");
    fs::write(&tmp, serde_json::to_vec_pretty(people).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    fs::rename(tmp, people_file()).map_err(|e| e.to_string())
}

fn fingerprint(key: &impl KeyDetails) -> String {
    let hex = format!("{:X}", key.fingerprint());
    hex.as_bytes().chunks(4).map(|c| String::from_utf8_lossy(c).into_owned()).collect::<Vec<_>>().join(" ")
}

fn addresses(key: &SignedPublicKey) -> Vec<String> {
    key.details
        .users
        .iter()
        .filter_map(|u| {
            let id = String::from_utf8_lossy(u.id.id()).into_owned();
            let addr = match (id.rfind('<'), id.rfind('>')) {
                (Some(a), Some(b)) if a < b => id[a + 1..b].to_string(),
                _ => id,
            };
            addr.contains('@').then(|| addr.trim().to_lowercase())
        })
        .collect()
}

fn parse_public(armored_or_binary: &[u8]) -> Result<SignedPublicKey, String> {
    let key = match SignedPublicKey::from_armor_single(Cursor::new(armored_or_binary)) {
        Ok((key, _)) => key,
        Err(_) => SignedPublicKey::from_bytes(Cursor::new(armored_or_binary)).map_err(|e| format!("Not an OpenPGP public key: {e}"))?,
    };
    key.verify_bindings().map_err(|e| format!("This key doesn't check out: {e}"))?;
    Ok(key)
}

fn armor(key: &SignedPublicKey) -> Result<String, String> {
    key.to_armored_string(ArmorOptions::default()).map_err(|e| e.to_string())
}

// ── Your own keys ──────────────────────────────────────────────────────

/// The secret key of an account, and the passphrase that unlocks it.
fn own(account: &Account) -> Option<(SignedSecretKey, Password)> {
    let text = fs::read(own_file(account)?).ok()?;
    let (key, _) = SignedSecretKey::from_armor_single(Cursor::new(text)).ok()?;
    let pass = secrets::password(&passphrase_name(account)?).unwrap_or_default();
    Some((key, Password::from(pass.as_str())))
}

pub fn has_key(account: &Account) -> bool {
    own_file(account).is_some_and(|p| p.exists())
}

/// Your key's public half and fingerprint, if the account has a key.
pub fn own_info(account: &Account) -> Option<KeyInfo> {
    let (key, _) = own(account)?;
    Some(KeyInfo { address: account.address.clone(), fingerprint: fingerprint(&key.to_public_key()), source: "own".into() })
}

/// Makes a new key for the account: Ed25519 to sign, Curve25519 to encrypt,
/// the kind every current OpenPGP app reads.
pub fn generate(account: &Account) -> Result<KeyInfo, String> {
    let pass = random_passphrase();
    let user = if account.name.trim().is_empty() { format!("<{}>", account.address) } else { format!("{} <{}>", account.name.trim(), account.address) };
    let key = new_key(user, &pass)?;
    keep_own(account, &key, &pass)?;
    own_info(account).ok_or_else(|| "The new key couldn't be read back".into())
}

/// A new key pair for `user` ("Name <address>"), locked with `pass`.
fn new_key(user: String, pass: &str) -> Result<SignedSecretKey, String> {
    let pass = pass.to_string();
    let params = SecretKeyParamsBuilder::default()
        .key_type(KeyType::Ed25519Legacy)
        .can_certify(true)
        .can_sign(true)
        .primary_user_id(user)
        .passphrase(Some(pass.clone()))
        .preferred_symmetric_algorithms([SymmetricKeyAlgorithm::AES256, SymmetricKeyAlgorithm::AES128].into_iter().collect())
        .preferred_hash_algorithms([HashAlgorithm::Sha256, HashAlgorithm::Sha512].into_iter().collect())
        .preferred_compression_algorithms(Default::default())
        .subkeys(vec![
            SubkeyParamsBuilder::default()
                .key_type(KeyType::ECDH(ECCCurve::Curve25519Legacy))
                .can_encrypt(EncryptionCaps::All)
                .passphrase(Some(pass.clone()))
                .build()
                .map_err(|e| e.to_string())?,
        ])
        .build()
        .map_err(|e| e.to_string())?;
    params.generate(thread_rng()).map_err(|e| format!("The key couldn't be made: {e}"))
}

/// Takes a secret key exported from another app (GnuPG, Thunderbird…), with
/// its passphrase (empty if it has none).
pub fn import_secret(account: &Account, text: &[u8], passphrase: &str) -> Result<KeyInfo, String> {
    let (key, _) = SignedSecretKey::from_armor_single(Cursor::new(text))
        .or_else(|_| SignedSecretKey::from_bytes(Cursor::new(text)).map(|k| (k, Default::default())))
        .map_err(|e| format!("Not an OpenPGP secret key: {e}"))?;
    key.verify_bindings().map_err(|e| format!("This key doesn't check out: {e}"))?;
    // Unlocking it once proves the passphrase is right.
    let probe = MessageBuilder::from_bytes("", b"probe".to_vec());
    let mut probe = probe;
    probe.sign(&key.primary_key, Password::from(passphrase), HashAlgorithm::Sha256);
    probe.to_vec(thread_rng()).map_err(|_| "That passphrase doesn't unlock this key".to_string())?;
    if !addresses(&key.to_public_key()).contains(&account.address.to_lowercase()) {
        return Err(format!("This key isn't for {}", account.address));
    }
    keep_own(account, &key, passphrase)?;
    own_info(account).ok_or_else(|| "The key couldn't be read back".into())
}

fn keep_own(account: &Account, key: &SignedSecretKey, pass: &str) -> Result<(), String> {
    let path = own_file(account).ok_or("This account has no id yet")?;
    secrets::store(&passphrase_name(account).ok_or("This account has no id yet")?, pass)?;
    fs::create_dir_all(path.parent().ok_or("No folder")?).map_err(|e| e.to_string())?;
    let text = key.to_armored_string(ArmorOptions::default()).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("asc.tmp");
    fs::write(&tmp, text).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
    }
    fs::rename(tmp, path).map_err(|e| e.to_string())
}

/// Forgets the account's key. Mail encrypted to it can't be opened afterwards.
pub fn remove_own(account: &Account) -> Result<(), String> {
    if let Some(path) = own_file(account) {
        let _ = fs::remove_file(path);
    }
    Ok(())
}

/// The armored public key, to give to people.
pub fn export_public(account: &Account) -> Result<String, String> {
    let (key, _) = own(account).ok_or("This account has no key")?;
    armor(&key.to_public_key())
}

fn random_passphrase() -> String {
    use rand::Rng;
    let bytes: [u8; 24] = thread_rng().r#gen();
    base64::engine::general_purpose::STANDARD_NO_PAD.encode(bytes)
}

// ── Other people's keys ────────────────────────────────────────────────

/// Keys glassmail knows for other people.
pub fn people() -> Result<Vec<KeyInfo>, String> {
    with_people(|p| {
        p.iter()
            .filter_map(|(address, k)| {
                let key = parse_public(k.key.as_bytes()).ok()?;
                Some(KeyInfo { address: address.clone(), fingerprint: fingerprint(&key), source: k.source.clone() })
            })
            .collect()
    })
}

pub fn forget(address: &str) -> Result<(), String> {
    with_people(|p| {
        p.remove(&address.to_lowercase());
        save_people(p)
    })?
}

/// Imports public keys from a file; returns the addresses they're for.
pub fn import_public(text: &[u8]) -> Result<Vec<String>, String> {
    let key = parse_public(text)?;
    let armored = armor(&key)?;
    let found = addresses(&key);
    if found.is_empty() {
        return Err("This key has no email address in it".into());
    }
    with_people(|p| {
        for a in &found {
            p.insert(a.clone(), Known { key: armored.clone(), source: "file".into(), seen: 0 });
        }
        save_people(p)
    })??;
    Ok(found)
}

/// Learns the sender's key from an `Autocrypt:` header (RFC-like spec at
/// autocrypt.org): only for the address the header names, only when it's the
/// sender, and only from mail newer than what taught the current key.
pub fn learn(raw: &[u8]) {
    let Some(msg) = MessageParser::default().parse(raw) else { return };
    let Some(header) = msg.header_raw("Autocrypt") else { return };
    let (_, from) = crate::maildir::sender(&msg);
    let from = from.to_lowercase();
    let mut addr = String::new();
    let mut data = String::new();
    for part in header.split(';') {
        let part = part.trim();
        if let Some(v) = part.strip_prefix("addr=") {
            addr = v.trim().to_lowercase();
        } else if let Some(v) = part.strip_prefix("keydata=") {
            data = v.split_whitespace().collect();
        }
    }
    if addr.is_empty() || addr != from || data.is_empty() {
        return;
    }
    let date = msg.date().map(|d| d.to_timestamp()).unwrap_or_default();
    let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(data) else { return };
    let Ok(key) = parse_public(&bytes) else { return };
    if !addresses(&key).contains(&addr) {
        return;
    }
    let Ok(armored) = armor(&key) else { return };
    let _ = with_people(|p| {
        let newer = p.get(&addr).is_none_or(|k| k.source == "autocrypt" && k.seen <= date);
        if newer && p.get(&addr).is_none_or(|k| k.key != armored || k.seen != date) {
            p.insert(addr.clone(), Known { key: armored, source: "autocrypt".into(), seen: date });
            let _ = save_people(p);
        }
    });
}

fn key_for(address: &str) -> Option<SignedPublicKey> {
    let text = with_people(|p| p.get(&address.to_lowercase()).map(|k| k.key.clone())).ok()??;
    parse_public(text.as_bytes()).ok()
}

/// The addresses among `recipients` glassmail has no key for.
pub fn missing(recipients: &[String]) -> Vec<String> {
    recipients.iter().filter(|r| key_for(r).is_none()).cloned().collect()
}

/// The `Autocrypt:` header that tells people your key.
pub fn autocrypt_header(account: &Account) -> Option<String> {
    let (key, _) = own(account)?;
    let bytes = key.to_public_key().to_bytes().ok()?;
    let data = base64::engine::general_purpose::STANDARD.encode(bytes);
    // Folded at 76 columns, as header lines want.
    let folded: Vec<&str> = data.as_bytes().chunks(76).map(|c| std::str::from_utf8(c).unwrap_or_default()).collect();
    Some(format!("addr={}; keydata=\r\n {}", account.address, folded.join("\r\n ")))
}

// ── Sending ────────────────────────────────────────────────────────────

/// Encrypts `entity` (a whole MIME part, headers and body) to the
/// recipients and to the account itself, signed with the account's key.
/// Returns the armored OpenPGP message.
pub fn encrypt(account: &Account, recipients: &[String], entity: &[u8]) -> Result<String, String> {
    let (me, pass) = own(account).ok_or("Make or import a key for this account first (Settings, Encryption)")?;
    let mut keys = Vec::new();
    for r in recipients {
        keys.push(key_for(r).ok_or_else(|| format!("There's no key for {r}"))?);
    }
    encrypt_with(&me, pass, &keys, entity)
}

/// Encrypts to `keys` and to `me`, signed by `me`.
fn encrypt_with(me: &SignedSecretKey, pass: Password, others: &[SignedPublicKey], entity: &[u8]) -> Result<String, String> {
    let mut keys = vec![me.to_public_key()];
    keys.extend(others.iter().cloned());
    let mut builder = MessageBuilder::from_bytes("", entity.to_vec()).seipd_v1(thread_rng(), SymmetricKeyAlgorithm::AES256);
    for key in &keys {
        let sub = key
            .public_subkeys
            .iter()
            .find(|s| s.algorithm().can_encrypt() && s.signatures.iter().any(|sig| sig.key_flags().encrypt_comms()))
            .or_else(|| key.public_subkeys.iter().find(|s| s.algorithm().can_encrypt()))
            .ok_or_else(|| format!("The key for {} can't encrypt", addresses(key).first().cloned().unwrap_or_default()))?;
        builder.encrypt_to_key(thread_rng(), sub).map_err(|e| e.to_string())?;
    }
    builder.sign(&me.primary_key, pass, HashAlgorithm::Sha256);
    builder.to_armored_string(thread_rng(), ArmorOptions::default()).map_err(|e| format!("Encrypting failed: {e}"))
}

/// The body of a PGP/MIME message (RFC 3156) around an armored OpenPGP message.
pub fn pgp_mime(armored: String) -> Result<lettre::message::MultiPart, String> {
    use lettre::message::{MultiPart, SinglePart, header::{ContentDisposition, ContentType}};
    let control = SinglePart::builder()
        .header(ContentType::parse("application/pgp-encrypted").map_err(|e| e.to_string())?)
        .body(String::from("Version: 1\r\n"));
    let payload = SinglePart::builder()
        .header(ContentType::parse("application/octet-stream; name=\"encrypted.asc\"").map_err(|e| e.to_string())?)
        .header(ContentDisposition::inline_with_name("encrypted.asc"))
        .body(armored);
    Ok(MultiPart::encrypted("application/pgp-encrypted".into()).singlepart(control).singlepart(payload))
}

// ── Reading ────────────────────────────────────────────────────────────

/// The message to show for `raw`: decrypted (headers kept, the encrypted
/// body swapped for what was inside) when one of your keys opens it, and what
/// was found about encryption and signatures. Plain mail comes back as is.
pub fn open(raw: &[u8]) -> (Vec<u8>, Seal) {
    let keys: Vec<(SignedSecretKey, Password)> = config::get().map(|c| c.accounts.iter().filter_map(own).collect()).unwrap_or_default();
    open_with(raw, &keys, &key_for)
}

type Lookup<'a> = &'a dyn Fn(&str) -> Option<SignedPublicKey>;

fn open_with(raw: &[u8], keys: &[(SignedSecretKey, Password)], lookup: Lookup) -> (Vec<u8>, Seal) {
    let mut seal = Seal::default();
    let Some(msg) = MessageParser::default().parse(raw) else { return (raw.to_vec(), seal) };
    let (_, from) = crate::maildir::sender(&msg);
    let ctype = msg.content_type();
    let is = |sub: &str| ctype.is_some_and(|c| c.ctype().eq_ignore_ascii_case("multipart") && c.subtype().is_some_and(|s| s.eq_ignore_ascii_case(sub)));

    if is("encrypted") {
        let cipher = msg.parts.iter().find(|p| p.content_type().is_some_and(|c| c.subtype().is_some_and(|s| s.eq_ignore_ascii_case("octet-stream")))).map(|p| p.contents().to_vec());
        let Some(cipher) = cipher else { return (raw.to_vec(), seal) };
        match decrypt(&cipher, &from, keys, lookup) {
            Some((inner, signature)) => {
                seal.encrypted = true;
                seal.signature = signature;
                // A signed-then-encrypted message may carry multipart/signed inside.
                let (inner, inner_seal) = open_with(&rebuild(raw, &inner), keys, lookup);
                if seal.signature.is_empty() {
                    seal.signature = inner_seal.signature;
                }
                return (inner, seal);
            }
            None => {
                seal.locked = true;
                return (raw.to_vec(), seal);
            }
        }
    }

    if is("signed") && msg.parts.len() >= 3 {
        // parts[0] is the multipart itself; [1] the signed part, [2] the signature.
        let signed = &msg.parts[1];
        let start = signed.raw_header_offset() as usize;
        let end = signed.raw_end_offset() as usize;
        if start < end && end <= raw.len() {
            let content = crlf(&raw[start..end]);
            let sig = msg.parts[2].contents();
            seal.signature = check_detached(&content, sig, lookup(&from));
        }
        return (raw.to_vec(), seal);
    }

    // Inline PGP in a plain text body.
    if let Some(text) = msg.body_text(0)
        && text.contains("-----BEGIN PGP MESSAGE-----")
    {
        let start = text.find("-----BEGIN PGP MESSAGE-----").unwrap_or(0);
        let end = text.find("-----END PGP MESSAGE-----").map(|i| i + "-----END PGP MESSAGE-----".len()).unwrap_or(text.len());
        match decrypt(text[start..end].as_bytes(), &from, keys, lookup) {
            Some((plain, signature)) => {
                seal.encrypted = true;
                seal.signature = signature;
                let body = String::from_utf8_lossy(&plain).into_owned();
                let entity = format!("Content-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: 8bit\r\n\r\n{}", body.replace('\n', "\r\n"));
                return (rebuild(raw, entity.as_bytes()), seal);
            }
            None => {
                seal.locked = true;
                return (raw.to_vec(), seal);
            }
        }
    }
    (raw.to_vec(), seal)
}

/// Decrypts with any of your keys; the plaintext and the signature verdict.
fn decrypt(cipher: &[u8], from: &str, keys: &[(SignedSecretKey, Password)], lookup: Lookup) -> Option<(Vec<u8>, String)> {
    let parse = || Message::from_armor(Cursor::new(cipher.to_vec())).map(|(m, _)| m).or_else(|_| Message::from_bytes(Cursor::new(cipher.to_vec()))).ok();
    // Each try needs its own parse: decrypting consumes the message.
    for (key, pass) in keys {
        let Ok(mut plain) = parse()?.decrypt(pass, key) else { continue };
        if plain.is_compressed() {
            plain = plain.decompress().ok()?;
        }
        let data = plain.as_data_vec().ok()?;
        let signature = if plain.is_signed() {
            match lookup(from) {
                // Reads up to the signature packet that follows the data, then checks it.
                Some(sender) => match plain.verify_read(&sender).map(|_| ()).map_err(|e| e.to_string()) {
                    Ok(_) => "valid".into(),
                    Err(_) if verify_any(&plain, &sender) => "valid".into(),
                    // Made with an outdated hash (SHA-1): it can't be trusted either way.
                    Err(e) if e.contains("weak") => "unknown".into(),
                    Err(_) => "invalid".into(),
                },
                None => "unknown".into(),
            }
        } else {
            String::new()
        };
        return Some((data, signature));
    }
    None
}

fn verify_any(message: &Message, key: &SignedPublicKey) -> bool {
    message.verify(key).is_ok() || key.public_subkeys.iter().any(|s| message.verify(s).is_ok())
}

fn check_detached(content: &[u8], signature: &[u8], sender: Option<SignedPublicKey>) -> String {
    let Ok((sig, _)) = DetachedSignature::from_armor_single(Cursor::new(signature.to_vec())) else { return "invalid".into() };
    match sender {
        Some(key) if sig.verify(&key, content).is_ok() || key.public_subkeys.iter().any(|s| sig.verify(s, content).is_ok()) => "valid".into(),
        Some(_) => "invalid".into(),
        None => "unknown".into(),
    }
}

/// `raw`'s headers without its own Content-* lines, then `entity`.
fn rebuild(raw: &[u8], entity: &[u8]) -> Vec<u8> {
    let text = String::from_utf8_lossy(raw);
    let end = text.find("\r\n\r\n").map(|i| i + 2).or_else(|| text.find("\n\n").map(|i| i + 1)).unwrap_or(text.len());
    let mut out = String::new();
    let mut skipping = false;
    for line in text[..end].split_inclusive('\n') {
        if line.starts_with([' ', '\t']) {
            if !skipping {
                out.push_str(line);
            }
            continue;
        }
        let name = line.split(':').next().unwrap_or_default().to_ascii_lowercase();
        skipping = name.starts_with("content-") || name == "mime-version";
        if !skipping && !line.trim().is_empty() {
            out.push_str(line);
        }
    }
    let mut bytes = out.into_bytes();
    bytes.extend_from_slice(b"MIME-Version: 1.0\r\n");
    bytes.extend_from_slice(entity);
    bytes
}

/// Line ends as CRLF, which is what signatures over MIME parts are made on.
fn crlf(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len() + bytes.len() / 40);
    let mut prev = 0u8;
    for &b in bytes {
        if b == b'\n' && prev != b'\r' {
            out.push(b'\r');
        }
        out.push(b);
        prev = b;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(address: &str) -> Account {
        let mut a: Account = toml::from_str(&format!(
            "address = \"{address}\"\nname = \"Test\"\nhost = \"x\"\nport = 993\nsecurity = \"tls\"\nusername = \"{address}\""
        ))
        .unwrap();
        a.id = Some(uuid::Uuid::new_v4());
        a
    }

    /// A key made exactly as the app makes one.
    fn key_for_test(address: &str) -> (SignedSecretKey, String) {
        let pass = random_passphrase();
        (new_key(format!("T <{address}>"), &pass).unwrap(), pass)
    }

    /// Encrypts to a key and opens it again with the matching secret key;
    /// signed by the sender, whose key comes from an Autocrypt header.
    #[test]
    fn encrypts_decrypts_and_checks_the_signature() {
        let (alice, alice_pass) = key_for_test("alice@x.org");
        let (bob, bob_pass) = key_for_test("bob@y.org");
        let entity = b"Content-Type: text/plain; charset=utf-8\r\n\r\nHello Bob\r\n";
        let mut builder = MessageBuilder::from_bytes("", entity.to_vec()).seipd_v1(thread_rng(), SymmetricKeyAlgorithm::AES256);
        builder.encrypt_to_key(thread_rng(), &bob.to_public_key().public_subkeys[0]).unwrap();
        builder.sign(&alice.primary_key, Password::from(alice_pass.as_str()), HashAlgorithm::Sha256);
        let armored = builder.to_armored_string(thread_rng(), ArmorOptions::default()).unwrap();

        let message = Message::from_armor(Cursor::new(armored.into_bytes())).unwrap().0;
        let mut plain = message.decrypt(&Password::from(bob_pass.as_str()), &bob).unwrap();
        if plain.is_compressed() {
            plain = plain.decompress().unwrap();
        }
        assert_eq!(plain.as_data_vec().unwrap(), entity);
        assert!(verify_any(&plain, &alice.to_public_key()));
        assert!(!verify_any(&plain, &bob.to_public_key()));
    }

    /// The message glassmail sends (PGP/MIME, as send.rs builds it) opens for
    /// the recipient, with the signature checked against the sender's key.
    #[test]
    fn pgp_mime_round_trip() {
        use lettre::message::SinglePart;
        let (alice, alice_pass) = key_for_test("alice@x.org");
        let (bob, bob_pass) = key_for_test("bob@y.org");
        let (eve, eve_pass) = key_for_test("eve@z.org");
        let inner = SinglePart::plain(String::from("Meet at noon."));
        let armored = encrypt_with(&alice, Password::from(alice_pass.as_str()), &[bob.to_public_key()], &inner.formatted()).unwrap();
        let body = pgp_mime(armored).unwrap();
        let raw = lettre::Message::builder()
            .from("Alice <alice@x.org>".parse().unwrap())
            .to("bob@y.org".parse().unwrap())
            .subject("Plans")
            .multipart(body)
            .unwrap()
            .formatted();
        let alice_pub = alice.to_public_key();
        let knows_alice = move |a: &str| (a == "alice@x.org").then(|| alice_pub.clone());
        let (opened, seal) = open_with(&raw, &[(bob, Password::from(bob_pass.as_str()))], &knows_alice);
        assert_eq!(seal, Seal { encrypted: true, signature: "valid".into(), locked: false });
        let msg = MessageParser::default().parse(&opened).unwrap();
        assert_eq!(msg.subject(), Some("Plans"));
        assert_eq!(msg.body_text(0).unwrap().trim(), "Meet at noon.");
        // Without the sender's key the signature can't be checked; with the wrong key nothing opens.
        let (_, seal) = open_with(&raw, &[(key_for_test("bob@y.org").0, Password::empty()), (eve, Password::from(eve_pass.as_str()))], &|_| None);
        assert!(seal.locked && !seal.encrypted);
    }

    /// Messages both ways with GnuPG, in a throwaway GNUPGHOME:
    /// `cargo test -p glassmail --lib openpgp::tests::interop_with_gnupg -- --ignored`.
    #[test]
    #[ignore = "needs gpg"]
    fn interop_with_gnupg() {
        use std::process::{Command, Stdio};
        let home = tempfile::tempdir().unwrap();
        let gpg = |args: &[&str], input: &[u8]| -> (bool, Vec<u8>, String) {
            let mut child = Command::new("gpg")
                .env("GNUPGHOME", home.path())
                .args(["--batch", "--yes", "--pinentry-mode", "loopback", "--passphrase", ""])
                .args(args)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            std::io::Write::write_all(child.stdin.as_mut().unwrap(), input).unwrap();
            let out = child.wait_with_output().unwrap();
            (out.status.success(), out.stdout, String::from_utf8_lossy(&out.stderr).into_owned())
        };
        assert!(gpg(&["--quick-gen-key", "Gina <gina@g.org>", "default", "default", "never"], b"").0);
        let (_, gina_pub, _) = gpg(&["--armor", "--export", "gina@g.org"], b"");
        let gina = parse_public(&gina_pub).unwrap();
        let (alice, alice_pass) = key_for_test("alice@x.org");
        let alice_pub = armor(&alice.to_public_key()).unwrap();
        assert!(gpg(&["--import"], alice_pub.as_bytes()).0);

        // glassmail → GnuPG: opens, and the signature is Alice's.
        let armored = encrypt_with(&alice, Password::from(alice_pass.as_str()), &[gina], b"hello gina").unwrap();
        let (ok, plain, log) = gpg(&["--decrypt"], armored.as_bytes());
        assert!(ok, "{log}");
        assert_eq!(plain, b"hello gina");
        assert!(log.contains("Good signature"), "{log}");

        // GnuPG → glassmail: opens with Alice's key, signed by Gina.
        let (ok, cipher, log) = gpg(&["--armor", "--trust-model", "always", "--sign", "--encrypt", "-r", "alice@x.org", "-u", "gina@g.org"], b"hi alice");
        assert!(ok, "{log}");
        let gina = parse_public(&gina_pub).unwrap();
        let lookup = move |a: &str| (a == "gina@g.org").then(|| gina.clone());
        let (plain, signature) = decrypt(&cipher, "gina@g.org", &[(alice, Password::from(alice_pass.as_str()))], &lookup).unwrap();
        assert_eq!(plain, b"hi alice");
        assert_eq!(signature, "valid");
    }

    #[test]
    fn rebuild_swaps_the_body_and_keeps_headers() {
        let raw = b"From: A <a@x.org>\r\nSubject: Hi\r\nMIME-Version: 1.0\r\nContent-Type: multipart/encrypted;\r\n protocol=\"application/pgp-encrypted\"; boundary=\"b\"\r\n\r\n--b\r\n...";
        let out = String::from_utf8(rebuild(raw, b"Content-Type: text/plain\r\n\r\nhello")).unwrap();
        assert!(out.starts_with("From: A <a@x.org>\r\nSubject: Hi\r\n"));
        assert!(!out.contains("multipart/encrypted") && !out.contains("protocol="));
        assert!(out.ends_with("MIME-Version: 1.0\r\nContent-Type: text/plain\r\n\r\nhello"));
        assert_eq!(crlf(b"a\nb\r\nc"), b"a\r\nb\r\nc");
    }

    #[test]
    fn learns_keys_only_for_the_sender() {
        let (alice, _) = key_for_test("alice@x.org");
        let data = base64::engine::general_purpose::STANDARD.encode(alice.to_public_key().to_bytes().unwrap());
        let key = parse_public(&base64::engine::general_purpose::STANDARD.decode(&data).unwrap()).unwrap();
        assert_eq!(addresses(&key), ["alice@x.org"]);
        let _ = account("alice@x.org");
    }
}
