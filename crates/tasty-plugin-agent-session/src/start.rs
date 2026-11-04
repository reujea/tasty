//! 대화 탭에서 세션을 **띄우고 잇는** 흐름 — 시작 폼 · 붙기 · 첫 안내 턴.
//!
//! plugin 상태(대화 · 활동)를 함께 만지므로 plugin 의 메서드로 둔다. `main.rs` 가 파일 크기 게이트에
//! 닿아 이 덩어리를 옮겼다.
use serde_json::{Value, json};
use tasty_plugin_sdk::{HostHandle, IpcMethodError};

use crate::*;

impl SupervisorPlugin {
    /// 세션을 새로 띄우고 **이 탭에 잇는다**.
    ///
    /// 못 이으면 띄운 것을 되돌린다 — 이어지지 않은 세션은 아무도 못 찾고
    /// 자원만 문다(`supervisor start` 와 같은 규율).
    /// ⚠️ **데몬을 인자로 받는다.** 안에서 `LocalSupervisor::new()` 를 부르면
    /// 시험이 **진짜 데몬에 세션을 띄운다**(실제로 그랬다 — 가짜를 넣었는데도
    /// 실물 id 가 돌아왔다).
    pub(crate) fn start_session_for(
        &self,
        host: &impl surface_link::HostCall,
        sup: &impl Supervisor,
        surface_id: u32,
        agent: &str,
        params: &Value,
    ) -> Result<Started, String> {
        let field = |k: &str| -> Option<String> {
            params
                .pointer(&format!("/params/{k}"))
                .or_else(|| params.get(k))
                .and_then(Value::as_str)
                .map(str::to_string)
                .filter(|v| !v.trim().is_empty())
        };
        let (mut cwd, model, name) = (field("cwd"), field("model"), field("name"));
        let permission_mode = field("permission_mode");
        // **이어받을 좌표** — supervisor 가 모르는, agent 프로필이 쓰던 id.
        //  이것을 주면 데몬이 `--resume` 경로로 띄워 **그 대화가 이어진다**.
        // 안 주면 종전대로 새 대화다.
        let adopt = field("adopt");
        if let Some(input) = adopt.as_deref() {
            // 그 대화를 이미 가진 기록부터 찾는다 — 연결돼 있으면 거절, 끊겼으면 그 기록을
            // 다시 잇는다(`session_resolve::adopt_target`).
            let (rows, _) = sup.list().map_err(|e| e.to_string())?;
            match session_resolve::adopt_target(&rows, input)? {
                session_resolve::Adopt::Reuse { id, cwd: was } => {
                    let cwd = was.or(cwd);
                    return self.tie_session(host, sup, surface_id, id, agent, cwd, params, false);
                }
                session_resolve::Adopt::New => {
                    // 작업 폴더를 안 정했으면 그 대화가 시작된 폴더에서 잇는다 — 안 주면 데몬의
                    // 폴더에서 돈다.
                    if cwd.is_none() {
                        cwd = session_resolve::adopted_cwd(sup, agent, input);
                    }
                }
            }
        }
        let opts = supervisor::SpawnOpts {
            agent,
            adopt: adopt.as_deref(),
            cwd: cwd.as_deref(),
            model: model.as_deref(),
            name: name.as_deref(),
            // 첫 메시지는 **여기서 안 싣는다** — `spawn` 의 `prompt` 는 답을
            // 기다리지 않아 그 출력이 다음 턴의 응답으로 밀린다(그쪽 실측).
            // 아래에서 `send_input` 으로 보내 답을 제자리에 받는다.
            prompt: None,
            permission_mode: permission_mode.as_deref(),
            // 이 탭이 물음에 답한다(`prompts`) — 데몬이 protocol 13 일 때만 실린다.
            permission_prompts: true,
            // 대화 탭 복제가 원본의 추가 작업 폴더를 싣는다(`copy_from`) — 데몬이 protocol 14 일 때만 실린다.
            add_dirs: &crate::copy_from::add_dirs_of(params),
            // 시작 폼의 역할 칸 · CLI `--roles` · 복제가 같은 칸(`roles`)으로 싣는다.
            roles: &crate::roles::names_of(params),
        };
        let sess = match sup.spawn(&opts) {
            Ok(v) => v,
            Err(e) => {
                tracing::warn!("agent_session surface {surface_id}: 세션을 못 띄웠다: {e}");
                //  사유를 **돌려준다** — 종전에는 로그에만 남아 화면이
                // 조용했고, 그 조용함이 spinner 로 나타났다.
                return Err(e.to_string());
            }
        };
        let Some(id) = sess.get("id").and_then(Value::as_str).map(str::to_string) else {
            return Err(crate::i18n::t("sup.err.spawn_no_id"));
        };
        // 데몬이 이어받을 대화를 쥔 **끊긴 기존 기록을 되살려** 그 id 를 돌려줬으면(protocol 9 ·
        // `reused`, 참일 때만 실린다) 우리가 띄운 것이 아니다 — 못 이어도 멈추지 않는다.
        let reused = sess.get("reused").and_then(Value::as_bool).unwrap_or(false);
        let mut started =
            self.tie_session(host, sup, surface_id, id, agent, cwd, params, !reused)?;
        started.warnings = spawn_warnings(&sess);
        Ok(started)
    }

