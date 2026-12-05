//! `oauth.toml`: the OAuth sign-in profiles, one per variable name a manual reads (`${MSGRAPH_TOKEN}`),
//! and where the token files' key is kept. utcp ships no profiles and no client IDs: every value
//! comes from the user.

use crate::paths::UtcpPaths;
use anyhow::{anyhow, bail, Context, Result};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::SystemTime;

/// Where the 32-byte key that encrypts the token files is kept.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum StoreKind {
    /// The OS keyring (today the same as `keyring`; it fails, never falls back, without one).
    #[default]
    Auto,
    /// The OS keyring: Secret Service on Linux, Credential Manager on Windows.
    Keyring,
    /// A file only this user can read (`key_file`), for machines without a keyring.
    KeyFile,
}

/// How `utcp auth login` signs in unless told otherwise.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Flow {
    /// Authorization code with PKCE in a browser, answered on a local (loopback) address.
    #[default]
    Browser,
    /// RFC 8628 device code: a code to enter on another device's browser.
    DeviceCode,
}

/// One `[profiles.<NAME>]` table.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    /// OpenID Connect issuer: the endpoints are read from its discovery document.
    pub issuer: Option<String>,
    /// Endpoints, each overriding the issuer's.
    pub authorize_url: Option<String>,
    pub token_url: Option<String>,
    pub device_authorization_url: Option<String>,
    pub client_id: String,
    #[serde(default)]
    pub scopes: Vec<String>,
    #[serde(default)]
    pub flow: Flow,
    /// The loopback redirect without a port (utcp adds it). Default `http://localhost`.
    pub redirect_uri: Option<String>,
    /// A fixed port for the redirect; default a free one.
    pub redirect_port: Option<u16>,
    /// Sent as `login_hint`, so the sign-in page can preselect the account.
    pub login_hint: Option<String>,
    /// For providers that want a client secret even from a desktop client (Google): `"ask"` (`auth
    /// login` asks for it, hidden) or `"${VAR}"` (from the secret sources). Never the secret itself.
    /// The secret used at sign-in is kept in the encrypted token file for refreshes.
    pub client_secret: Option<String>,
}

/// Where a profile's client secret comes from at sign-in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientSecretSource {
    /// `utcp auth login` asks for it on the terminal, without showing it.
    Ask,
    /// A variable from utcp's secret sources (`.env`, the secrets command, the environment).
    Var(String),
}

pub const DEFAULT_REDIRECT_URI: &str = "http://localhost";

impl Profile {
    /// The profile values a token was issued for. A token file records it; when the profile
    /// changes, the old token is not used (a new sign-in is needed).
    pub fn binding(&self) -> String {
        use sha2::{Digest, Sha256};
        let mut scopes = self.scopes.clone();
        scopes.sort();
        let parts = serde_json::json!([
            self.issuer,
            self.authorize_url,
            self.token_url,
            self.device_authorization_url,
            self.client_id,
            scopes,
        ]);
        let digest = Sha256::digest(parts.to_string().as_bytes());
        digest[..12].iter().map(|b| format!("{b:02x}")).collect()
    }

    pub fn redirect_uri(&self) -> &str {
        self.redirect_uri.as_deref().unwrap_or(DEFAULT_REDIRECT_URI)
    }

    /// `None` for a public client without a secret.
    pub fn client_secret_source(&self) -> Result<Option<ClientSecretSource>> {
        let Some(value) = self.client_secret.as_deref() else {
            return Ok(None);
        };
        if value == "ask" {
            return Ok(Some(ClientSecretSource::Ask));
        }
        match value
            .strip_prefix("${")
            .and_then(|rest| rest.strip_suffix('}'))
            .filter(|name| is_var_name(name))
        {
            Some(name) => Ok(Some(ClientSecretSource::Var(name.to_string()))),
            None => bail!(
                "`client_secret` must be \"ask\" or \"${{VAR}}\", never the secret itself (oauth.toml \
                 is configuration, not a secret store)"
            ),
        }
    }

    fn check(&self, name: &str) -> Result<()> {
        if self.client_id.trim().is_empty() {
            bail!("profile {name}: `client_id` is empty");
        }
        if self.issuer.is_none() && self.token_url.is_none() {
            bail!("profile {name}: set `issuer` (its endpoints are discovered) or `token_url`");
        }
        for (field, url) in [
            ("issuer", &self.issuer),
            ("authorize_url", &self.authorize_url),
            ("token_url", &self.token_url),
            ("device_authorization_url", &self.device_authorization_url),
        ] {
            if let Some(url) = url {
                check_endpoint(url).with_context(|| format!("profile {name}: `{field}`"))?;
            }
        }
        parse_redirect(self.redirect_uri())
            .with_context(|| format!("profile {name}: `redirect_uri`"))?;
        self.client_secret_source()
            .with_context(|| format!("profile {name}"))?;
        Ok(())
    }
}

