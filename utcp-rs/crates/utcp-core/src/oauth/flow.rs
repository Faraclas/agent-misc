//! The OAuth exchanges: endpoint discovery, sign-in in a browser (authorization code with PKCE,
//! answered on a loopback address), sign-in with a device code (RFC 8628), and refresh. Tokens and
//! codes never appear in errors or output.

use super::config::{check_endpoint, parse_redirect, Profile};
use super::store::TokenRecord;
use anyhow::{anyhow, bail, Context, Result};
use oauth2::basic::{BasicErrorResponseType, BasicTokenType};
use oauth2::{
    AuthUrl, AuthorizationCode, ClientId, CsrfToken, DeviceAuthorizationUrl,
    ExtraDeviceAuthorizationFields, PkceCodeChallenge, RedirectUrl, RefreshToken,
    RequestTokenError, Scope, StandardErrorResponse, TokenResponse, TokenUrl,
};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// How long `utcp auth login` waits for the browser to come back.
pub const BROWSER_TIMEOUT: Duration = Duration::from_secs(300);

/// The client for the identity provider: no redirects (a token endpoint never redirects, and
/// following one could send the code elsewhere), bounded time.
pub fn http_client() -> reqwest::Client {
    crate::security::tls_ready();
    reqwest::Client::builder()
        .user_agent(concat!("utcp-rs/", env!("CARGO_PKG_VERSION")))
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(30))
        .connect_timeout(Duration::from_secs(15))
        .build()
        .expect("Failed to build the OAuth HTTP client")
}

/// A profile's endpoints, from its explicit URLs and otherwise its issuer's discovery document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoints {
    pub authorize: Option<String>,
    pub token: String,
    pub device: Option<String>,
}

#[derive(Deserialize)]
struct Discovery {
    authorization_endpoint: Option<String>,
    token_endpoint: Option<String>,
    device_authorization_endpoint: Option<String>,
}

pub async fn endpoints(http: &reqwest::Client, profile: &Profile) -> Result<Endpoints> {
    let explicit = profile.token_url.is_some()
        && (profile.authorize_url.is_some() || profile.device_authorization_url.is_some());
    let discovered = match (&profile.issuer, explicit) {
        (Some(issuer), false) => Some(discover(http, issuer).await?),
        _ => None,
    };
    let pick = |own: &Option<String>, found: Option<&Option<String>>| {
        own.clone().or_else(|| found.cloned().flatten())
    };
    let d = discovered.as_ref();
    let ep = Endpoints {
        authorize: pick(&profile.authorize_url, d.map(|d| &d.authorization_endpoint)),
        token: pick(&profile.token_url, d.map(|d| &d.token_endpoint))
            .ok_or_else(|| anyhow!("the issuer's discovery document has no token_endpoint"))?,
        device: pick(
            &profile.device_authorization_url,
            d.map(|d| &d.device_authorization_endpoint),
        ),
    };
    for url in [Some(&ep.token), ep.authorize.as_ref(), ep.device.as_ref()]
        .into_iter()
        .flatten()
    {
        check_endpoint(url).context("a discovered endpoint")?;
    }
    Ok(ep)
}

/// OpenID Connect discovery (`<issuer>/.well-known/openid-configuration`), then RFC 8414
/// (`/.well-known/oauth-authorization-server<path>`).
async fn discover(http: &reqwest::Client, issuer: &str) -> Result<Discovery> {
    let issuer = issuer.trim_end_matches('/');
    let mut tried = Vec::new();
    let mut urls = vec![format!("{issuer}/.well-known/openid-configuration")];
    if let Ok(u) = url::Url::parse(issuer) {
        let path = u.path().trim_end_matches('/');
        let origin = u.origin().ascii_serialization();
        urls.push(format!(
            "{origin}/.well-known/oauth-authorization-server{path}"
        ));
    }
    for url in urls {
        match http.get(&url).send().await {
            Ok(resp) if resp.status().is_success() => {
                return resp
                    .json()
                    .await
                    .with_context(|| format!("{url} is not a discovery document"));
            }
            Ok(resp) => tried.push(format!("{url}: HTTP {}", resp.status().as_u16())),
            Err(e) => tried.push(format!("{url}: {e}")),
        }
    }
    bail!(
        "can't read the issuer's endpoints ({}); set `token_url` and `authorize_url` or \
         `device_authorization_url` in the profile",
        tried.join("; ")
    )
}

