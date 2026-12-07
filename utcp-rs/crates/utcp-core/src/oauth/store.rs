//! Where OAuth tokens are kept: one encrypted file per profile, `<state>/oauth/<NAME>.enc`, sealed
//! with ChaCha20-Poly1305 under one random 32-byte key per installation. The key lives in the OS
//! keyring (Secret Service, Credential Manager), or, chosen explicitly, in a file only this user can
//! read. Tokens never go into the keyring themselves: Credential Manager holds at most 2,560 bytes
//! per secret, less than one Microsoft Entra access token.

use super::config::{OAuthConfig, StoreKind};
use crate::paths::UtcpPaths;
use anyhow::{anyhow, bail, Context, Result};
use base64::Engine as _;
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, CHACHA20_POLY1305, NONCE_LEN};
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub type Key = [u8; 32];

/// The keyring entry's service name; the user name says which installation it belongs to.
pub const KEYRING_SERVICE: &str = "utcp";
const MAGIC: &[u8; 8] = b"UTCPOAT1";
const B64: base64::engine::GeneralPurpose = base64::engine::general_purpose::STANDARD;

/// Where this installation's key is.
#[derive(Clone)]
pub enum KeySource {
    /// The OS keyring; `store` replaces the platform's store (tests use the mock store).
    Keyring {
        user: String,
        store: Option<Arc<keyring_core::CredentialStore>>,
    },
    /// A key file, `0600` and owned by this user on Unix.
    File(PathBuf),
}

impl KeySource {
    pub fn for_config(config: &OAuthConfig, paths: &UtcpPaths) -> Result<Self> {
        Ok(match config.store {
            StoreKind::Auto | StoreKind::Keyring => KeySource::Keyring {
                user: keyring_user(paths),
                store: None,
            },
            StoreKind::KeyFile => KeySource::File(
                config
                    .key_file_path()
                    .ok_or_else(|| anyhow!("`store = \"key-file\"` needs `key_file`"))?,
            ),
        })
    }

    /// For status output: where the key is, never the key.
    pub fn describe(&self) -> String {
        match self {
            KeySource::Keyring { user, .. } => {
                format!(
                    "{} (entry {KEYRING_SERVICE}/{user})",
                    platform_keyring_name()
                )
            }
            KeySource::File(path) => format!("key file {}", path.display()),
        }
    }

    fn cache_id(&self) -> Option<String> {
        match self {
            // A test's own store is never cached, so tests stay independent.
            KeySource::Keyring { user, store: None } => Some(format!("keyring:{user}")),
            _ => None,
        }
    }

    /// The key, or `None` when none was created yet. Blocking (D-Bus, file system).
    pub fn load(&self) -> Result<Option<Key>> {
        if let Some(id) = self.cache_id() {
            if let Some(key) = KEY_CACHE.lock().unwrap_or_else(|e| e.into_inner()).get(&id) {
                return Ok(Some(*key));
            }
        }
        let key = match self {
            KeySource::Keyring { user, store } => {
                let entry = keyring_entry(store.as_ref(), user)?;
                match entry.get_password() {
                    Ok(text) => Some(decode_key(&text).context("the key in the OS keyring")?),
                    Err(keyring_core::Error::NoEntry) => None,
                    Err(e) => return Err(keyring_error(e)),
                }
            }
            KeySource::File(path) => match fs::symlink_metadata(path) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                Err(e) => bail!("key file {} can't be read: {e}", path.display()),
                Ok(meta) => {
                    check_private_file(path, &meta)?;
                    let text = fs::read_to_string(path)
                        .with_context(|| format!("key file {} can't be read", path.display()))?;
                    Some(
                        decode_key(&text)
                            .with_context(|| format!("key file {}", path.display()))?,
                    )
                }
            },
        };
        if let (Some(id), Some(key)) = (self.cache_id(), key) {
            KEY_CACHE
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(id, key);
        }
        Ok(key)
    }

    /// The key, created now when there is none (a sign-in). `oauth_dir/key.lock` keeps two
    /// sign-ins from creating two keys.
    pub fn load_or_create(&self, oauth_dir: &Path) -> Result<Key> {
        let _lock = lock_file(&oauth_dir.join("key.lock"))?;
        if let Some(key) = self.load()? {
            return Ok(key);
        }
        let mut key = [0u8; 32];
        SystemRandom::new()
            .fill(&mut key)
            .map_err(|_| anyhow!("the system random number generator failed"))?;
        let text = B64.encode(key);
        match self {
            KeySource::Keyring { user, store } => keyring_entry(store.as_ref(), user)?
                .set_password(&text)
                .map_err(keyring_error)?,
            KeySource::File(path) => create_key_file(path, &text)?,
        }
        Ok(key)
    }
}

