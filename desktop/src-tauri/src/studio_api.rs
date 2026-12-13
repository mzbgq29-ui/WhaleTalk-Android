//! Bounded, loopback-only AstrBot/SnowLuma adapter. Tokens never reach events.
use crate::error::{HostError, Result};
use crate::events::EventBus;
use crate::paths::{read_bounded, AppPaths};
use futures_util::StreamExt;
use reqwest::{Client, Method, Url};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::{Mutex, RwLock};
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
    paths: Option<AppPaths>,
    auth_lock: Arc<Mutex<()>>,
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
            paths: None,
            auth_lock: Arc::new(Mutex::new(())),
            origins: Arc::new(RwLock::new(HashMap::new())),
            tokens: Arc::new(RwLock::new(HashMap::new())),
        }
    }
    pub fn with_paths(mut self, paths: AppPaths) -> Self {
        self.paths = Some(paths);
        self
    }
    pub async fn clear_tokens(&self, service: StudioService) {
        self.tokens.write().await.remove(&service);
    }
    async fn authenticate(&self, service: StudioService) -> Result<String> {
        let _guard = self.auth_lock.lock().await;
        if let Some(token) = self.token(service).await {
            return Ok(token);
        }
        let paths = self
            .paths
            .as_ref()
            .ok_or_else(|| HostError::NotReady("本机服务尚未配置凭据".into()))?;
        match service {
            StudioService::AstrBot => {
                let account = crate::credentials::manage(paths, "read").await?;
                self.login_internal(
                    account["username"].as_str().unwrap_or_default(),
                    account["password"].as_str().unwrap_or_default(),
                    "",
                )
                .await?;
            }
            StudioService::SnowLuma => {
                let password = read_bounded(
                    &paths.persistent("snowluma").join("bootstrap-password"),
                    4096,
                )?;
                let password = std::str::from_utf8(&password)
                    .map_err(|_| HostError::message("SnowLuma 初始密码格式无效"))?
                    .trim();
                let response = self
                    .client
                    .post(self.url(service, "/api/login").await?)
                    .json(&json!({"password": password}))
                    .send()
                    .await
                    .map_err(|_| HostError::NotReady("SnowLuma 暂时无法连接".into()))?;
                let value = service_response(service, response).await?;
                let token = value["data"]["token"]
                    .as_str()
                    .or_else(|| value["token"].as_str())
                    .ok_or_else(|| HostError::NotReady("SnowLuma 登录失败".into()))?;
                self.set_token(service, token).await?;
            }
        }
        self.token(service)
            .await
            .ok_or_else(|| HostError::NotReady("本机服务未返回登录凭据".into()))
    }
    async fn invalidate(&self, service: StudioService, original: &str) {
        let mut tokens = self.tokens.write().await;
        if tokens
            .get(&service)
            .is_some_and(|token| token.value == original)
        {
            tokens.remove(&service);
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
        let _guard = self.auth_lock.lock().await;
        self.login_internal(username, password, code).await
    }
    async fn login_internal(&self, username: &str, password: &str, code: &str) -> Result<Value> {
        if username.is_empty() || username.len() > 256 || password.len() > 8192 || code.len() > 256
        {
            return Err(HostError::message("账号、密码或验证码长度无效"));
        }
        let response = self
            .client
            .post(self.url(StudioService::AstrBot, "/api/auth/login").await?)
            .json(&json!({"username": username, "password": password, "code": code}))
            .send()
            .await
            .map_err(|_| HostError::NotReady("AstrBot 暂时无法连接".into()))?;
        let value = service_response(StudioService::AstrBot, response)
            .await
            .map_err(|_| HostError::NotReady("登录失败，请检查账号、密码与验证码".into()))?;
        let data = &value["data"];
        let password_upgrade_required =
            data["password_upgrade_required"].as_bool().unwrap_or(false);
        let token = data["token"]
            .as_str()
            .ok_or_else(|| HostError::NotReady("AstrBot 未返回登录凭据".into()))?;
        self.set_token(StudioService::AstrBot, token).await?;
        Ok(json!({
            "authenticated": true,
            "change_pwd_hint": data["change_pwd_hint"].as_bool().unwrap_or(false),
            "password_upgrade_required": password_upgrade_required
        }))
    }
    pub async fn bot_login(&self, username: &str, password: &str, code: &str) -> Result<Value> {
        self.login(username, password, code).await
    }
    pub async fn bot_request(
        &self,
        method: &str,
        path: &str,
        payload: Option<Value>,
    ) -> Result<Value> {
        let value = self
            .request(StudioService::AstrBot, path, api_method(method)?, payload)
            .await?;
        Ok(value.get("data").cloned().unwrap_or(Value::Null))
    }
    pub async fn snowluma_request(
        &self,
        method: &str,
        path: &str,
        payload: Option<Value>,
    ) -> Result<Value> {
        self.request(StudioService::SnowLuma, path, api_method(method)?, payload)
            .await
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
        api_method(method.as_str())?;
        let url = self.url(service, path).await?;
        if matches!(
            path.split('?').next(),
            Some("/api/auth/login" | "/api/login")
        ) {
            return Err(HostError::message("请使用本机管理账号登录命令"));
        }
        if body
            .as_ref()
            .is_some_and(|value| value.to_string().len() > MAX_JSON)
        {
            return Err(HostError::message("请求内容超过 4 MiB 限制"));
        }
        for attempt in 0..2 {
            let token = self.authenticate(service).await?;
            let mut request = self
                .client
                .request(method.clone(), url.clone())
                .bearer_auth(&token);
            if let Some(body) = &body {
                request = request.json(body);
            }
            let response = request
                .send()
                .await
                .map_err(|_| HostError::NotReady("本机服务请求失败，请检查运行状态".into()))?;
            if response.status() == reqwest::StatusCode::UNAUTHORIZED {
                self.invalidate(service, &token).await;
                if attempt == 0 {
                    continue;
                }
                return Err(HostError::NotReady("本机服务认证已失效，请重新登录".into()));
            }
            return service_response(service, response).await;
        }
        Err(HostError::NotReady("本机服务认证已失效，请重新登录".into()))
    }
    pub async fn bot_upload(
        &self,
        path: &str,
        file_path: &Path,
        field_name: &str,
        extra_fields: &BTreeMap<String, String>,
    ) -> Result<Value> {
        let url = self.url(StudioService::AstrBot, path).await?;
        if matches!(path.split('?').next(), Some("/api/auth/login")) {
            return Err(HostError::message("请使用本机管理账号登录命令"));
        }
        let file_path = file_path.to_owned();
        let filename = file_path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| HostError::message("上传文件名无效"))?
            .to_owned();
        multipart_name(field_name)?;
        multipart_name(&filename)?;
        if extra_fields.len() > 64 {
            return Err(HostError::message("上传附加字段过大"));
        }
        let mut fields_size = 0_usize;
        for (key, value) in extra_fields {
            multipart_name(key)?;
            fields_size = fields_size
                .saturating_add(key.len())
                .saturating_add(value.len());
            if fields_size > 65536 {
                return Err(HostError::message("上传附加字段过大"));
            }
        }
        let bytes = tokio::task::spawn_blocking(move || read_bounded(&file_path, 64 * 1024 * 1024))
            .await??;
        let boundary = format!("WhaleTalk{}", uuid::Uuid::new_v4().simple());
        let mut body = Vec::new();
        for (key, value) in extra_fields {
            body.extend_from_slice(
                format!(
                    "--{boundary}\r\nContent-Disposition: form-data; \
                     name=\"{key}\"\r\n\r\n{value}\r\n"
                )
                .as_bytes(),
            );
        }
        body.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"{field_name}\"; \
                 filename=\"{filename}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
            )
            .as_bytes(),
        );
        body.extend_from_slice(&bytes);
        drop(bytes);
        body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        let request = self
            .client
            .post(url)
            .header(
                "Content-Type",
                format!("multipart/form-data; boundary={boundary}"),
            )
            .body(body);
        for attempt in 0..2 {
            let token = self.authenticate(StudioService::AstrBot).await?;
            let response = request
                .try_clone()
                .ok_or_else(|| HostError::message("无法重建上传请求"))?
                .bearer_auth(&token)
                .send()
                .await
                .map_err(|_| HostError::NotReady("文件上传失败，请检查运行状态".into()))?;
            if response.status() == reqwest::StatusCode::UNAUTHORIZED {
                self.invalidate(StudioService::AstrBot, &token).await;
                if attempt == 0 {
                    continue;
                }
                return Err(HostError::NotReady("本机服务认证已失效，请重新登录".into()));
            }
            let value = service_response(StudioService::AstrBot, response).await?;
            return Ok(value.get("data").cloned().unwrap_or(Value::Null));
        }
        Err(HostError::NotReady("本机服务认证已失效，请重新登录".into()))
    }

    /// Returns after HTTP headers validate. The caller inserts the cancellation
    /// token before exposing acceptance to the client.
    pub async fn send_chat(
        &self,
        session: &str,
        request_id: &str,
        text: &str,
        events: &EventBus,
    ) -> Result<CancellationToken> {
        let mut attempt = 0;
        let response = loop {
            let token = self.authenticate(StudioService::AstrBot).await?;
            let response = self
                .client
                .post(self.url(StudioService::AstrBot, "/api/chat/send").await?)
                .bearer_auth(&token)
                .header("Accept", "text/event-stream")
                .json(&json!({"session_id": session, "message": text, "locale": "zh-CN"}))
                .send()
                .await
                .map_err(|_| HostError::NotReady("对话服务暂时无法连接".into()))?;
            if response.status() == reqwest::StatusCode::UNAUTHORIZED {
                self.invalidate(StudioService::AstrBot, &token).await;
                if attempt == 0 {
                    attempt += 1;
                    continue;
                }
            }
            break response;
        };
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
        let request_id = request_id.to_owned();
        let events = events.clone();
        tokio::spawn(async move {
            let mut stream = response.bytes_stream();
            let mut decoder = SseDecoder::default();
            let mut total = 0;
            let result = async {
                loop {
                    let item = tokio::select! {
                        _ = child.cancelled() => return Ok::<(), HostError>(()),
                        value = stream.next() => value,
                    };
                    let Some(chunk) = item else {
                        break;
                    };
                    let chunk = chunk?;
                    total += chunk.len();
                    if total > 16 * MAX_JSON {
                        return Err(HostError::message("chat stream exceeds size limit"));
                    }
                    for value in decoder.push(&chunk)? {
                        events.emit(
                            "chat:event",
                            json!({"session": session,"requestId": request_id, "data": value}),
                        );
                    }
                }
                for value in decoder.push(b"\n\n")? {
                    events.emit(
                        "chat:event",
                        json!({"session": session,"requestId": request_id, "data": value}),
                    );
                }
                Ok(())
            }
            .await;
            if let Err(error) = result {
                events.emit(
                    "chat:event",
                    json!({"session":session,"requestId":request_id,"error":crate::commands::safe_error(error)}),
                );
            }
            events.emit(
                "chat:event",
                json!({"session":session,"requestId":request_id,"done":true,"cancelled":child.is_cancelled()}),
            );
            child.cancel();
        });
        Ok(cancel)
    }
}

