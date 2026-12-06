//! Built-in OAuth 2.0 public-client sign-in (`utcp auth`). A profile in `oauth.toml` is named after
//! the variable a manual reads (`${MSGRAPH_TOKEN}`); after `utcp auth login MSGRAPH_TOKEN`, every call
//! that needs that variable gets a current access token, refreshed when it is about to expire.
//! A profile's token wins over a value of the same name from anywhere else.
//!
//! Tokens are kept as described in [`store`]. Access tokens are also held in memory (the daemon
//! keeps them between calls); a call checks the token file with one `stat` and reads it again only
//! when it changed (another process refreshed it, or a new sign-in or `logout` replaced it).
//! Refreshes are single-flight: one per profile at a time in a process, and across processes under
//! the profile's lock file, rereading the file first, so a rotating refresh token is never spent
//! twice. Tool calls never prompt: without a usable sign-in they fail and name the command to run.

pub mod config;
pub mod flow;
pub mod store;

use crate::paths::UtcpPaths;
use anyhow::{anyhow, Context, Result};
use config::{Flow, OAuthConfig, Profile};
use serde::Serialize;
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;
use store::{KeySource, TokenRecord};

/// A token counts as expired this many seconds early (at most half its lifetime), so a call never
/// starts with a token that expires on the way.
const EXPIRY_MARGIN_SECS: i64 = 300;

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

fn is_fresh(record: &TokenRecord, now: i64) -> bool {
    match record.expires_at {
        None => true,
        Some(expires_at) => {
            let lifetime = (expires_at - record.obtained_at).max(0);
            now + EXPIRY_MARGIN_SECS.min(lifetime / 2) < expires_at
        }
    }
}

type FileStamp = (Option<SystemTime>, u64);

fn file_stamp(path: &Path) -> Option<FileStamp> {
    std::fs::metadata(path)
        .ok()
        .map(|m| (m.modified().ok(), m.len()))
}

struct Cached {
    record: TokenRecord,
    stamp: FileStamp,
}

type CacheKey = (PathBuf, String);
static TOKENS: once_cell::sync::Lazy<Mutex<HashMap<CacheKey, Cached>>> =
    once_cell::sync::Lazy::new(|| Mutex::new(HashMap::new()));
static FLIGHTS: once_cell::sync::Lazy<Mutex<HashMap<CacheKey, Arc<tokio::sync::Mutex<()>>>>> =
    once_cell::sync::Lazy::new(|| Mutex::new(HashMap::new()));

/// The remembered record of `key` when its file is unchanged, it belongs to the profile as it is now,
/// and its access token is fresh.
fn cached(key: &CacheKey, path: &Path, binding: &str) -> Option<TokenRecord> {
    let stamp = file_stamp(path)?;
    let tokens = TOKENS.lock().unwrap_or_else(|e| e.into_inner());
    let c = tokens.get(key)?;
    (c.stamp == stamp && c.record.binding == binding && is_fresh(&c.record, now()))
        .then(|| c.record.clone())
}

fn remember(key: CacheKey, path: &Path, record: &TokenRecord) {
    let mut tokens = TOKENS.lock().unwrap_or_else(|e| e.into_inner());
    match file_stamp(path) {
        Some(stamp) => {
            tokens.insert(
                key,
                Cached {
                    record: record.clone(),
                    stamp,
                },
            );
        }
        None => {
            tokens.remove(&key);
        }
    }
}

fn forget(key: &CacheKey) {
    TOKENS.lock().unwrap_or_else(|e| e.into_inner()).remove(key);
}

fn flight(key: &CacheKey) -> Arc<tokio::sync::Mutex<()>> {
    FLIGHTS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .entry(key.clone())
        .or_default()
        .clone()
}

fn login_hint(name: &str) -> String {
    format!("Run `utcp auth login {name}`.")
}

/// Runs blocking work (keyring, files, locks) off the async threads.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| anyhow!("internal task failed: {e}"))?
}