static KEY_CACHE: once_cell::sync::Lazy<Mutex<HashMap<String, Key>>> =
    once_cell::sync::Lazy::new(|| Mutex::new(HashMap::new()));

/// One keyring entry per installation: separate setups (`UTCP_STATE_DIR`) get separate keys.
fn keyring_user(paths: &UtcpPaths) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(paths.state_dir.to_string_lossy().as_bytes());
    let id: String = digest[..6].iter().map(|b| format!("{b:02x}")).collect();
    format!("oauth-key-{id}")
}

fn platform_keyring_name() -> &'static str {
    if cfg!(target_os = "linux") {
        "OS keyring (Secret Service)"
    } else if cfg!(windows) {
        "OS keyring (Windows Credential Manager)"
    } else {
        "OS keyring"
    }
}

fn keyring_entry(
    store: Option<&Arc<keyring_core::CredentialStore>>,
    user: &str,
) -> Result<keyring_core::Entry> {
    match store {
        Some(store) => {
            keyring_core::Entry::new_in_store(store, KEYRING_SERVICE, user).map_err(keyring_error)
        }
        None => platform_entry(user),
    }
}

#[cfg(windows)]
fn platform_entry(user: &str) -> Result<keyring_core::Entry> {
    // Kept on this machine: Enterprise persistence (the store's default) would roam with the profile.
    let local = HashMap::from([("persistence", "Local")]);
    keyring_core::Entry::new_in_store_with_modifiers(
        &platform_store()?,
        KEYRING_SERVICE,
        user,
        &local,
    )
    .map_err(keyring_error)
}

#[cfg(not(windows))]
fn platform_entry(user: &str) -> Result<keyring_core::Entry> {
    keyring_core::Entry::new_in_store(&platform_store()?, KEYRING_SERVICE, user)
        .map_err(keyring_error)
}

#[cfg(target_os = "linux")]
fn platform_store() -> Result<Arc<keyring_core::CredentialStore>> {
    let store = zbus_secret_service_keyring_store::Store::new().map_err(keyring_error)?;
    Ok(store)
}

#[cfg(windows)]
fn platform_store() -> Result<Arc<keyring_core::CredentialStore>> {
    let store = windows_native_keyring_store::Store::new().map_err(keyring_error)?;
    Ok(store)
}

#[cfg(not(any(target_os = "linux", windows)))]
fn platform_store() -> Result<Arc<keyring_core::CredentialStore>> {
    bail!(
        "utcp has no OS keyring support on this platform; set `store = \"key-file\"` and \
         `key_file` in oauth.toml"
    )
}

/// A keyring failure says what to do on a machine without one; it never holds a secret.
fn keyring_error(e: keyring_core::Error) -> anyhow::Error {
    match e {
        keyring_core::Error::PlatformFailure(_) | keyring_core::Error::NoStorageAccess(_) => {
            anyhow!(
                "the OS keyring is not available ({e}). {}On a machine without one (a container, a \
                 server), set `store = \"key-file\"` and `key_file = \"<path>\"` in oauth.toml",
                logon_session_hint(&e.to_string())
            )
        }
        other => anyhow!("OS keyring: {other}"),
    }
}

/// Windows refuses Credential Manager with `ERROR_NO_SUCH_LOGON_SESSION` (1312, "A specified logon
/// session does not exist") in a session without stored logon credentials, such as an OpenSSH session
/// signed in with a key (an S4U logon). The desktop or an RDP session works.
fn logon_session_hint(message: &str) -> &'static str {
    let lower = message.to_ascii_lowercase();
    if lower.contains("1312")
        || lower.contains("0x80070520")
        || lower.contains("no_such_logon_session")
        || lower.contains("logon session does not exist")
    {
        "This Windows session has no Credential Manager (an SSH session signed in with a key has \
         none): run `utcp auth login` from the Windows desktop or an RDP session instead. "
    } else {
        ""
    }
}

fn decode_key(text: &str) -> Result<Key> {
    let bytes = B64
        .decode(text.trim())
        .map_err(|_| anyhow!("is not a base64 key"))?;
    bytes
        .try_into()
        .map_err(|_| anyhow!("is not a 32-byte key"))
}