    /// 세션을 탭에 잇고 첫 맥락 턴을 마련한다. `spawned` 면 못 이었을 때 띄운 것을 되돌린다 —
    /// 다시 잇는 기존 기록은 우리가 띄운 것이 아니라 건드리지 않는다.
    #[allow(clippy::too_many_arguments)] // reason: start_session_for 의 두 갈래가 같은 값을 넘긴다 — 묶음 타입은 이 한 자리만 쓴다
    pub(crate) fn tie_session(
        &self,
        host: &impl surface_link::HostCall,
        sup: &impl Supervisor,
        surface_id: u32,
        id: String,
        agent: &str,
        cwd: Option<String>,
        params: &Value,
        spawned: bool,
    ) -> Result<Started, String> {
        let prompt = params
            .pointer("/params/prompt")
            .or_else(|| params.get("prompt"))
            .and_then(Value::as_str)
            .map(str::to_string)
            .filter(|v| !v.trim().is_empty());
        if let Err(e) = surface_link::link(host, surface_id, &id) {
            tracing::warn!("agent_session surface {surface_id}: 못 이었다: {e}");
            if spawned {
                #[expect(
                    clippy::let_underscore_must_use,
                    reason = "A rollback failure would hide the link error that is being returned."
                )]
                let _ = sup.stop(&id); // 되돌리기 실패는 삼킨다 — 원래 사유가 더 중요하다
            }
            return Err(e.to_string());
        }
        //  **자기가 어디에 있는지 알려 준다**(0.1.29).
        //
        // 데몬의 `session.spawn` 에는 `env` 가 **없다**(실측 — 그쪽
        // `Request::Spawn` 은 agent/name/model/prompt/cwd/adopt 뿐이다).
        // 쉘 surface 는 PTY 를 띄울 때 호스트가 `TASTY_SURFACE_ID` 를
        // 꽂아 주지만(`tasty-terminal`), 이 세션은 **데몬이** 띄우므로
        // 그 경로가 없다. 그래서 환경이 아니라 **첫 턴 문면**으로 준다.
        //
        // ⚠️ `spawn` 의 `prompt` 에 싣지 않는다 — 그쪽은 답을 안 기다려
        // 출력이 다음 턴의 응답으로 밀린다(위 주석과 같은 축).
        //
        // ⚠️ **여기서 보내지 않는다.** `send_input` 은 턴이 끝나야 돌아와, plugin 루프에서
        // 부르면 그동안 **다른 모든 탭이 멈추고** 첫 메시지가 길면 호스트가 plugin 을
        // 응답 없음으로 끊는다. 보내는 것은 호출부가 대화를 만든 뒤 워커로 한다
        // (`begin_started`).
        let brief = session_brief(surface_id, &id, agent, cwd.as_deref());
        Ok(Started {
            id,
            brief,
            prompt,
            warnings: Vec::new(),
        })
    }

    /// 띄운 세션의 첫 턴들을 **워커로** 보낸다 — 맥락 먼저, 첫 메시지는 그 뒤.
    ///
    /// 첫 메시지는 대기열에 넣고 맥락이 도는 동안 세션을 바쁨으로 둔다(`Convo::briefing`).
    /// 맥락이 끝나면(`agent_session.brief_done`) 대기열이 그것을 이 탭의 턴으로 보내, 답이
    /// 화면의 제자리에 붙는다. 맥락의 답은 화면에 안 낸다 — 안내가 답을 요구하지 않는다.
    pub(crate) fn begin_started(
        &mut self,
        host: &HostHandle,
        sid: u32,
        brief: String,
        prompt: Option<String>,
    ) {
        let Some(c) = self.convos.get_mut(&sid) else {
            return;
        };
        let Some(session) = c.session_id.clone() else {
            return;
        };
        if let Some(p) = prompt {
            crate::send_queue::push(c, &p);
        }
        c.briefing = true;
        // 맥락 턴도 이 탭이 연 턴이다 — 그 답이 "에이전트가 이어서" 로 붙지 않게(`own_turns`).
        c.own_turns.opened();
        let worker_host = host.clone();
        let spawned = std::thread::Builder::new()
            .name(format!("agent-session-brief-{sid}"))
            .spawn(move || {
                if let Err(e) = supervisor::LocalSupervisor::new().send_input(&session, &brief) {
                    // 실패해도 세션은 산다 — 맥락이 없을 뿐이다.
                    tracing::warn!("agent_session surface {sid}: 맥락 전달 실패: {e}");
                }
                // 되던지기가 실패하면 plugin 이 내려가는 중이다 — 조용히 끝낸다.
                #[expect(clippy::let_underscore_must_use, reason = "A failed self-invoke means the plugin is shutting down; nobody is left to tell.")]
                let _ = worker_host.self_invoke(BRIEF_DONE, json!({ "surface_id": sid }));
            })
            .is_ok();
        if !spawned {
            // 맥락 없이 간다 — 바쁨으로 남기면 첫 메시지가 영영 안 나간다.
            tracing::warn!("agent_session surface {sid}: 맥락 워커를 못 띄웠다");
            c.briefing = false;
            c.own_turns.closed(std::time::Instant::now());
        }
        if let Some(c) = self.convos.get(&sid) {
            session_surface::push(&SdkHost(host), sid, c, false);
        }
        self.flush_queues();
    }

    /// 시작 폼이 온 경우 — 세션을 띄워 이 탭에 잇고 대화창으로 바꾼다.
    pub(crate) fn start_from_form(
        &mut self,
        host: &HostHandle,
        sid: u32,
        form: &session_surface::StartForm,
    ) {
        let h = SdkHost(host);
        let sup = supervisor::LocalSupervisor::new();
        // `start_session_for` 가 `cwd`·`model`·`name` 을 여기서 읽는다 —
        // 탭 만들기 경로와 **같은 함수**를 쓴다(같은 값을 두 길로 넣으면
        // 한쪽만 고쳐질 자리가 생긴다).
        let params = serde_json::json!({ "params": {
            "cwd": form.cwd,
            "model": form.model,
            "name": form.name,
            "adopt": form.adopt,
            "permission_mode": form.permission_mode,
            "roles": form.roles,
        }});
        match self.start_session_for(&h, &sup, sid, &form.agent, &params) {
            Ok(s) => {
                let convo = session_surface::Convo {
                    session_id: Some(s.id),
                    start_warning: (!s.warnings.is_empty()).then(|| s.warnings.join("\n")),
                    ..Default::default()
                };
                self.convos.insert(sid, convo);
                self.begin_started(host, sid, s.brief, s.prompt);
            }
            Err(why) => {
                // 못 띄웠으면 **폼을 다시 그린다** — 빈 화면으로 두면 사용자가
                // 무엇이 잘못됐는지 모른 채 기다린다.
                //
                //  **사유를 실어야 화면이 바뀐다.** 안 실으면 HTML 이
                // 직전과 바이트까지 같아 호스트가 재적재를 건너뛰고
                // (`resync_webview_urls` 의 URL 비교), 스크립트가 씌운
                // spinner 가 **영영 남는다**(실사용 보고 2026-09-30).
                let mut convo = self.convos.remove(&sid).unwrap_or_default();
                convo.start_error = Some(why);
                session_surface::push(&h, sid, &convo, false);
                self.convos.insert(sid, convo);
            }
        }
    }

    /// 기존 세션을 이 탭에 잇고 대화창으로 바꾼다.
    ///
    /// **띄우지 않는다** — 이미 있는 것에 붙는 것이라 자원이 새로 들지 않는다.
    /// CLI 로 세션을 이은 탭이 아직 시작 폼이면 대화창으로 다시 연다 — 잇기는 surface meta 만 써서
    /// 화면은 폼에 남았고, 그 탭으로 보낸 말은 세션 없는 대기열에 갇혔다(실측 2026-10-21).
    /// `supervisor start` — `copy_of` 가 오면 원본 탭의 설정을 얹어 띄운다(`copy_from`). 돌려주는 bool 은
    /// 새 탭에 옮길 체크리스트 게이트다 — 탭 상태라 세션을 띄운 뒤 대화가 다시 열리고 나서 켠다.
    pub(crate) fn start_by_ipc(
        &self,
        host: &impl surface_link::HostCall,
        sup: &impl Supervisor,
        params: &Value,
    ) -> (Result<Value, IpcMethodError>, bool) {
        let Some(src) = crate::copy_from::source_of(params) else {
            return (handle_start(host, sup, params), false);
        };
        let gate_on = self.convos.get(&src).is_some_and(|c| c.gate.on);
        match crate::copy_from::read_source(host, sup, src, gate_on) {
            Ok(c) => {
                let merged = crate::copy_from::apply_to(params, &c);
                (handle_start(host, sup, &merged), c.gate_on)
            }
            Err(why) => (Err(IpcMethodError::new(why)), false),
        }
    }

    /// 복제한 체크리스트 게이트를 새 탭에 켠다 — 시작에 성공했고 그 탭 대화가 있을 때만.
    pub(crate) fn carry_gate(
        &mut self,
        out: &Result<Value, IpcMethodError>,
        params: &Value,
        on: bool,
    ) {
        if let (true, Ok(_), Ok(sid)) = (on, out, require_surface(params)) {
            self.set_gate(sid, true);
        }
    }

    pub(crate) fn reopen_linked(&mut self, out: &Result<Value, IpcMethodError>, params: &Value) {
        if let (Ok(_), Ok(sid)) = (out, require_surface(params))
            && self
                .convos
                .get(&sid)
                .is_some_and(|c| c.session_id.is_none())
        {
            self.open_session_surface(sid, &json!({}), false);
        }
    }

    pub(crate) fn attach_from_form(&mut self, host: &HostHandle, sid: u32, session_id: &str) {
        let h = SdkHost(host);
        if let Err(e) = surface_link::link(&h, sid, session_id) {
            tracing::warn!("agent_session surface {sid}: 못 이었다: {e}");
            // 폼을 다시 그린다 — 빈 화면으로 두면 무엇이 잘못됐는지 모른다.
            self.open_session_surface(sid, &serde_json::json!({}), false);
            return;
        }
        let convo = session_surface::Convo {
            session_id: Some(session_id.to_string()),
            ..Default::default()
        };
        session_surface::push(&h, sid, &convo, false);
        self.convos.insert(sid, convo);
    }
}

