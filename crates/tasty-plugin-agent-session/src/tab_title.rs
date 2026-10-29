//! 대화 탭의 **탭 제목** — 제목이 없는 탭에 이어진 세션을 알아볼 이름을 붙인다.
//!
//! # 왜 따로 있나
//!
//! 대화 탭은 모두 kind 이름("Agent Session")으로 떠서, 여럿 열면 어느 탭이 어느
//! 세션인지 탭 바에서 안 보인다. 세션이 이어지는 길은 여럿이다 — 시작 폼, 붙기 폼,
//! 탭 만들기 인자, CLI `link-add`, 재시작 뒤 복원. 그 자리마다 제목을 붙이면 한
//! 곳이 빠진다. 그래서 **활동 폴러가 매 주기 가져오는 세션 목록**을 보고, 아직
//! 손대지 않은 탭에 한 번 보낸다(`surface.set_title`).
//!
//! # 있는 제목은 바꾸지 않는다
//!
//! 권장 제목은 **그 surface 에 제목이 없을 때만** 들어간다(`expect: null`). 판정은
//! host 가 한 잠금 안에서 하므로, 그 사이 CLI 로 정한 제목도 덮지 않는다. 한 번
//! 넣은 뒤에는 작업 폴더가 바뀌어도 다시 보내지 않는다. 사용자가 탭 이름을 직접
//! 지었으면 그 이름이 표시명에서 이긴다(OSC 제목과 같은 층이다 — ADR-0348).
//!
//! 세션이 떨어지거나 다른 세션으로 바뀌면 **우리가 넣은 제목이 그대로 남아 있을
//! 때만** 지운다(`expect: <그 제목>`). 그동안 다른 쪽이 바꿨으면 그 제목을 둔다.
//!
//! # 무슨 이름인가
//!
//! `<agent> · <작업 폴더 이름>`. 작업 폴더가 없으면(그 세션은 agent 설정을 따른다 —
//! `SessionRow::cwd`) `<agent> · <세션 id 앞 8자>`. 데몬은 세션을 띄울 때 받은
//! `name` 을 목록에 싣지 않아서 그 값은 못 쓴다(실측 2026-10-12: 5건 모두 칸이 없다).

use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::session_surface::Convos;
use crate::surface_link::HostCall;

/// 탭마다 어느 세션 때 판정했고, 그때 우리가 넣은 제목이 무엇인가.
struct Settled {
    session: String,
    /// 우리가 넣었으면 `Some`. 이미 제목이 있어 안 넣었거나 실패했으면 `None`.
    ours: Option<String>,
}

/// 탭별 판정 기록. 한 번 판정한 탭에는 같은 세션인 동안 다시 보내지 않는다.
#[derive(Default)]
pub struct TabTitles {
    settled: BTreeMap<u32, Settled>,
}

/// 폴러가 실어 보낼 세션 행 — 제목과 상태줄에 쓰는 칸만.
pub fn rows_json(rows: &[crate::supervisor::SessionRow]) -> Value {
    Value::Array(
        rows.iter()
            .map(|r| {
                json!({
                    "id": r.id,
                    "agent": r.agent_name,
                    "cwd": r.cwd(),
                    // 상태줄의 에이전트 세션 id 도 같은 주기의 목록으로 채운다.
                    "agent_session_id": r.agent_session_id(),
                    // 상태줄의 이름 · 프로세스 칸 — 데몬이 실을 때만 있다(`session_info`).
                    "name": r.raw().get("name"),
                    "kind": r.raw().get("kind"),
                    "turn_quiet_secs": r.raw().get("turn_quiet_secs"),
                    "needs_input": r.raw().get("needs_input"),
                    "pid": r.raw().get("pid"),
                    "rss_kb": r.raw().get("rss_kb"),
                    "started_unix": r.raw().get("started_unix"),
                })
            })
            .collect(),
    )
}