/// The current token record of profile `name`: from memory when its file is unchanged and the token
/// is fresh, else from the file, refreshed first when it is about to expire (or `force`).
async fn current_record(
    paths: &UtcpPaths,
    config: &OAuthConfig,
    name: &str,
    force: bool,
) -> Result<TokenRecord> {
    let profile = config.profile(name)?.clone();
    let dir = paths.oauth_dir();
    let path = store::token_path(&dir, name);
    let key: CacheKey = (dir.clone(), name.to_string());
    let binding = profile.binding();
    if !force {
        if let Some(record) = cached(&key, &path, &binding) {
            return Ok(record);
        }
    }
    let flight = flight(&key);
    let _one_at_a_time = flight.lock().await;
    if !force {
        if let Some(record) = cached(&key, &path, &binding) {
            return Ok(record);
        }
    }
    let source = KeySource::for_config(config, paths)?;
    let record = refresh_locked(&dir, name, &profile, source, force, &flow::http_client()).await?;
    remember(key, &path, &record);
    Ok(record)
}

/// Under profile `name`'s lock file: reads its record, and refreshes and saves it when it is about
/// to expire (or `force`). Another process holding the lock may have refreshed it already; the
/// reread sees that and uses its token.
async fn refresh_locked(
    dir: &Path,
    name: &str,
    profile: &Profile,
    source: KeySource,
    force: bool,
    http: &reqwest::Client,
) -> Result<TokenRecord> {
    let (lock, record) = {
        let (dir, owned, source) = (dir.to_path_buf(), name.to_string(), source.clone());
        blocking(move || {
            let lock = store::lock_file(&store::token_lock_path(&dir, &owned))?;
            let record = store::read_record(&source, &dir, &owned)?;
            Ok((lock, record))
        })
        .await
        .with_context(|| format!("OAuth profile {name}"))?
    };
    let record = record
        .ok_or_else(|| anyhow!("OAuth profile {name}: not signed in. {}", login_hint(name)))?;
    if record.binding != profile.binding() {
        return Err(anyhow!(
            "OAuth profile {name}: oauth.toml changed this profile's server, client or scopes \
             since its sign-in, so its token is not used. {}",
            login_hint(name)
        ));
    }
    if !force && is_fresh(&record, now()) {
        return Ok(record);
    }
    if record.refresh_token.is_none() {
        return Err(anyhow!(
            "OAuth profile {name}: the access token expired and the server issued no refresh \
             token (for Microsoft Entra, add \"offline_access\" to `scopes`). {}",
            login_hint(name)
        ));
    }
    let fresh = flow::refresh(http, profile, &record)
        .await
        .map_err(|e| match &e {
            flow::TokenError::Server { code, .. } if code == "invalid_grant" => anyhow!(
                "OAuth profile {name}: the sign-in expired or was revoked ({e}). {}",
                login_hint(name)
            ),
            _ => anyhow!("OAuth profile {name}: could not refresh the access token: {e}"),
        })?;
    let (dir, name, saved) = (dir.to_path_buf(), name.to_string(), fresh.clone());
    blocking(move || {
        let key = source
            .load()?
            .ok_or_else(|| anyhow!("the key is gone from the {}", source.describe()))?;
        store::write_sealed(
            &store::token_path(&dir, &name),
            &store::seal(&key, &name, &saved)?,
        )?;
        drop(lock);
        Ok(())
    })
    .await
    .context("saving the refreshed token")?;
    Ok(fresh)
}

