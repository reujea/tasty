use super::ATTACH_REJECTED;
use serde_json::Value;

/// 연결 오류 문자열에서 서버의 거절 사유를 읽는다. 서버 거절이 아니면 `None`이다.
pub fn attach_rejection_reason(error: &str) -> Option<&str> {
    let (_, rest) = error.split_once(ATTACH_REJECTED)?;
    rest.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .next()
        .filter(|reason| !reason.is_empty())
}

/// 서버가 점유 거절과 함께 보낸 클라이언트 번호만 읽는다.
pub fn rejected_holder(error: &str) -> Option<u32> {
    error
        .strip_prefix(ATTACH_REJECTED)?
        .strip_prefix("already_attached (holder ")?
        .strip_suffix(')')?
        .parse()
        .ok()
}

pub fn parse_attach_descriptor(ctrl: &Value) -> anyhow::Result<(String, Vec<Value>, Value)> {
    match ctrl.get("event").and_then(|v| v.as_str()) {
        Some("attached_workspace") => {}
        Some("attach_error") => {
            let reason = ctrl
                .get("reason")
                .and_then(|v| v.as_str())
                .unwrap_or("unknown");
            if reason == "already_attached"
                && let Some(id) = ctrl["holder"].as_u64().and_then(|n| u32::try_from(n).ok())
            {
                anyhow::bail!("{ATTACH_REJECTED}{reason} (holder {id})");
            }
            let reason = reason.split_whitespace().next().unwrap_or("unknown");
            anyhow::bail!("{ATTACH_REJECTED}{reason}");
        }
        other => anyhow::bail!("unexpected attach control event: {other:?}"),
    }
    let name = ctrl
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("remote")
        .to_string();
    let surfaces = ctrl
        .get("surfaces")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let tree = ctrl.get("tree").cloned().unwrap_or(Value::Null);
    Ok((name, surfaces, tree))
}