/// 세션 하나의 권장 탭 제목.
pub fn title_for(session_id: &str, agent: Option<&str>, cwd: Option<&str>) -> String {
    let short: String = session_id.chars().take(8).collect();
    let place = cwd
        .and_then(|c| {
            std::path::Path::new(c.trim_end_matches(['/', '\\']))
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
        })
        .filter(|n| !n.is_empty())
        .unwrap_or(short.clone());
    match agent.filter(|a| !a.is_empty()) {
        Some(a) => format!("{a} · {place}"),
        None => short,
    }
}

impl TabTitles {
    /// 폴러가 가져온 세션 목록(`rows`)으로 아직 판정하지 않은 탭에 제목을 넣는다.
    ///
    /// 목록이 없거나 그 세션이 목록에 없으면 판정을 미룬다 — 다음 주기에 다시 본다.
    pub fn apply<H: HostCall>(&mut self, host: &H, convos: &Convos, params: &Value) {
        self.settled.retain(|sid, _| convos.contains_key(sid));
        let rows = params
            .pointer("/params/rows")
            .or_else(|| params.get("rows"))
            .and_then(Value::as_array);
        let str_of = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
        for (&sid, convo) in convos {
            let session = convo.session_id.as_deref();
            if let Some(done) = self.settled.get(&sid) {
                if Some(done.session.as_str()) == session {
                    continue;
                }
                // 세션이 떨어졌거나 바뀌었다 — 우리 제목이 남아 있을 때만 거둔다.
                if let Some(t) = &done.ours {
                    send(host, sid, None, Some(t));
                }
                self.settled.remove(&sid);
            }
            let Some(session) = session else { continue };
            let Some(row) = rows.and_then(|rs| {
                rs.iter()
                    .find(|r| r.get("id").and_then(Value::as_str) == Some(session))
            }) else {
                continue;
            };
            let title = title_for(
                session,
                str_of(row, "agent").as_deref(),
                str_of(row, "cwd").as_deref(),
            );
            let ours = send(host, sid, Some(&title), None).then_some(title);
            // 실패해도 판정한 것으로 둔다 — 2초마다 다시 시도해 로그를 채우지 않는다.
            self.settled.insert(
                sid,
                Settled {
                    session: session.to_string(),
                    ours,
                },
            );
        }
    }
}