/// The access tokens one tool call needs: for each `${VAR}` placeholder whose name (or one of the
/// names it is looked up as) is an OAuth profile, `(VAR, token)`. Empty without `oauth.toml`, or when
/// it can't be used (the call then fails on the unset placeholder, and [`config_problem`] says why).
/// A profile switched to its key (`utcp auth use NAME key`) is skipped, so the placeholder is filled
/// from the secret sources as if there were no profile.
pub async fn tokens_for_call(
    paths: &UtcpPaths,
    manual_name: &str,
    placeholders: &BTreeSet<String>,
) -> Result<Vec<(String, String)>> {
    let Some(Ok(config)) = config::load(paths) else {
        return Ok(Vec::new());
    };
    let keyed = key_mode_profiles(paths);
    let mut tokens = Vec::new();
    for var in placeholders {
        let profile = crate::catalog::secret_var_candidates(manual_name, var)
            .into_iter()
            .find(|candidate| {
                config.profiles.contains_key(candidate) && !keyed.contains(candidate)
            });
        if let Some(profile) = profile {
            let record = current_record(paths, &config, &profile, false)
                .await
                .map_err(|e| with_key_hint(e, &profile))?;
            tokens.push((var.clone(), record.access_token));
        }
    }
    Ok(tokens)
}

/// `e` (a profile's sign-in can't be used) with how to use a stored key instead.
fn with_key_hint(e: anyhow::Error, name: &str) -> anyhow::Error {
    anyhow!(
        "{e:#} Or, to use a stored key or token for {name} instead: `utcp auth use {name} key`."
    )
}

/// Where a profile's variable comes from (`utcp auth use`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Use {
    /// The sign-in's access token (the default).
    Oauth,
    /// The secret sources (secrets command, environment, `.env`), as if there were no profile.
    Key,
}

impl std::fmt::Display for Use {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Use::Oauth => "oauth",
            Use::Key => "key",
        })
    }
}

/// `<state>/oauth/use.toml`, written by `utcp auth use`: the profiles switched to their key. It lives
/// with the tokens, not in `oauth.toml`, which is the user's own file and is never rewritten.
fn use_file(paths: &UtcpPaths) -> PathBuf {
    paths.oauth_dir().join("use.toml")
}

#[derive(Debug, Default, serde::Deserialize, Serialize)]
struct UseFile {
    #[serde(default)]
    key: BTreeSet<String>,
}

/// The profiles switched to their key. An unreadable file counts as none (calls then use the
/// sign-ins, and `auth use` rewrites it).
pub fn key_mode_profiles(paths: &UtcpPaths) -> BTreeSet<String> {
    std::fs::read_to_string(use_file(paths))
        .ok()
        .and_then(|text| toml::from_str::<UseFile>(&text).ok())
        .map(|f| f.key)
        .unwrap_or_default()
}

/// Where profile `name`'s variable comes from.
pub fn use_of(paths: &UtcpPaths, name: &str) -> Use {
    if key_mode_profiles(paths).contains(name) {
        Use::Key
    } else {
        Use::Oauth
    }
}

/// `utcp auth use NAME oauth|key`: switches where profile `name`'s variable comes from. The sign-in
/// is kept either way. Returns the previous setting.
pub fn set_use(paths: &UtcpPaths, name: &str, to: Use) -> Result<Use> {
    let config = config::require(paths)?;
    config.profile(name)?;
    let mut keyed = key_mode_profiles(paths);
    let before = if keyed.contains(name) {
        Use::Key
    } else {
        Use::Oauth
    };
    match to {
        Use::Key => keyed.insert(name.to_string()),
        Use::Oauth => keyed.remove(name),
    };
    let dir = paths.oauth_dir();
    std::fs::create_dir_all(&dir).with_context(|| format!("can't create {}", dir.display()))?;
    let text = format!(
        "# Written by `utcp auth use`: these profiles' variables come from the secret sources (secrets\n\
         # command, environment, .env), not from their sign-in. `utcp auth use NAME oauth` undoes it.\n{}",
        toml::to_string(&UseFile { key: keyed }).context("writing use.toml")?
    );
    let path = use_file(paths);
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, text).with_context(|| format!("can't write {}", tmp.display()))?;
    std::fs::rename(&tmp, &path).with_context(|| format!("can't write {}", path.display()))?;
    Ok(before)
}

/// Where `utcp auth exec` got a variable's value from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueSource {
    /// The profile's sign-in (an access token, refreshed when it was about to expire).
    SignIn,
    /// The secret sources: the secrets command, the environment or utcp's `.env`.
    Secrets,
}