/// An endpoint must use https; plain http only on this machine (a local test server).
pub fn check_endpoint(url: &str) -> Result<url::Url> {
    let parsed = url::Url::parse(url).map_err(|e| anyhow!("`{url}` is not a URL: {e}"))?;
    match parsed.scheme() {
        "https" => Ok(parsed),
        "http" if parsed.host_str().is_some_and(is_loopback_host) => Ok(parsed),
        _ => bail!("`{url}` must use https (http only for localhost)"),
    }
}

fn is_loopback_host(host: &str) -> bool {
    matches!(host, "localhost" | "127.0.0.1" | "[::1]" | "::1")
}

/// A parsed `redirect_uri`: the host to send (`localhost`, `127.0.0.1` or `[::1]`) and the path the
/// browser comes back to. `path` is what was written, possibly empty; [`Self::callback_path`] is what
/// the browser requests (an empty path arrives as `/`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Redirect {
    pub host: String,
    pub path: String,
}

impl Redirect {
    pub fn callback_path(&self) -> &str {
        if self.path.is_empty() {
            "/"
        } else {
            &self.path
        }
    }

    /// The redirect URI sent to the server, with the port the listener got.
    pub fn uri(&self, port: u16) -> String {
        format!("http://{}:{port}{}", self.host, self.path)
    }
}

pub fn parse_redirect(uri: &str) -> Result<Redirect> {
    let rest = uri.strip_prefix("http://").ok_or_else(|| {
        anyhow!("`{uri}` must start with http:// (a local address on this machine)")
    })?;
    let (authority, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, ""),
    };
    if path.contains(['?', '#']) {
        bail!("`{uri}` must not have a query or fragment");
    }
    let host = match authority {
        "localhost" | "127.0.0.1" | "[::1]" => authority,
        _ if authority.contains(':') && !authority.starts_with('[') => {
            bail!("`{uri}`: leave the port out (utcp picks a free one, or set `redirect_port`)")
        }
        _ => bail!("`{uri}`: the host must be localhost, 127.0.0.1 or [::1]"),
    };
    Ok(Redirect {
        host: host.to_string(),
        path: path.to_string(),
    })
}

/// The whole `oauth.toml`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OAuthConfig {
    #[serde(default)]
    pub store: StoreKind,
    /// The key file for `store = "key-file"` (`~` allowed). Keep it outside utcp's state folder,
    /// so a copy of that folder alone cannot decrypt the tokens.
    pub key_file: Option<String>,
    #[serde(default)]
    pub profiles: BTreeMap<String, Profile>,
}

impl OAuthConfig {
    pub fn parse(text: &str) -> Result<Self> {
        let config: Self = toml::from_str(text).map_err(|e| anyhow!("{}", e.message()))?;
        for (name, profile) in &config.profiles {
            if !is_var_name(name) {
                bail!("profile name `{name}` must be a variable name (letters, digits, _)");
            }
            profile.check(name)?;
        }
        if config.store == StoreKind::KeyFile && config.key_file.is_none() {
            bail!("`store = \"key-file\"` needs `key_file = \"<path>\"`");
        }
        Ok(config)
    }

    pub fn key_file_path(&self) -> Option<PathBuf> {
        self.key_file.as_deref().map(crate::secrets::expand_home)
    }

    pub fn profile(&self, name: &str) -> Result<&Profile> {
        self.profiles.get(name).ok_or_else(|| {
            let known: Vec<&str> = self.profiles.keys().map(String::as_str).collect();
            if known.is_empty() {
                anyhow!("oauth.toml has no profiles; add [profiles.{name}]")
            } else {
                anyhow!(
                    "no profile {name} in oauth.toml (it has: {})",
                    known.join(", ")
                )
            }
        })
    }
}

fn is_var_name(name: &str) -> bool {
    let mut chars = name.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

type Stamp = (Option<SystemTime>, u64);
type Loaded = Option<Result<OAuthConfig, String>>;
static CACHE: Mutex<Vec<(PathBuf, Stamp, Loaded)>> = Mutex::new(Vec::new());

/// `oauth.toml` of this setup: `None` when there is none, an error when it can't be used. Read again
/// only when the file changes, so a call checks it with one `stat`.
pub fn load(paths: &UtcpPaths) -> Option<Result<OAuthConfig, String>> {
    let path = paths.oauth_file();
    let stamp = match std::fs::metadata(&path) {
        Ok(meta) => (meta.modified().ok(), meta.len()),
        Err(_) => return None,
    };
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, _, loaded)) = cache.iter().find(|(p, s, _)| *p == path && *s == stamp) {
        return loaded.clone();
    }
    let loaded = Some(
        std::fs::read_to_string(&path)
            .map_err(|e| format!("oauth.toml can't be read: {e}"))
            .and_then(|text| OAuthConfig::parse(&text).map_err(|e| format!("oauth.toml: {e:#}"))),
    );
    cache.retain(|(p, _, _)| *p != path);
    cache.push((path, stamp, loaded.clone()));
    loaded
}