fn api_method(method: &str) -> Result<Method> {
    match method {
        "GET" => Ok(Method::GET),
        "POST" => Ok(Method::POST),
        "PUT" => Ok(Method::PUT),
        "PATCH" => Ok(Method::PATCH),
        "DELETE" => Ok(Method::DELETE),
        _ => Err(HostError::message("仅支持 GET、POST、PUT、PATCH、DELETE")),
    }
}

fn multipart_name(value: &str) -> Result<()> {
    if value.is_empty()
        || value.len() > 255
        || value.contains(['"', '\\'])
        || value.chars().any(char::is_control)
    {
        return Err(HostError::message("上传字段或文件名无效"));
    }
    Ok(())
}

async fn service_response(service: StudioService, response: reqwest::Response) -> Result<Value> {
    let status = response.status();
    if !status.is_success() {
        return Err(HostError::message(format!(
            "本机服务请求未完成（{status}）"
        )));
    }
    let bytes = bounded_response(response, MAX_JSON)
        .await
        .map_err(|_| HostError::message("本机服务响应过大或传输中断"))?;
    if bytes.is_empty() && status == reqwest::StatusCode::NO_CONTENT {
        return Ok(Value::Null);
    }
    let value: Value = serde_json::from_slice(&bytes)
        .map_err(|_| HostError::message("本机服务返回格式无法识别"))?;
    let okay = match service {
        StudioService::AstrBot => matches!(value["status"].as_str(), Some("ok" | "success")),
        StudioService::SnowLuma => {
            if value.get("code").is_some() {
                value["code"] == 0
            } else if value.get("success").is_some() {
                value["success"] == true
            } else if value.get("retcode").is_some() {
                value["retcode"] == 0 && value["status"] == "ok"
            } else {
                value["list"].is_array()
            }
        }
    };
    if !okay || value["success"] == false {
        let message = whaletalk_core::redactor::redact(
            value["message"].as_str().unwrap_or("本机服务未完成操作"),
        );
        return Err(HostError::message(
            message.chars().take(220).collect::<String>(),
        ));
    }
    Ok(value)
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
    if path.len() > 8192
        || !route.starts_with("/api/")
        || path.contains(['\\', '#'])
        || path.chars().any(char::is_control)
        || route.split('/').any(|part| matches!(part, "." | ".."))
        || unsafe_encoded_route(route)
    {
        return Err(HostError::message("invalid loopback API path"));
    }
    Ok(())
}
fn unsafe_encoded_route(route: &str) -> bool {
    let mut decoded = Vec::new();
    let bytes = route.as_bytes();
    let mut position = 0;
    while position < bytes.len() {
        if bytes[position] == b'%' {
            let Some(pair) = bytes.get(position + 1..position + 3) else {
                return true;
            };
            let Ok(text) = std::str::from_utf8(pair) else {
                return true;
            };
            let Ok(byte) = u8::from_str_radix(text, 16) else {
                return true;
            };
            if byte.is_ascii_control() || matches!(byte, b'/' | b'\\' | b'%') {
                return true;
            }
            decoded.push(byte);
            position += 3;
        } else {
            decoded.push(bytes[position]);
            position += 1;
        }
    }
    decoded
        .split(|byte| *byte == b'/')
        .any(|part| part == b"." || part == b"..")
}

