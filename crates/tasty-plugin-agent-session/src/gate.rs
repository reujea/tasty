//! 대화 탭의 **체크리스트 게이트** — 터미널 claude 의 `continue-checklist`(Stop hook)에 해당한다(ADR-0371).
//!
//! 터미널은 Stop hook 이 턴 끝을 막고 점검 문구를 되먹인다. 대화 탭은 hook 이 없으므로, 이 탭이 보낸 턴이
//! 성공으로 끝났는데 답에 완료 표지(sentinel)가 없으면 **점검 문구를 보이는 다음 턴으로 보낸다**.
//! 판정 순서는 터미널과 같다 — 표지가 있으면 통과, 라운드가 상한이면 통과, 그 외 다시 보냄.
//!
//! - 켜고 끄기: **보낼 때 고른다** — 입력칸에서 Alt+Enter(또는 Alt 를 누른 채 누르는 Loop 단추)로 보내면
//!   그 말에 켜지고, Enter(Send)로 보내면 꺼진다. 상태는 탭에 남아(스냅샷 포함) 그 일이 끝나거나 다음 말을
//!   보낼 때까지 간다. IPC `agent_session.gate` · CLI 로도 켜고 끈다.
//! - 상한: 설정 › 플러그인 › 에이전트 세션의 체크리스트 게이트 묶음(`gate_max_rounds`). 문구 · 표지(`gate_prompt` ·
//!   `gate_sentinel`)는 설정 창에 읽기 전용 글로만 보이고, 저장값이 없으면 코드 기본값을 쓴다.
//! - 사용자가 새 말을 보내면 라운드는 0 부터다(그 턴의 보낸 말이 점검 문구가 아니면 새 일이다).
//! - 현행화 · compact 가 도는 동안은 판정하지 않는다 — 게이트가 먼저, 현행화는 그 턴이 끝난 뒤다.

use serde_json::{Value, json};
use tasty_plugin_sdk::IpcMethodError;

use crate::SdkHost;
use crate::i18n;
use crate::session_surface::{Convo, Turn, query_of};
use crate::surface_link::HostCall;

/// Loop 로 보낸 말이 보내기 주소에 함께 싣는 칸(`agent-send=<n>&t=<글>&lp=1`).
pub(crate) const LOOP_FIELD: &str = "lp=1";

/// 설정 키 — 매니페스트 `storage_key` 와 같아야 한다(`manifest_defaults_match_the_code`).
pub const PROMPT_KEY: &str = "gate_prompt";
pub const SENTINEL_KEY: &str = "gate_sentinel";
pub const ROUNDS_KEY: &str = "gate_max_rounds";

/// 기본값 — 터미널 claude 의 continue-checklist 문구 · 표지 · 상한과 같다.
pub const DEFAULT_SENTINEL: &str = tasty_plugin_agent_common::checklist::DEFAULT_SENTINEL;
pub const DEFAULT_MAX_ROUNDS: f64 = 3.0;
/// 기본 점검 지시문 — 모델에게 가는 문구라 로케일을 따른다. 표지는 [`DEFAULT_SENTINEL`] 과 같아야 한다.
pub fn default_prompt() -> String {
    crate::i18n::t("sup.default.gate_prompt")
}
const ROUNDS_MIN: f64 = 1.0;
const ROUNDS_MAX: f64 = 10.0;

/// 탭 하나의 게이트 상태.
#[derive(Debug, Default)]
pub struct GateState {
    /// 켰나 — 스냅샷에 남는다.
    pub on: bool,
    /// 이번 일에서 점검 문구를 보낸 횟수.
    pub rounds: u32,
    /// 마지막으로 판정한 턴 자리 — 같은 턴을 두 번 판정하지 않는다.
    pub judged: Option<usize>,
}

/// 설정 묶음.
#[derive(Debug, Clone, PartialEq)]
pub struct Knobs {
    pub prompt: String,
    pub sentinel: String,
    pub max_rounds: u32,
}

fn setting<H: HostCall>(host: &H, key: &str) -> Option<Value> {
    host.call("settings.get_plugin_setting", json!({ "storage_key": key }))
        .ok()?
        .get("value")
        .cloned()
        .filter(|v| !v.is_null())
}

fn text_or<H: HostCall>(host: &H, key: &str, default: &str) -> String {
    setting(host, key)
        .and_then(|v| v.as_str().map(str::trim).map(str::to_string))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| default.to_string())
}