/// [`load`], with a missing file as an error that says what to create.
pub fn require(paths: &UtcpPaths) -> Result<OAuthConfig> {
    match load(paths) {
        Some(Ok(config)) => Ok(config),
        Some(Err(e)) => Err(anyhow!(e)),
        None => Err(anyhow!(
            "no OAuth profiles: create {} with a [profiles.<NAME>] table (see the operating guide)",
            paths.oauth_file().display()
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENTRA: &str = r#"
        [profiles.MSGRAPH_TOKEN]
        issuer = "https://login.example.com/00000000-0000-0000-0000-000000000000/v2.0"
        client_id = "11111111-1111-1111-1111-111111111111"
        scopes = ["https://graph.example.com/.default", "offline_access"]
    "#;

    #[test]
    fn a_profile_takes_defaults_and_binds_to_its_server_client_and_scopes() {
        let config = OAuthConfig::parse(ENTRA).unwrap();
        assert_eq!(config.store, StoreKind::Auto);
        let p = config.profile("MSGRAPH_TOKEN").unwrap();
        assert_eq!(p.flow, Flow::Browser);
        assert_eq!(p.redirect_uri(), "http://localhost");

        let mut other = p.clone();
        other.redirect_port = Some(5000);
        other.login_hint = Some("a@example.com".into());
        assert_eq!(
            other.binding(),
            p.binding(),
            "sign-in details don't change the binding"
        );
        other.scopes.reverse();
        assert_eq!(other.binding(), p.binding(), "scope order doesn't matter");
        other.client_id = "22222222-2222-2222-2222-222222222222".into();
        assert_ne!(other.binding(), p.binding());

        let err = config.profile("NOPE").unwrap_err().to_string();
        assert!(err.contains("MSGRAPH_TOKEN"), "{err}");
    }

    #[test]
    fn invalid_profiles_are_refused_with_the_reason() {
        let base = "[profiles.X]\nclient_id = \"c\"\ntoken_url = \"https://a/t\"\n";
        let cases = [
            (
                "[profiles.X]\nclient_id = \"c\"\n".to_string(),
                "set `issuer`",
            ),
            (
                "[profiles.X]\nclient_id = \"\"\ntoken_url = \"https://a/t\"\n".to_string(),
                "empty",
            ),
            (
                "[profiles.X]\nclient_id = \"c\"\ntoken_url = \"http://a.example/t\"\n".to_string(),
                "https",
            ),
            (base.replace("X]", "X-Y]"), "variable name"),
            (format!("{base}secret = 1\n"), "unknown field"),
            (
                format!("{base}redirect_uri = \"http://localhost:8080\"\n"),
                "leave the port out",
            ),
            (
                format!("{base}redirect_uri = \"http://example.com\"\n"),
                "must be localhost",
            ),
            ("store = \"key-file\"\n".to_string(), "key_file"),
            ("store = \"plaintext\"\n".to_string(), "unknown variant"),
            (
                format!("{base}client_secret = \"GOCSPX-abc\"\n"),
                "never the secret itself",
            ),
            (
                format!("{base}client_secret = \"${{1BAD}}\"\n"),
                "never the secret itself",
            ),
        ];
        for (text, want) in cases {
            let err = format!("{:#}", OAuthConfig::parse(&text).unwrap_err());
            assert!(err.contains(want), "{text}: {err}");
        }
        // A local test server may use http.
        OAuthConfig::parse(&base.replace("https://a/t", "http://127.0.0.1:9/t")).unwrap();
        for (value, want) in [
            ("ask", ClientSecretSource::Ask),
            (
                "${GOOGLE_SECRET}",
                ClientSecretSource::Var("GOOGLE_SECRET".into()),
            ),
        ] {
            let config =
                OAuthConfig::parse(&format!("{base}client_secret = \"{value}\"\n")).unwrap();
            assert_eq!(
                config.profiles["X"].client_secret_source().unwrap(),
                Some(want)
            );
        }
    }

    #[test]
    fn redirects_keep_the_written_path_and_get_the_port() {
        let r = parse_redirect("http://localhost").unwrap();
        assert_eq!(r.uri(5000), "http://localhost:5000");
        assert_eq!(r.callback_path(), "/");
        let r = parse_redirect("http://127.0.0.1/callback").unwrap();
        assert_eq!(r.uri(5000), "http://127.0.0.1:5000/callback");
        assert_eq!(r.callback_path(), "/callback");
        assert_eq!(
            parse_redirect("http://[::1]/").unwrap().uri(1),
            "http://[::1]:1/"
        );
        assert!(parse_redirect("https://localhost").is_err());
        assert!(parse_redirect("http://localhost/?a=1").is_err());
    }

    #[test]
    fn the_file_is_read_again_only_when_it_changes() {
        let tmp = tempfile::TempDir::new().unwrap();
        let paths = crate::paths::test_support::paths_in(tmp.path());
        assert!(load(&paths).is_none());
        assert!(require(&paths)
            .unwrap_err()
            .to_string()
            .contains("oauth.toml"));
        std::fs::create_dir_all(&paths.config_dir).unwrap();
        std::fs::write(paths.oauth_file(), ENTRA).unwrap();
        assert_eq!(load(&paths).unwrap().unwrap().profiles.len(), 1);
        std::fs::write(paths.oauth_file(), "store = 3\n").unwrap();
        assert!(load(&paths).unwrap().is_err());
    }
}
