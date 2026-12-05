pub mod graphql;
pub mod rest;

use std::sync::{Arc, RwLock};
use std::time::Duration;

use chrono::{DateTime, Utc};
use reqwest::header::{
    HeaderMap, HeaderName, HeaderValue, ACCEPT, AUTHORIZATION, IF_NONE_MATCH, USER_AGENT,
};
use reqwest::{Client, Response, StatusCode};
use serde::de::DeserializeOwned;

use crate::error::{AppError, AppResult};

pub const GITHUB_API_BASE: &str = "https://api.github.com";
pub const GITHUB_GRAPHQL_URL: &str = "https://api.github.com/graphql";
const APP_USER_AGENT: &str = "gh-board/0.1.0";
const GITHUB_API_VERSION: &str = "2022-11-28";

/// Tracked GitHub API rate-limit telemetry parsed from response headers.
#[derive(Debug, Clone, Default)]
pub struct RateLimitInfo {
    pub remaining: Option<u32>,
    pub limit: Option<u32>,
    pub reset_at: Option<String>,
}

/// Outcome of a conditional `If-None-Match` REST GET request.
#[derive(Debug)]
pub enum ConditionalResponse<T> {
    NotModified,
    Modified { data: T, etag: Option<String> },
}

/// Shared GitHub REST & GraphQL HTTP client with ETag and rate-limit tracking.
#[derive(Clone)]
pub struct GitHubClient {
    http: Client,
    no_redirect_http: Client,
    rate_limit: Arc<RwLock<RateLimitInfo>>,
}

impl GitHubClient {
    pub fn new() -> AppResult<Self> {
        let mut default_headers = HeaderMap::new();
        default_headers.insert(USER_AGENT, HeaderValue::from_static(APP_USER_AGENT));
        default_headers.insert(
            HeaderName::from_static("x-github-api-version"),
            HeaderValue::from_static(GITHUB_API_VERSION),
        );

        let http = Client::builder()
            .default_headers(default_headers)
            .timeout(Duration::from_secs(30))
            .build()?;

        let mut media_headers = HeaderMap::new();
        media_headers.insert(USER_AGENT, HeaderValue::from_static(APP_USER_AGENT));

        let no_redirect_http = Client::builder()
            .default_headers(media_headers)
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(30))
            .build()?;

        Ok(Self {
            http,
            no_redirect_http,
            rate_limit: Arc::new(RwLock::new(RateLimitInfo::default())),
        })
    }

    pub fn http(&self) -> &Client {
        &self.http
    }

    /// HTTP client with automatic redirects disabled for safe manual hop-by-hop image proxying.
    pub fn no_redirect_http(&self) -> &Client {
        &self.no_redirect_http
    }

    pub fn rate_limit(&self) -> RateLimitInfo {
        self.rate_limit
            .read()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub(crate) fn update_rate_limit(&self, headers: &HeaderMap) {
        let remaining = headers
            .get("x-ratelimit-remaining")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.parse::<u32>().ok());
        let limit = headers
            .get("x-ratelimit-limit")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.parse::<u32>().ok());
        let reset_at = headers
            .get("x-ratelimit-reset")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.parse::<i64>().ok())
            .and_then(|ts| DateTime::<Utc>::from_timestamp(ts, 0))
            .map(|dt| dt.to_rfc3339());

        if remaining.is_some() || limit.is_some() || reset_at.is_some() {
            if let Ok(mut guard) = self.rate_limit.write() {
                if remaining.is_some() {
                    guard.remaining = remaining;
                }
                if limit.is_some() {
                    guard.limit = limit;
                }
                if reset_at.is_some() {
                    guard.reset_at = reset_at;
                }
            }
        }
    }

    pub(crate) fn auth_header(token: &str) -> AppResult<HeaderValue> {
        HeaderValue::from_str(&format!("Bearer {}", token.trim()))
            .map_err(|e| AppError::Auth(format!("Invalid authorization token header: {e}")))
    }

    /// Performs a conditional REST GET using `If-None-Match` (`ETag`), returning
    /// `ConditionalResponse::NotModified` on `304 Not Modified` without consuming rate limit.
    pub async fn get_conditional_json<T: DeserializeOwned>(
        &self,
        token: &str,
        url: &str,
        etag: Option<&str>,
    ) -> AppResult<ConditionalResponse<T>> {
        let mut req = self
            .http
            .get(url)
            .header(AUTHORIZATION, Self::auth_header(token)?)
            .header(ACCEPT, "application/vnd.github+json");

        if let Some(tag) = etag {
            if let Ok(val) = HeaderValue::from_str(tag) {
                req = req.header(IF_NONE_MATCH, val);
            }
        }

        let resp = req.send().await?;
        self.update_rate_limit(resp.headers());

        if resp.status() == StatusCode::NOT_MODIFIED {
            return Ok(ConditionalResponse::NotModified);
        }

        let new_etag = resp
            .headers()
            .get("etag")
            .and_then(|v| v.to_str().ok())
            .map(ToOwned::to_owned);

        let data: T = self.parse_json_response(resp).await?;
        Ok(ConditionalResponse::Modified {
            data,
            etag: new_etag,
        })
    }

    pub(crate) async fn parse_json_response<T: DeserializeOwned>(
        &self,
        resp: Response,
    ) -> AppResult<T> {
        let status = resp.status();
        self.update_rate_limit(resp.headers());

        if status == StatusCode::FORBIDDEN || status == StatusCode::TOO_MANY_REQUESTS {
            let remaining = resp
                .headers()
                .get("x-ratelimit-remaining")
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.parse::<u32>().ok());
            if remaining == Some(0) || status == StatusCode::TOO_MANY_REQUESTS {
                return Err(AppError::RateLimited {
                    reset_at: self.rate_limit().reset_at,
                });
            }
        }

        if !status.is_success() {
            let text = resp.text().await.unwrap_or_default();
            let message = serde_json::from_str::<serde_json::Value>(&text)
                .ok()
                .and_then(|v| v.get("message").and_then(|m| m.as_str()).map(ToOwned::to_owned))
                .unwrap_or(text);
            return Err(AppError::GitHubApi {
                status: status.as_u16(),
                message,
            });
        }

        Ok(resp.json::<T>().await?)
    }
}