/// The value a call would use for `${name}`, for `utcp auth exec`: the profile's access token
/// (refreshed if needed) unless there is no profile or it is switched to its key; else the value from
/// the secret sources. Never logged or printed.
pub async fn value_for(paths: &UtcpPaths, name: &str) -> Result<(String, ValueSource)> {
    if let Some(Ok(config)) = config::load(paths) {
        if config.profiles.contains_key(name) && use_of(paths, name) == Use::Oauth {
            let record = current_record(paths, &config, name, false)
                .await
                .map_err(|e| with_key_hint(e, name))?;
            return Ok((record.access_token, ValueSource::SignIn));
        }
    }
    let wanted: BTreeSet<String> = [name.to_string()].into_iter().collect();
    let env = {
        let paths = paths.clone();
        blocking(move || Ok(crate::catalog::load_env_map_for(&paths, Some(&wanted)))).await?
    };
    env.get(name)
        .filter(|v| !v.is_empty())
        .map(|v| (v.clone(), ValueSource::Secrets))
        .ok_or_else(|| {
            anyhow!(
                "{name} is not set: no OAuth profile of that name is in use, and the secret sources (the \
                 secrets command, the environment, utcp's .env) have no value for it"
            )
        })
}

/// Why `oauth.toml` can't be used, if it can't.
pub fn config_problem(paths: &UtcpPaths) -> Option<String> {
    config::load(paths).and_then(Result::err)
}

/// The profile names of a usable `oauth.toml` whose sign-in calls use (none without one): profiles
/// switched to their key (`utcp auth use NAME key`) are left out, so their variable is reported and
/// resolved like any other secret.
pub fn profile_names(paths: &UtcpPaths) -> BTreeSet<String> {
    match config::load(paths) {
        Some(Ok(config)) => {
            let keyed = key_mode_profiles(paths);
            config
                .profiles
                .into_keys()
                .filter(|name| !keyed.contains(name))
                .collect()
        }
        _ => BTreeSet::new(),
    }
}

/// Whether profile `name` has a token file (a sign-in that hasn't been logged out). Reads no
/// key, so `doctor` never touches the keyring.
pub fn has_sign_in(paths: &UtcpPaths, name: &str) -> bool {
    store::token_path(&paths.oauth_dir(), name).is_file()
}

/// For a dry run, which shows variables only as set or unset: `env_map` with each signed-in
/// profile marked as set. The marker is never sent anywhere.
pub fn mark_signed_in(
    paths: &UtcpPaths,
    env_map: &HashMap<String, String>,
) -> HashMap<String, String> {
    let mut map = env_map.clone();
    for name in profile_names(paths) {
        if has_sign_in(paths, &name) {
            map.insert(name, "[OAuth access token]".into());
        }
    }
    map
}

/// `oauth.toml` for `doctor`: profiles and whether each is signed in, from the file system only (no
/// keyring access, no decryption).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct OAuthOverview {
    pub config_file: String,
    /// Where the token files' key is; `None` when `oauth.toml` can't be used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_store: Option<String>,
    #[serde(default)]
    pub profiles: Vec<ProfileSignIn>,
    /// Why `oauth.toml` can't be used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct ProfileSignIn {
    pub name: String,
    pub signed_in: bool,
    /// Switched to its key (`utcp auth use NAME key`): calls don't use the sign-in.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub uses_key: bool,
}

/// `None` without `oauth.toml`.
pub fn overview(paths: &UtcpPaths) -> Option<OAuthOverview> {
    let loaded = config::load(paths)?;
    let mut overview = OAuthOverview {
        config_file: paths.oauth_file().display().to_string(),
        key_store: None,
        profiles: Vec::new(),
        error: None,
    };
    match loaded {
        Err(e) => overview.error = Some(e),
        Ok(config) => {
            overview.key_store = KeySource::for_config(&config, paths)
                .ok()
                .map(|s| s.describe());
            let keyed = key_mode_profiles(paths);
            overview.profiles = config
                .profiles
                .keys()
                .map(|name| ProfileSignIn {
                    name: name.clone(),
                    signed_in: has_sign_in(paths, name),
                    uses_key: keyed.contains(name),
                })
                .collect();
        }
    }
    Some(overview)
}

