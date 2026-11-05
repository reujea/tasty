//! 대화 탭이 **Claude Code hook 없이** 내는 신호 — 응답 흐름에서 읽는다. 자식 환경에서
//! `TASTY_*` 를 빼므로 claude hook 은 이 탭에 보고하지 않는다.
//!
//! 터미널 claude 는 hook(`tasty claude hook <event>`)이 상태를 알려 준다. 대화 탭은 데몬을 거쳐 이미
//! claude 의 원문(stream-json)과 세션 목록 행을 받으므로, 같은 사실을 거기서 꺼낸다.
//!
//! | hook 이 하던 일 | 여기서 쓰는 신호 |
//! |---|---|
//! | PreToolUse/PostToolUse[AskUserQuestion] → 입력 대기 | 원문 `assistant` 의 `tool_use`(이름 `AskUserQuestion`) · 짝 `tool_result` |
//! | 턴 중 오류 → `claude-error` | 원문 `result` 의 `is_error` · `subtype`(`error_*`) |
//! | SessionEnd → `claude-idle` · 완료 표시 | 세션 행 `state` 가 끝·실패·회수 아닌 멈춤으로 바뀜 |
//! | SessionStart → 대화 id 표지 | 세션 행 `agent_session_id` · 원문 `system/init` 의 `session_id` |
//!
//! 대화 id 표지는 `claude-session-id` 가 아니라 [`AGENT_SESSION_META_KEY`] 다 — 그 키가 있으면 claude
//! plugin 의 `reboot` 이 터미널로 보고 Ctrl+C 를 보낸다.

use serde_json::{Value, json};

use crate::session_surface::Convo;
use crate::surface_link::HostCall;

/// 대화 탭의 claude 대화 id 를 남기는 surface meta 키.
pub const AGENT_SESSION_META_KEY: &str = "agent-session-id";

/// 원문 한 줄에서 읽은 신호.
#[derive(Debug, PartialEq, Eq)]
pub enum Raw {
    /// claude 가 사용자에게 물었다(`AskUserQuestion` 호출) — 그 tool_use id.
    AskStart(String),
    /// 그 물음에 답이 왔다(짝 `tool_result`).
    AskEnd(String),
    /// 턴 결과가 오류다.
    TurnError,
    /// 대화 id(`system/init`).
    SessionInit(String),
}

/// 탭 하나의 hook 없는 신호 상태. 저장하지 않는다.
#[derive(Debug, Default)]
pub struct State {
    /// 원문으로 본 물음 — 데몬 행의 물음(protocol 13)이 없을 때만 쓴다.
    pub ask: Option<String>,
    /// 이번 턴의 결과가 오류였다 — 턴 끝의 hook 을 `claude-error` 로 바꾼다. `started` 에서 지운다.
    pub turn_error: bool,
    /// 마지막으로 본 세션 행의 (state, reclaimed).
    pub last_row: Option<(String, bool)>,
    /// 마지막으로 남긴 대화 id 표지.
    pub meta_session: Option<String>,
}

fn content_items(v: &Value) -> impl Iterator<Item = &Value> {
    v.pointer("/message/content")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
}

/// 원문 한 줄의 신호들. claude stream-json 이 아니면 비어 있다.
pub fn signals(format: &str, line: &str) -> Vec<Raw> {
    if format != crate::usage::CLAUDE_STREAM_JSON {
        return Vec::new();
    }
    let Ok(v) = serde_json::from_str::<Value>(line) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    match v.get("type").and_then(Value::as_str) {
        Some("assistant") => {
            for c in content_items(&v) {
                if c.get("type").and_then(Value::as_str) == Some("tool_use")
                    && c.get("name").and_then(Value::as_str) == Some("AskUserQuestion")
                    && let Some(id) = c.get("id").and_then(Value::as_str)
                {
                    out.push(Raw::AskStart(id.to_string()));
                }
            }
        }
        Some("user") => {
            for c in content_items(&v) {
                if c.get("type").and_then(Value::as_str) == Some("tool_result")
                    && let Some(id) = c.get("tool_use_id").and_then(Value::as_str)
                {
                    out.push(Raw::AskEnd(id.to_string()));
                }
            }
        }
        Some("result") => {
            let is_error = v.get("is_error").and_then(Value::as_bool) == Some(true);
            let error_subtype = v
                .get("subtype")
                .and_then(Value::as_str)
                .is_some_and(|s| s.starts_with("error"));
            if is_error || error_subtype {
                out.push(Raw::TurnError);
            }
        }
        Some("system") if v.get("subtype").and_then(Value::as_str) == Some("init") => {
            if let Some(id) = v.get("session_id").and_then(Value::as_str) {
                out.push(Raw::SessionInit(id.to_string()));
            }
        }
        _ => {}
    }
    out
}

