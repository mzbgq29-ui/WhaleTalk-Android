//! Bounded, loopback-only AstrBot/SnowLuma adapter. Tokens never reach events.
use crate::error::{HostError, Result};
use crate::events::EventBus;
use futures_util::StreamExt;
use reqwest::{Client, Method, Url};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::RwLock;
use tokio_util::sync::CancellationToken;

const MAX_JSON: usize = 4 * 1024 * 1024;
const MAX_SSE_LINE: usize = 256 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum StudioService {
    AstrBot,
    SnowLuma,
}

#[derive(Clone)]
pub struct StudioApi {
    client: Client,
    origins: Arc<RwLock<HashMap<StudioService, Url>>>,
    tokens: Arc<RwLock<HashMap<StudioService, AccessToken>>>,
}
#[derive(Clone)]
struct AccessToken {
    value: String,
    expires_at: u64,
}
impl fmt::Debug for StudioApi {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StudioApi").finish_non_exhaustive()
    }
}

impl StudioApi {
    pub fn new() -> Result<Self> {
        let client = Client::builder()
            .no_proxy()
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(180))
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        Ok(Self::with_client(client))
    }
    pub fn with_client(client: Client) -> Self {
        Self {
            client,
            origins: Arc::new(RwLock::new(HashMap::new())),
            tokens: Arc::new(RwLock::new(HashMap::new())),
        }
    }
    pub async fn set_origin(&self, service: StudioService, origin: &str) -> Result<()> {
        self.origins
            .write()
            .await
            .insert(service, loopback_origin(origin)?);
        Ok(())
    }
    async fn url(&self, service: StudioService, path: &str) -> Result<Url> {
        validate_api_path(path)?;
        let origins = self.origins.read().await;
        let origin = origins
            .get(&service)
            .ok_or_else(|| HostError::NotReady("loopback endpoint not configured".into()))?;
        origin
            .join(path)
            .map_err(|_| HostError::message("invalid API path"))
    }
    pub async fn set_token(&self, service: StudioService, token: impl Into<String>) -> Result<()> {
        let token = token.into();
        if token.is_empty()
            || token.len() > 8192
            || token.chars().any(|c| c.is_control() || c.is_whitespace())
        {
            return Err(HostError::message("invalid service token"));
        }
        self.tokens.write().await.insert(
            service,
            AccessToken {
                value: token,
                expires_at: epoch_secs() + 50 * 60,
            },
        );
        Ok(())
    }
    async fn token(&self, service: StudioService) -> Option<String> {
        let mut tokens = self.tokens.write().await;
        if tokens
            .get(&service)
            .is_some_and(|t| t.expires_at <= epoch_secs())
        {
            tokens.remove(&service);
        }
        tokens.get(&service).map(|t| t.value.clone())
    }
    pub async fn login(&self, username: &str, password: &str, code: &str) -> Result<Value> {
        let mut result = self
            .request(
                StudioService::AstrBot,
                "/api/auth/login",
                Method::POST,
                Some(json!({"username":username,"password":password,"code":code})),
            )
            .await?;
        let token = result["data"]["token"].as_str().ok_or_else(|| {
            HostError::NotReady("AstrBot requires authentication or account setup".into())
        })?;
        self.set_token(StudioService::AstrBot, token).await?;
        if let Some(data) = result.get_mut("data").and_then(Value::as_object_mut) {
            data.remove("token");
        }
        Ok(result)
    }
    pub async fn get(&self, service: StudioService, path: &str) -> Result<Value> {
        self.request(service, path, Method::GET, None).await
    }
    pub async fn post(&self, service: StudioService, path: &str, body: Value) -> Result<Value> {
        self.request(service, path, Method::POST, Some(body)).await
    }
    pub async fn request(
        &self,
        service: StudioService,
        path: &str,
        method: Method,
        body: Option<Value>,
    ) -> Result<Value> {
        let mut request = self.client.request(method, self.url(service, path).await?);
        if let Some(token) = self.token(service).await {
            request = request.bearer_auth(token);
        }
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request.send().await?;
        if response.status() == reqwest::StatusCode::UNAUTHORIZED {
            self.tokens.write().await.remove(&service);
            return Err(HostError::NotReady("服务登录已过期，请重新登录".into()));
        }
        if !response.status().is_success() {
            return Err(HostError::message(format!(
                "service request failed ({})",
                response.status()
            )));
        }
        let bytes = bounded_response(response, MAX_JSON).await?;
        let value: Value = serde_json::from_slice(&bytes)?;
        if value
            .get("status")
            .is_some_and(|s| s != "ok" && s != "success")
            || value.get("success") == Some(&Value::Bool(false))
        {
            return Err(HostError::message(whaletalk_core::redactor::redact(
                value["message"]
                    .as_str()
                    .unwrap_or("service request failed"),
            )));
        }
        Ok(value)
    }

    /// Returns after HTTP headers validate. The caller inserts the cancellation
    /// token before exposing acceptance to the client.
    pub async fn send_chat(
        &self,
        session: &str,
        text: &str,
        events: &EventBus,
    ) -> Result<CancellationToken> {
        let token = self
            .token(StudioService::AstrBot)
            .await
            .ok_or_else(|| HostError::NotReady("AstrBot authentication is required".into()))?;
        let response = self
            .client
            .post(self.url(StudioService::AstrBot, "/api/chat/send").await?)
            .bearer_auth(token)
            .header("Accept", "text/event-stream")
            .json(&json!({"session_id":session,"message":text,"locale":"zh-CN"}))
            .send()
            .await?;
        if !response.status().is_success()
            || !response
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .is_some_and(|v| v.starts_with("text/event-stream"))
        {
            return Err(HostError::message(
                "chat endpoint did not return an event stream",
            ));
        }
        let cancel = CancellationToken::new();
        let child = cancel.clone();
        let session = session.to_owned();
        let events = events.clone();
        tokio::spawn(async move {
            let mut stream = response.bytes_stream();
            let mut decoder = SseDecoder::default();
            let mut total = 0;
            let result = async {
                loop {
                    let item = tokio::select! { _ = child.cancelled() => return Ok::<(), HostError>(()), value = stream.next() => value };
                    let Some(chunk) = item else { break; };
                    let chunk = chunk?; total += chunk.len();
                    if total > 16 * MAX_JSON { return Err(HostError::message("chat stream exceeds size limit")); }
                    for value in decoder.push(&chunk)? { events.emit("chat:event", json!({"session":session,"data":value})); }
                }
                for value in decoder.push(b"\n\n")? { events.emit("chat:event", json!({"session":session,"data":value})); }
                Ok(())
            }.await;
            if let Err(error) = result {
                events.emit(
                    "chat:event",
                    json!({"session":session,"error":crate::commands::safe_error(error)}),
                );
            }
            events.emit(
                "chat:event",
                json!({"session":session,"done":true,"cancelled":child.is_cancelled()}),
            );
            child.cancel();
        });
        Ok(cancel)
    }
}

