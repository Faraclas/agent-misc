//! Minimal blocking HTTP layer. Spec download takes a `Transport` so offline tests run without network access.

use std::time::Duration;

pub struct Request {
    pub method: &'static str,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<Vec<u8>>,
}

pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Response {
    pub fn header(&self, name: &str) -> Option<&str> {
        let name = name.to_ascii_lowercase();
        self.headers
            .iter()
            .find(|(k, _)| *k == name)
            .map(|(_, v)| v.as_str())
    }
}

pub type Transport = Box<dyn FnMut(&Request) -> Result<Response, String>>;

/// Microsoft Graph's v1.0 OpenAPI YAML is ~45 MB; cap runaway downloads at 256 MB.
const BODY_LIMIT: u64 = 256 * 1024 * 1024;

fn with_headers<B>(
    mut builder: ureq::RequestBuilder<B>,
    headers: &[(String, String)],
) -> ureq::RequestBuilder<B> {
    for (k, v) in headers {
        builder = builder.header(k, v);
    }
    builder
}

pub fn ureq_transport() -> Transport {
    let tls = ureq::tls::TlsConfig::builder()
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        // aws-lc-rs with X25519MLKEM768 first (rustls `prefer-post-quantum`).
        .unversioned_rustls_crypto_provider(std::sync::Arc::new(
            rustls::crypto::aws_lc_rs::default_provider(),
        ))
        .build();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(tls)
        .timeout_global(Some(Duration::from_secs(120)))
        .http_status_as_error(false)
        .build()
        .into();
    Box::new(move |req: &Request| {
        let (url, h) = (&req.url, &req.headers);
        let body = req.body.as_deref().unwrap_or(&[]);
        let sent = match req.method {
            "OPTIONS" => with_headers(agent.options(url), h).call(),
            "DELETE" => with_headers(agent.delete(url), h).call(),
            "POST" => with_headers(agent.post(url), h).send(body),
            "PUT" => with_headers(agent.put(url), h).send(body),
            "PATCH" => with_headers(agent.patch(url), h).send(body),
            _ => with_headers(agent.get(url), h).call(),
        };
        let mut resp = sent.map_err(|e| e.to_string())?;
        let status = resp.status().as_u16();
        let headers = resp
            .headers()
            .iter()
            .map(|(k, v)| {
                (
                    k.as_str().to_ascii_lowercase(),
                    v.to_str().unwrap_or("").to_string(),
                )
            })
            .collect();
        let body = resp
            .body_mut()
            .with_config()
            .limit(BODY_LIMIT)
            .read_to_vec()
            .map_err(|e| e.to_string())?;
        Ok(Response {
            status,
            headers,
            body,
        })
    })
}