/// 설정을 읽는다 — 안 건드린 칸 · 빈 칸은 기본값, 상한은 1..=10 으로 끌어온다.
pub fn read_knobs<H: HostCall>(host: &H) -> Knobs {
    let max_rounds = setting(host, ROUNDS_KEY)
        .and_then(|v| v.as_f64())
        .filter(|n| n.is_finite())
        .unwrap_or(DEFAULT_MAX_ROUNDS)
        .clamp(ROUNDS_MIN, ROUNDS_MAX) as u32;
    Knobs {
        prompt: text_or(host, PROMPT_KEY, &default_prompt()),
        sentinel: text_or(host, SENTINEL_KEY, DEFAULT_SENTINEL),
        max_rounds,
    }
}

/// 실제로 보낼 문구 — 사용자 문구에 표지가 없으면 끝내는 법을 한 줄 덧붙인다(안 그러면 상한까지 돈다).
pub fn effective_prompt(k: &Knobs) -> String {
    if k.prompt.contains(&k.sentinel) {
        k.prompt.clone()
    } else {
        format!(
            "{}\n{}",
            k.prompt,
            i18n::t1("sup.gate.sentinel_note", &k.sentinel)
        )
    }
}

/// 판정 결과.
#[derive(Debug, PartialEq, Eq)]
pub enum Decision {
    Pass,
    /// 점검 문구를 보낸다 — 이번이 몇 번째 라운드인지.
    Send {
        rounds: u32,
    },
}

/// 끝난 턴 하나를 판정한다 — 순수 함수. `gate_text` 는 [`effective_prompt`].
pub fn decide(turn: &Turn, stopped: bool, gate_text: &str, k: &Knobs, rounds: u32) -> Decision {
    if turn.pending || turn.error.is_some() || stopped || turn.sent.is_empty() {
        return Decision::Pass;
    }
    // 사용자가 보낸 새 일이면 0 부터 센다 — 점검 문구에 대한 답일 때만 이어 센다.
    let current = if turn.sent == gate_text { rounds } else { 0 };
    use tasty_plugin_agent_common::checklist;
    match checklist::decide(&turn.got, &k.sentinel, current, k.max_rounds) {
        checklist::Decision::Pass => Decision::Pass,
        checklist::Decision::Continue { rounds } => Decision::Send { rounds },
    }
}

/// 이 보내기가 Loop(Alt+Enter)인가. 보내기 주소의 칸으로만 읽는다 — 글(`t=`)은 인코딩돼 있어
/// 사용자가 친 `lp=1` 이 칸으로 보이지 않는다.
pub fn parse_loop(url: &str) -> bool {
    query_of(url).is_some_and(|q| q.split('&').any(|f| f == LOOP_FIELD))
}

/// 보낼 때 게이트를 정한다 — Loop 면 켜고, 그냥 보내면 끈다. 라운드는 0 부터다. 지금 마지막
/// 턴(도는 중이면 그 턴)은 판정하지 않는다 — 이 말이 만들 턴부터 본다.
pub(crate) fn arm_for_send(c: &mut Convo, on: bool) {
    c.gate.on = on;
    c.gate.rounds = 0;
    c.gate.judged = c.turns.len().checked_sub(1);
}

/// 보내기 주소로 게이트를 정한다 — 주소에 Loop 칸이 있으면 켜고, 없으면 끈다([`arm_for_send`]).
pub(crate) fn arm_for_send_url(c: &mut Convo, sid: u32, url: &str) {
    let looped = parse_loop(url);
    arm_for_send(c, looped);
    if looped {
        tracing::info!("[agent_session] surface={sid}: Loop 로 보냈다 — 체크리스트 게이트를 켠다");
    }
}

/// 스냅샷에 켬 상태를 싣는다 — 끈 탭은 칸을 안 만든다.
pub fn with_gate(mut v: Value, on: bool) -> Value {
    if on && let Some(o) = v.as_object_mut() {
        o.insert("gate_on".to_string(), Value::Bool(true));
    }
    v
}

