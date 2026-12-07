//! Sign-in, refresh and call-time tokens against an in-process mock identity provider. Every test
//! uses `store = "key-file"` in a temporary folder: no test touches the user's keyring.

use super::*;
use axum::extract::{Query, State};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use axum::{Form, Json, Router};
use serde_json::json;
use std::collections::HashSet;
use std::time::Duration;
use tempfile::TempDir;

#[derive(Default)]
struct Idp {
    base: String,
    /// code -> (PKCE challenge, redirect_uri)
    codes: HashMap<String, (String, String)>,
    live_refresh: HashSet<String>,
    spent_refresh: HashSet<String>,
    next: u32,
    token_calls: u32,
    refresh_calls: u32,
    /// `expires_in` of new access tokens; `None` leaves it out.
    expires_in: Option<i64>,
    no_refresh_token: bool,
    deny: bool,
    device_pending: u32,
    last_redirect_uri: Option<String>,
    last_login_hint: Option<String>,
    refresh_delay_ms: u64,
    /// Like Google: the token endpoint wants this client secret (in the request body).
    require_secret: Option<String>,
}

type Shared = Arc<Mutex<Idp>>;

fn issue(idp: &mut Idp) -> serde_json::Value {
    idp.next += 1;
    let n = idp.next;
    let mut body = json!({
        "access_token": format!("access-{n}"),
        "token_type": "Bearer",
        "scope": "api.read offline_access",
    });
    if let Some(secs) = idp.expires_in {
        body["expires_in"] = json!(secs);
    }
    if !idp.no_refresh_token {
        let rt = format!("refresh-{n}");
        idp.live_refresh.insert(rt.clone());
        body["refresh_token"] = json!(rt);
    }
    body
}

fn oauth_error(code: &str, description: &str) -> Response {
    (
        axum::http::StatusCode::BAD_REQUEST,
        Json(json!({"error": code, "error_description": description})),
    )
        .into_response()
}