/// What `auth login`, `auth refresh` and `auth status` report about one sign-in: never a token.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct SignIn {
    /// When the access token expires (RFC 3339), if the server said.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,
    /// Seconds from now until then; negative when already expired.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_in_secs: Option<i64>,
    /// A refresh token was issued: utcp can renew the access token without a new sign-in.
    pub refresh_token: bool,
    /// The scopes the server says it granted, if it said.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
}

impl SignIn {
    fn of(record: &TokenRecord) -> Self {
        let now = now();
        Self {
            expires_at: record
                .expires_at
                .and_then(|t| chrono::DateTime::from_timestamp(t, 0).map(|d| d.to_rfc3339())),
            expires_in_secs: record.expires_at.map(|t| t - now),
            refresh_token: record.refresh_token.is_some(),
            scope: record.scope.clone(),
        }
    }
}

/// Signs in profile `name` and saves its tokens. `flow` overrides the profile's; `open` shows the
/// browser sign-in page (it gets the URL), `say` prints device-code instructions, and `ask_secret` asks
/// for a client secret without showing it (profiles with `client_secret = "ask"`). The key and the
/// client secret are made ready before the sign-in starts, so neither fails after the user signed in.
pub async fn login(
    paths: &UtcpPaths,
    name: &str,
    flow: Option<Flow>,
    open: &(dyn Fn(&str) + Sync),
    say: &(dyn Fn(&str) + Sync),
    ask_secret: &(dyn Fn(&str) -> Result<String> + Sync),
) -> Result<SignIn> {
    let config = config::require(paths)?;
    let profile = config.profile(name)?.clone();
    let secret = match profile.client_secret_source()? {
        None => None,
        Some(config::ClientSecretSource::Ask) => {
            let secret = ask_secret(&format!("Client secret for {name}"))?;
            let secret = secret.trim().to_string();
            anyhow::ensure!(!secret.is_empty(), "no client secret was entered");
            Some(secret)
        }
        Some(config::ClientSecretSource::Var(var)) => {
            let wanted: BTreeSet<String> = [var.clone()].into_iter().collect();
            let env = crate::catalog::load_env_map_for(paths, Some(&wanted));
            let secret = env
                .get(&var)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            Some(secret.ok_or_else(|| {
                anyhow!(
                    "profile {name}: `client_secret` names ${{{var}}}, which is not set; add it where \
                     utcp reads secrets (its .env file, the secrets command or the environment)"
                )
            })?)
        }
    };
    let source = KeySource::for_config(&config, paths)?;
    let dir = paths.oauth_dir();
    let key = {
        let (source, dir) = (source.clone(), dir.clone());
        blocking(move || source.load_or_create(&dir)).await?
    };
    let http = flow::http_client();
    let endpoints = flow::endpoints(&http, &profile).await?;
    let record = match flow.unwrap_or(profile.flow) {
        Flow::Browser => {
            flow::login_browser(
                &http,
                &profile,
                &endpoints,
                secret,
                open,
                flow::BROWSER_TIMEOUT,
            )
            .await?
        }
        Flow::DeviceCode => flow::login_device(&http, &profile, &endpoints, secret, say).await?,
    };
    let summary = SignIn::of(&record);
    let cache_key: CacheKey = (dir.clone(), name.to_string());
    let name = name.to_string();
    let path = store::token_path(&dir, &name);
    blocking(move || {
        let _lock = store::lock_file(&store::token_lock_path(&dir, &name))?;
        store::write_sealed(&path, &store::seal(&key, &name, &record)?)
    })
    .await?;
    forget(&cache_key);
    Ok(summary)
}