fn is_claude(convo: &Convo) -> bool {
    convo.agent_kind.as_deref().is_none_or(|k| k == "claude")
}

/// 원문 한 줄을 반영한다 — 물음 강조·hook, 턴 오류 표지, 대화 id 표지.
pub fn on_raw<H: HostCall>(host: &H, sid: u32, convo: &mut Convo, format: &str, line: &str) {
    for s in signals(format, line) {
        match s {
            Raw::AskStart(id) => {
                // 데몬이 물음을 행에 싣는 세션(protocol 13)은 `prompts` 가 이미 알린다 — 겹쳐 쏘지 않는다.
                if convo.needs_input.is_some() || convo.hookless.ask.is_some() {
                    continue;
                }
                convo.hookless.ask = Some(id);
                if let Err(e) = host.call(
                    "surface.completion",
                    json!({ "surface_id": sid, "kind": "needs_input" }),
                ) {
                    tracing::warn!("[agent_session] surface={sid}: 입력 대기 표시를 못 켰다: {e}");
                }
                if is_claude(convo)
                    && let Err(e) =
                        crate::surface_link::fire_hook(host, sid, crate::prompts::NEEDS_INPUT_EVENT)
                {
                    tracing::warn!(
                        "[agent_session] surface={sid}: hook 'needs-input' 발사 실패: {e}"
                    );
                }
            }
            Raw::AskEnd(id) => {
                if convo.hookless.ask.as_deref() == Some(id.as_str()) {
                    convo.hookless.ask = None;
                    if let Err(e) = crate::surface_link::clear_reclaimed_mark(host, sid) {
                        tracing::debug!(
                            "[agent_session] surface={sid}: 입력 대기 표시를 못 거뒀다: {e}"
                        );
                    }
                }
            }
            Raw::TurnError => convo.hookless.turn_error = true,
            Raw::SessionInit(id) => note_session_meta(host, sid, convo, &id),
        }
    }
}

/// 대화 id 표지를 남긴다 — 바뀔 때만 쓴다.
pub fn note_session_meta<H: HostCall>(host: &H, sid: u32, convo: &mut Convo, id: &str) {
    if id.is_empty() || convo.hookless.meta_session.as_deref() == Some(id) {
        return;
    }
    match host.call(
        "surface.meta.set",
        json!({ "surface_id": sid, "key": AGENT_SESSION_META_KEY, "value": id }),
    ) {
        Ok(_) => convo.hookless.meta_session = Some(id.to_string()),
        Err(e) => tracing::debug!("[agent_session] surface={sid}: 대화 id 표지를 못 남겼다: {e}"),
    }
}

/// 세션이 끝났을 때 낼 hook — 상태가 **바뀌는 순간** 한 번. 회수(reclaimed)는 쉬는 것이라 알리지 않는다.
pub fn session_end_event(
    prev: Option<&(String, bool)>,
    state: &str,
    reclaimed: bool,
) -> Option<&'static str> {
    let ended = match state {
        "finished" => Some("claude-idle"),
        "failed" => Some("claude-error"),
        "stopped" if !reclaimed => Some("claude-idle"),
        _ => None,
    }?;
    let same = prev.is_some_and(|(s, r)| s == state && *r == reclaimed);
    // 첫 관측(탭이 막 붙었을 때)은 이미 끝나 있던 세션이다 — 지금 끝난 것이 아니다.
    (!same && prev.is_some()).then_some(ended)
}

