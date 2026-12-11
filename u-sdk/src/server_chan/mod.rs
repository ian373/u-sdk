//! ServerChan Max 推送客户端。
//!
//! [官方文档](https://doc.max.ft07.com/)

use std::time::Duration;

use bon::{Builder, bon};
use reqwest::header::{AUTHORIZATION, HeaderValue, RETRY_AFTER};
use reqwest::{StatusCode, Url};
use serde::{Deserialize, Serialize};

const MAX_DESCRIPTION_BYTES: usize = 32 * 1024;
const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(thiserror::Error, Debug)]
pub enum Error {
    #[error("invalid ServerChan Max SendKey")]
    InvalidSendKey,
    #[error("the message title must contain a non-whitespace character")]
    InvalidTitle,
    #[error("the message description exceeds 32 KiB")]
    DescriptionTooLong,
    #[error("failed to initialize the HTTPS client")]
    ClientBuild,
    #[error("the ServerChan Max request timed out")]
    Timeout,
    #[error("the ServerChan Max request failed")]
    Transport,
    #[error("ServerChan Max rate limited the request (HTTP 429, kind: {kind:?})")]
    RateLimited {
        kind: RateLimitKind,
        retry_after: Option<Duration>,
        request_id: Option<String>,
    },
    #[error("ServerChan Max rejected the request (HTTP {status}, code: {code:?})")]
    Api {
        status: StatusCode,
        code: ApiErrorCode,
        request_id: Option<String>,
    },
    #[error("unexpected ServerChan Max response (HTTP {status})")]
    Http {
        status: StatusCode,
        retry_after: Option<Duration>,
        request_id: Option<String>,
    },
    #[error("invalid ServerChan Max success response")]
    InvalidResponse { request_id: Option<String> },
}

/// 服务端报告的限流类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RateLimitKind {
    /// 账号每分钟发送额度。
    Account,
    /// SendKey 触发防火墙限流。
    SendKey,
    /// IP 触发防火墙限流。
    Ip,
    /// 响应未提供可识别的限流类型。
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApiErrorCode {
    InvalidTitle,
    InvalidBody,
    Validation,
    InvalidKey,
    HostMismatch,
    KeyDisabled,
    Banned,
    Forbidden,
}

/// Max 已受理推送，消息 ID 可用于追踪投递。
#[derive(Debug)]
pub struct SendResponse {
    pub message_id: String,
    pub request_id: Option<String>,
}

#[derive(Deserialize)]
struct SendResponseBody {
    message_id: String,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum ErrorBody {
    Api {
        #[serde(alias = "error")]
        code: ApiErrorCode,
    },
    RateLimit {
        #[serde(alias = "error")]
        code: RateLimitCode,
        scope: Option<String>,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum RateLimitCode {
    RateLimited,
    TooManyRequests,
}

/// 要发送的推送消息。
#[derive(Builder, Serialize)]
pub struct Message<'a> {
    #[builder(start_fn)]
    #[serde(skip_serializing)]
    client: &'a Client,
    #[builder(field)]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tags: Vec<&'a str>,
    /// 推送标题。
    title: &'a str,
    /// 推送正文，支持 Markdown。
    #[serde(rename = "desp", skip_serializing_if = "Option::is_none")]
    description: Option<&'a str>,
    /// 通知栏摘要。
    #[serde(skip_serializing_if = "Option::is_none")]
    short: Option<&'a str>,
}

impl<'a, S: message_builder::State> MessageBuilder<'a, S> {
    /// 追加标签，Max 会去重并最多保留 10 个。
    pub fn tags(mut self, tags: impl IntoIterator<Item = &'a str>) -> Self {
        self.tags.extend(tags);
        self
    }
}

/// 使用同一把 Max SendKey 发送推送。
pub struct Client {
    endpoint: Url,
    authorization: HeaderValue,
    http_client: reqwest::Client,
}

#[bon]
impl Client {
    /// 使用 Max SendKey 构建客户端。省略 `timeout` 时，每次请求的总超时为 5 秒。
    #[builder]
    pub fn new(
        send_key: &str,
        #[builder(default = DEFAULT_REQUEST_TIMEOUT)] timeout: Duration,
    ) -> Result<Self, Error> {
        let (uid, _) = send_key
            .strip_prefix("scx-")
            .and_then(|key| key.split_once('-'))
            .filter(|(uid, secret)| {
                !uid.is_empty()
                    && uid.len() <= 63
                    && uid.bytes().all(|byte| byte.is_ascii_digit())
                    && secret.len() == 24
                    && secret.bytes().all(|byte| byte.is_ascii_alphanumeric())
            })
            .ok_or(Error::InvalidSendKey)?;
        let endpoint = Url::parse(&format!("https://{uid}.max.ft07.com/v1/send"))
            .map_err(|_| Error::InvalidSendKey)?;
        let mut authorization = HeaderValue::from_str(&format!("Bearer {send_key}"))
            .map_err(|_| Error::InvalidSendKey)?;
        authorization.set_sensitive(true);

        let http_client = reqwest::Client::builder()
            .https_only(true)
            .min_tls_version(reqwest::tls::Version::TLS_1_2)
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .timeout(timeout)
            .build()
            .map_err(|_| Error::ClientBuild)?;

        Ok(Self {
            endpoint,
            authorization,
            http_client,
        })
    }

    /// 构建一次推送请求。
    pub fn send_msg(&self) -> MessageBuilder<'_> {
        Message::builder(self)
    }
}

impl Message<'_> {
    /// 发送一次推送请求。超时后，服务端可能已受理。
    pub async fn send(&self) -> Result<SendResponse, Error> {
        if self.title.trim().is_empty() {
            return Err(Error::InvalidTitle);
        }
        if self
            .description
            .is_some_and(|description| description.len() > MAX_DESCRIPTION_BYTES)
        {
            return Err(Error::DescriptionTooLong);
        }

        let client = self.client;
        let response = client
            .http_client
            .post(client.endpoint.clone())
            .header(AUTHORIZATION, client.authorization.clone())
            .json(self)
            .send()
            .await
            .map_err(|error| request_error(error, None))?;
        let status = response.status();
        let request_id = response
            .headers()
            .get("x-request-id")
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);