type Client = oauth2::basic::BasicClient<
    oauth2::EndpointMaybeSet,
    oauth2::EndpointMaybeSet,
    oauth2::EndpointNotSet,
    oauth2::EndpointNotSet,
    oauth2::EndpointSet,
>;

/// The OAuth client for `profile`. A client secret goes in the request body (`client_secret_post`,
/// which every provider we target accepts).
fn client(profile: &Profile, ep: &Endpoints, secret: Option<&str>) -> Result<Client> {
    let client = oauth2::basic::BasicClient::new(ClientId::new(profile.client_id.clone()))
        .set_auth_uri_option(ep.authorize.clone().map(AuthUrl::new).transpose()?)
        .set_device_authorization_url_option(
            ep.device
                .clone()
                .map(DeviceAuthorizationUrl::new)
                .transpose()?,
        )
        .set_token_uri(TokenUrl::new(ep.token.clone())?)
        .set_auth_type(oauth2::AuthType::RequestBody);
    Ok(match secret {
        Some(secret) => client.set_client_secret(oauth2::ClientSecret::new(secret.to_string())),
        None => client,
    })
}

fn scopes(profile: &Profile) -> impl Iterator<Item = Scope> + '_ {
    profile.scopes.iter().cloned().map(Scope::new)
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

fn record_from(
    response: &oauth2::basic::BasicTokenResponse,
    profile: &Profile,
    token_url: &str,
    previous_refresh: Option<String>,
    client_secret: Option<String>,
) -> Result<TokenRecord> {
    if *response.token_type() != BasicTokenType::Bearer {
        bail!(
            "the server issued a {:?} token; utcp sends only bearer tokens",
            response.token_type()
        );
    }
    let obtained_at = now();
    Ok(TokenRecord {
        binding: profile.binding(),
        token_url: token_url.to_string(),
        access_token: response.access_token().secret().clone(),
        expires_at: response
            .expires_in()
            .map(|d| obtained_at + d.as_secs().min(i64::MAX as u64 / 2) as i64),
        obtained_at,
        // A rotated refresh token replaces the old one; without one, the old one stays.
        refresh_token: response
            .refresh_token()
            .map(|t| t.secret().clone())
            .or(previous_refresh),
        scope: response.scopes().map(|scopes| {
            scopes
                .iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(" ")
        }),
        client_secret,
    })
}

/// A token-endpoint failure as text that holds no token: the server's error code and
/// description, or the transport problem.
fn token_error<RE, T>(e: RequestTokenError<RE, StandardErrorResponse<T>>) -> TokenError
where
    RE: std::error::Error + 'static,
    T: oauth2::ErrorResponseType + std::fmt::Display + 'static,
{
    match e {
        RequestTokenError::ServerResponse(r) => TokenError::Server {
            code: r.error().to_string(),
            description: r.error_description().cloned(),
        },
        RequestTokenError::Request(e) => TokenError::Other(format!("request failed: {e}")),
        RequestTokenError::Parse(e, _) => {
            TokenError::Other(format!("the server's answer can't be read: {e}"))
        }
        RequestTokenError::Other(e) => TokenError::Other(e),
    }
}

/// Why a token request failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenError {
    /// The server refused it (`invalid_grant` means the sign-in expired or was revoked).
    Server {
        code: String,
        description: Option<String>,
    },
    Other(String),
}

impl std::fmt::Display for TokenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TokenError::Server {
                code,
                description: Some(d),
            } => write!(f, "{code}: {}", first_line(d)),
            TokenError::Server { code, .. } => write!(f, "{code}"),
            TokenError::Other(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for TokenError {}

/// Entra's descriptions run to several lines with trace and correlation ids.
fn first_line(text: &str) -> &str {
    text.lines().next().unwrap_or("").trim()
}

/// Exchanges a refresh token for new tokens.
pub async fn refresh(
    http: &reqwest::Client,
    profile: &Profile,
    record: &TokenRecord,
) -> std::result::Result<TokenRecord, TokenError> {
    let refresh_token = record
        .refresh_token
        .clone()
        .ok_or_else(|| TokenError::Other("no refresh token was issued".into()))?;
    let ep = Endpoints {
        authorize: None,
        token: record.token_url.clone(),
        device: None,
    };
    let client = client(profile, &ep, record.client_secret.as_deref())
        .map_err(|e| TokenError::Other(e.to_string()))?;
    let response = client
        .exchange_refresh_token(&RefreshToken::new(refresh_token.clone()))
        .add_scopes(scopes(profile))
        .request_async(http)
        .await
        .map_err(token_error::<_, BasicErrorResponseType>)?;
    record_from(
        &response,
        profile,
        &record.token_url,
        Some(refresh_token),
        record.client_secret.clone(),
    )
    .map_err(|e| TokenError::Other(e.to_string()))
}

/// Entra and Google add a ready-made instruction to the device authorization answer.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct DeviceFields {
    message: Option<String>,
}