fn epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |v| v.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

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
        for v in [
            "//host/api",
            "/api/../secret",
            "/api/%2e%2e/secret",
            "/api/%252e%252e/secret",
            "/api/%00secret",
            "/api/ok\r\nHost: example.com",
        ] {
            assert!(validate_api_path(v).is_err());
        }
    }
    #[test]
    fn encoded_session_ids_and_multipart_headers_are_validated() {
        assert!(validate_api_path("/api/v1/config-routes/qq%3AFriendMessage%3A12345").is_ok());
        assert!(validate_api_path("/api/kb/list?name=%E9%B2%B8%E9%B1%BC").is_ok());
        assert!(multipart_name("文档.pdf").is_ok());
        assert!(multipart_name("file\r\nInjected: yes").is_err());
        assert!(multipart_name("x\"; name=\"other").is_err());
        assert!(api_method("CONNECT").is_err());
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

    #[tokio::test]
    async fn unauthorized_retries_once_using_a_concurrently_refreshed_token() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let api = StudioApi::new().unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        api.set_origin(StudioService::AstrBot, &origin)
            .await
            .unwrap();
        api.set_token(StudioService::AstrBot, "old-token")
            .await
            .unwrap();
        let server_api = api.clone();
        let server = tokio::spawn(async move {
            for attempt in 0..2 {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut request = Vec::new();
                let mut buffer = [0; 512];
                while !request.windows(4).any(|part| part == b"\r\n\r\n") {
                    let size = stream.read(&mut buffer).await.unwrap();
                    assert_ne!(size, 0);
                    request.extend_from_slice(&buffer[..size]);
                    assert!(request.len() <= 8192);
                }
                let header = String::from_utf8(request).unwrap().to_ascii_lowercase();
                if attempt == 0 {
                    assert!(header.contains("authorization: bearer old-token"));
                    server_api
                        .set_token(StudioService::AstrBot, "new-token")
                        .await
                        .unwrap();
                    let response = concat!(
                        "HTTP/1.1 401 Unauthorized\r\n",
                        "Content-Length: 0\r\nConnection: close\r\n\r\n"
                    );
                    stream.write_all(response.as_bytes()).await.unwrap();
                } else {
                    assert!(header.contains("authorization: bearer new-token"));
                    let body = br#"{"status":"ok","data":{"actual":42}}"#;
                    let response = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    stream.write_all(response.as_bytes()).await.unwrap();
                    stream.write_all(body).await.unwrap();
                }
            }
        });
        let request = api.bot_request("GET", "/api/stat/get", None);
        let value = request.await.unwrap();
        assert_eq!(value, json!({"actual": 42}));
        server.await.unwrap();
    }
}