/// 조건부로 제목을 보낸다. `expect` 가 `None` 이면 "제목이 없을 때만", `Some(t)` 면
/// "지금 제목이 `t` 일 때만". host 가 바꿨으면 `true`.
fn send<H: HostCall>(host: &H, sid: u32, title: Option<&str>, expect: Option<&str>) -> bool {
    match host.call(
        "surface.set_title",
        json!({ "surface_id": sid, "title": title, "expect": expect }),
    ) {
        Ok(v) => v.get("applied").and_then(Value::as_bool).unwrap_or(false),
        Err(e) if crate::surface_link::host_lacks_method(&e) => {
            tracing::debug!("agent_session surface {sid}: 호스트에 surface.set_title 이 없다");
            false
        }
        Err(e) => {
            tracing::warn!("agent_session surface {sid}: 탭 제목을 못 바꿨다: {e}");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session_surface::Convo;
    use std::cell::RefCell;
    use std::collections::HashMap;

    /// host 의 조건부 판정을 흉내 낸다 — 제목 칸과 호출 기록을 든다.
    #[derive(Default)]
    struct FakeHost {
        titles: RefCell<HashMap<u64, String>>,
        calls: RefCell<Vec<Value>>,
    }

    impl HostCall for FakeHost {
        fn call(&self, method: &str, params: Value) -> Result<Value, String> {
            assert_eq!(method, "surface.set_title");
            self.calls.borrow_mut().push(params.clone());
            let sid = params["surface_id"].as_u64().unwrap();
            let mut titles = self.titles.borrow_mut();
            let cur = titles.get(&sid).cloned();
            let applied = match params.get("expect") {
                None => true,
                Some(Value::Null) => cur.is_none(),
                Some(e) => cur.as_deref() == e.as_str(),
            };
            if applied {
                match params["title"].as_str() {
                    Some(t) => titles.insert(sid, t.to_string()),
                    None => titles.remove(&sid),
                };
            }
            Ok(json!({ "ok": true, "applied": applied }))
        }
    }

    impl FakeHost {
        fn title(&self, sid: u64) -> Option<String> {
            self.titles.borrow().get(&sid).cloned()
        }
    }

    fn with_session(sid: u32, session: Option<&str>) -> Convos {
        let mut c = Convos::new();
        c.insert(
            sid,
            Convo {
                session_id: session.map(str::to_string),
                ..Default::default()
            },
        );
        c
    }

    fn rows(cwd: &str) -> Value {
        json!({ "rows": [
            { "id": "s1", "agent": "dev", "cwd": cwd },
            { "id": "s2", "agent": "dev", "cwd": "/w/two" },
        ] })
    }

    #[test]
    fn the_title_names_the_agent_and_the_folder() {
        assert_eq!(
            title_for("8d84f557-4716", Some("dev"), Some("/Users/me/agent-web/")),
            "dev · agent-web"
        );
    }

    #[test]
    fn without_a_folder_the_title_falls_back_to_the_short_id() {
        assert_eq!(
            title_for("8d84f557-4716", Some("dev"), None),
            "dev · 8d84f557"
        );
        assert_eq!(title_for("8d84f557-4716", None, None), "8d84f557");
    }

    #[test]
    fn an_untitled_tab_gets_the_suggested_title_once() {
        let host = FakeHost::default();
        let mut t = TabTitles::default();
        let convos = with_session(4, Some("s1"));
        t.apply(&host, &convos, &rows("/w/tasty"));
        // 작업 폴더가 바뀌어도 다시 보내지 않는다 — 한 번 넣은 제목은 그대로다.
        t.apply(&host, &convos, &rows("/w/other"));
        assert_eq!(host.calls.borrow().len(), 1);
        assert_eq!(host.calls.borrow()[0]["expect"], Value::Null);
        assert_eq!(host.title(4).as_deref(), Some("dev · tasty"));
    }

    #[test]
    fn a_tab_that_already_has_a_title_keeps_it() {
        let host = FakeHost::default();
        host.titles.borrow_mut().insert(4, "my agent".into());
        let mut t = TabTitles::default();
        let convos = with_session(4, Some("s1"));
        t.apply(&host, &convos, &rows("/w/tasty"));
        t.apply(&host, &convos, &rows("/w/tasty"));
        assert_eq!(host.title(4).as_deref(), Some("my agent"));
        // 거절된 뒤에도 매 주기 다시 묻지 않는다.
        assert_eq!(host.calls.borrow().len(), 1);
    }

    #[test]
    fn no_session_list_defers_the_decision() {
        let host = FakeHost::default();
        let mut t = TabTitles::default();
        let convos = with_session(4, Some("s1"));
        t.apply(&host, &convos, &json!({ "ok": false }));
        t.apply(&host, &convos, &json!({ "rows": [] }));
        assert!(host.calls.borrow().is_empty());
        t.apply(&host, &convos, &rows("/w/tasty"));
        assert_eq!(host.title(4).as_deref(), Some("dev · tasty"));
    }

    #[test]
    fn losing_the_session_clears_only_a_title_we_still_own() {
        let host = FakeHost::default();
        let mut t = TabTitles::default();
        t.apply(&host, &with_session(4, Some("s1")), &rows("/w/tasty"));
        t.apply(&host, &with_session(4, None), &rows("/w/tasty"));
        assert_eq!(host.title(4), None);

        // 그사이 다른 쪽이 바꾼 제목은 세션이 떨어져도 남는다.
        t.apply(&host, &with_session(4, Some("s1")), &rows("/w/tasty"));
        host.titles.borrow_mut().insert(4, "renamed".into());
        t.apply(&host, &with_session(4, None), &rows("/w/tasty"));
        assert_eq!(host.title(4).as_deref(), Some("renamed"));
    }

    #[test]
    fn switching_to_another_session_retitles_only_our_own_title() {
        let host = FakeHost::default();
        let mut t = TabTitles::default();
        t.apply(&host, &with_session(4, Some("s1")), &rows("/w/tasty"));
        t.apply(&host, &with_session(4, Some("s2")), &rows("/w/tasty"));
        assert_eq!(host.title(4).as_deref(), Some("dev · two"));
    }
}