/// 스냅샷에서 켬 상태를 읽는다.
pub fn gate_from_snapshot(params: &Value) -> bool {
    params
        .pointer("/params/gate_on")
        .or_else(|| params.get("gate_on"))
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// 판정할 때인가 — 켰고, 한가하고, 대기열 · 물음 · 비우기 · 현행화가 없을 때.
fn ready(c: &Convo, busy: bool) -> bool {
    c.gate.on
        && !busy
        && !c.clearing
        && !c.sync.running()
        && c.queued.is_empty()
        && c.needs_input.is_none()
        && c.session_id.is_some()
}

impl crate::SupervisorPlugin {
    /// `flush_queues` 의 끝 — 켠 탭의 마지막 턴을 판정하고 필요하면 점검 문구를 보낸다.
    pub(crate) fn run_pending_gates(&mut self) {
        let Some(host) = self.host.clone() else {
            return;
        };
        let mut due: Vec<(u32, String, u32)> = Vec::new();
        let mut knobs: Option<Knobs> = None;
        for (&sid, c) in self.convos.iter_mut() {
            let busy = self.activity.turn_busy(c);
            if !ready(c, busy) {
                continue;
            }
            let Some(at) = c.turns.len().checked_sub(1) else {
                continue;
            };
            if c.gate.judged == Some(at) {
                continue;
            }
            c.gate.judged = Some(at);
            let k = knobs
                .get_or_insert_with(|| read_knobs(&SdkHost(&host)))
                .clone();
            let text = effective_prompt(&k);
            let stopped = c.stopped.contains(&at);
            match decide(&c.turns[at], stopped, &text, &k, c.gate.rounds) {
                Decision::Pass => c.gate.rounds = 0,
                Decision::Send { rounds } => {
                    c.gate.rounds = rounds;
                    due.push((sid, text, rounds));
                }
            }
        }
        for (sid, text, rounds) in due {
            tracing::info!(
                "[agent_session] surface={sid}: 체크리스트 게이트 — 점검 문구를 보낸다({rounds}번째)"
            );
            self.send_turn(&host, sid, &text, None);
        }
    }

    /// 켜고 끈다 — IPC · CLI 가 부른다(보내기 경로는 [`arm_for_send`]).
    pub(crate) fn set_gate(&mut self, sid: u32, on: bool) -> bool {
        let Some(c) = self.convos.get_mut(&sid) else {
            return false;
        };
        // 켜는 순간의 마지막 턴은 판정하지 않는다 — 켠 뒤에 끝나는 턴부터 본다.
        arm_for_send(c, on);
        tracing::info!(
            "[agent_session] surface={sid}: 체크리스트 게이트 {}",
            if on { "켬" } else { "끔" }
        );
        true
    }

    /// `agent_session.gate` — `state` 가 `on` · `off` 면 바꾸고, `status` 면 보기만 한다.
    pub(crate) fn gate_by_ipc(&mut self, params: &Value) -> Result<Value, IpcMethodError> {
        let host = self
            .host
            .clone()
            .ok_or_else(|| IpcMethodError::new(i18n::t("sup.err.worker_spawn")))?;
        let (sid, _session) = crate::ipc::session_for(&SdkHost(&host), params)?;
        if !self.convos.contains_key(&sid) {
            return Err(IpcMethodError::new(i18n::t("sup.sync.need_tab")));
        }
        let state = params
            .pointer("/params/state")
            .or_else(|| params.get("state"))
            .and_then(Value::as_str)
            .unwrap_or("status");
        match state {
            "on" => {
                self.set_gate(sid, true);
            }
            "off" => {
                self.set_gate(sid, false);
            }
            "status" => {}
            other => return Err(IpcMethodError::new(i18n::t1("sup.gate.bad_state", other))),
        }
        let c = &self.convos[&sid];
        Ok(json!({ "surface_id": sid, "gate": c.gate.on, "rounds": c.gate.rounds }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn k() -> Knobs {
        Knobs {
            prompt: default_prompt(),
            sentinel: DEFAULT_SENTINEL.into(),
            max_rounds: 3,
        }
    }

    fn turn(sent: &str, got: &str) -> Turn {
        Turn {
            sent: sent.into(),
            got: got.into(),
            pending: false,
            at: None,
            error: None,
        }
    }

    #[test]
    fn the_sentinel_passes_and_its_absence_sends_the_checklist() {
        // U-G9
        let k = k();
        let gate = effective_prompt(&k);
        assert_eq!(
            decide(
                &turn("일해", "끝 [[TASTY-CHECKLIST-DONE]]"),
                false,
                &gate,
                &k,
                0
            ),
            Decision::Pass
        );
        assert_eq!(
            decide(&turn("일해", "다 했다"), false, &gate, &k, 0),
            Decision::Send { rounds: 1 }
        );
    }

    #[test]
    fn rounds_stop_at_the_limit_and_restart_on_a_new_message() {
        let k = k();
        let gate = effective_prompt(&k);
        assert_eq!(
            decide(&turn(&gate, "아직"), false, &gate, &k, 2),
            Decision::Send { rounds: 3 }
        );
        assert_eq!(
            decide(&turn(&gate, "아직"), false, &gate, &k, 3),
            Decision::Pass,
            "상한"
        );
        assert_eq!(
            decide(&turn("새 일", "했다"), false, &gate, &k, 3),
            Decision::Send { rounds: 1 },
            "사용자 새 말은 0 부터"
        );
    }

    #[test]
    fn failed_stopped_or_empty_turns_are_not_judged() {
        let k = k();
        let gate = effective_prompt(&k);
        let mut failed = turn("일해", "x");
        failed.error = Some("boom".into());
        assert_eq!(decide(&failed, false, &gate, &k, 0), Decision::Pass);
        assert_eq!(
            decide(&turn("일해", "x"), true, &gate, &k, 0),
            Decision::Pass,
            "중지한 턴"
        );
        assert_eq!(
            decide(&turn("", "에이전트가 이어서"), false, &gate, &k, 0),
            Decision::Pass
        );
    }

    #[test]
    fn a_prompt_without_the_sentinel_gets_the_closing_line() {
        let mut k = k();
        assert!(
            effective_prompt(&k).contains(DEFAULT_SENTINEL),
            "기본 문구는 표지를 품는다"
        );
        k.prompt = "점검해라".into();
        assert!(
            effective_prompt(&k).contains(DEFAULT_SENTINEL),
            "표지 없는 문구에는 끝내는 법을 덧붙인다"
        );
    }

    #[test]
    fn a_loop_send_is_read_from_its_own_field_and_the_snapshot_round_trips() {
        assert!(parse_loop("about:blank#agent-send=3&t=hi&lp=1"));
        assert!(!parse_loop("about:blank#agent-send=3&t=hi"));
        // 사용자가 친 `lp=1` 은 인코딩돼 글 안에 있다 — 칸이 아니다.
        assert!(!parse_loop("about:blank#agent-send=3&t=lp%3D1"));
        assert!(gate_from_snapshot(&with_gate(
            json!({"session_id": "s"}),
            true
        )));
        assert!(!gate_from_snapshot(&with_gate(
            json!({"session_id": "s"}),
            false
        )));
    }

    /// Loop 로 보내면 켜지고 라운드는 0, 지금 마지막 턴은 판정하지 않는다. 그냥 보내면 꺼진다.
    #[test]
    fn sending_arms_or_disarms_the_gate() {
        let mut c = Convo::default();
        c.turns.push(turn("앞의 일", "끝"));
        c.gate.rounds = 2;
        arm_for_send(&mut c, true);
        assert!(c.gate.on);
        assert_eq!(c.gate.rounds, 0);
        assert_eq!(
            c.gate.judged,
            Some(0),
            "보내기 전의 턴은 판정 대상이 아니다"
        );
        arm_for_send(&mut c, false);
        assert!(!c.gate.on);
    }

    /// 보내기 주소가 게이트를 정한다 — Loop 칸이 있으면 켜고, 없으면 끈다.
    #[test]
    fn the_send_address_arms_or_disarms_the_gate() {
        let mut c = Convo::default();
        arm_for_send_url(&mut c, 3, "about:blank#agent-send=3&t=hi&lp=1");
        assert!(c.gate.on, "Loop 로 보냈는데 게이트가 꺼져 있다");
        arm_for_send_url(&mut c, 3, "about:blank#agent-send=3&t=hi");
        assert!(!c.gate.on, "그냥 보냈는데 게이트가 켜져 있다");
    }

    #[test]
    fn manifest_defaults_match_the_code() {
        let m = include_str!("../tasty-plugin.toml");
        let field = |key: &str, f: &str| {
            m.split("[[contributes.settings_pages.items]]")
                .find(|b| b.contains(&format!("storage_key = \"{key}\"")))
                .unwrap_or_else(|| panic!("{key} 칸이 없다"))
                .lines()
                .find_map(|l| l.trim().strip_prefix(&format!("{f} = ")))
                .unwrap_or_else(|| panic!("{key}.{f} 가 없다"))
                .trim()
                .trim_matches('"')
                .to_string()
        };
        // 문구 · 표지 칸은 읽기 전용 글이다 — 설정 창이 보이는 기본 글이 코드가 쓰는 기본값과 같아야 한다.
        // 문구는 같은 번역 키를 가리키고(`default_prompt`), 표지는 상수를 그대로 싣는다.
        for key in [PROMPT_KEY, SENTINEL_KEY] {
            assert_eq!(
                field(key, "kind"),
                "text",
                "{key} 를 고칠 수 있는 칸으로 냈다"
            );
        }
        assert_eq!(field(PROMPT_KEY, "default_key"), "sup.default.gate_prompt");
        assert!(include_str!("gate.rs").contains("crate::i18n::t(\"sup.default.gate_prompt\")"));
        assert_eq!(field(SENTINEL_KEY, "default"), DEFAULT_SENTINEL);
        assert_eq!(
            field(ROUNDS_KEY, "default").parse::<f64>().ok(),
            Some(DEFAULT_MAX_ROUNDS)
        );
        assert_eq!(
            field(ROUNDS_KEY, "min").parse::<f64>().ok(),
            Some(ROUNDS_MIN)
        );
        assert_eq!(
            field(ROUNDS_KEY, "max").parse::<f64>().ok(),
            Some(ROUNDS_MAX)
        );
    }
}