impl ExtraDeviceAuthorizationFields for DeviceFields {}

/// Signs in with a device code: prints where to go and the code, then waits until the user has
/// signed in there (or the code expires).
pub async fn login_device(
    http: &reqwest::Client,
    profile: &Profile,
    ep: &Endpoints,
    secret: Option<String>,
    say: &(dyn Fn(&str) + Sync),
) -> Result<TokenRecord> {
    if ep.device.is_none() {
        bail!(
            "this profile has no device authorization endpoint: set `device_authorization_url`, \
             or sign in with the browser"
        );
    }
    let client = client(profile, ep, secret.as_deref())?;
    let details: oauth2::DeviceAuthorizationResponse<DeviceFields> = client
        .exchange_device_code()?
        .add_scopes(scopes(profile))
        .request_async(http)
        .await
        .map_err(|e| {
            anyhow!(
                "the device authorization request failed: {}",
                token_error(e)
            )
        })?;
    match &details.extra_fields().message {
        Some(message) => say(message),
        None => say(&format!(
            "To sign in, open {} and enter the code {}",
            details.verification_uri().as_str(),
            details.user_code().secret()
        )),
    }
    let response = client
        .exchange_device_access_token(&details)
        .request_async(http, tokio::time::sleep, None)
        .await
        .map_err(|e| anyhow!("sign-in did not complete: {}", token_error(e)))?;
    record_from(&response, profile, &ep.token, None, secret)
}

/// Signs in in a browser: listens on the loopback redirect, has `open` show the sign-in page, and
/// exchanges the code it gets back (with the PKCE verifier) for tokens.
pub async fn login_browser(
    http: &reqwest::Client,
    profile: &Profile,
    ep: &Endpoints,
    secret: Option<String>,
    open: &(dyn Fn(&str) + Sync),
    timeout: Duration,
) -> Result<TokenRecord> {
    if ep.authorize.is_none() {
        bail!(
            "this profile has no authorization endpoint: set `authorize_url`, or sign in with \
             --device-code"
        );
    }
    let redirect = parse_redirect(profile.redirect_uri())?;
    let listeners = Listeners::bind(&redirect.host, profile.redirect_port.unwrap_or(0)).await?;
    let redirect_uri = redirect.uri(listeners.port);
    let client = client(profile, ep, secret.as_deref())?;
    let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
    let redirect_url = RedirectUrl::new(redirect_uri.clone())?;
    let mut request = client
        .authorize_url(CsrfToken::new_random)?
        .add_scopes(scopes(profile))
        .set_pkce_challenge(challenge)
        .set_redirect_uri(Cow::Borrowed(&redirect_url));
    if let Some(hint) = &profile.login_hint {
        request = request.add_extra_param("login_hint", hint.clone());
    }
    let (url, state) = request.url();
    open(url.as_str());

    let code = tokio::time::timeout(
        timeout,
        listeners.wait_for_code(redirect.callback_path(), state.secret()),
    )
    .await
    .map_err(|_| anyhow!("no sign-in arrived within {} s", timeout.as_secs()))??;

    let response = client
        .exchange_code(AuthorizationCode::new(code))
        .set_pkce_verifier(verifier)
        .set_redirect_uri(Cow::Borrowed(&redirect_url))
        .request_async(http)
        .await
        .map_err(|e| anyhow!("the code exchange failed: {}", token_error(e)))?;
    record_from(&response, profile, &ep.token, None, secret)
}

/// The loopback listeners for one sign-in: `127.0.0.1` and, for `localhost`, `[::1]` on the same
/// port (a browser may resolve `localhost` to either). Never a public interface.
struct Listeners {
    port: u16,
    v4: Option<TcpListener>,
    v6: Option<TcpListener>,
}