fn s256(verifier: &str) -> String {
    use base64::Engine as _;
    use sha2::{Digest, Sha256};
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

async fn discovery(State(idp): State<Shared>) -> Json<serde_json::Value> {
    let base = idp.lock().unwrap().base.clone();
    Json(json!({
        "issuer": base,
        "authorization_endpoint": format!("{base}/authorize"),
        "token_endpoint": format!("{base}/token"),
        "device_authorization_endpoint": format!("{base}/device"),
    }))
}

async fn authorize(
    State(idp): State<Shared>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let mut idp = idp.lock().unwrap();
    assert_eq!(q["response_type"], "code");
    assert_eq!(q["client_id"], "test-client");
    assert_eq!(q["code_challenge_method"], "S256", "PKCE with S256 only");
    let redirect = q["redirect_uri"].clone();
    idp.last_redirect_uri = Some(redirect.clone());
    idp.last_login_hint = q.get("login_hint").cloned();
    let state = urlencoding::encode(&q["state"]).into_owned();
    if idp.deny {
        return Redirect::to(&format!(
            "{redirect}?error=access_denied&error_description=The+user+declined.%0D%0ATrace+ID%3A+1&state={state}"
        ))
        .into_response();
    }
    idp.next += 1;
    let code = format!("code-{}", idp.next);
    idp.codes.insert(
        code.clone(),
        (q["code_challenge"].clone(), redirect.clone()),
    );
    Redirect::to(&format!("{redirect}?code={code}&state={state}")).into_response()
}

async fn device(State(_idp): State<Shared>, Form(f): Form<HashMap<String, String>>) -> Response {
    assert_eq!(f["client_id"], "test-client");
    Json(json!({
        "device_code": "dev-code",
        "user_code": "ABCD-EFGH",
        "verification_uri": "https://idp.example/devicelogin",
        "expires_in": 900,
        "interval": 1,
        "message": "To sign in, use a web browser to open https://idp.example/devicelogin and enter the code ABCD-EFGH.",
    }))
    .into_response()
}

async fn token(State(shared): State<Shared>, Form(f): Form<HashMap<String, String>>) -> Response {
    let delay = shared.lock().unwrap().refresh_delay_ms;
    if f["grant_type"] == "refresh_token" && delay > 0 {
        tokio::time::sleep(Duration::from_millis(delay)).await;
    }
    let mut idp = shared.lock().unwrap();
    idp.token_calls += 1;
    assert_eq!(
        f["client_id"], "test-client",
        "a public client sends its id"
    );
    match &idp.require_secret {
        None => assert!(!f.contains_key("client_secret")),
        Some(want) => {
            if f.get("client_secret") != Some(want) {
                return oauth_error("invalid_request", "client_secret is missing.");
            }
        }
    }
    match f["grant_type"].as_str() {
        "authorization_code" => {
            let Some((challenge, redirect)) = idp.codes.remove(&f["code"]) else {
                return oauth_error("invalid_grant", "unknown code");
            };
            if f["redirect_uri"] != redirect {
                return oauth_error("invalid_grant", "redirect_uri differs");
            }
            if s256(&f["code_verifier"]) != challenge {
                return oauth_error("invalid_grant", "PKCE verifier doesn't match");
            }
            Json(issue(&mut idp)).into_response()
        }
        "refresh_token" => {
            idp.refresh_calls += 1;
            let rt = f["refresh_token"].clone();
            if idp.spent_refresh.contains(&rt) {
                // RFC 9700 reuse detection: a rotated token used again revokes the family.
                idp.live_refresh.clear();
                return oauth_error("invalid_grant", "refresh token reused");
            }
            if !idp.live_refresh.remove(&rt) {
                return oauth_error(
                    "invalid_grant",
                    "AADSTS70000: The grant was revoked.\r\nTrace ID: 42",
                );
            }
            idp.spent_refresh.insert(rt);
            Json(issue(&mut idp)).into_response()
        }
        "urn:ietf:params:oauth:grant-type:device_code" => {
            assert_eq!(f["device_code"], "dev-code");
            if idp.device_pending > 0 {
                idp.device_pending -= 1;
                return oauth_error("authorization_pending", "waiting");
            }
            Json(issue(&mut idp)).into_response()
        }
        other => panic!("unexpected grant {other}"),
    }
}

async fn start_idp(tweak: impl FnOnce(&mut Idp)) -> Shared {
    let shared: Shared = Arc::new(Mutex::new(Idp {
        expires_in: Some(3600),
        ..Idp::default()
    }));
    tweak(&mut shared.lock().unwrap());
    let app = Router::new()
        .route("/.well-known/openid-configuration", get(discovery))
        .route("/authorize", get(authorize))
        .route("/device", post(device))
        .route("/token", post(token))
        .with_state(shared.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    shared.lock().unwrap().base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    shared
}

struct Setup {
    _tmp: TempDir,
    paths: UtcpPaths,
    idp: Shared,
}

/// A setup with profile `API_TOKEN` at a fresh mock provider, its key in a key file.
async fn setup(tweak: impl FnOnce(&mut Idp)) -> Setup {
    let idp = start_idp(tweak).await;
    let tmp = TempDir::new().unwrap();
    let paths = crate::paths::test_support::paths_in(tmp.path());
    std::fs::create_dir_all(&paths.config_dir).unwrap();
    let base = idp.lock().unwrap().base.clone();
    let key_file = tmp.path().join("secret").join("utcp.key");
    std::fs::write(
        paths.oauth_file(),
        format!(
            "store = \"key-file\"\nkey_file = '{}'\n\n[profiles.API_TOKEN]\nissuer = \"{base}\"\n\
             client_id = \"test-client\"\nscopes = [\"api.read\", \"offline_access\"]\n\
             login_hint = \"ada@example.com\"\n",
            key_file.display()
        ),
    )
    .unwrap();
    Setup {
        _tmp: tmp,
        paths,
        idp,
    }
}

/// Plays the browser: follows the sign-in page's redirect back to utcp's loopback address.
fn browser(url: &str) {
    let url = url.to_string();
    tokio::spawn(async move {
        let _ = reqwest::get(url).await;
    });
}

fn quiet(_: &str) {}

fn no_secret(_: &str) -> Result<String> {
    panic!("this profile has no client secret")
}

fn names(list: &[&str]) -> BTreeSet<String> {
    list.iter().map(|s| s.to_string()).collect()
}

async fn token_for(s: &Setup) -> Result<String> {
    let tokens = tokens_for_call(&s.paths, "api", &names(&["API_TOKEN", "OTHER"])).await?;
    assert!(
        tokens.len() == 1 && tokens[0].0 == "API_TOKEN",
        "{tokens:?}"
    );
    Ok(tokens[0].1.clone())
}

fn err_text<T: std::fmt::Debug>(r: Result<T>) -> String {
    format!("{:#}", r.unwrap_err())
}

/// Replaces the saved record with `edit` applied (to simulate an expired token).
fn edit_record(s: &Setup, edit: impl FnOnce(&mut TokenRecord)) {
    let config = config::require(&s.paths).unwrap();
    let source = KeySource::for_config(&config, &s.paths).unwrap();
    let dir = s.paths.oauth_dir();
    let mut record = store::read_record(&source, &dir, "API_TOKEN")
        .unwrap()
        .unwrap();
    edit(&mut record);
    let key = source.load().unwrap().unwrap();
    store::write_sealed(
        &store::token_path(&dir, "API_TOKEN"),
        &store::seal(&key, "API_TOKEN", &record).unwrap(),
    )
    .unwrap();
}

fn expire(record: &mut TokenRecord) {
    record.obtained_at = now() - 4000;
    record.expires_at = Some(now() - 400);
}

#[tokio::test]
async fn a_browser_sign_in_gives_calls_a_token_without_asking_again() {
    let s = setup(|_| {}).await;
    let sign_in = login(&s.paths, "API_TOKEN", None, &browser, &quiet, &no_secret)
        .await
        .unwrap();
    assert!(sign_in.refresh_token);
    assert_eq!(sign_in.scope.as_deref(), Some("api.read offline_access"));
    assert!((3590..=3600).contains(&sign_in.expires_in_secs.unwrap()));
    {
        let idp = s.idp.lock().unwrap();
        let redirect = idp.last_redirect_uri.clone().unwrap();
        assert!(
            redirect.starts_with("http://localhost:") && !redirect.ends_with('/'),
            "the default redirect is a bare http://localhost:<port>: {redirect}"
        );
        assert_eq!(idp.last_login_hint.as_deref(), Some("ada@example.com"));
    }

    // The file holds no token in the clear.
    let sealed = std::fs::read(store::token_path(&s.paths.oauth_dir(), "API_TOKEN")).unwrap();
    assert!(!String::from_utf8_lossy(&sealed).contains("access-"));

    assert_eq!(token_for(&s).await.unwrap(), "access-2");
    assert_eq!(token_for(&s).await.unwrap(), "access-2");
    assert_eq!(
        s.idp.lock().unwrap().token_calls,
        1,
        "no refresh while fresh"
    );

    let status = status(&s.paths, None).await.unwrap();
    assert!(status.key_store.starts_with("key file"), "{status:?}");
    let p = &status.profiles[0];
    assert!(
        p.signed_in && p.problem.is_none() && p.sign_in.refresh_token,
        "{p:?}"
    );
    let shown = serde_json::to_string(&status).unwrap();
    assert!(
        !shown.contains("access-") && !shown.contains("refresh-"),
        "{shown}"
    );
}

/// `utcp auth use NAME key`: calls, `profile_names` (doctor, the daemon, dry runs) and `auth exec`
/// take the variable from the secret sources while the sign-in is kept; `oauth` switches back.
#[tokio::test]
async fn a_profile_switched_to_its_key_uses_the_secret_sources_and_keeps_its_sign_in() {
    let s = setup(|_| {}).await;
    // Not signed in: the error names both ways out.
    let err = err_text(token_for(&s).await);
    assert!(
        err.contains("utcp auth login API_TOKEN") && err.contains("utcp auth use API_TOKEN key"),
        "{err}"
    );
    login(&s.paths, "API_TOKEN", None, &browser, &quiet, &no_secret)
        .await
        .unwrap();
    assert_eq!(token_for(&s).await.unwrap(), "access-2");
    assert_eq!(
        value_for(&s.paths, "API_TOKEN").await.unwrap(),
        ("access-2".to_string(), ValueSource::SignIn)
    );

    assert_eq!(
        set_use(&s.paths, "API_TOKEN", Use::Key).unwrap(),
        Use::Oauth
    );
    assert_eq!(set_use(&s.paths, "API_TOKEN", Use::Key).unwrap(), Use::Key);
    assert!(tokens_for_call(&s.paths, "api", &names(&["API_TOKEN"]))
        .await
        .unwrap()
        .is_empty());
    assert!(profile_names(&s.paths).is_empty());
    assert_eq!(
        status(&s.paths, None).await.unwrap().profiles[0].uses,
        Use::Key
    );
    assert!(overview(&s.paths).unwrap().profiles[0].uses_key);
    // No key stored yet: exec says so; then from utcp's .env.
    let err = err_text(value_for(&s.paths, "API_TOKEN").await);
    assert!(err.contains("API_TOKEN is not set"), "{err}");
    std::fs::write(&s.paths.env_file, "API_TOKEN=pat-from-env-file\n").unwrap();
    assert_eq!(
        value_for(&s.paths, "API_TOKEN").await.unwrap(),
        ("pat-from-env-file".to_string(), ValueSource::Secrets)
    );
    assert!(has_sign_in(&s.paths, "API_TOKEN"), "the sign-in is kept");

    assert_eq!(
        set_use(&s.paths, "API_TOKEN", Use::Oauth).unwrap(),
        Use::Key
    );
    assert_eq!(token_for(&s).await.unwrap(), "access-2");
    assert_eq!(profile_names(&s.paths), names(&["API_TOKEN"]));
    let err = err_text(set_use(&s.paths, "NOPE", Use::Key));
    assert!(err.contains("NOPE"), "{err}");
}

#[tokio::test]
async fn an_expiring_token_is_refreshed_and_the_rotated_refresh_token_saved() {
    let s = setup(|_| {}).await;
    login(&s.paths, "API_TOKEN", None, &browser, &quiet, &no_secret)
        .await
        .unwrap();
    edit_record(&s, expire);
    assert_eq!(token_for(&s).await.unwrap(), "access-3");
    assert_eq!(
        token_for(&s).await.unwrap(),
        "access-3",
        "the new token is kept"
    );
    // The rotated refresh token was saved: the next refresh uses it (the old one is spent).
    edit_record(&s, expire);
    assert_eq!(token_for(&s).await.unwrap(), "access-4");
    let idp = s.idp.lock().unwrap();
    assert_eq!(idp.refresh_calls, 2);
    assert!(idp.live_refresh.contains("refresh-4"));
}

#[tokio::test]
async fn concurrent_calls_refresh_once() {
    let s = setup(|idp| idp.refresh_delay_ms = 200).await;
    login(&s.paths, "API_TOKEN", None, &browser, &quiet, &no_secret)
        .await
        .unwrap();
    edit_record(&s, expire);
    let calls: Vec<_> = (0..6).map(|_| token_for(&s)).collect();
    let tokens = futures::future::join_all(calls).await;
    for t in tokens {
        assert_eq!(t.unwrap(), "access-3");
    }
    assert_eq!(s.idp.lock().unwrap().refresh_calls, 1);
}

/// Two processes (here: two refreshes that don't share the in-process single flight) hold the
/// profile's lock file in turn; the second rereads the file and uses the first one's token instead
/// of spending the rotated refresh token again (which this provider punishes by revoking it).
#[tokio::test]
async fn refreshes_in_two_processes_take_turns_on_the_lock_file() {
    let s = setup(|idp| idp.refresh_delay_ms = 200).await;
    login(&s.paths, "API_TOKEN", None, &browser, &quiet, &no_secret)
        .await
        .unwrap();
    edit_record(&s, expire);
    let config = config::require(&s.paths).unwrap();
    let profile = config.profiles["API_TOKEN"].clone();
    let source = KeySource::for_config(&config, &s.paths).unwrap();
    let dir = s.paths.oauth_dir();
    let (http_a, http_b) = (flow::http_client(), flow::http_client());
    let (a, b) = tokio::join!(
        refresh_locked(&dir, "API_TOKEN", &profile, source.clone(), false, &http_a),
        refresh_locked(&dir, "API_TOKEN", &profile, source.clone(), false, &http_b),
    );
    assert_eq!(a.unwrap().access_token, "access-3");
    assert_eq!(b.unwrap().access_token, "access-3");
    let idp = s.idp.lock().unwrap();
    assert_eq!(idp.refresh_calls, 1);
    assert!(idp.live_refresh.contains("refresh-3"), "not revoked");
}

#[tokio::test]
async fn a_revoked_sign_in_says_to_sign_in_again() {
    let s = setup(|_| {}).await;
    login(&s.paths, "API_TOKEN", None, &browser, &quiet, &no_secret)
        .await
        .unwrap();
    s.idp.lock().unwrap().live_refresh.clear();
    edit_record(&s, expire);
    let err = err_text(token_for(&s).await);
    assert!(err.contains("expired or was revoked"), "{err}");
    assert!(err.contains("AADSTS70000: The grant was revoked."), "{err}");
    assert!(!err.contains("Trace ID"), "only the first line: {err}");
    assert!(err.contains("utcp auth login API_TOKEN"), "{err}");
    assert!(!err.contains("refresh-"), "{err}");
}

#[tokio::test]
async fn without_a_refresh_token_an_expired_sign_in_names_offline_access() {
    let s = setup(|idp| idp.no_refresh_token = true).await;
    let sign_in = login(&s.paths, "API_TOKEN", None, &browser, &quiet, &no_secret)
        .await
        .unwrap();
    assert!(!sign_in.refresh_token);
    assert_eq!(token_for(&s).await.unwrap(), "access-2");
    edit_record(&s, expire);
    let err = err_text(token_for(&s).await);
    assert!(err.contains("offline_access"), "{err}");
    let st = status(&s.paths, Some("API_TOKEN")).await.unwrap();
    assert!(st.profiles[0]
        .problem
        .as_deref()
        .unwrap()
        .contains("offline_access"));
}

#[tokio::test]
async fn a_token_without_a_lifetime_is_used_until_refreshed_by_hand() {
    let s = setup(|idp| idp.expires_in = None).await;
    let sign_in = login(&s.paths, "API_TOKEN", None, &browser, &quiet, &no_secret)
        .await
        .unwrap();
    assert_eq!(sign_in.expires_at, None);
    assert_eq!(token_for(&s).await.unwrap(), "access-2");
    let refreshed = refresh_now(&s.paths, "API_TOKEN").await.unwrap();
    assert!(refreshed.refresh_token);
    assert_eq!(token_for(&s).await.unwrap(), "access-3");
}

#[tokio::test]
async fn a_changed_profile_or_a_logout_stops_the_old_token() {
    let s = setup(|_| {}).await;
    assert!(err_text(token_for(&s).await).contains("not signed in"));
    login(&s.paths, "API_TOKEN", None, &browser, &quiet, &no_secret)
        .await
        .unwrap();
    assert_eq!(token_for(&s).await.unwrap(), "access-2");

    // A logout ends it at once, also for a process that remembers the token (the daemon).
    assert!(logout(&s.paths, "API_TOKEN").await.unwrap());
    assert!(!logout(&s.paths, "API_TOKEN").await.unwrap());
    let err = err_text(token_for(&s).await);
    assert!(
        err.contains("not signed in") && err.contains("utcp auth login API_TOKEN"),
        "{err}"
    );

    login(&s.paths, "API_TOKEN", None, &browser, &quiet, &no_secret)
        .await
        .unwrap();
    assert_eq!(token_for(&s).await.unwrap(), "access-4");
    let text = std::fs::read_to_string(s.paths.oauth_file()).unwrap();
    std::fs::write(
        s.paths.oauth_file(),
        text.replace("\"api.read\", ", "\"api.write\", "),
    )
    .unwrap();
    let err = err_text(token_for(&s).await);
    assert!(err.contains("changed this profile"), "{err}");
}

#[tokio::test]
async fn a_device_code_sign_in_prints_the_servers_instructions() {
    let s = setup(|idp| idp.device_pending = 1).await;
    let said = Arc::new(Mutex::new(Vec::<String>::new()));
    let said2 = said.clone();
    let say = move |m: &str| said2.lock().unwrap().push(m.to_string());
    let no_browser = |_: &str| panic!("a device code sign-in opens no browser");
    let sign_in = login(
        &s.paths,
        "API_TOKEN",
        Some(Flow::DeviceCode),
        &no_browser,
        &say,
        &no_secret,
    )
    .await
    .unwrap();
    assert!(sign_in.refresh_token);
    assert!(said.lock().unwrap()[0].contains("enter the code ABCD-EFGH"));
    assert_eq!(token_for(&s).await.unwrap(), "access-1");
}

#[tokio::test]
async fn the_loopback_ignores_answers_without_this_sign_ins_state() {
    let s = setup(|_| {}).await;
    let open = |url: &str| {
        let url = url::Url::parse(url).unwrap();
        let redirect = url
            .query_pairs()
            .find(|(k, _)| k == "redirect_uri")
            .unwrap()
            .1
            .into_owned();
        let auth = url.to_string();
        tokio::spawn(async move {
            let client = crate::security::plain_client();
            // A page that guesses: wrong state, then another path. Neither ends the sign-in.
            let r = client
                .get(format!("{redirect}/?code=evil&state=guess"))
                .send()
                .await
                .unwrap();
            assert_eq!(r.status(), 400);
            let r = client
                .get(format!("{redirect}/favicon.ico"))
                .send()
                .await
                .unwrap();
            assert_eq!(r.status(), 404);
            let r = reqwest::get(auth).await.unwrap();
            assert_eq!(r.status(), 200);
            assert!(r.text().await.unwrap().contains("You can close this tab"));
        });
    };
    login(&s.paths, "API_TOKEN", None, &open, &quiet, &no_secret)
        .await
        .unwrap();
    assert_eq!(token_for(&s).await.unwrap(), "access-2");
}

#[tokio::test]
async fn a_refused_sign_in_reports_the_servers_reason() {
    let s = setup(|idp| idp.deny = true).await;
    let err = err_text(login(&s.paths, "API_TOKEN", None, &browser, &quiet, &no_secret).await);
    assert!(
        err.contains("sign-in was refused (access_denied: The user declined.)"),
        "{err}"
    );
    assert!(!store::token_path(&s.paths.oauth_dir(), "API_TOKEN").exists());
}

#[tokio::test]
async fn a_redirect_on_127_0_0_1_with_a_path_listens_there() {
    let s = setup(|_| {}).await;
    let text = std::fs::read_to_string(s.paths.oauth_file()).unwrap();
    std::fs::write(
        s.paths.oauth_file(),
        format!("{text}redirect_uri = \"http://127.0.0.1/callback\"\n"),
    )
    .unwrap();
    login(&s.paths, "API_TOKEN", None, &browser, &quiet, &no_secret)
        .await
        .unwrap();
    let redirect = s.idp.lock().unwrap().last_redirect_uri.clone().unwrap();
    assert!(
        redirect.starts_with("http://127.0.0.1:") && redirect.ends_with("/callback"),
        "{redirect}"
    );
}

#[tokio::test]
async fn names_without_a_profile_and_setups_without_oauth_toml_get_no_tokens() {
    let s = setup(|_| {}).await;
    let none = tokens_for_call(&s.paths, "api", &names(&["GITHUB_TOKEN"]))
        .await
        .unwrap();
    assert!(none.is_empty());
    std::fs::remove_file(s.paths.oauth_file()).unwrap();
    let none = tokens_for_call(&s.paths, "api", &names(&["API_TOKEN"]))
        .await
        .unwrap();
    assert!(none.is_empty());
    std::fs::write(s.paths.oauth_file(), "store = 1\n").unwrap();
    assert!(tokens_for_call(&s.paths, "api", &names(&["API_TOKEN"]))
        .await
        .unwrap()
        .is_empty());
    assert!(config_problem(&s.paths).unwrap().contains("oauth.toml"));
}

/// A profile named for one manual (`ONENOTE_API_TOKEN` for manual `onenote`) gives that manual its
/// own sign-in; every other manual still gets the shared `API_TOKEN` (found live on Gentoo, where the
/// shared token won and OneNote answered 401).
#[tokio::test]
async fn a_profile_named_for_the_manual_wins_over_the_shared_one() {
    let s = setup(|_| {}).await;
    let text = std::fs::read_to_string(s.paths.oauth_file()).unwrap();
    let own = text
        .split("[profiles.API_TOKEN]")
        .nth(1)
        .unwrap()
        .to_string();
    std::fs::write(
        s.paths.oauth_file(),
        format!("{text}\n[profiles.ONENOTE_API_TOKEN]{own}"),
    )
    .unwrap();
    login(&s.paths, "API_TOKEN", None, &browser, &quiet, &no_secret)
        .await
        .unwrap();
    login(
        &s.paths,
        "ONENOTE_API_TOKEN",
        None,
        &browser,
        &quiet,
        &no_secret,
    )
    .await
    .unwrap();
    let token = |manual: &'static str| {
        let paths = s.paths.clone();
        async move {
            tokens_for_call(&paths, manual, &names(&["API_TOKEN"]))
                .await
                .unwrap()
        }
    };
    assert_eq!(
        token("onenote").await,
        [("API_TOKEN".to_string(), "access-4".to_string())]
    );
    assert_eq!(
        token("mail").await,
        [("API_TOKEN".to_string(), "access-2".to_string())]
    );
}

/// Google wants the client secret even from a desktop client (measured live 2026-12-04:
/// "invalid_request: client_secret is missing."). `client_secret = "ask"` asks for it at sign-in, and
/// the token file keeps it (encrypted) for refreshes.
#[tokio::test]
async fn a_client_secret_is_asked_once_and_kept_for_refreshes() {
    let s = setup(|idp| idp.require_secret = Some("s3cret-value".into())).await;
    let err = err_text(login(&s.paths, "API_TOKEN", None, &browser, &quiet, &no_secret).await);
    assert!(err.contains("client_secret is missing"), "{err}");

    let text = std::fs::read_to_string(s.paths.oauth_file()).unwrap();
    std::fs::write(
        s.paths.oauth_file(),
        format!("{text}client_secret = \"ask\"\n"),
    )
    .unwrap();
    let asked = Arc::new(Mutex::new(Vec::<String>::new()));
    let asked2 = asked.clone();
    let ask = move |prompt: &str| -> Result<String> {
        asked2.lock().unwrap().push(prompt.to_string());
        Ok("  s3cret-value\n".to_string())
    };
    login(&s.paths, "API_TOKEN", None, &browser, &quiet, &ask)
        .await
        .unwrap();
    assert_eq!(*asked.lock().unwrap(), ["Client secret for API_TOKEN"]);
    let sealed = std::fs::read(store::token_path(&s.paths.oauth_dir(), "API_TOKEN")).unwrap();
    assert!(!String::from_utf8_lossy(&sealed).contains("s3cret"));

    // A refresh sends it again from the token file: no prompt. (The refused first attempt used up
    // one of the mock's numbers: code 1, then code 2 and access 3 at sign-in, access 4 now.)
    edit_record(&s, expire);
    assert_eq!(token_for(&s).await.unwrap(), "access-4");
    let shown = serde_json::to_string(&status(&s.paths, None).await.unwrap()).unwrap();
    assert!(!shown.contains("s3cret"), "{shown}");

    // An empty answer is refused before anything is sent.
    let empty = |_: &str| -> Result<String> { Ok("\n".into()) };
    let err = err_text(login(&s.paths, "API_TOKEN", None, &browser, &quiet, &empty).await);
    assert!(err.contains("no client secret was entered"), "{err}");
}

#[tokio::test]
async fn a_client_secret_can_come_from_the_secret_sources() {
    let s = setup(|idp| idp.require_secret = Some("s3cret-value".into())).await;
    let text = std::fs::read_to_string(s.paths.oauth_file()).unwrap();
    std::fs::write(
        s.paths.oauth_file(),
        format!("{text}client_secret = \"${{TEST_OAUTH_CLIENT_SECRET}}\"\n"),
    )
    .unwrap();
    // Not set anywhere: fails before the browser opens.
    let never = |_: &str| panic!("no browser before the secret is found");
    let err = err_text(login(&s.paths, "API_TOKEN", None, &never, &quiet, &no_secret).await);
    assert!(
        err.contains("${TEST_OAUTH_CLIENT_SECRET}") && err.contains("not set"),
        "{err}"
    );

    std::fs::write(&s.paths.env_file, "TEST_OAUTH_CLIENT_SECRET=s3cret-value\n").unwrap();
    login(&s.paths, "API_TOKEN", None, &browser, &quiet, &no_secret)
        .await
        .unwrap();
    edit_record(&s, expire);
    assert_eq!(token_for(&s).await.unwrap(), "access-3");
}

#[test]
fn freshness_keeps_a_margin_of_five_minutes_or_half_the_lifetime() {
    let at = |obtained_at, expires_at| TokenRecord {
        obtained_at,
        expires_at,
        ..store::test_support::record("t")
    };
    let now = 1_000_000;
    assert!(is_fresh(&at(now, Some(now + 3600)), now));
    assert!(is_fresh(&at(now - 3000, Some(now + 301)), now));
    assert!(!is_fresh(&at(now - 3000, Some(now + 299)), now));
    // A 2-minute token is fresh for its first minute.
    assert!(is_fresh(&at(now - 50, Some(now + 70)), now));
    assert!(!is_fresh(&at(now - 70, Some(now + 50)), now));
    assert!(is_fresh(&at(now, None), now));
}