#[cfg(unix)]
fn check_private_file(path: &Path, meta: &fs::Metadata) -> Result<()> {
    use std::os::unix::fs::MetadataExt;
    // SAFETY: geteuid has no preconditions and cannot fail.
    let uid = unsafe { libc::geteuid() };
    if !meta.is_file() || meta.uid() != uid {
        bail!(
            "key file {} must be a regular file owned by this user",
            path.display()
        );
    }
    if meta.mode() & 0o077 != 0 {
        bail!(
            "key file {} must be readable only by its owner: chmod 600 {}",
            path.display(),
            path.display()
        );
    }
    Ok(())
}

#[cfg(not(unix))]
fn check_private_file(path: &Path, meta: &fs::Metadata) -> Result<()> {
    if !meta.is_file() {
        bail!("key file {} must be a regular file", path.display());
    }
    Ok(())
}

fn create_key_file(path: &Path, text: &str) -> Result<()> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)
            .with_context(|| format!("can't create the folder of key file {}", path.display()))?;
    }
    let mut file = private_options()
        .create_new(true)
        .open(path)
        .with_context(|| format!("can't create key file {}", path.display()))?;
    file.write_all(format!("{text}\n").as_bytes())?;
    file.sync_all()?;
    Ok(())
}

fn private_options() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options
}

/// An exclusive advisory lock, held until the returned file is dropped. Blocking.
pub fn lock_file(path: &Path) -> Result<File> {
    use fs2::FileExt;
    if let Some(parent) = path.parent() {
        create_private_dir(parent)?;
    }
    let file = private_options()
        .create(true)
        .truncate(false)
        .open(path)
        .with_context(|| format!("can't open lock file {}", path.display()))?;
    file.lock_exclusive()
        .with_context(|| format!("can't lock {}", path.display()))?;
    Ok(file)
}

fn create_private_dir(dir: &Path) -> Result<()> {
    fs::create_dir_all(dir).with_context(|| format!("can't create {}", dir.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
    }
    Ok(())
}

/// What a token file holds. Never printed: `Debug` hides the tokens.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenRecord {
    /// [`super::config::Profile::binding`] of the profile it was issued for.
    pub binding: String,
    /// The token endpoint used at sign-in, so a refresh needs no discovery.
    pub token_url: String,
    pub access_token: String,
    /// Unix seconds; `None` when the server gave no lifetime.
    pub expires_at: Option<i64>,
    /// Unix seconds when the access token was issued (this machine's clock).
    pub obtained_at: i64,
    pub refresh_token: Option<String>,
    /// The scopes the server says it granted (`scope` of the token response), if it said.
    pub scope: Option<String>,
    /// The client secret used at sign-in (profiles with `client_secret`), for refreshes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_secret: Option<String>,
}

impl std::fmt::Debug for TokenRecord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TokenRecord")
            .field("binding", &self.binding)
            .field("token_url", &self.token_url)
            .field("access_token", &"[REDACTED]")
            .field("expires_at", &self.expires_at)
            .field("obtained_at", &self.obtained_at)
            .field(
                "refresh_token",
                &self.refresh_token.as_ref().map(|_| "[REDACTED]"),
            )
            .field("scope", &self.scope)
            .field(
                "client_secret",
                &self.client_secret.as_ref().map(|_| "[REDACTED]"),
            )
            .finish()
    }
}

/// Seals a record for profile `name`: magic, a fresh random nonce, then the ciphertext. The magic
/// and the profile name are authenticated too, so a file copied to another profile's name fails.
pub fn seal(key: &Key, name: &str, record: &TokenRecord) -> Result<Vec<u8>> {
    let mut nonce = [0u8; NONCE_LEN];
    SystemRandom::new()
        .fill(&mut nonce)
        .map_err(|_| anyhow!("the system random number generator failed"))?;
    let mut data = serde_json::to_vec(record)?;
    aead_key(key)
        .seal_in_place_append_tag(
            Nonce::assume_unique_for_key(nonce),
            Aad::from(aad(name)),
            &mut data,
        )
        .map_err(|_| anyhow!("encryption failed"))?;
    let mut out = Vec::with_capacity(MAGIC.len() + NONCE_LEN + data.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&data);
    Ok(out)
}