        if status != StatusCode::OK {
            let retry_after = response
                .headers()
                .get(RETRY_AFTER)
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.parse().ok())
                .map(Duration::from_secs);
            let body = response.json().await.ok();
            return Err(classify_http_error(status, body, retry_after, request_id));
        }

        let SendResponseBody { message_id } = match response.json().await {
            Ok(body) => body,
            Err(error) => return Err(request_error(error, request_id)),
        };
        if message_id.is_empty() || !message_id.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(Error::InvalidResponse { request_id });
        }
        Ok(SendResponse {
            message_id,
            request_id,
        })
    }
}

fn classify_http_error(
    status: StatusCode,
    body: Option<ErrorBody>,
    retry_after: Option<Duration>,
    request_id: Option<String>,
) -> Error {
    match (status, body) {
        (StatusCode::TOO_MANY_REQUESTS, body) => {
            let kind = match body {
                Some(ErrorBody::RateLimit {
                    code: RateLimitCode::RateLimited,
                    ..
                }) => RateLimitKind::Account,
                Some(ErrorBody::RateLimit {
                    code: RateLimitCode::TooManyRequests,
                    scope,
                }) => match scope.as_deref() {
                    Some("sendkey") => RateLimitKind::SendKey,
                    Some("ip") => RateLimitKind::Ip,
                    _ => RateLimitKind::Unknown,
                },
                _ => RateLimitKind::Unknown,
            };
            Error::RateLimited {
                kind,
                retry_after,
                request_id,
            }
        }
        (status, Some(ErrorBody::Api { code })) if status.is_client_error() => Error::Api {
            status,
            code,
            request_id,
        },
        _ => Error::Http {
            status,
            retry_after,
            request_id,
        },
    }
}

fn request_error(error: reqwest::Error, request_id: Option<String>) -> Error {
    if error.is_timeout() {
        Error::Timeout
    } else if error.is_decode() {
        Error::InvalidResponse { request_id }
    } else {
        Error::Transport
    }
}

#[cfg(test)]
mod tests {
    use super::{ApiErrorCode, Duration, Error, RateLimitKind, StatusCode, classify_http_error};

    #[test]
    fn classifies_429_with_or_without_json() {
        let delay = Duration::from_secs(30);
        for (body, expected_kind) in [
            (r#"{"code":"rate_limited"}"#, RateLimitKind::Account),
            (
                r#"{"error":"too_many_requests","scope":"sendkey"}"#,
                RateLimitKind::SendKey,
            ),
            (
                r#"{"error":"too_many_requests","scope":"ip"}"#,
                RateLimitKind::Ip,
            ),
            ("", RateLimitKind::Unknown),
        ] {
            let error = classify_http_error(
                StatusCode::TOO_MANY_REQUESTS,
                serde_json::from_str(body).ok(),
                Some(delay),
                Some("trace-1".to_owned()),
            );
            assert!(
                matches!(
                    &error,
                    Error::RateLimited { kind, retry_after, request_id }
                        if *kind == expected_kind
                            && *retry_after == Some(delay)
                            && request_id.as_deref() == Some("trace-1")
                ),
                "{error:?}"
            );
        }
    }

    #[test]
    fn distinguishes_api_rejection_from_http_failure() {
        let error = classify_http_error(
            StatusCode::FORBIDDEN,
            serde_json::from_str(r#"{"error":"forbidden"}"#).ok(),
            None,
            Some("trace-2".to_owned()),
        );
        assert!(
            matches!(
                &error,
                Error::Api {
                    status: StatusCode::FORBIDDEN,
                    code: ApiErrorCode::Forbidden,
                    request_id,
                } if request_id.as_deref() == Some("trace-2")
            ),
            "{error:?}"
        );

        let delay = Duration::from_secs(5);
        let error = classify_http_error(StatusCode::SERVICE_UNAVAILABLE, None, Some(delay), None);
        assert!(
            matches!(
                &error,
                Error::Http { status: StatusCode::SERVICE_UNAVAILABLE, retry_after, .. }
                    if *retry_after == Some(delay)
            ),
            "{error:?}"
        );
    }
}