impl Listeners {
    async fn bind(host: &str, port: u16) -> Result<Self> {
        let bind = |addr: &str| {
            let addr = addr.to_string();
            async move {
                TcpListener::bind(&addr)
                    .await
                    .with_context(|| format!("can't listen on {addr} for the sign-in redirect"))
            }
        };
        match host {
            "[::1]" => {
                let v6 = bind(&format!("[::1]:{port}")).await?;
                let port = v6.local_addr()?.port();
                Ok(Self {
                    port,
                    v4: None,
                    v6: Some(v6),
                })
            }
            _ => {
                let v4 = bind(&format!("127.0.0.1:{port}")).await?;
                let port = v4.local_addr()?.port();
                // A machine without IPv6 still signs in over 127.0.0.1.
                let v6 = if host == "localhost" {
                    bind(&format!("[::1]:{port}")).await.ok()
                } else {
                    None
                };
                Ok(Self {
                    port,
                    v4: Some(v4),
                    v6,
                })
            }
        }
    }

    async fn accept(&self) -> std::io::Result<TcpStream> {
        async fn on(l: &Option<TcpListener>) -> std::io::Result<TcpStream> {
            match l {
                Some(l) => l.accept().await.map(|(s, _)| s),
                None => std::future::pending().await,
            }
        }
        tokio::select! {
            s = on(&self.v4) => s,
            s = on(&self.v6) => s,
        }
    }

    /// Serves requests until one on `path` carries this sign-in's `state`; answers others with an
    /// error page and keeps waiting (a page that doesn't know the state can't end the sign-in).
    async fn wait_for_code(&self, path: &str, state: &str) -> Result<String> {
        loop {
            let Ok(mut stream) = self.accept().await else {
                continue;
            };
            let Ok(Ok(target)) =
                tokio::time::timeout(Duration::from_secs(10), read_request_target(&mut stream))
                    .await
            else {
                continue;
            };
            let (req_path, query) = target.split_once('?').unwrap_or((&target, ""));
            if req_path != path {
                respond(&mut stream, "404 Not Found", "Not the sign-in address.").await;
                continue;
            }
            let params: std::collections::HashMap<String, String> =
                url::form_urlencoded::parse(query.as_bytes())
                    .into_owned()
                    .collect();
            if params.get("state").map(String::as_str) != Some(state) {
                respond(
                    &mut stream,
                    "400 Bad Request",
                    "This sign-in answer doesn't match.",
                )
                .await;
                continue;
            }
            if let Some(error) = params.get("error") {
                respond(
                    &mut stream,
                    "400 Bad Request",
                    "Sign-in failed. See the terminal.",
                )
                .await;
                let detail = params
                    .get("error_description")
                    .map(|d| format!(": {}", first_line(d)))
                    .unwrap_or_default();
                bail!("sign-in was refused ({error}{detail})");
            }
            let Some(code) = params.get("code") else {
                respond(&mut stream, "400 Bad Request", "No code in this answer.").await;
                bail!("the sign-in answer has no code");
            };
            respond(
                &mut stream,
                "200 OK",
                "Signed in to utcp. You can close this tab.",
            )
            .await;
            return Ok(code.clone());
        }
    }
}

/// The request target of an HTTP/1 request line (`GET /?code=… HTTP/1.1`), reading at most 16 KiB.
async fn read_request_target(stream: &mut TcpStream) -> Result<String> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 2048];
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = stream.read(&mut chunk).await?;
        if n == 0 || buf.len() > 16 * 1024 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    let head = String::from_utf8_lossy(&buf);
    let line = head.lines().next().unwrap_or("");
    let mut parts = line.split_whitespace();
    match (parts.next(), parts.next()) {
        (Some("GET"), Some(target)) => Ok(target.to_string()),
        _ => Err(anyhow!("not a GET request")),
    }
}

async fn respond(stream: &mut TcpStream, status: &str, text: &str) {
    let body = format!("<!doctype html><meta charset=\"utf-8\"><title>utcp</title><p>{text}</p>");
    let reply = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\
         Cache-Control: no-store\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(reply.as_bytes()).await;
    let _ = stream.shutdown().await;
}

/// Opens `url` in the user's browser; failures are ignored (the URL is printed as well).
pub fn open_browser(url: &str) {
    use std::process::{Command, Stdio};
    #[cfg(target_os = "linux")]
    let mut cmd = {
        let mut c = Command::new("xdg-open");
        c.arg(url);
        c
    };
    #[cfg(windows)]
    let mut cmd = {
        // `start` would split the URL at `&`; this handler takes it whole.
        let mut c = Command::new("rundll32");
        c.args(["url.dll,FileProtocolHandler", url]);
        c
    };
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = Command::new("open");
        c.arg(url);
        c
    };
    #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
    let mut cmd = {
        let mut c = Command::new("xdg-open");
        c.arg(url);
        c
    };
    let _ = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}
