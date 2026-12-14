//! HTTP endpoint rules shared by the Worker and libSQL clients: one parse
//! of the base URL decides both where reqwest connects and whether TLS and
//! a budget are required, and response bodies are read with a size cap.

use crate::common::is_local_host;
use anomaly_target::TargetError;
use reqwest::Url;
use std::time::Duration;

/// Largest response body either client reads, in bytes.
pub const MAX_RESPONSE_BYTES: usize = 8 * 1024 * 1024;

/// A parsed base URL and whether it points off this machine.
#[derive(Debug, Clone)]
pub struct HttpEndpoint {
    url: Url,
    hosted: bool,
}

impl HttpEndpoint {
    /// Parse `raw` once with the same WHATWG parser reqwest uses. Accepts
    /// `https://`, `libsql://` (read as `https://`) and `http://` when the
    /// host is loopback. Userinfo, queries and fragments are refused: the
    /// credential travels in the bearer header only.
    pub fn parse(raw: &str) -> Result<Self, TargetError> {
        let malformed = || TargetError::Connection("malformed URL".into());
        let trimmed = raw.trim();
        let rewritten = match trimmed.get(..9) {
            Some(p) if p.eq_ignore_ascii_case("libsql://") => format!("https://{}", &trimmed[9..]),
            _ => trimmed.to_string(),
        };
        let url = Url::parse(&rewritten).map_err(|_| malformed())?;
        if !url.username().is_empty() || url.password().is_some() {
            return Err(TargetError::Connection(
                "URL must not carry credentials".into(),
            ));
        }
        if url.query().is_some() || url.fragment().is_some() {
            return Err(TargetError::Connection(
                "URL must not carry a query or fragment".into(),
            ));
        }
        let host = url
            .host_str()
            .filter(|h| !h.is_empty())
            .ok_or_else(malformed)?;
        let local = is_local_host(host);
        match url.scheme() {
            "https" => {}
            "http" if local => {}
            _ => return Err(TargetError::InsecureEndpoint),
        }
        Ok(HttpEndpoint {
            url,
            hosted: !local,
        })
    }

    /// Whether the host is not on this machine.
    pub fn hosted(&self) -> bool {
        self.hosted
    }

    /// The base URL with `path` appended to its path.
    pub fn join(&self, path: &str) -> Url {
        let mut u = self.url.clone();
        let base = u.path().trim_end_matches('/').to_string();
        u.set_path(&format!("{base}{path}"));
        u
    }

    /// A client for this endpoint: https only when hosted, no redirects
    /// (a redirect could carry the bearer secret elsewhere).
    pub fn client(&self) -> Result<reqwest::Client, TargetError> {
        reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .https_only(self.hosted)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| TargetError::Connection(e.without_url().to_string()))
    }
}

/// Why a response body could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BodyError {
    /// More than the cap was sent.
    TooLarge,
    /// The connection failed while reading.
    Io(String),
}

impl std::fmt::Display for BodyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BodyError::TooLarge => write!(f, "response above {MAX_RESPONSE_BYTES} bytes"),
            BodyError::Io(e) => f.write_str(e),
        }
    }
}

