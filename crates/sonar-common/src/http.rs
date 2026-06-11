//! Shared scaffolding for talking to a sonar server over HTTP: base-URL
//! normalization, path joining, and bearer-token auth. Request/response
//! semantics stay with each caller (the CLI parses error bodies for humans;
//! the server's upstream transport maps failures to its own error type).

/// A `reqwest` client bound to one server: a normalized base URL plus an
/// optional bearer token applied to every request.
pub struct ApiClient {
    client: reqwest::Client,
    base_url: String,
    api_key: Option<String>,
}

impl ApiClient {
    pub fn new(base_url: String, api_key: Option<String>) -> Self {
        ApiClient {
            client: reqwest::Client::new(),
            base_url: base_url.trim_end_matches('/').to_string(),
            api_key,
        }
    }

    /// An authenticated GET request to `path` (relative to the base URL).
    pub fn get(&self, path: &str) -> reqwest::RequestBuilder {
        self.authenticate(self.client.get(self.url(path)))
    }

    /// An authenticated POST request to `path` (relative to the base URL).
    pub fn post(&self, path: &str) -> reqwest::RequestBuilder {
        self.authenticate(self.client.post(self.url(path)))
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.base_url, path)
    }

    fn authenticate(&self, request: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        match &self.api_key {
            Some(api_key) => request.bearer_auth(api_key),
            None => request,
        }
    }
}