/// 세션 행 하나를 반영한다 — 세션 종료 알림과 대화 id 표지.
pub fn note_row<H: HostCall>(host: &H, sid: u32, convo: &mut Convo, row: &Value) {
    if let Some(id) = row.get("agent_session_id").and_then(Value::as_str) {
        note_session_meta(host, sid, convo, id);
    }
    let Some(state) = row.get("state").and_then(Value::as_str) else {
        return;
    };
    let reclaimed = row.get("reclaimed").and_then(Value::as_bool) == Some(true);
    let event = session_end_event(convo.hookless.last_row.as_ref(), state, reclaimed);
    convo.hookless.last_row = Some((state.to_string(), reclaimed));
    let Some(event) = event else {
        return;
    };
    tracing::info!("[agent_session] surface={sid}: 세션이 끝났다({state}) — '{event}'");
    if let Err(e) = crate::surface_link::mark_done(host, sid) {
        tracing::warn!("[agent_session] surface={sid}: 세션 종료 표시를 못 켰다: {e}");
    }
    if is_claude(convo)
        && let Err(e) = crate::surface_link::fire_hook(host, sid, event)
    {
        tracing::warn!("[agent_session] surface={sid}: hook '{event}' 발사 실패: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const F: &str = crate::usage::CLAUDE_STREAM_JSON;

    #[test]
    fn an_ask_user_question_call_and_its_answer_are_read() {
        // U-G4
        let ask = r#"{"type":"assistant","message":{"content":[{"type":"text","text":"x"},{"type":"tool_use","id":"tu1","name":"AskUserQuestion","input":{}}]}}"#;
        assert_eq!(signals(F, ask), vec![Raw::AskStart("tu1".into())]);
        let other = r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"tu2","name":"Read","input":{}}]}}"#;
        assert!(signals(F, other).is_empty(), "다른 도구는 물음이 아니다");
        let ans = r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"tu1","content":"a"}]}}"#;
        assert_eq!(signals(F, ans), vec![Raw::AskEnd("tu1".into())]);
        assert!(
            signals("pi-json", ask).is_empty(),
            "claude 원문이 아니면 읽지 않는다"
        );
    }

    #[test]
    fn an_error_result_and_the_init_id_are_read() {
        // U-G6 · U-G3
        assert_eq!(
            signals(F, r#"{"type":"result","is_error":true}"#),
            vec![Raw::TurnError]
        );
        assert_eq!(
            signals(F, r#"{"type":"result","subtype":"error_max_turns"}"#),
            vec![Raw::TurnError]
        );
        assert!(
            signals(
                F,
                r#"{"type":"result","subtype":"success","is_error":false}"#
            )
            .is_empty()
        );
        assert_eq!(
            signals(
                F,
                r#"{"type":"system","subtype":"init","session_id":"abc"}"#
            ),
            vec![Raw::SessionInit("abc".into())]
        );
    }

    #[derive(Default)]
    struct Host(std::cell::RefCell<Vec<(String, Value)>>);
    impl HostCall for Host {
        fn call(&self, method: &str, params: Value) -> Result<Value, String> {
            self.0.borrow_mut().push((method.to_string(), params));
            Ok(Value::Null)
        }
    }
    impl Host {
        fn count(&self, method: &str) -> usize {
            self.0.borrow().iter().filter(|(m, _)| m == method).count()
        }
    }

    #[test]
    fn an_ask_is_signalled_once_and_not_on_top_of_a_daemon_question() {
        // U-G4
        let ask = r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"tu1","name":"AskUserQuestion","input":{}}]}}"#;
        let host = Host::default();
        let mut c = Convo::default();
        on_raw(&host, 1, &mut c, F, ask);
        on_raw(&host, 1, &mut c, F, ask);
        assert_eq!(host.count("surface.fire_hook"), 1, "같은 물음은 한 번");
        let host = Host::default();
        let mut c = Convo {
            needs_input: Some(crate::prompts::Pending {
                request_id: "r1".into(),
                kind: "question".into(),
                tool: "AskUserQuestion".into(),
                input: Value::Null,
            }),
            ..Default::default()
        };
        on_raw(&host, 1, &mut c, F, ask);
        assert_eq!(
            host.count("surface.fire_hook"),
            0,
            "데몬 물음이 이미 알렸다"
        );
    }

    #[test]
    fn a_session_end_is_announced_once_on_the_transition() {
        // U-G5
        let run = Some(("running".to_string(), false));
        assert_eq!(
            session_end_event(run.as_ref(), "stopped", false),
            Some("claude-idle")
        );
        assert_eq!(
            session_end_event(run.as_ref(), "stopped", true),
            None,
            "회수는 알리지 않는다"
        );
        assert_eq!(
            session_end_event(run.as_ref(), "failed", false),
            Some("claude-error")
        );
        assert_eq!(
            session_end_event(run.as_ref(), "finished", false),
            Some("claude-idle")
        );
        let stopped = Some(("stopped".to_string(), false));
        assert_eq!(
            session_end_event(stopped.as_ref(), "stopped", false),
            None,
            "같은 상태 반복은 0"
        );
        assert_eq!(
            session_end_event(None, "stopped", false),
            None,
            "첫 관측은 이미 끝나 있던 것"
        );
    }

    #[test]
    fn the_session_meta_is_written_only_when_it_changes() {
        // U-G3
        let host = Host::default();
        let mut c = Convo::default();
        note_session_meta(&host, 1, &mut c, "a");
        note_session_meta(&host, 1, &mut c, "a");
        note_session_meta(&host, 1, &mut c, "b");
        assert_eq!(host.count("surface.meta.set"), 2);
        let keys: Vec<String> = host
            .0
            .borrow()
            .iter()
            .map(|(_, p)| p["key"].as_str().unwrap_or_default().to_string())
            .collect();
        assert!(
            keys.iter().all(|k| k == AGENT_SESSION_META_KEY),
            "claude-session-id 를 쓰지 않는다"
        );
    }
}