/// Opens a sealed record of profile `name`. A wrong key, a changed file or a file of another
/// profile all fail the same way.
pub fn open(key: &Key, name: &str, bytes: &[u8]) -> Result<TokenRecord> {
    let rest = bytes
        .strip_prefix(MAGIC.as_slice())
        .ok_or_else(|| anyhow!("is not a utcp token file"))?;
    if rest.len() < NONCE_LEN {
        bail!("is truncated");
    }
    let (nonce, sealed) = rest.split_at(NONCE_LEN);
    let nonce = Nonce::try_assume_unique_for_key(nonce).map_err(|_| anyhow!("is truncated"))?;
    let mut data = sealed.to_vec();
    let plain = aead_key(key)
        .open_in_place(nonce, Aad::from(aad(name)), &mut data)
        .map_err(|_| {
            anyhow!(
                "can't be decrypted with this installation's key (the key changed, or the file \
                 was altered or belongs to another profile)"
            )
        })?;
    serde_json::from_slice(plain).map_err(|_| anyhow!("holds data utcp can't read"))
}

fn aead_key(key: &Key) -> LessSafeKey {
    LessSafeKey::new(UnboundKey::new(&CHACHA20_POLY1305, key).expect("a 32-byte key"))
}

fn aad(name: &str) -> Vec<u8> {
    let mut aad = MAGIC.to_vec();
    aad.extend_from_slice(name.as_bytes());
    aad
}

pub fn token_path(oauth_dir: &Path, name: &str) -> PathBuf {
    oauth_dir.join(format!("{name}.enc"))
}

pub fn token_lock_path(oauth_dir: &Path, name: &str) -> PathBuf {
    oauth_dir.join(format!("{name}.lock"))
}

/// Writes a sealed record atomically (`0600`, then rename), so a reader never sees half a file.
pub fn write_sealed(path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = path.parent().ok_or_else(|| anyhow!("no folder"))?;
    create_private_dir(dir)?;
    let tmp = dir.join(format!(
        ".{}.tmp.{}",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("token"),
        std::process::id()
    ));
    let written = (|| -> Result<()> {
        let mut file = private_options()
            .create(true)
            .truncate(true)
            .open(&tmp)
            .with_context(|| format!("can't write {}", tmp.display()))?;
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&tmp, path).with_context(|| format!("can't replace {}", path.display()))
    })();
    if written.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    written
}

