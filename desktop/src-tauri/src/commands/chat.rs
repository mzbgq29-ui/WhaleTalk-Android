use super::{safe_error, validate_identifier};
use crate::state::AppState;
use crate::studio_api::StudioService;
use serde_json::{json, Value};
use tauri::State;

#[tauri::command]
pub async fn chat_sessions(state: State<'_, AppState>) -> Result<Value, String> {
    state
        .api
        .get(StudioService::AstrBot, "/api/chat/sessions")
        .await
        .map_err(safe_error)
}
#[tauri::command]
pub async fn chat_history(session: String, state: State<'_, AppState>) -> Result<Value, String> {
    validate_identifier(&session, "会话")?;
    let query: String =
        reqwest::Url::parse_with_params("http://127.0.0.1", &[("session_id", &session)])
            .map_err(safe_error)?
            .query()
            .unwrap_or_default()
            .into();
    state
        .api
        .get(
            StudioService::AstrBot,
            &format!("/api/chat/get_session?{query}"),
        )
        .await
        .map_err(safe_error)
}
#[tauri::command]
pub async fn chat_create_session(
    title: String,
    state: State<'_, AppState>,
) -> Result<Value, String> {
    if title.trim().is_empty() || title.chars().count() > 120 {
        return Err("会话标题无效".into());
    }
    let session = state
        .api
        .get(StudioService::AstrBot, "/api/chat/new_session")
        .await
        .map_err(safe_error)?;
    let id = session["data"]["session_id"]
        .as_str()
        .ok_or("服务未返回会话 ID")?;
    state
        .api
        .post(
            StudioService::AstrBot,
            "/api/chat/update_session_display_name",
            json!({"session_id":id,"display_name":title.trim()}),
        )
        .await
        .map_err(safe_error)?;
    Ok(session)
}
#[tauri::command]
pub async fn chat_delete_session(
    session: String,
    state: State<'_, AppState>,
) -> Result<(), String> {
    validate_identifier(&session, "会话")?;
    state
        .api
        .request(
            StudioService::AstrBot,
            &format!("/api/v1/chat/sessions/{}", segment(&session)),
            reqwest::Method::DELETE,
            None,
        )
        .await
        .map_err(safe_error)?;
    Ok(())
}
#[tauri::command]
pub async fn chat_send(
    session: String,
    message: String,
    request_id: String,
    state: State<'_, AppState>,
) -> Result<Value, String> {
    validate_identifier(&session, "会话")?;
    validate_identifier(&request_id, "请求")?;
    if message.trim().is_empty() || message.chars().count() > 32_000 {
        return Err("消息不能为空且不得超过 32000 字符".into());
    }
    let mut chats = state.chats.lock().await;
    chats.retain(|_, (_, token)| !token.is_cancelled());
    if chats.contains_key(&session) {
        return Err("此会话仍在生成回复".into());
    }
    if chats.len() >= 8 {
        return Err("同时生成的会话过多".into());
    }
    let token = state
        .api
        .send_chat(&session, &request_id, message.trim(), &state.events)
        .await
        .map_err(safe_error)?;
    chats.insert(session.clone(), (request_id, token));
    Ok(json!({"session":session,"accepted":true,"event":"chat:event"}))
}
#[tauri::command]
pub async fn chat_cancel(
    session: String,
    request_id: String,
    state: State<'_, AppState>,
) -> Result<bool, String> {
    validate_identifier(&session, "会话")?;
    let mut chats = state.chats.lock().await;
    let Some((active, token)) = chats.get(&session) else {
        return Ok(false);
    };
    if active != &request_id || token.is_cancelled() {
        return Ok(false);
    }
    token.cancel();
    // Keep the session reserved until the engine has received the stop request.
    let stopped = state
        .api
        .post(
            StudioService::AstrBot,
            "/api/chat/stop",
            json!({"session_id":session}),
        )
        .await
        .map_err(safe_error)?;
    chats.remove(&session);
    Ok(stopped["data"]["stopped_count"]
        .as_u64()
        .unwrap_or_default()
        > 0)
}

pub(crate) fn segment(value: &str) -> String {
    let mut url = reqwest::Url::parse("http://127.0.0.1/").expect("constant URL");
    url.path_segments_mut()
        .expect("URL supports segments")
        .push(value);
    url.path().trim_start_matches('/').into()
}
#[cfg(test)]
mod tests {
    #[test]
    fn identifiers_are_encoded_as_one_url_segment() {
        assert_eq!(super::segment("a?b#c"), "a%3Fb%23c");
    }
}