/// Read a response body chunk by chunk, stopping past `max` bytes.
pub async fn read_capped(mut resp: reqwest::Response, max: usize) -> Result<Vec<u8>, BodyError> {
    if resp
        .content_length()
        .is_some_and(|n| usize::try_from(n).map_or(true, |n| n > max))
    {
        return Err(BodyError::TooLarge);
    }
    let mut body = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| BodyError::Io(e.without_url().to_string()))?
    {
        if body.len() + chunk.len() > max {
            return Err(BodyError::TooLarge);
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hosted(raw: &str) -> Result<bool, TargetError> {
        HttpEndpoint::parse(raw).map(|e| e.hosted())
    }

    #[test]
    fn plain_forms() {
        assert!(!hosted("http://127.0.0.1:9/").unwrap());
        assert!(!hosted("http://localhost:8787").unwrap());
        assert!(!hosted("http://[::1]:8787/").unwrap());
        assert!(!hosted("https://127.0.0.1/").unwrap());
        assert!(hosted("https://x.example/").unwrap());
        assert!(hosted("libsql://db-org.turso.io").unwrap());
        assert!(hosted("LIBSQL://db-org.turso.io").unwrap());
        assert!(matches!(
            hosted("http://x.example/"),
            Err(TargetError::InsecureEndpoint)
        ));
        assert!(hosted("garbage").is_err());
        assert!(matches!(
            hosted("ftp://127.0.0.1/"),
            Err(TargetError::InsecureEndpoint)
        ));
    }

    #[test]
    fn backslash_authority_is_not_local() {
        // WHATWG URL treats `\` as `/` in special schemes, so the host is
        // evil.example and `@127.0.0.1:8787` is path. The old splitter
        // judged this local and allowed plain http with the secret.
        let raw = "http://evil.example\\@127.0.0.1:8787";
        assert!(matches!(hosted(raw), Err(TargetError::InsecureEndpoint)));
        let ep = HttpEndpoint::parse("https://evil.example\\@127.0.0.1:8787").unwrap();
        assert!(ep.hosted());
        assert_eq!(ep.join("/v1/txn").host_str(), Some("evil.example"));
        // The mirror image is local, and reqwest connects to loopback too.
        let ep = HttpEndpoint::parse("http://127.0.0.1\\@evil.example/").unwrap();
        assert!(!ep.hosted());
        assert_eq!(ep.join("/v1/txn").host_str(), Some("127.0.0.1"));
    }

    #[test]
    fn tricky_forms() {
        // Userinfo is refused outright, local or not.
        for raw in [
            "http://evil.example@127.0.0.1:8787/",
            "http://127.0.0.1@evil.example/",
            "https://u:p@x.example/",
        ] {
            assert!(
                matches!(hosted(raw), Err(TargetError::Connection(_))),
                "{raw}"
            );
        }
        // Uppercase scheme and host are normalised by the parser.
        assert!(!hosted("HTTP://LOCALHOST:8787").unwrap());
        assert!(hosted("HTTPS://X.EXAMPLE").unwrap());
        // Percent-encoded host decodes to what reqwest will connect to.
        assert!(!hosted("http://%6c%6fcalhost:8787/").unwrap());
        assert!(matches!(
            hosted("http://%65vil.example/"),
            Err(TargetError::InsecureEndpoint)
        ));
        // Numeric IPv4 forms are canonicalised before the loopback check.
        assert!(!hosted("http://0x7f.1/").unwrap());
        assert!(!hosted("http://2130706433/").unwrap());
        // A trailing dot is a different name: treated as hosted.
        assert!(matches!(
            hosted("http://localhost./"),
            Err(TargetError::InsecureEndpoint)
        ));
        assert!(matches!(
            hosted("http://[::ffff:203.0.113.5]/"),
            Err(TargetError::InsecureEndpoint)
        ));
        assert!(matches!(
            hosted("http://127.0.0.1/?x=1"),
            Err(TargetError::Connection(_))
        ));
        assert!(matches!(
            hosted("http://127.0.0.1/#f"),
            Err(TargetError::Connection(_))
        ));
    }

    #[test]
    fn join_and_client() {
        let ep = HttpEndpoint::parse("http://127.0.0.1:8787/base/").unwrap();
        assert_eq!(
            ep.join("/v1/txn").as_str(),
            "http://127.0.0.1:8787/base/v1/txn"
        );
        let ep = HttpEndpoint::parse("libsql://db.example").unwrap();
        assert_eq!(
            ep.join("/v2/pipeline").as_str(),
            "https://db.example/v2/pipeline"
        );
        assert!(ep.client().is_ok());
        assert!(BodyError::TooLarge.to_string().contains("8388608"));
        assert_eq!(BodyError::Io("x".into()).to_string(), "x");
    }
}