#[derive(Default)]
struct SseDecoder {
    buffer: Vec<u8>,
    data: Vec<String>,
}
impl SseDecoder {
    fn push(&mut self, bytes: &[u8]) -> Result<Vec<Value>> {
        let mut output = Vec::new();
        for &byte in bytes {
            if byte != b'\n' {
                self.buffer.push(byte);
                if self.buffer.len() > MAX_SSE_LINE {
                    return Err(HostError::message("SSE line exceeds limit"));
                }
                continue;
            }
            let line = String::from_utf8(std::mem::take(&mut self.buffer))
                .map_err(|_| HostError::message("invalid SSE UTF-8"))?;
            let line = line.trim_end_matches('\r');
            if line.is_empty() {
                if !self.data.is_empty() {
                    let text = std::mem::take(&mut self.data).join("\n");
                    if text.trim() != "[DONE]" {
                        output.push(serde_json::from_str(&text)?);
                    }
                }
            } else if let Some(data) = line.strip_prefix("data:") {
                self.data
                    .push(data.strip_prefix(' ').unwrap_or(data).into());
                if self.data.iter().map(String::len).sum::<usize>() > MAX_SSE_LINE {
                    return Err(HostError::message("SSE event exceeds limit"));
                }
            }
        }
        Ok(output)
    }
}

pub async fn bounded_response(response: reqwest::Response, maximum: usize) -> Result<Vec<u8>> {
    if response
        .content_length()
        .is_some_and(|size| size > maximum as u64)
    {
        return Err(HostError::message("HTTP response exceeds limit"));
    }
    let mut stream = response.bytes_stream();
    let mut bytes = Vec::new();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk?;
        if bytes.len().saturating_add(chunk.len()) > maximum {
            return Err(HostError::message("HTTP response exceeds limit"));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

pub fn loopback_origin(value: &str) -> Result<Url> {
    let url = Url::parse(value).map_err(|_| HostError::message("invalid service origin"))?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str() != Some("127.0.0.1")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || url.path() != "/"
    {
        return Err(HostError::message(
            "service origins must be bare loopback URLs",
        ));
    }
    Ok(url)
}
fn validate_api_path(path: &str) -> Result<()> {
    let route = path.split('?').next().unwrap_or_default();
    if !route.starts_with("/api/")
        || path.contains(['\\', '\n', '\r', '#'])
        || route.contains('%')
        || route.contains("..")
    {
        return Err(HostError::message("invalid loopback API path"));
    }
    Ok(())
}
fn epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |v| v.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn loopback_validation_blocks_redirect_targets_and_credentials() {
        assert!(loopback_origin("http://127.0.0.1:6185").is_ok());
        for v in [
            "https://example.com",
            "http://localhost:6185",
            "http://127.0.0.1:6185/api",
            "http://user@127.0.0.1:6185",
        ] {
            assert!(loopback_origin(v).is_err());
        }
        for v in ["//host/api", "/api/../secret", "/api/%2e%2e/secret"] {
            assert!(validate_api_path(v).is_err());
        }
    }
    #[tokio::test]
    async fn credentials_expire_without_debug_exposure() {
        let api = StudioApi::new().unwrap();
        api.set_token(StudioService::AstrBot, "private-value")
            .await
            .unwrap();
        assert!(!format!("{api:?}").contains("private-value"));
        api.tokens
            .write()
            .await
            .get_mut(&StudioService::AstrBot)
            .unwrap()
            .expires_at = 0;
        assert!(api.token(StudioService::AstrBot).await.is_none());
    }
    #[test]
    fn sse_reassembles_utf8_chunks_multiline_data_and_done() {
        let mut decoder = SseDecoder::default();
        let bytes = "data: {\"text\":\"鲸语\"}\r\n\r\n".as_bytes();
        let mut values = Vec::new();
        for byte in bytes {
            values.extend(decoder.push(&[*byte]).unwrap());
        }
        assert_eq!(values, vec![json!({"text":"鲸语"})]);
        assert!(decoder.push(b"data: [DONE]\n\n").unwrap().is_empty());
        assert_eq!(
            decoder
                .push(b"data: {\n data ignored\ndata: \"n\":1}\n\n")
                .unwrap(),
            vec![json!({"n":1})]
        );
    }
    #[test]
    fn sse_memory_is_bounded() {
        assert!(SseDecoder::default()
            .push(&vec![b'x'; MAX_SSE_LINE + 1])
            .is_err());
    }
}