/// Refreshes profile `name` now, whether or not its access token is about to expire.
pub async fn refresh_now(paths: &UtcpPaths, name: &str) -> Result<SignIn> {
    let config = config::require(paths)?;
    let record = current_record(paths, &config, name, true).await?;
    Ok(SignIn::of(&record))
}

/// Deletes profile `name`'s tokens. `false` when it was not signed in. The server's sign-in is not
/// revoked (Microsoft Entra has no revocation endpoint for it); it ends when it expires.
pub async fn logout(paths: &UtcpPaths, name: &str) -> Result<bool> {
    let config = config::require(paths)?;
    config.profile(name)?;
    let dir = paths.oauth_dir();
    let cache_key: CacheKey = (dir.clone(), name.to_string());
    let name = name.to_string();
    let removed = blocking(move || {
        let _lock = store::lock_file(&store::token_lock_path(&dir, &name))?;
        match std::fs::remove_file(store::token_path(&dir, &name)) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(anyhow!("can't delete the token file: {e}")),
        }
    })
    .await?;
    forget(&cache_key);
    Ok(removed)
}

/// One profile in `utcp auth status`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProfileStatus {
    pub name: String,
    pub signed_in: bool,
    /// What calls use for the profile's variable (`utcp auth use`).
    #[serde(rename = "use")]
    pub uses: Use,
    #[serde(flatten)]
    pub sign_in: SignIn,
    /// Why the sign-in can't be used (and what to do), if it can't.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

/// `utcp auth status`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AuthStatus {
    pub config_file: String,
    /// Where the token files' key is.
    pub key_store: String,
    pub token_folder: String,
    pub profiles: Vec<ProfileStatus>,
}

/// The state of every profile (or only `only`), from the token files. Refreshes nothing.
pub async fn status(paths: &UtcpPaths, only: Option<&str>) -> Result<AuthStatus> {
    let config = config::require(paths)?;
    if let Some(name) = only {
        config.profile(name)?;
    }
    let source = KeySource::for_config(&config, paths)?;
    let dir = paths.oauth_dir();
    let names: Vec<String> = config
        .profiles
        .keys()
        .filter(|n| only.is_none_or(|o| o == n.as_str()))
        .cloned()
        .collect();
    let keyed = key_mode_profiles(paths);
    let profiles = {
        let (config, source, dir) = (config.clone(), source.clone(), dir.clone());
        blocking(move || {
            Ok(names
                .into_iter()
                .map(|name| {
                    let uses = if keyed.contains(&name) {
                        Use::Key
                    } else {
                        Use::Oauth
                    };
                    profile_status(&config, &source, &dir, name, uses)
                })
                .collect())
        })
        .await?
    };
    Ok(AuthStatus {
        config_file: paths.oauth_file().display().to_string(),
        key_store: source.describe(),
        token_folder: dir.display().to_string(),
        profiles,
    })
}

fn profile_status(
    config: &OAuthConfig,
    source: &KeySource,
    dir: &Path,
    name: String,
    uses: Use,
) -> ProfileStatus {
    let mut status = ProfileStatus {
        name: name.clone(),
        signed_in: false,
        uses,
        sign_in: SignIn::default(),
        problem: None,
    };
    match store::read_record(source, dir, &name) {
        Ok(None) => status.problem = Some(format!("not signed in. {}", login_hint(&name))),
        Err(e) => status.problem = Some(format!("{e:#}. {}", login_hint(&name))),
        Ok(Some(record)) => {
            status.signed_in = true;
            status.sign_in = SignIn::of(&record);
            let binding = config.profiles[&name].binding();
            if record.binding != binding {
                status.problem = Some(format!(
                    "oauth.toml changed this profile since its sign-in. {}",
                    login_hint(&name)
                ));
            } else if !is_fresh(&record, now()) && record.refresh_token.is_none() {
                status.problem = Some(format!(
                    "expired, and no refresh token was issued (for Microsoft Entra, add \
                     \"offline_access\" to `scopes`). {}",
                    login_hint(&name)
                ));
            }
        }
    }
    status
}

#[cfg(test)]
mod tests;