/// Reads and opens profile `name`'s token file: `None` when there is none. Blocking.
pub fn read_record(
    source: &KeySource,
    oauth_dir: &Path,
    name: &str,
) -> Result<Option<TokenRecord>> {
    let path = token_path(oauth_dir, name);
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => bail!("{} can't be read: {e}", path.display()),
    };
    let key = source.load()?.ok_or_else(|| {
        anyhow!(
            "the key for {} is gone from the {} (a reset keyring or another machine)",
            path.display(),
            source.describe()
        )
    })?;
    open(&key, name, &bytes)
        .map(Some)
        .with_context(|| path.display().to_string())
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;

    /// A key source in keyring_core's in-memory mock store.
    pub fn mock_keyring() -> KeySource {
        let store: Arc<keyring_core::CredentialStore> = keyring_core::mock::Store::new().unwrap();
        KeySource::Keyring {
            user: "oauth-key-test".into(),
            store: Some(store),
        }
    }

    pub fn record(access: &str) -> TokenRecord {
        TokenRecord {
            binding: "b".into(),
            token_url: "https://idp.example/token".into(),
            access_token: access.into(),
            expires_at: Some(2_000_000_000),
            obtained_at: 1_999_996_400,
            refresh_token: Some("refresh-secret".into()),
            scope: Some("a b".into()),
            client_secret: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::*;
    use super::*;

    /// Windows' 1312 (an SSH session signed in with a key) gets the desktop/RDP hint; other keyring
    /// failures don't.
    #[test]
    fn a_missing_logon_session_says_to_sign_in_from_the_desktop() {
        for message in [
            // Measured on Windows 11 (puma, 2026-12-07) from a key-based OpenSSH session.
            "Couldn't access platform storage: Windows ERROR_NO_SUCH_LOGON_SESSION",
            "Platform secure storage failure: A specified logon session does not exist. It may already \
             have been terminated. (0x80070520)",
            "Windows error 1312",
        ] {
            assert!(
                logon_session_hint(message).contains("Windows desktop or an RDP session"),
                "{message}"
            );
        }
        assert_eq!(
            logon_session_hint("org.freedesktop.DBus.Error.ServiceUnknown"),
            ""
        );
    }

    #[test]
    fn sealed_records_open_only_with_their_key_and_name() {
        let key = [7u8; 32];
        let rec = record("access-secret");
        let sealed = seal(&key, "MSGRAPH_TOKEN", &rec).unwrap();
        assert!(sealed.starts_with(MAGIC));
        let text = String::from_utf8_lossy(&sealed);
        assert!(!text.contains("access-secret") && !text.contains("refresh-secret"));
        assert_eq!(open(&key, "MSGRAPH_TOKEN", &sealed).unwrap(), rec);
        assert_ne!(
            seal(&key, "MSGRAPH_TOKEN", &rec).unwrap(),
            sealed,
            "a fresh nonce on every write"
        );

        let wrong = |r: Result<TokenRecord>| format!("{:#}", r.unwrap_err());
        assert!(wrong(open(&[8u8; 32], "MSGRAPH_TOKEN", &sealed)).contains("can't be decrypted"));
        assert!(wrong(open(&key, "OTHER_TOKEN", &sealed)).contains("can't be decrypted"));
        let mut altered = sealed.clone();
        *altered.last_mut().unwrap() ^= 1;
        assert!(wrong(open(&key, "MSGRAPH_TOKEN", &altered)).contains("can't be decrypted"));
        assert!(wrong(open(&key, "MSGRAPH_TOKEN", b"UTCPOAT1abc")).contains("truncated"));
        assert!(wrong(open(&key, "MSGRAPH_TOKEN", b"{}")).contains("not a utcp token file"));
        let shown = format!("{rec:?}");
        assert!(
            !shown.contains("access-secret") && !shown.contains("refresh-secret"),
            "{shown}"
        );
    }

    #[test]
    fn a_keyring_key_is_created_once_and_reused() {
        let tmp = tempfile::TempDir::new().unwrap();
        let source = mock_keyring();
        assert_eq!(source.load().unwrap(), None);
        let key = source.load_or_create(tmp.path()).unwrap();
        assert_eq!(source.load().unwrap(), Some(key));
        assert_eq!(source.load_or_create(tmp.path()).unwrap(), key);

        let dir = tmp.path().join("oauth");
        write_sealed(
            &token_path(&dir, "A"),
            &seal(&key, "A", &record("t")).unwrap(),
        )
        .unwrap();
        assert_eq!(
            read_record(&source, &dir, "A")
                .unwrap()
                .unwrap()
                .access_token,
            "t"
        );
        assert_eq!(read_record(&source, &dir, "B").unwrap(), None);

        // A keyring without the key (reset, another machine): the file can't be used.
        let err = format!("{:#}", read_record(&mock_keyring(), &dir, "A").unwrap_err());
        assert!(err.contains("is gone from the OS keyring"), "{err}");
    }

    #[test]
    fn a_key_file_is_created_private_and_must_stay_private() {
        let tmp = tempfile::TempDir::new().unwrap();
        let path = tmp.path().join("secrets/utcp-oauth.key");
        let source = KeySource::File(path.clone());
        assert_eq!(source.load().unwrap(), None);
        let key = source.load_or_create(tmp.path()).unwrap();
        assert_eq!(source.load().unwrap(), Some(key));
        assert_eq!(
            decode_key(&fs::read_to_string(&path).unwrap()).unwrap(),
            key
        );

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
            fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
            let err = source.load().unwrap_err().to_string();
            assert!(err.contains("chmod 600"), "{err}");
        }

        fs::write(tmp.path().join("bad.key"), "not base64!").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(
                tmp.path().join("bad.key"),
                fs::Permissions::from_mode(0o600),
            )
            .unwrap();
        }
        let err = format!(
            "{:#}",
            KeySource::File(tmp.path().join("bad.key"))
                .load()
                .unwrap_err()
        );
        assert!(err.contains("not a base64 key"), "{err}");
    }

    #[test]
    fn token_files_are_private_and_replaced_whole() {
        let tmp = tempfile::TempDir::new().unwrap();
        let dir = tmp.path().join("oauth");
        let path = token_path(&dir, "A");
        write_sealed(&path, b"one").unwrap();
        write_sealed(&path, b"two").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"two");
        let names: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, ["A.enc"], "no temporary file is left");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
            assert_eq!(
                fs::metadata(&dir).unwrap().permissions().mode() & 0o777,
                0o700
            );
        }
    }
}
