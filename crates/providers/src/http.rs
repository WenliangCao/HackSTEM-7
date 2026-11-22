use std::fmt;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum HttpMethod {
    Get,
    Post,
}

#[derive(Clone, PartialEq, Eq)]
pub struct HttpRequest {
    pub method: HttpMethod,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<Vec<u8>>,
}

impl fmt::Debug for HttpRequest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let headers: Vec<(&str, &str)> = self
            .headers
            .iter()
            .map(|(name, value)| {
                (
                    name.as_str(),
                    if is_safe_debug_header(name) {
                        value.as_str()
                    } else {
                        "***"
                    },
                )
            })
            .collect();
        formatter
            .debug_struct("HttpRequest")
            .field("method", &self.method)
            .field("url", &self.url)
            .field("headers", &headers)
            .field("body", &self.body)
            .finish()
    }
}

fn is_safe_debug_header(name: &str) -> bool {
    [
        "accept",
        "accept-encoding",
        "accept-language",
        "anthropic-version",
        "cache-control",
        "content-length",
        "content-type",
        "user-agent",
    ]
    .iter()
    .any(|header| name.eq_ignore_ascii_case(header))
}

impl HttpRequest {
    pub fn get(url: impl Into<String>) -> Self {
        Self {
            method: HttpMethod::Get,
            url: url.into(),
            headers: Vec::new(),
            body: None,
        }
    }

    pub fn post_json(url: impl Into<String>, body: Vec<u8>) -> Self {
        Self {
            method: HttpMethod::Post,
            url: url.into(),
            headers: vec![("Content-Type".to_owned(), "application/json".to_owned())],
            body: Some(body),
        }
    }

    pub fn with_header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub body: Vec<u8>,
}

impl HttpResponse {
    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }

    pub fn body_text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::HttpRequest;

    #[test]
    fn http_request_debug_redacts_auth_headers_and_keeps_regular_headers() {
        let request =
            HttpRequest::post_json("https://api.example.test/v1/messages", b"{}".to_vec())
                .with_header("authorization", "test-only-auth-secret")
                .with_header("X-API-KEY", "test-only-api-key")
                .with_header("x-Goog-Api-Key", "test-only-google-key")
                .with_header("Api-Key", "test-only-generic-key")
                .with_header("X-Auth-Token", "test-only-auth-token")
                .with_header("X-HackSTEM-Key", "test-only-mwe-key")
                .with_header("X-Token", "test-only-custom-token");

        let debug = format!("{request:?}");
        for secret in [
            "test-only-auth-secret",
            "test-only-api-key",
            "test-only-google-key",
            "test-only-generic-key",
            "test-only-auth-token",
            "test-only-mwe-key",
            "test-only-custom-token",
        ] {
            assert!(!debug.contains(secret));
        }
        assert!(debug.matches("***").count() >= 7);
        assert!(debug.contains("Content-Type"));
        assert!(debug.contains("application/json"));
        assert!(debug.contains("https://api.example.test/v1/messages"));
    }
}