/// 데몬이 띄우며 남긴 경고의 문면 — `warnings[].detail`(protocol 15, 없으면 칸이 생략된다).
///
/// 바깥 claude 가 같은 대화를 쥔 채 이어받은 경우가 그것이다: 데몬은 거절하지 않고 진행하되 한 대화
/// 기록에 두 프로세스가 쓴다는 사실을 알린다. 모르는 `kind` 여도 `detail` 을 그대로 보인다(상대 계약 §7-D).
pub(crate) fn spawn_warnings(sess: &Value) -> Vec<String> {
    sess.get("warnings")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|w| {
                    w.get("detail")
                        .and_then(Value::as_str)
                        .or_else(|| w.get("kind").and_then(Value::as_str))
                        .map(str::to_string)
                })
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod warning_tests {
    use super::spawn_warnings;
    use serde_json::json;

    #[test]
    fn the_detail_of_each_warning_is_kept() {
        let sess = json!({"id": "s", "warnings": [
            {"kind": "coordinate_held_outside", "pid": 47250, "detail": "두 프로세스가 쓴다"},
            {"kind": "something_new"}
        ]});
        assert_eq!(
            spawn_warnings(&sess),
            vec!["두 프로세스가 쓴다", "something_new"]
        );
        assert!(spawn_warnings(&json!({"id": "s"})).is_empty());
    }
}
