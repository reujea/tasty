#![forbid(unsafe_code)]
// 이유: 시험 빌드에서만 `let _` 로 값을 버린다 — `i18n::tr()` 가 실물 lang
// 파일을 임시 폴더에 풀 때다(만들기·쓰기 실패는 빈 표가 되어 시험이
// 빨간불로 잡는다). 출하 경로에는 그 코드가 없다.
#![cfg_attr(test, allow(clippy::let_underscore_must_use))]

//! Agent Session plugin — Claude Code 를 stream-json 모드로 띄워 대화 탭(`agent_session`)으로 보인다.
//!
//! claude 자식은 이 plugin 프로세스가 직접 띄우고 쥔다([`local`]). 탭은 webview 문서이고 턴 기록은
//! `webview.post_message` 로 증분 갱신한다. 실행 설정은 이름별 프로필 파일(`agents`)에서 온다.
//! 동작 계약은 `docs/surfaces/agent-session/index.md` 에 있다.
//!
//! # 이 plugin 이 하지 않는 것
//!
//! - **호스트의 `terminal.*` 를 대체하지 않는다.** 그쪽은 *"이 surface 의 자식"* 을 묻고
//!   이쪽은 *"이 plugin 이 띄운 세션"* 을 묻는다 — 다른 물음이라 합치지 않는다.
//! - claude 가 아닌 에이전트는 띄우지 않는다.
//!
//! # 의존 방향
//!
//! `agent-supervisor` 크레이트에 의존하지 **않는다**. 계약은 소켓과 JSON 뿐이며
//! 이 plugin 은 별도 OS 프로세스다 — 호스트 코드에도 의존하지 않고
//! `tasty-plugin-sdk` 만 쓴다.

/// **`supervisor` 의 구현 세부다** — 밖에서 직접 부르지 않는다.
/// 소켓·프레이밍이 이 안에 있고, 계약은 `supervisor::Supervisor` 가 낸다.
mod activity;
mod add_dir;
mod agent_log;
mod agents;
mod budget;
mod cache_watch;
mod catch_up;
mod clear;
mod client;
mod commands;
mod context_menu;
mod copy_from;
mod folder_pick;
mod gate;
mod history;
mod hookless;
mod i18n;
mod idle_clock;
mod idle_reclaim;
mod ipc;
mod lazy_webview;
mod local;
mod manage;
mod md_table;
mod messages;
mod models;
mod overdue;
mod own_turns;
mod prompts;
mod rate_block;
mod rate_meter;
mod remaining;
mod retry_429;
mod roles;
mod send_queue;
mod session_info;
mod session_log;
mod session_resolve;
mod session_surface;
mod shell_path;
mod skills;
mod start;
mod statusline;
mod stream;
mod subagents;
mod supervisor;
mod surface_link;
mod sync_compact;
mod sys_note;
mod tell;
mod traffic;
mod turn_archive;
mod turn_time;
mod usage;
mod view_state;

/// 자동 sync 주기. 회수 임계(기본 600초)보다 훨씬 촘촘하되, 호출 비용
/// (~0.10초)이 묻힐 만큼은 길게.
const AUTO_SYNC_EVERY: std::time::Duration = std::time::Duration::from_secs(30);

use ipc::*;
use serde_json::{Value, json};
use supervisor::Supervisor;
use tasty_plugin_sdk::{
    HostHandle, IpcMethodCtx, IpcMethodError, Plugin, SurfaceCreateCtx, SurfaceResult,
};

const PLUGIN_ID: &str = "com.tasty.agent-session";
const PLUGIN_VERSION: &str = env!("CARGO_PKG_VERSION");

/// **전제 미충족** — 데몬 부재·소켓 사망. 재시도해도 같다.
///
/// 그쪽 CLI 의 종료 코드 2 와 같은 축이다. JSON-RPC 구현 정의 범위
/// (-32000..-32099)에서 골랐다.
const CODE_PRECONDITION: i32 = -32001;
/// 프로토콜 불일치 — 프레이밍·JSON 모양이 어긋났다.
const CODE_PROTOCOL: i32 = -32002;
/// **데몬이 거절했다** — 말은 통했고 요청이 안 받아들여졌다.
///
/// ⚠️ `CODE_PROTOCOL` 과 가른다. 저것은 *"말이 안 통한다"* 라 연결을
/// 다시 맺어야 하고, 이것은 **요청을 고쳐야** 한다(없는 세션·없는 agent·
/// 맞지 않는 상태). 한 코드로 합치면 소비자가 재시도 여부를 못 정한다.
const CODE_DAEMON_REFUSED: i32 = -32003;

/// 데몬 오류 `kind` 를 우리 코드로 옮긴다.
///
/// **`reason` 문자열로 분기하지 않는다** — 그것은 사람용이라 바뀐다.
/// supervisor 가 `kind` 를 구조로 주는 이유가 이것이다(그쪽 spec §4).
///
/// **모르는 `kind` 는 거절로 본다** — 결함(`failed`)으로 올리면 없는
/// 회귀를 세고, 전제 미충족으로 내리면 진짜 결함을 놓친다. 그 사이가
/// *"우리가 모르는 거절"* 이다.
/// 데몬 오류를 **한 자리에서** IPC 오류로 옮긴다.
///
/// 종전에는 이 갈래가 네 곳에 흩어져 있었고, `Daemon` 을 더하자 그
/// 넷이 전부 컴파일 오류가 됐다 — 갈래가 늘 때마다 같은 일이 난다.
fn to_ipc_error(e: supervisor::ClientError) -> IpcMethodError {
    // **결함만 경고로 올린다.** 전제 미충족(데몬 없음·CLI 없음)까지
    // 경고로 찍으면 로그가 환경 문제로 덮여 진짜 회귀가 묻힌다.
    if e.is_product_failure() {
        tracing::warn!("agent-supervisor 제품 결함: {e}");
    }
    match e {
        // 전제 미충족을 결함으로 올리지 않는다 — 데몬이 없는 것은
        // 환경이지 버그가 아니며, 섞으면 사용자가 무한 재시도한다.
        supervisor::ClientError::Unavailable(m) => IpcMethodError::with_code(m, CODE_PRECONDITION),
        // 데몬이 묶였거나 답이 늦은 것도 환경이다 — 결함으로 안 올린다.
        e @ supervisor::ClientError::TimedOut(_) => {
            IpcMethodError::with_code(e.to_string(), CODE_PRECONDITION)
        }
        supervisor::ClientError::Daemon { kind, detail } => {
            IpcMethodError::with_code(detail, code_for_daemon_kind(&kind))
        }
    }
}

fn code_for_daemon_kind(kind: &str) -> i32 {
    match kind {
        // 환경 문제 — 재시도해도 같다. 사용자가 고칠 것이 있다.
        "precondition" => CODE_PRECONDITION,
        // 제품 결함 — 회귀로 집계된다.
        "failed" => CODE_PROTOCOL,
        // 요청을 고치면 된다(없는 세션·없는 agent·맞지 않는 상태·잘못된 요청).
        _ => CODE_DAEMON_REFUSED,
    }
}

/// 맥락 워커가 끝을 알리는 자기 호출 — `begin_started` 가 띄운 워커만 부른다.
const BRIEF_DONE: &str = "agent_session.brief_done";

/// 띄우고 이은 세션과, 그 세션에 아직 안 보낸 첫 턴들.
struct Started {
    id: String,
    /// 자기 자리를 알려 주는 첫 턴(`session_brief`).
    brief: String,
    /// 시작 요청에 실려 온 첫 메시지.
    prompt: Option<String>,
    /// 데몬이 띄우며 남긴 경고(protocol 15 `session.warnings` 의 `detail`) — 탭에 보인다.
    warnings: Vec<String>,
}

#[derive(Default)]
struct SupervisorPlugin {
    /// `on_start` 에서 받아 둔다 — `create_surface` 는 host 를 안 준다(SDK 계약).
    host: Option<HostHandle>,
    /// `agent_session` surface 별 대화 기록.
    convos: session_surface::Convos,
    /// `file_picker.trigger` 로 보낸 요청 id → 그 요청을 낸 surface.
    ///
    /// ⚠️ 답(`file_picker.result`)에는 **surface 가 안 실려 온다** —
    /// `request_id` 뿐이다. 이 표가 없으면 어느 탭의 폴더를 바꿀지 모른다.
    pending_pick: std::collections::HashMap<u64, u32>,
    /// 탭이 보내지 않은 턴까지 포함한 "에이전트가 일하는 중" 표시.
    activity: activity::Activity,
    /// 현행화 설정 4칸의 짧은 수명 캐시 — 흐름 이벤트마다 도는 자리가 호스트에 다시 묻지 않게.
    knobs: sync_compact::KnobCache,
    /// 이 탭이 안 보낸 턴의 답을 대화에 붙이는 세션 구독.
    streams: stream::Streams,
    /// 대화 탭의 턴을 기다리는 `agent_session.tell` 들(`tell` 모듈).
    tells: tell::Tells,
    /// 이번 잠에 회수 표시를 이미 켠 탭(`ipc::handle_sync`) — 다시 켜지 않는다.
    reclaim_marked: std::collections::BTreeSet<u32>,
    /// 탭의 대화 비우기를 기다리는 `agent_session.clear` 들(`clear` 모듈).
    clears: clear::Waiting,
    /// agent 프로필별 429 차단 — 막힌 프로필의 자동 전송을 함께 멈춘다(`rate_block`).
    blocks: rate_block::Blocks,
    /// agent 프로필별 최근 1분 사용 — 별도 스레드가 잰다(`rate_meter`).
    meters: rate_meter::Meters,
}

/// 피커 결과를 **어느 탭의 어떤 폴더**로 풀지 정한다.
///
/// host 호출과 떼어 둔다 — 이 판단(내 요청인가 · 취소인가 · 폴더가
/// 뽑히는가)이 셋 다 조용히 틀릴 수 있는 자리라 시험이 닿아야 한다.
///
/// ⚠️ **표에서 지우는 것은 취소여도 한다.** 안 지우면 취소된 요청이
/// 표에 영영 남는다(요청 id 는 재사용되지 않으니 샌다).
fn resolve_pick(
    pending: &mut std::collections::HashMap<u64, u32>,
    r: &folder_pick::ResultWire,
) -> Option<(u32, String)> {
    let sid = pending.remove(&r.request_id)?;
    // 취소는 **아무것도 안 바꾼다** — 쳐 둔 경로를 지우면 안 된다.
    Some((sid, folder_pick::dir_from_result(r)?))
}

impl SupervisorPlugin {
    /// 대화 탭의 조작 링크(중지 · 비우기 · 이전 대화)면 처리하고 `true` — 아니면 `false`(다른 갈래가 본다).
    fn tab_control(&mut self, host: &HostHandle, sid: u32, url: &str) -> bool {
        if session_surface::parse_stop(url) {
            self.stop_from_tab(host, sid);
        } else if clear::parse_click(url) {
            self.clear_from_tab(host, sid, None);
        } else if self.add_dir_typed(host, sid, url) {
            // 입력칸에 친 `/add-dir` — 데몬의 세션별 추가 폴더로 간다.
        } else if self.clear_typed(host, sid, url) {
            // 입력칸에 친 `/clear` — 말이 아니라 비우기다.
        } else if session_surface::parse_older(url) {
            if let Some(c) = self.convos.get_mut(&sid) {
                turn_archive::expand_older(&SdkHost(host), sid, c);
            }
        } else if let Some(what) = subagents::parse(url) {
            // "하위 에이전트" 줄 · 패널 머리 — 패널을 열고 닫거나 다시 읽는다.
            if let Some(c) = self.convos.get_mut(&sid) {
                subagents::click(
                    &SdkHost(host),
                    &supervisor::LocalSupervisor::new(),
                    sid,
                    c,
                    what,
                );
            }
        } else if let Some(c) = self.convos.get(&sid)
            && statusline::copy_cwd(&SdkHost(host), sid, c, url)
        {
            // 상태줄의 작업 폴더 — 전체 경로를 복사했다.
        } else if let Some(c) = self.convos.get(&sid)
            && statusline::copy_session(&SdkHost(host), sid, c, url)
        {
            // 상태줄의 대화 id — 전체 id 를 복사했다.
        } else if statusline::copy_surface(&SdkHost(host), sid, url) {
            // 상태줄의 surface id — 그 값을 복사했다.
        } else if statusline::parse_toggle(url)
            && let Some(c) = self.convos.get_mut(&sid)
        {
            // 상태줄 접기 · 펴기 — 탭이 쥐고 다시 그린다.
            c.status_folded = !c.status_folded;
            self.activity.refresh_status(&SdkHost(host), sid, c);
        } else if let Some(c) = self.convos.get_mut(&sid)
            && prompts::handle_click(
                &SdkHost(host),
                &supervisor::LocalSupervisor::new(),
                sid,
                c,
                url,
            )
        {
            // 물음(권한 확인 · 질문)의 답 단추 — 답을 보내고 카드를 거뒀다.
        } else {
            return false;
        }
        true
    }

    /// 대화 탭의 중지(단추 · Esc) — 이 surface 세션의 도는 턴만 멈춘다. 보낸 것을 기억해,
    /// 곧 실패로 닫힐 그 턴을 실패가 아니라 멈춘 턴으로 그리게 한다(`finish_turn`).
    fn stop_from_tab(&mut self, host: &HostHandle, sid: u32) {
        let r = ipc::handle_abort(
            &SdkHost(host),
            &supervisor::LocalSupervisor::new(),
            &serde_json::json!({ "surface_id": sid }),
        );
        match r {
            Ok(_) => {
                if let Some(c) = self.convos.get_mut(&sid) {
                    c.stop_requested = true;
                }
                tracing::info!("[agent_session] surface={sid}: 중지를 보냈다");
            }
            Err(e) => tracing::warn!("[agent_session] surface={sid}: 중지 실패: {e:?}"),
        }
        // 데몬이 모르는 턴은 데몬 중지로 안 닫힌다 — 탭에서 닫는다(`overdue::should_force_stop`).
        let now = std::time::Instant::now();
        let Some(c) = self.convos.get_mut(&sid) else {
            return;
        };
        let active = self.activity.daemon_active(c);
        if overdue::should_force_stop(c, active, now) {
            let closed = overdue::force_stop(c);
            tracing::info!(
                "[agent_session] surface={sid}: 중지 — 탭이 기다리던 턴 {closed:?} 을 닫았다"
            );
            for at in closed {
                session_surface::patch(&SdkHost(host), sid, &session_surface::stopped_msg(at));
            }
            if let Some(c) = self.convos.get(&sid) {
                self.activity.refresh_status(&SdkHost(host), sid, c);
            }
            self.flush_queues();
        } else {
            c.last_stop_at = Some(now);
        }
    }

    /// 한 턴을 보낸다 — 화면에 보일 것만 여기서 만들고 **왕복은 워커가** 한다.
    ///
    /// **함수로 뽑은 이유**(0.1.51): 시작 폼의 *첫 메시지* 도 같은 길로
    /// 보내야 한다. 블록을 복사하면 두 벌이 생기고, 한쪽만 고쳐지는 날
    /// **그쪽 경로에서만 답이 안 오는** 형태로 나타난다 — 이 저장소가
    /// 여러 번 밟은 자리다.
    ///
    /// `staged` 는 페이지가 대기 칸에 올려 둔 임시 항목 번호다 — 보낸 말을 그 자리에서
    /// 빼고 대화 끝에 진행 중 턴으로 옮긴다(`send_queue::settle_script`).
    fn send_turn(&mut self, host: &HostHandle, sid: u32, text: &str, staged: Option<u64>) {
        let text = text.to_string();
        let Some(session) = self.convos.get(&sid).and_then(|c| c.session_id.clone()) else {
            return;
        };
        let at = match self.convos.get_mut(&sid) {
            Some(c) => session_surface::begin_turn(c, &text),
            None => return,
        };
        // 대기열에 있던 `tell` 은 이 턴에 실렸다 — 이 턴의 답으로 답한다.
        self.tells.bind(sid, at);
        if let Some(c) = self.convos.get(&sid) {
            session_surface::patch(
                &SdkHost(host),
                sid,
                &send_queue::settle_msg(staged, &c.queued, Some(&text)),
            );
            self.activity.refresh_status(&SdkHost(host), sid, c);
        }
        //  **여기서 다시 싣지 않는다**(0.1.24). 보낸 말은 위 스크립트가 그 자리만
        // 그린다 — 문서를 갈아끼우면 (1) 깜빡이고 (2) 사용자가 그 사이 친 다음
        // 메시지가 **지워진다**(실사용 보고 2026-09-30).
        //
        // 모델(`Convo.turns`)에는 `begin_turn` 이 이미 넣었으므로, 탭을
        // 닫았다 열거나 재시작해도 그 턴은 스냅샷으로 되살아난다.

        let worker_host = host.clone();
        if std::thread::Builder::new()
            .name(format!("agent-session-send-{sid}"))
            .spawn(move || {
                let sup = supervisor::LocalSupervisor::new();
                // 상한을 넘긴 것은 실패가 아니다 — 턴은 데몬에서 계속 돌 수 있다.
                // 그 답은 구독(`stream`)이 받아 이 자리에 붙인다.
                // `raw` 는 이 턴을 기다리는 `tell` 에 그대로 돌려준다 — 탭 없는 길과 모양이 같다.
                let (ok, overdue, body, raw) = match sup.send_input(&session, &text) {
                    Ok(v) => (true, false, session_surface::answer_of(&v), v),
                    Err(e @ supervisor::ClientError::TimedOut(_)) => {
                        (false, true, e.to_string(), Value::Null)
                    }
                    Err(e) => (false, false, e.to_string(), Value::Null),
                };
                // 되던지기가 실패하면 plugin 이 내려가는 중이다 — 조용히 끝낸다.
                #[expect(clippy::let_underscore_must_use, reason = "A failed self-invoke means the plugin is shutting down; nobody is left to tell.")]
                let _ = worker_host.self_invoke(
                    "agent_session.turn_done",
                    json!({ "surface_id": sid, "at": at, "ok": ok, "overdue": overdue, "text": body, "raw": raw }),
                );
            })
            .is_err()
        {
            //  워커를 못 띄우면 **그 턴이 영영 대기로 남는다**. 조용히
            // 두지 않고 그 자리에 사유를 적는다.
            if let Some(c) = self.convos.get_mut(&sid) {
                session_surface::finish_turn(c, at, Err(crate::i18n::t("sup.err.worker_spawn")));
            }
            if let Some(c) = self.convos.get(&sid) {
                session_surface::push(&SdkHost(host), sid, c, false);
            }
        }
    }

    /// 이 표면을 되살릴 스냅샷 — 이어진 세션 id 하나다.
    ///
    /// **`surface.meta` 만으로는 재시작을 못 넘는다.** 호스트가 복원 직후
    /// live 아닌 Surface scope 를 전부 지우고(`purge_dead_surfaces`)
    /// `surface_id` 는 매 실행 재발급되므로, 옛 id 에 달린 짝은 사라진다.
    /// 레이아웃 스냅샷은 호스트가 파일로 영속하므로 그 길로 나른다.
    fn snapshot_for(&self, surface_id: u32) -> Value {
        // 캐시가 아니라 **지금 실물을 묻는다** — 잇기는 언제든 바뀐다
        // (`link-add`). 캐시한 값을 저장하면 마지막 잇기가 안 실린다.
        let linked = self
            .host
            .as_ref()
            .and_then(|h| surface_link::session_of_surface(&SdkHost(h), surface_id).ok());
        // 대화도 함께 싣는다(R4) — 데몬의 `output` 은 **답만** 들고 질문이
        // 없어 화면을 재구성하지 못한다(실측). 이 탭이 무엇을 보여 주고
        // 있었는지는 우리만 안다.
        let turns = self
            .convos
            .get(&surface_id)
            .map(|c| c.turns.as_slice())
            .unwrap_or(&[]);
        let queued = self
            .convos
            .get(&surface_id)
            .map(|c| c.queued.as_slice())
            .unwrap_or(&[]);
        let gate_on = self.convos.get(&surface_id).is_some_and(|c| c.gate.on);
        gate::with_gate(
            send_queue::with_queued(
                session_surface::snapshot_with_turns(linked.as_deref(), turns),
                queued,
            ),
            gate_on,
        )
    }

    /// `agent_session.tell` 을 보내고 **답은 나중에** 한다 — 대화 탭이면 그 탭의 대기열로, 아니면 워커로.
    ///
    /// 여기서 난 오류도 `reply` 로 보낸다 — 답을 미뤘으므로 돌려주는 값은 버려진다.
    fn tell_later(&mut self, params: &Value, reply: tell::Reply) {
        let Some(hh) = self.host.clone() else {
            reply(Err(IpcMethodError::new(i18n::t("sup.err.worker_spawn"))));
            return;
        };
        let target = session_for(&SdkHost(&hh), params)
            .and_then(|(sid, session)| Ok((sid, session, ipc::tell_text(params)?)));
        let (sid, session, text) = match target {
            Ok(t) => t,
            Err(e) => {
                reply(Err(e));
                return;
            }
        };
        let Some(c) = self.convos.get_mut(&sid) else {
            tell::direct(hh, reply, sid, session, params.clone());
            return;
        };
        let busy = self.activity.turn_busy(c);
        // 물음(권한·AskUserQuestion)을 기다리는 탭이면 이 말은 대기열로 들어갈 뿐 물음을 풀지 못한다.
        // 답을 기다리게 두면 보낸 쪽은 상한까지 서 있다가 "도는 중" 만 받는다 — 곧바로 그렇게 답한다.
        if tell::waits_on_question(c) {
            send_queue::push(c, &text);
            reply(Ok(tell::queued_behind_question(sid, &session)));
            session_surface::patch(
                &SdkHost(&hh),
                sid,
                &send_queue::settle_msg(None, &c.queued, None),
            );
            return;
        }
        self.tells.park(sid, session, reply, tell::BUDGET);
        match send_queue::take_or_queue(c, &text, busy) {
            Some(batch) => self.send_turn(&hh, sid, &batch, None),
            None => {
                // 터미널 입력과 같은 로그 — 갇힌 tell 을 로그로 찾을 수 있게 한다(B37).
                tracing::info!(
                    "[agent_session] surface={sid}: 턴이 도는 중이라 tell 을 쌓았다 ({}건 대기)",
                    c.queued.len()
                );
                session_surface::patch(
                    &SdkHost(&hh),
                    sid,
                    &send_queue::settle_msg(None, &c.queued, None),
                )
            }
        }
    }

    /// 쌓인 말이 있는 탭 중 **세션이 한가해진 것**에 한 메시지로 합쳐 보낸다.
    ///
    /// 턴의 끝을 아는 자리가 셋이라(이 탭의 답 · 구독 · 활동 폴링) 셋 다 부른다.
    /// 이 탭의 답이 와도 데몬이 아직 턴을 돈다고 하면 다음 폴링까지 기다린다 —
    /// 데몬이 그 세션을 놓기 전에 보내면 앞 턴과 겹친다.
    fn flush_queues(&mut self) {
        let Some(host) = self.host.clone() else {
            return;
        };
        // 설정을 짧은 캐시로 다시 읽는다 — 트래픽 한도가 이 자리에서 조절기에 걸린다(`KnobCache::get`).
        // 쌓인 말을 보내기 전이라, 그 전송이 세션을 다시 띄우면 그 자식은 지금 설정으로 뜬다.
        let knobs = self.knobs.get(&SdkHost(&host), std::time::Instant::now());
        // 상태줄의 두 시계 — 휴식 시계는 탭 조작 · 명령으로도 밀리는데 그 자리는 상태줄을 안 그린다.
        self.note_clocks(&host, &knobs);
        // 메모리 절약 — 열린 문서가 쓰던 글을 보낼지 정한다(`view_state`).
        self.note_view_saver(&host, knobs.memory_saver);
        let ready: Vec<(u32, String)> = self
            .convos
            .iter_mut()
            .filter(|(_, c)| !c.queued.is_empty())
            .filter_map(|(&sid, c)| {
                if self.activity.turn_busy(c) {
                    return None;
                }
                send_queue::take_batch(c).map(|t| (sid, t))
            })
            .collect();
        for (sid, text) in ready {
            tracing::info!("[agent_session] surface={sid}: 쌓인 말을 합쳐 보낸다");
            self.send_turn(&host, sid, &text, None);
        }
        // 턴 끝 · 구독 · 폴링이 모두 여기를 지난다 — 게이트(먼저)와 현행화의 다음 단계도 여기서 판정한다.
        self.run_pending_gates();
        self.apply_meters();
        self.run_pending_syncs();
        self.run_pending_retries();
    }

    /// `restoring` 이면 `params` 는 이 plugin 이 저장한 스냅샷이다 — 그 안의
    /// `session_id` 는 데몬에 묻지 않고 잇는다(`session_resolve::link_saved`).
    fn open_session_surface(&mut self, surface_id: u32, params: &Value, restoring: bool) {
        let Some(host) = self.host.clone() else {
            return;
        };
        let h = SdkHost(&host);
        // 대화 탭 복제(`copy_of`) — 원본 탭의 설정을 `agent` 갈래가 읽는 칸으로 바꿔 아래를 그대로 지난다.
        // 못 읽으면 시작 화면에 사유를 싣는다(원본이 그새 닫혔거나 세션이 끊긴 경우).
        let mut copy_error = None;
        let copied;
        let params = match copy_from::source_of(params).filter(|_| !restoring) {
            Some(src) => {
                let gate_on = self.convos.get(&src).is_some_and(|c| c.gate.on);
                match copy_from::read_source(&h, &supervisor::LocalSupervisor::new(), src, gate_on)
                {
                    Ok(c) => {
                        copied = copy_from::apply_to(params, &c);
                        &copied
                    }
                    Err(why) => {
                        copy_error = Some(why);
                        params
                    }
                }
            }
            None => params,
        };
        // 폼 값은 `params.params` 아래에 중첩돼 온다(SDK 계약 — html·markdown
        // plugin 과 같다). 평평한 자리도 함께 본다.
        let field = |k: &str| -> Option<String> {
            params
                .pointer(&format!("/params/{k}"))
                .or_else(|| params.get(k))
                .and_then(Value::as_str)
                .map(str::to_string)
                .filter(|v| !v.trim().is_empty())
        };

        // 세션을 정하는 순서는 **셋**이다:
        // 1. `session_id` 로 지목    — 이미 있는 것에 붙는다
        // 2. `agent` 로 새로 띄운다  — 그리고 이 탭에 잇는다
        // 3. 둘 다 없으면 이 surface 에 이미 이어진 것
        // **meta 는 평평한 칸에서 안 찾는다**(2026-10-06 정정).
        //
        // 호스트가 레이아웃·preset 을 담을 때 이 surface 의 `surface_meta` 를
        // 함께 싣는데, **전용 칸**(`__surface_meta`)에 둔다 — plugin 데이터와
        // 섞으면 복원 때 어느 키가 meta 에서 왔는지 가릴 수 없다.
        //
        // 그리고 복원 시점에 호스트가 그것을 **새 surface id 로 되심는다**
        // (id 는 재시작하면 바뀐다 — 실측 2 -> 4). 그러니 우리는 평소대로
        // 3번 갈래(`session_of_surface`)로 물으면 된다 — 그쪽이 `surface.
        // meta.get` 을 부른다.
        // 1번 갈래의 실패 사유 — 폼에 남겨 왜 안 이어졌는지 보이게 한다.
        let mut start_error = copy_error;
        // 2번 갈래로 띄웠으면 첫 턴들 — 대화를 만든 뒤 워커로 보낸다.
        let mut started: Option<Started> = None;
        let session = match field("session_id") {
            Some(saved) if restoring => match session_resolve::link_saved(&h, surface_id, &saved) {
                Ok(id) => Some(id),
                Err(why) => {
                    start_error = Some(why);
                    None
                }
            },
            Some(input) => match self.attach_by_input(&h, surface_id, &input) {
                Ok(id) => Some(id),
                Err(why) => {
                    start_error = Some(why);
                    None
                }
            },
            None => match field("agent") {
                Some(agent) => self
                    .start_session_for(
                        &h,
                        &supervisor::LocalSupervisor::new(),
                        surface_id,
                        &agent,
                        params,
                    )
                    // 못 띄운 사유를 시작 화면에 싣는다 — 버리면 빈 폼만 보여 왜 안 됐는지 모른다.
                    .map_err(|why| start_error = Some(why))
                    .ok()
                    .map(|s| {
                        let id = s.id.clone();
                        started = Some(s);
                        id
                    }),
                None => surface_link::session_of_surface(&h, surface_id).ok(),
            },
        };

        // 세션이 없으면 시작 폼을 그린다 — 단추로 놓을 agent 를 지금 도는
        // 세션들에서 모은다(데몬이 소켓으로 설정을 안 내주기 때문이다).
        let (known_agents, attachable) = if session.is_none() {
            session_resolve::form_choices(&h)
        } else {
            (Vec::new(), Vec::new())
        };

        // 시작 화면에만 프로필 명부가 필요하다 — 폴더가 비어도 기본 프로필 하나는 온다(`agents::load`).
        let profiles = if session.is_none() {
            supervisor::LocalSupervisor::new()
                .agent_list()
                .unwrap_or_else(|_| vec![agents::AgentProfile::default_claude()])
        } else {
            Vec::new()
        };

        // **대화를 되싣는다**(R4). 복원이면 `params` 가 곧 우리가 저장한
        // 스냅샷이다 — 신규 생성이면 `turns` 칸이 없어 빈 대화가 된다.
        //
        // ⚠️ 여기서 안 읽으면 저장은 되는데 **화면에 안 나온다** — 저장과
        // 가시성은 다른 축이다(spec 완료조건 2번).
        let turns = session_surface::turns_from_snapshot(params);
        // 디스크로 옮겼던 턴 수 — 파일이 정본이다(스냅샷에 수를 따로 적으면 둘이 갈린다).
        let archived = session
            .as_deref()
            .zip(turn_archive::data_dir())
            .and_then(|(s, d)| turn_archive::archive_path(&d, s))
            .map_or(0, |p| turn_archive::count(&p));
        // 다른 곳에서 쓰던 대화면 이전 턴을 대화 기록에서 싣는다(턴 한도만큼만 메모리에).
        let (turns, archived) =
            history::for_tab(&h, session.as_deref(), turns, archived, restoring);
        // 복원인데 스냅샷이 비었으면 뒤에서 읽는다 — 복원 응답을 늦추지 않는다(`history` 주석).
        if let Some(s) = session
            .as_deref()
            .filter(|_| restoring && turns.is_empty() && archived == 0)
        {
            history::load_in_background(
                host.clone(),
                surface_id,
                s.to_string(),
                turn_archive::read_limits(&h),
            );
        }
        // 복원된 탭이면 빠진 답을 기록 꼬리로 맞춘다 — 도는 턴 중에 plugin 이 교체됐을 수 있다. 스냅샷이 비었어도
        // 켠다: 도는 턴은 스냅샷에 안 남아, 교체 순간 그 턴뿐이던 탭은 빈 채로 온다(실측). 읽는 때는 활동 폴링이
        // 그 세션을 한가하다고 볼 때다(`catch_up` 모듈).
        let catch_up_on_finish = restoring && session.is_some();
        // 쌓여 있던 말도 되살린다 — 세션이 한가하면 다음 폴링이 보낸다.
        let queued = send_queue::restore(session.as_deref(), params);
        // 마지막으로 본 상태줄 값 — meta 에 남겨 둔 것(`surface_link::USAGE_META_KEY`). 다음 원문이 오면 덮는다.
        let usage = session
            .as_ref()
            .and_then(|_| surface_link::load_usage(&h, surface_id))
            .map(|v| usage::from_snapshot(&v))
            .unwrap_or_default();
        // 시작 화면의 역할 칸 · 관리 절 — 세션이 이어진 탭은 안 쓴다.
        let form_roles = if session.is_none() {
            roles::load(roles::default_file().as_deref())
        } else {
            Vec::new()
        };
        let convo = session_surface::Convo {
            // 메모리 절약은 지금 설정으로 시작한다 — 꺼짐으로 그린 첫 문서에 켜짐 메시지(`view.save`)가 처리기보다
            // 먼저 닿으면 사라져, 그 문서는 쓰던 글을 끝내 안 보낸다(VM 실측 2026-11-04).
            view: view_state::ViewState {
                draft: view_state::restore(session.as_deref()),
                save: self.knobs.get(&h, std::time::Instant::now()).memory_saver,
            },
            surface_id,
            usage,
            queued,
            session_id: session,
            known_agents,
            attachable,
            roles: form_roles,
            profiles,
            turns,
            archived,
            start_error,
            catch_up_on_finish,
            gate: gate::GateState {
                on: gate::gate_from_snapshot(params),
                ..Default::default()
            },
            start_warning: started
                .as_ref()
                .filter(|s| !s.warnings.is_empty())
                .map(|s| s.warnings.join("\n")),
            ..Default::default()
        };
        session_surface::push(&h, surface_id, &convo, false);
        self.convos.insert(surface_id, convo);
        if let Some(s) = started {
            self.begin_started(&host, surface_id, s.brief, s.prompt);
        }
    }

    /// 탭 만들기의 `session_id` 칸 — 데몬이 아는 세션으로 풀고 **이 탭에 잇는다**.
    ///
    /// 잇지 않으면 이 탭만 그 세션을 알고, CLI(`tell`·`status`)와 재시작 복원은
    /// surface meta 로 찾으므로 그 탭을 세션 없는 탭으로 본다(실측 2026-10-12).
    fn attach_by_input(
        &self,
        host: &impl surface_link::HostCall,
        surface_id: u32,
        input: &str,
    ) -> Result<String, String> {
        let listed = supervisor::LocalSupervisor::new()
            .list()
            .map(|(rows, _)| rows);
        session_resolve::attach(host, listed, surface_id, input)
    }

    /// 세션을 지운 뒤 목록을 **새로 받는다**.
    ///
    /// `Convo.attachable` 은 폼을 그릴 때 담아 둔 값이다. 지우고 그대로
    /// 다시 그리면 **지운 세션이 목록에 남는다** — 사용자는 삭제가 안 된
    /// 줄 안다.
    fn refresh_attachable(&mut self, surface_id: u32) {
        let Some(host) = self.host.clone() else {
            return;
        };
        let (known, attachable) = session_resolve::form_choices(&SdkHost(&host));
        if let Some(c) = self.convos.get_mut(&surface_id) {
            c.known_agents = known;
            c.attachable = attachable;
            c.tab_id = Some(surface_id);
        }
    }
}

impl Plugin for SupervisorPlugin {
    fn id(&self) -> &str {
        PLUGIN_ID
    }

    fn version(&self) -> &str {
        PLUGIN_VERSION
    }

    /// 회수를 **주기적으로 화면에 맞춘다**.
    ///
    /// # 왜 폴링인가 — 구독으로는 못 잡는다
    ///
    /// 회수는 `session.subscribe` 채널에 **안 온다**(실측 2026-09-21:
    /// `stop` 을 걸어도 조용하다). 그쪽이 내는 것은 턴 이벤트뿐이라
    /// `watch` 로는 영영 못 본다.
    ///
    /// # 왜 별도 스레드인가
    ///
    /// 요청 하나가 plugin 루프를 점유한다(실측: 막힌 채로 두면 호스트가
    /// 60초에 죽인다). 그래서 **재우는 일은 워커가** 하고, 실제 작업은
    /// `self_invoke` 로 정규 경로에 되던진다 — `tasty-plugin-markdown` 이
    /// idle auto-reload 에 쓰는 형태와 같다.
    ///
    /// 비용은 호출당 **~0.10초**이고 **이어진 수와 무관하다**(실측 1건 대
    /// 6건이 같았다 — 대부분이 왕복 비용이다). 30초 주기면 부담이 없다.
    fn on_start(&mut self, host: HostHandle, _bus: tasty_plugin_sdk::BusHandle) {
        self.host = Some(host.clone());
        self.activity.spawn_poller(host.clone());
        let skills_host = host.clone();
        skills::start(move |job| {
            let started = std::time::Instant::now();
            let Some(found) =
                skills::for_session(&supervisor::LocalSupervisor::new(), &job.session)
            else {
                return;
            };
            tracing::info!(
                "[agent_session] surface={} 스킬 훑기 {}ms",
                job.surface_id,
                started.elapsed().as_millis()
            );
            let items = commands::menu_items(job.agent_kind.as_deref(), &found);
            skills::store(&job.session, found);
            session_surface::patch(
                &SdkHost(&skills_host),
                job.surface_id,
                &json!({ "type": "commands", "items": items }),
            );
        });
        self.meters.start();
        if std::thread::Builder::new()
            .name("agent-session-autosync".to_string())
            .spawn(move || {
                loop {
                    std::thread::sleep(AUTO_SYNC_EVERY);
                    // 실패는 **삼킨다** — 데몬이 없을 때가 정상이고, 그때마다
                    // 시끄러우면 로그가 쓸모없어진다. 다음 주기에 또 해 본다.
                    if host.self_invoke("agent_session.sync", json!({})).is_err() {
                        // 되던질 수 없으면 plugin 이 내려가는 중이다 — 끝낸다.
                        break;
                    }
                }
            })
            .is_err()
        {
            tracing::warn!("자동 sync 워커를 못 띄웠다 — 회수 표시는 손으로 sync 해야 한다");
        }
    }

    /// `supervisor` kind 탭이 열렸다 — 세션 목록을 그린다.
    ///
    /// ⚠️ **`host` 를 `on_start` 에서 받아 둔다** — 이 콜백은 host 를 안 준다
    /// (SDK 계약). html·markdown plugin 이 같은 형태다.
    fn create_surface(&mut self, ctx: SurfaceCreateCtx) -> SurfaceResult {
        self.open_session_surface(ctx.surface_id, &ctx.params, false);
        SurfaceResult {
            snapshot: Some(self.snapshot_for(ctx.surface_id)),
            ..Default::default()
        }
    }

    /// 탭을 닫으면 그 세션을 **재운다**(2026-10-02 · 사용자 결정).
    ///
    /// # 왜 재우나 — 죽이지도, 그대로 두지도 않는다
    ///
    /// 종전에는 이 훅을 **구현하지 않았다**(SDK 기본은 빈 몸통). 그래서
    /// 탭을 닫아도 세션이 `running` 으로 남아 프로세스를 계속 점유했고,
    /// 데몬의 유휴 회수가 임계 시간 뒤에야 거뒀다(사용자 보고).
    ///
    /// ⚠️ **`delete` 가 아니다.** `stop` 은 좌표를 보존하므로 되살릴 때
    /// (Ctrl+Shift+T·재시작 복원) `resume` 으로 **대화가 이어진다** —
    /// 실측(2026-10-02): `stopped` 세션에 `send` 하면 자동 resume 되고
    /// 이전 턴의 내용을 기억했다. 지우면 그 복원이 빈 화면이 된다.
    ///
    /// **실패를 삼키지 않는다.** 재우지 못하면 그 세션은 계속 도는데,
    /// 그 사실이 어디에도 안 남으면 *"닫았는데 왜 살아 있나"* 를 다시
    /// 겪는다(지금 이 결함이 그 모양이었다).
    fn destroy_surface(&mut self, surface_id: u32) {
        self.tells.drop_surface(surface_id);
        skills::forget(surface_id);
        self.clears.drop_surface(surface_id);
        // 이 탭이 쥐고 있던 세션 — 없으면(대시보드 등) 할 일이 없다.
        let Some(id) = self
            .convos
            .get(&surface_id)
            .and_then(|c| c.session_id.clone())
        else {
            self.convos.remove(&surface_id);
            return;
        };
        // 이 탭이 디스크로 옮겨 둔 대화도 함께 거둔다 — 탭이 닫히면 메모리의 대화도 사라진다.
        turn_archive::remove_for(&id);
        send_queue::remove_for(&id);
        view_state::remove_for(&id);
        match supervisor::LocalSupervisor::new().stop(&id) {
            Ok(()) => tracing::info!("[agent_session] 탭 닫힘 — 세션 {id} 를 재웠다"),
            Err(e) => tracing::warn!("[agent_session] 탭 닫힘 — 세션 {id} 를 못 재웠다: {e}"),
        }
        self.convos.remove(&surface_id);
    }

    /// 페이지가 navigation 을 시도했다 — 이 surface 의 **입력**이다.
    ///
    /// webview 는 plugin 에 직접 이벤트를 못 보낸다. 그래서 입력 폼이
    /// fragment 로 이동하고 호스트가 그것을 여기로 넘긴다(markdown 선례).
    fn on_webview_navigation_attempt(
        &mut self,
        ctx: tasty_plugin_sdk::WebviewNavigationAttemptCtx,
    ) {
        // 우클릭 — 호스트 메뉴("터미널 ID 복사")를 연다. 매번 남기는 아래 기록에서 뺀다.
        if let Some(req) = context_menu::parse(&ctx.url) {
            if let Some(host) = self.host.clone() {
                context_menu::open(&SdkHost(&host), ctx.surface_id, req);
            }
            return;
        }
        // 쓰던 글(메모리 절약) — 아래 로그보다 먼저 거둔다. 치는 글이 300ms 마다 로그에 남으면 안 된다.
        if self.take_view_nav(ctx.surface_id, &ctx.url) {
            return;
        }
        // 이 surface 가 낸 것이 아니면 무시한다 — 다른 링크까지 입력으로 읽으면
        // 사용자가 안 보낸 말이 에이전트에게 간다.
        // 실물 URL 을 남긴다 — 어떤 모양으로 오는지 추측하지 않는다(한 번
        // 틀린 모양을 가정해 시험까지 그 위에 세웠다).
        tracing::warn!(
            "[agent_session] surface={} navigation url = {}",
            ctx.surface_id,
            ctx.url
        );
        let sid = ctx.surface_id;
        let Some(host) = self.host.clone() else {
            return;
        };
        // 탭 조작(보내기 · 중지 · 비우기 · 폴더 · 응답 …)은 `#` 꼬리표로 온다 — 사람이 손댄 것이니 휴식
        // 시계를 민다. 우리가 부른 적재는 꼬리표가 없다.
        if sync_compact::is_tab_action(&ctx.url)
            && let Some(c) = self.convos.get_mut(&sid)
        {
            c.sync.touch(std::time::Instant::now());
        }

        // **다시 싣기를 여기서 가르지 않는다**(0.1.54 · 0.1.50 되돌림).
        //
        // 0.1.50 이 맨 `about:blank` 를 *우클릭 Reload* 로 보고 다시 그렸다.
        // **그 전제가 틀렸다** — 통지에는 `url` 과 `surface_id` 뿐이고
        // **원인(`cause`)이 안 실린다**(`WebviewNavigationAttemptCtx`).
        // 그래서 *우리가 부른 적재* 와 *사용자 reload* 가 **같은 모양**으로
        // 온다. 결과는 `paint` → 재적재 → 그 통지 → 또 `paint` 였고,
        // 실측에서 세 surface 가 번갈아 **6회** 돌았다.
        //
        // ⚠️ **호스트가 막는 쪽(`NavigationCause::Reload`)은 그대로 둔다** —
        // 거기서는 `cause` 를 안다. 흰 화면은 그쪽이 이미 없앤다. 다만
        // *다시 그려 주는 것* 은 원인을 알 수 있을 때만 할 수 있고, 그
        // 수단이 생기기 전에는 **안 하는 것이 맞다**(틀린 자리에서 그리면
        // 멀쩡한 화면을 덮는다).

        // 대화 조작 — 중지(단추 · Esc, CLI `supervisor abort` 와 같은 처리기) · 이전 대화 펼치기.
        if self.tab_control(&host, sid, &ctx.url) {
            return;
        }

        // 기존 세션에 붙기 — 새로 띄우지 않는다.
        if let Some(id) = session_surface::parse_attach(&ctx.url) {
            self.attach_from_form(&host, sid, &id);
            return;
        }

        // 폴더 찾기 — host 피커를 연다. 답은 `on_event` 로 비동기로 온다.
        if let Some(target) = session_surface::parse_browse(&ctx.url) {
            // 답을 어느 칸에 넣을지 기억한다 — 답에는 요청 id 만 온다. 연결 탭의 칸만 시작 폴더를 준다.
            let start = self.convos.get_mut(&sid).and_then(|c| {
                c.pick_target = target;
                (target == session_surface::PickField::Start && !c.cwd_pick.is_empty())
                    .then(|| c.cwd_pick.clone())
            });
            match host.call(
                "file_picker.trigger",
                folder_pick::trigger_params(sid, start.as_deref(), &ctx.url),
            ) {
                Ok(v) => {
                    match v.get("request_id").and_then(serde_json::Value::as_u64) {
                        Some(rid) => {
                            // 어느 탭의 요청인지 기억한다 — 답에는 surface 가
                            // 안 실려 오고 `request_id` 만 온다.
                            self.pending_pick.insert(rid, sid);
                            // 성공도 남긴다 — 화면을 못 볼 때 *"열렸다"* 와
                            // *"안 눌렸다"* 를 로그만으로 갈라야 한다.
                            tracing::info!(
                                "[agent_session] 폴더 피커 열림 surface={sid} request_id={rid}"
                            );
                        }
                        // 호스트가 OK 를 냈는데 id 가 없다 — 답을 영영 못 받는다.
                        None => tracing::warn!(
                            "[agent_session] file_picker.trigger 응답에 request_id 가 없다: {v}"
                        ),
                    }
                }
                // 피커가 이미 열려 있으면 host 가 거부한다(단일 인스턴스).
                // 조용히 삼키지 않는다 — 단추가 안 먹은 것처럼 보인다.
                Err(e) => tracing::warn!("file_picker.trigger 실패: {e}"),
            }
            return;
        }

        // 폴더 단추 — **시작하지 않는다.** 값만 받아 폼을 다시 그린다.
        // 이 갈래가 없으면 webview 는 폼에서 떠난 채 아무것도 안 그려
        // 빈 화면이 된다(같은 축을 `action=""` 로 한 번 밟았다).
        if let Some(c) = session_surface::parse_cwd_pick(&ctx.url) {
            if let Some(convo) = self.convos.get_mut(&sid) {
                convo.cwd_pick = c;
            }
            if let Some(convo) = self.convos.get(&sid) {
                session_surface::push(&SdkHost(&host), sid, convo, false);
            }
            return;
        }

        // **세션 삭제** — 되돌릴 수 없다. 확인을 거친 것만 실행한다.
        //
        // 첫 클릭(`confirmed=false`)은 **아무것도 하지 않는다** — 화면이
        // 그 행을 확인으로 바꾸는 일은 스크립트가 맡는다. 여기서 다시
        // 그리면 문서가 재적재되어 사용자가 방금 친 검색어가 날아간다.
        // **목록 새로고침** — 읽기라 확인 단계가 없다.
        //
        // 데몬이 정본이고 이 화면은 열 때 받은 값을 들고 있다. 다른
        // 곳에서 세션이 생기거나 사라져도 **이 탭은 모른다** — 그때
        // 쓰는 단추다.
        if session_surface::parse_refresh(&ctx.url) {
            self.refresh_attachable(sid);
            if let Some(c) = self.convos.get(&sid) {
                session_surface::push(&SdkHost(&host), sid, c, false);
            }
            return;
        }

        if let Some((ids, confirmed)) = session_surface::parse_delete_many(&ctx.url) {
            if !confirmed {
                return;
            }
            delete_sessions(&supervisor::LocalSupervisor::new(), &ids);
            // 목록을 다시 그린다 — 지운 것이 사라져야 지워진 줄 안다.
            //
            // **붙을 수 있는 목록을 새로 받아야 한다.** `Convo` 의
            // `attachable` 은 폼을 그릴 때 담아 둔 값이라, 그대로 다시
            // 그리면 방금 지운 세션이 **그대로 남는다**.
            self.refresh_attachable(sid);
            if let Some(c) = self.convos.get(&sid) {
                session_surface::push(&SdkHost(&host), sid, c, false);
            }
            return;
        }

        // 시작 폼의 관리 절(프로필 · 역할) — 고친 뒤 폼을 다시 그린다.
        if let Some(action) = manage::parse(&ctx.url) {
            self.apply_manage(&host, sid, &action);
            return;
        }

        // 시작 폼 — 세션이 없는 탭은 이 폼을 그린다.
        if let Some(form) = session_surface::parse_start(&ctx.url) {
            self.start_from_form(&host, sid, &form);
            return;
        }

        let Some(text) = session_surface::parse_input(&ctx.url) else {
            return;
        };

        // **여기서 잠금 화면을 싣지 않는다**(0.1.17 · 실측으로 뒤집혔다).
        //
        // 종전에는 *"보내는 동안 폼을 잠근다"* 며 `push(busy=true)` 를 먼저
        // 불렀다. 그런데 `send` 가 **동기 블로킹**이라 그 사이 webview 는
        // 그려지지 않는다 — 실측(2026-09-29) 두 `push` 가 **3ms 차이**로
        // 함께 났고(55.685 → 55.688), 제출과는 3.7초 떨어져 있었다.
        //
        // 즉 잠금 화면은 **한 번도 보인 적이 없고**, 문서 전체 재적재를
        // 한 번 더 시켜 **깜빡임만 두 배**로 만들었다. `set_url` 이 유일한
        // 갱신 수단이라 한 번 실을 때마다 흰 바탕이 스친다.
        // **보낼 때 세션을 다시 찾는다.** 탭을 연 **뒤에** 이으면
        // (`link-add`) 열 때 캐시한 값은 비어 있다 — 실물에서 "이 탭에 이어진
        // 세션이 없다" 가 그것이었다. 잇기는 언제든 바뀔 수 있으니 **그때
        // 물어보는 것**이 맞다.
        if let Some(c) = self.convos.get_mut(&sid)
            && c.session_id.is_none()
        {
            c.session_id = surface_link::session_of_surface(&SdkHost(&host), sid).ok();
        }
        //  **전송을 워커에 넘긴다**(0.1.23).
        //
        // `send_input` 은 모델이 답을 다 낼 때까지 안 돌아온다
        // (`client.rs` 의 `TURN_TIMEOUT`). 여기서 그대로 부르면 그 동안
        // plugin 루프가 **통째로 막혀** 두 번째 메시지를 못 받고, 60초를
        // 넘기면 호스트가 plugin 을 죽인다(실측 기록 — `client.rs` 주석).
        //
        // ⇒ 화면에 보일 것만 여기서 만들고(`begin_turn`), 실제 왕복은
        // 스레드가 한다. 답이 오면 `agent_session.turn_done` 으로 **정규
        // 경로에 되던져** 화면을 갱신한다 — 30초 자동 sync 가 쓰는 길과
        // 같은 형태다(`on_start` 참조).
        //  **턴이 도는 동안이면 쌓는다**(`send_queue`). 도는 세션에 또 보내면 데몬
        // 전체가 그 턴을 기다리며 선다(실측 2026-10-12).
        let staged = send_queue::parse_nonce(&ctx.url);
        let Some(c) = self.convos.get_mut(&sid) else {
            return;
        };
        // Loop(Alt+Enter)로 보냈으면 이 말에 체크리스트 게이트를 켜고, 그냥 보냈으면 끈다 — 쌓이는
        // 말이어도 받은 순간에 정한다(마지막으로 보낸 방식이 이긴다).
        gate::arm_for_send_url(c, sid, &ctx.url);
        let busy = self.activity.turn_busy(c);
        match send_queue::take_or_queue(c, &text, busy) {
            Some(now) => self.send_turn(&host, sid, &now, staged),
            None => {
                tracing::info!(
                    "[agent_session] surface={sid}: 턴이 도는 중이라 쌓았다 ({}건 대기)",
                    c.queued.len()
                );
                session_surface::patch(
                    &SdkHost(&host),
                    sid,
                    &send_queue::settle_msg(staged, &c.queued, None),
                );
            }
        }
    }

    /// host 가 미는 이벤트 — 지금은 폴더 피커 결과 하나다.
    fn on_event(&mut self, ctx: tasty_plugin_sdk::EventDispatchCtx) {
        if ctx.envelope.key == context_menu::SELECTED_EVENT {
            if let Some(host) = self.host.clone() {
                context_menu::on_selected(&SdkHost(&host), &ctx.envelope.payload, |sid| {
                    self.convos.contains_key(&sid)
                });
            }
            return;
        }
        if ctx.envelope.key == lazy_webview::WEBVIEW_CREATED_EVENT {
            if let Some(host) = self.host.clone() {
                self.webview_created(&SdkHost(&host), &ctx.envelope.payload);
            }
            return;
        }
        if ctx.envelope.key != folder_pick::FILE_PICKER_RESULT_EVENT {
            return;
        }
        let Some(r) = folder_pick::ResultWire::parse(&ctx.envelope.payload) else {
            tracing::warn!("file_picker.result 모양이 틀리다");
            return;
        };
        // 수신 자체를 남긴다 — 피커는 떴는데 값이 안 실리는 경우와
        // 아예 안 뜬 경우를 로그로 가른다.
        tracing::info!(
            "[agent_session] 피커 결과 request_id={} cancelled={} paths={}",
            r.request_id,
            r.cancelled,
            r.paths.len()
        );
        let Some((sid, dir)) = resolve_pick(&mut self.pending_pick, &r) else {
            return;
        };
        tracing::info!("[agent_session] 작업 폴더 = {dir} (surface={sid})");
        let Some(host) = self.host.clone() else {
            return;
        };
        let Some(c) = self.convos.get_mut(&sid) else {
            return;
        };
        // 연결 탭의 칸은 다시 그릴 때마다 되싣는다(`cwd_pick`). 관리 탭의 칸은 한 번만 싣는다 —
        // 남겨 두면 다음에 다시 그릴 때마다 사용자가 고친 값을 덮는다.
        if c.pick_target == session_surface::PickField::Start {
            c.cwd_pick = dir;
            session_surface::push(&SdkHost(&host), sid, c, false);
        } else {
            c.field_pick = Some((c.pick_target, dir));
            session_surface::push(&SdkHost(&host), sid, c, false);
            c.field_pick = None;
        }
    }

    /// 재시작 복원 — 같은 화면을 다시 그린다.
    ///
    /// 이 표면은 **상태를 안 든다**(매번 데몬에 묻는다). 그래서 복원이
    /// 저장된 것을 되읽을 필요 없이 그냥 다시 그리면 된다.
    fn restore_surface(&mut self, ctx: tasty_plugin_sdk::SurfaceRestoreCtx) -> SurfaceResult {
        // **`create_surface` 와 같은 갈래를 써야 한다.** 여기서 kind 를 안 보면
        // 재시작·복원 때 대화 탭이 **대시보드로 바뀐다**(실물에서 밟았다).
        self.open_session_surface(ctx.surface_id, &ctx.data, true);
        SurfaceResult {
            snapshot: Some(self.snapshot_for(ctx.surface_id)),
            ..Default::default()
        }
    }

    fn handle_ipc_method(&mut self, ctx: IpcMethodCtx) -> Result<Value, IpcMethodError> {
        // `tell` 은 턴이 끝나야 답이 있다 — 답을 미뤄 worker 를 막지 않는다(`tell` 모듈).
        let deferred = matches!(
            ctx.method.as_str(),
            "agent_session.tell"
                | "agent_session.clear"
                | "agent_session.add_dir"
                | "agent_session.remove_dir"
        )
        .then(|| ctx.defer())
        .flatten();
        let IpcMethodCtx {
            method,
            params,
            host,
            ..
        } = ctx;
        // 데몬 경계를 **한 자리에서** 만든다 — 종전에는 핸들러마다
        // `default_port_file()` 를 다시 불렀다(11군데).
        let sup = supervisor::LocalSupervisor::new();
        // 호스트도 **경계 하나로** 본다 — 여기서 한 번만 감싼다.
        let host = SdkHost(&host);
        // 세션을 겨눈 명령은 휴식 시계를 민다 — 회수 기한만 늦추고 캐시 시계는 안 건드린다.
        if sync_compact::TOUCHING_METHODS.contains(&method.as_str())
            && let Ok(sid) = require_surface(&params)
            && let Some(c) = self.convos.get_mut(&sid)
        {
            c.sync.touch(std::time::Instant::now());
        }
        match method.as_str() {
            "agent_session.list" => handle_list(&sup),
            "agent_session.link" => {
                let r = handle_link(&host, &sup, &params);
                self.reopen_linked(&r, &params);
                r
            }
            "agent_session.of_surface" => handle_of_surface(&host, &params),
            "agent_session.unlink" => handle_unlink(&host, &params),
            "agent_session.siblings" => handle_siblings(&host, &params),
            "agent_session.links" => handle_links(&host),
            // API 트래픽 조절의 한도 · 바이트 · 터널 수.
            "agent_session.traffic" => Ok(traffic::global().report()),
            "agent_session.status" => handle_status(&host, &sup, &params),
            "agent_session.sleep" => handle_sleep(&host, &sup, &params),
            "agent_session.tell" => match deferred {
                Some(reply) => {
                    self.tell_later(&params, Box::new(move |r| reply.send(r)));
                    Ok(Value::Null)
                }
                None => handle_tell(&host, &sup, &params),
            },
            "agent_session.clear" => match deferred {
                Some(reply) => {
                    self.clear_later(&params, Box::new(move |r| reply.send(r)));
                    Ok(Value::Null)
                }
                None => Err(IpcMethodError::new(i18n::t("sup.err.worker_spawn"))),
            },
            // 워커가 `/clear` 턴을 끝냈다 — 탭의 대화를 비우고 다시 그린다.
            clear::METHOD => {
                let (sid, got) = clear::parse_done(&params)
                    .ok_or_else(|| IpcMethodError::new(i18n::t("sup.err.need_surface_id")))?;
                self.clear_done(sid, got);
                Ok(json!({ "surface_id": sid }))
            }
            // 대화 탭의 현행화 → compact(수동). 시작했는지만 답한다 — 끝은 탭의 상태줄이 보인다.
            "agent_session.sync_compact" => self.sync_by_ipc(&params),
            // 대화 탭의 체크리스트 게이트를 켜고 끄거나 본다.
            "agent_session.gate" => self.gate_by_ipc(&params),
            // 워커가 compact 턴을 끝냈다.
            sync_compact::METHOD => {
                let (sid, got) = sync_compact::parse_done(&params)
                    .ok_or_else(|| IpcMethodError::new(i18n::t("sup.err.need_surface_id")))?;
                self.sync_done(sid, got);
                Ok(json!({ "surface_id": sid }))
            }
            "agent_session.add_dir" => self.dir_deferred(deferred, &params, false),
            "agent_session.remove_dir" => self.dir_deferred(deferred, &params, true),
            "agent_session.lifecycle_busy" => {
                Ok(activity::busy_report(&self.activity, &self.convos))
            }
            "agent_session.sync" => handle_sync(&host, &sup, &mut self.reclaim_marked),
            //  워커가 답을 들고 돌아왔다 — 그 턴의 자리를 채우고 다시 그린다.
            //
            // 이 메서드는 **워커만 부른다**(`self_invoke`). 바깥에 열려
            // 있는 것이 마음에 걸릴 수 있으나, 남이 불러도 하는 일은
            // *"그 자리에 이 텍스트를 넣는다"* 뿐이라 데몬을 건드리지 않는다.
            "agent_session.turn_done" => {
                let sid = require_surface(&params)?;
                let at = params
                    .pointer("/params/at")
                    .or_else(|| params.get("at"))
                    .and_then(Value::as_u64)
                    .unwrap_or_default() as usize;
                let ok = params
                    .pointer("/params/ok")
                    .or_else(|| params.get("ok"))
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let text = params
                    .pointer("/params/text")
                    .or_else(|| params.get("text"))
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let overdue = params
                    .pointer("/params/overdue")
                    .or_else(|| params.get("overdue"))
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                if overdue {
                    tracing::warn!(
                        "[agent_session] surface={sid}: 턴 {at} 이 상한을 넘겼다 — 답은 구독으로 받는다 ({text})"
                    );
                    if let Some(c) = self.convos.get_mut(&sid)
                        && session_surface::mark_overdue(c, at)
                    {
                        session_surface::patch(&host, sid, &session_surface::overdue_msg(at));
                    }
                    self.tells
                        .settle(sid, at, |session| Ok(tell::still_running(sid, session)));
                    return Ok(json!({ "surface_id": sid, "at": at, "overdue": true }));
                }
                // 커맨드가 답 글을 비우면(`/compact`) 무슨 일이 있었는지 적는다(`commands`).
                let sent = self
                    .convos
                    .get(&sid)
                    .and_then(|c| c.turns.get(at))
                    .map(|t| t.sent.clone());
                // 스킬 · 플러그인을 다시 읽은 턴이면 `/` 목록도 다시 훑는다(`skills`).
                if ok
                    && sent.as_deref().is_some_and(skills::reloads)
                    && let Some(c) = self.convos.get(&sid)
                    && let Some(session) = c.session_id.as_deref()
                {
                    skills::rescan(sid, session, c.agent_kind.as_deref());
                }
                let got = if ok {
                    Ok(commands::shown_answer(
                        sent.as_deref().unwrap_or_default(),
                        text,
                    ))
                } else {
                    Err(text)
                };
                if self.tells.waiting(sid, at) {
                    let raw = params.get("raw").cloned().unwrap_or(Value::Null);
                    // 턴이 돌았으면 깨어 있다 — 탭 없는 길(`handle_tell`)처럼 표시를 거둔다.
                    let cleared = surface_link::clear_reclaimed(&host, sid).is_ok();
                    let got = got.clone();
                    self.tells.settle(sid, at, |session| match &got {
                        Ok(_) => Ok(tell::answer(sid, session, &raw, cleared)),
                        Err(why) => Err(IpcMethodError::new(why.clone())),
                    });
                }
                let mut stopped = false;
                if let Some(c) = self.convos.get_mut(&sid) {
                    session_surface::finish_turn(c, at, got.clone());
                    stopped = c.stopped.contains(&at);
                }
                self.note_turn_for_retry(sid, sent.as_deref(), &got, stopped);
                //  **문서를 다시 싣지 않는다**(0.1.24). `push` 를 쓰면 답이
                // 올 때마다 화면이 깜빡이고 **입력 중이던 텍스트가 사라진다**
                // (실사용 보고 2026-09-30). 그 자리만 고친다.
                let script = if stopped {
                    session_surface::stopped_msg(at)
                } else {
                    session_surface::finish_msg(at, &got)
                };
                session_surface::patch(&host, sid, &script);
                // 쌓인 말을 보내기 **전에** 자른다 — 보내면 새 턴이 돌기 시작해 자를 수 없다.
                // 상태줄보다도 먼저 — 그 줄의 주고받은 수가 자른 뒤의 값을 보여야 한다.
                if let Some(c) = self.convos.get_mut(&sid) {
                    turn_archive::enforce_on_tab(&host, sid, c);
                }
                if let Some(c) = self.convos.get(&sid) {
                    self.activity.refresh_status(&host, sid, c);
                }
                self.flush_queues();
                Ok(json!({ "surface_id": sid, "at": at }))
            }
            // 맥락 워커가 끝났다 — 바쁨을 풀고, 쌓인 첫 메시지를 이 탭의 턴으로 보낸다.
            BRIEF_DONE => {
                let sid = require_surface(&params)?;
                if let Some(c) = self.convos.get_mut(&sid) {
                    c.briefing = false;
                    c.own_turns.closed(std::time::Instant::now());
                }
                if let Some(c) = self.convos.get(&sid) {
                    self.activity.refresh_status(&host, sid, c);
                }
                self.flush_queues();
                Ok(json!({ "surface_id": sid }))
            }
            // 워커가 데몬의 `turn_active` 를 들고 돌아왔다(`activity` 모듈).
            activity::METHOD => {
                self.activity.apply(&host, &self.convos, &params);
                self.activity
                    .note_agent_sessions(&host, &mut self.convos, &params);
                // 같은 주기에 구독도 맞춘다 — 이어진 세션이 바뀐 것은 여기서 드러난다.
                if let Some(h) = self.host.clone() {
                    self.streams.sync(&h, &self.convos);
                }
                // 데몬은 끝났다는데 탭이 기다리는 overdue 턴을 닫는다(`overdue` 모듈, B37).
                self.close_stale_overdue(&host);
                // 복원된 탭 중 한가해진 것은 빠진 답을 채운다(`catch_up` 모듈).
                self.catch_up_idle(&host);
                // 도는 서브에이전트가 있는 탭은 패널을 다시 읽는다 — 백그라운드는 부모 줄 없이 끝난다.
                self.refresh_subagents(&host);
                self.flush_queues();
                Ok(json!({}))
            }
            // 복원된 탭의 이전 턴을 워커가 다 읽었다(`history` 모듈).
            history::METHOD => {
                if let Some(sid) = history::apply_loaded(&mut self.convos, &params)
                    && let Some(c) = self.convos.get(&sid)
                {
                    session_surface::push(&host, sid, c, self.activity.is_busy(c));
                }
                Ok(json!({}))
            }
            // 기록 꼬리를 다 읽었다 — 빠진 답을 채웠으면 다시 그린다(`catch_up` 모듈).
            catch_up::METHOD => {
                self.caught_up(&host, &params);
                Ok(json!({}))
            }
            // 세션 구독 워커가 이벤트를 넘겼다(`stream` 모듈).
            stream::METHOD => {
                self.after_stream(&host, &params);
                self.flush_queues();
                Ok(json!({}))
            }
            "agent_session.abort" => handle_abort(&host, &sup, &params),
            "agent_session.delete" => handle_delete(&sup, &params),
            "agent_session.start" => {
                let (r, gate_on) = self.start_by_ipc(&host, &sup, &params);
                self.reopen_linked(&r, &params);
                self.carry_gate(&r, &params, gate_on);
                r
            }
            "agent_session.broadcast" => handle_broadcast(&sup, &params),
            "agent_session.profile_list" => handle_profile_list(&sup),
            "agent_session.profile_show" => handle_profile_show(&sup, &params),
            "agent_session.profile_set" => handle_profile_set(&params),
            "agent_session.profile_remove" => handle_profile_remove(&params),
            "agent_session.role_list" => handle_role_list(),
            "agent_session.role_add" => handle_role_add(&params),
            "agent_session.role_scan" => handle_role_scan(&params),
            "agent_session.role_remove" => handle_role_remove(&params),
            "agent_session.watch" => handle_watch(&host, &sup, &params),
            "agent_session.output" => handle_output(&host, &sup, &params),
            // 에이전트 내역(읽기 전용) — 패널과 같은 값을 돌려준다(`subagents::by_ipc`).
            "agent_session.agent_log" => {
                let sid = require_surface(&params)?;
                subagents::by_ipc(&host, &sup, &mut self.convos, sid)
                    .ok_or_else(|| IpcMethodError::new(i18n::t("sup.err.tab_has_no_session")))
            }
            // 탭을 다시 그린다 — 자동 sync 와 사용자 호출 둘 다 쓴다.
            "agent_session.repaint" => {
                let sid = require_surface(&params)?;
                if let Some(c) = self.convos.get(&sid) {
                    session_surface::push(&host, sid, c, false);
                }
                Ok(json!({ "surface_id": sid, "repainted": true }))
            }
            // ⚠️ SDK 가 코드를 갖는 생성자를 준다 — `not_found` 는 -32601 이다.
            other => Err(IpcMethodError::not_found(other)),
        }
    }
}

// SDK 의 host 를 surface_link 의 좁은 trait 에 맞춘다.
//
// 어댑터를 두는 이유: `surface_link` 가 SDK 타입을 몰라야 시험이 호스트 없이
// 그 논리를 잰다. SDK 를 직접 쓰면 그 모듈을 검사하려고 plugin 런타임이
// 통째로 필요해진다(spec 의 "포트는 검증 가능성의 전제" 와 같은 축).
struct SdkHost<'a>(&'a HostHandle);

impl surface_link::HostCall for SdkHost<'_> {
    fn call(&self, method: &str, params: Value) -> Result<Value, String> {
        self.0.call(method, params).map_err(|e| e.to_string())
    }
}

fn require_surface(params: &Value) -> Result<u32, IpcMethodError> {
    params
        .get("surface_id")
        .and_then(Value::as_u64)
        .and_then(|v| u32::try_from(v).ok())
        .ok_or_else(|| IpcMethodError::new(i18n::t("sup.err.need_surface_id")))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();
    // 문구를 **기동 시 1회** 해석한다. `run()` 도 내부에서 `PluginEnv::load()`
    // 를 부르지만(연결용), 우리는 그보다 먼저 locale 을 알아야 한다 —
    // 첫 화면이 그려지기 전에 채워져야 키가 그대로 노출되지 않는다.
    //
    // 실패해도 죽지 않는다: `i18n::t` 가 키를 그대로 낸다.
    if let Ok(env) = tasty_plugin_sdk::PluginEnv::load() {
        i18n::init(tasty_plugin_sdk::i18n::Translator::from_plugin_env(&env));
    }
    shell_path::warm();
    let ran = tasty_plugin_sdk::run(SupervisorPlugin::default());
    // 호스트가 plugin 을 내리면 띄운 claude 자식도 함께 내린다 — 남기면 아무도 답을 안 읽는 프로세스가 된다.
    supervisor::LocalSupervisor::shutdown();
    ran?;
    Ok(())
}

#[cfg(test)]
mod handler_tests {
    //! 핸들러 논리 — **데몬 없이** 잰다.
    //!
    //! 인터페이스로 묶기 전에는 이 시험들을 쓸 수 없었다. `client` 의
    //! 자유 함수가 `port_file: &Path` 를 받아 **소켓이 있어야만** 돌았고,
    //! 그래서 `client` 시험 13건은 전부 *응답 파싱*만 재고 있었다.

    use super::*;
    use crate::supervisor::fake::FakeSupervisor;

    fn wire(id: u64, paths: &[&str], cancelled: bool) -> folder_pick::ResultWire {
        folder_pick::ResultWire {
            request_id: id,
            paths: paths.iter().map(|s| (*s).to_string()).collect(),
            cancelled,
        }
    }

    /// 답이 **자기 탭으로** 돌아간다 — 여러 탭이 동시에 피커를 썼어도.
    #[test]
    fn a_pick_goes_back_to_the_tab_that_asked() {
        let mut pending = std::collections::HashMap::from([(7, 100), (8, 200)]);
        let got = resolve_pick(&mut pending, &wire(8, &["/w/two/f.md"], false));
        assert_eq!(got, Some((200, "/w/two".to_string())));
        // 다른 탭의 요청은 **그대로 남는다**.
        assert_eq!(pending.get(&7), Some(&100), "남의 요청까지 지웠다");
    }

    /// 내가 안 낸 요청은 **무시한다** — 다른 plugin 의 답이 섞여 와도
    /// 엉뚱한 탭의 폴더를 바꾸지 않는다.
    #[test]
    fn a_result_we_never_asked_for_is_ignored() {
        let mut pending = std::collections::HashMap::from([(7, 100)]);
        assert_eq!(
            resolve_pick(&mut pending, &wire(99, &["/w/x/f.md"], false)),
            None
        );
        assert_eq!(pending.len(), 1, "내 요청이 사라졌다");
    }

    /// 취소는 폴더를 **안 바꾼다**. 다만 표에서는 **지운다** — 안 지우면
    /// 취소된 요청이 영영 남는다.
    #[test]
    fn cancelling_changes_nothing_but_still_clears_the_slot() {
        let mut pending = std::collections::HashMap::from([(7, 100)]);
        assert_eq!(
            resolve_pick(&mut pending, &wire(7, &["/w/x/f.md"], true)),
            None
        );
        assert!(pending.is_empty(), "취소된 요청이 표에 남았다");
    }

    /// `sleep` 은 **재우고 나서** 표시한다 — 순서가 뒤집히면 안 된다.
    ///
    /// 표시를 먼저 켜면, 재우기가 실패했을 때 **자고 있지도 않은 탭에
    /// 하이라이트가 남는다**.
    #[test]
    fn sleeping_stops_the_session_before_marking_the_tab() {
        let sup = FakeSupervisor::new();
        let host = surface_link::tests_support::FakeHost::linked(1, "세션1");

        let out = handle_sleep(&host, &sup, &json!({ "surface_id": 1 })).expect("sleep");

        assert_eq!(out["slept"], true);
        assert_eq!(sup.methods(), vec!["stop"], "데몬을 정확히 한 번 부른다");
        assert_eq!(out["marked"], true, "표시가 안 켜졌다");
    }

    /// 데몬이 없으면 **재우기가 실패하고 표시도 안 한다**.
    ///
    /// 실패했는데 표시가 켜지면 사용자는 *"재워졌다"* 고 읽는다 — 그 탭은
    /// 여전히 자원을 물고 있다.
    #[test]
    fn a_failed_sleep_does_not_mark_the_tab() {
        let sup = FakeSupervisor::failing("데몬 없음");
        let host = surface_link::tests_support::FakeHost::linked(1, "세션1");

        let r = handle_sleep(&host, &sup, &json!({ "surface_id": 1 }));

        assert!(r.is_err(), "데몬이 없는데 성공했다");
        assert_eq!(
            surface_link::attention_of(&host, 1).expect("조회"),
            None,
            "실패했는데 표시가 켜졌다 — 자원을 문 탭이 자는 것으로 보인다"
        );
    }

    /// `start` 는 **못 이으면 띄운 것을 되돌린다**.
    ///
    /// 되돌리지 않으면 세션은 떠 있는데 아무 탭도 그것을 모른다 —
    /// 자원만 문 유령이다.
    #[test]
    fn a_start_that_cannot_link_rolls_the_new_session_back() {
        let sup = FakeSupervisor::new();
        // 잇기가 실패하는 호스트(쓰기를 거절한다).
        let host = surface_link::tests_support::FakeHost::write_only_failure();

        let r = handle_start(&host, &sup, &json!({ "surface_id": 1, "agent": "cc" }));

        assert!(r.is_err(), "못 이었는데 성공했다");
        assert_eq!(
            sup.methods(),
            vec!["spawn", "stop"],
            "띄운 뒤 되돌리지 않았다 — 유령 세션이 남는다"
        );
    }

    /// sync 는 깨어 있는 세션의 **회수 표시만** 거둔다 — 턴 완료 표시는 남는다.
    #[test]
    fn sync_keeps_a_done_mark_and_clears_a_sleep_mark() {
        let sup = FakeSupervisor::new();
        let host = surface_link::tests_support::FakeHost::linked(1, "세션1");
        surface_link::mark_done(&host, 1).expect("표시");
        handle_sync(&host, &sup, &mut Default::default()).expect("sync");
        assert_eq!(
            surface_link::attention_of(&host, 1)
                .expect("조회")
                .as_deref(),
            Some("completion"),
            "깨어 있는 세션의 완료 표시를 지웠다"
        );
        surface_link::mark_reclaimed(&host, 1).expect("표시");
        let out = handle_sync(&host, &sup, &mut Default::default()).expect("sync");
        assert_eq!(surface_link::attention_of(&host, 1).expect("조회"), None);
        assert_eq!(out["cleared"], json!([1]));
    }

    /// CLI 로 잇거나 띄운 뒤 그 탭을 다시 연다 — 안 열면 탭이 시작 폼에 남는다.
    #[test]
    fn cli_link_and_start_reopen_the_tab() {
        let main = include_str!("main.rs");
        for arm in [
            r#""agent_session.link" => {"#,
            r#""agent_session.start" => {"#,
        ] {
            let body = main
                .split(arm)
                .nth(1)
                .and_then(|s| s.split("\n            }").next())
                .expect(arm);
            assert!(
                body.contains("self.reopen_linked("),
                "{arm} 가 탭을 다시 안 연다"
            );
        }
    }

    /// 탭에서 띄우는 세션은 물음을 탭이 받는다(`permission_prompts`) — 데몬 판은 `client` 가 거른다.
    #[test]
    fn a_tab_started_session_asks_for_prompts() {
        let sup = FakeSupervisor::new();
        let host = surface_link::tests_support::FakeHost::new();
        // 결과는 보지 않는다 — 이 시험이 재는 것은 spawn 에 실린 칸이고, 잇기의 성패는 다른 시험 몫이다.
        let _ = handle_start(&host, &sup, &json!({ "surface_id": 1, "agent": "cc" }));
        assert!(
            sup.prompts_requested.get(),
            "탭에서 띄웠는데 물음을 안 받겠다고 했다"
        );
    }

    /// 회수 표시는 잠들 때 한 번만 켠다 — 사용자가 지운 표시를 다음 주기가 되살리지 않는다.
    #[test]
    fn sync_marks_a_sleeping_session_once() {
        let sup = FakeSupervisor::new();
        *sup.state.borrow_mut() = "stopped".into();
        let host = surface_link::tests_support::FakeHost::linked(1, "세션1");
        let mut marked = std::collections::BTreeSet::new();
        handle_sync(&host, &sup, &mut marked).expect("sync");
        assert_eq!(
            surface_link::attention_of(&host, 1).unwrap().as_deref(),
            Some("needs_input")
        );
        surface_link::clear_reclaimed(&host, 1).expect("사용자가 읽었다");
        handle_sync(&host, &sup, &mut marked).expect("sync");
        assert_eq!(
            surface_link::attention_of(&host, 1).unwrap(),
            None,
            "읽은 표시를 되살렸다"
        );
        *sup.state.borrow_mut() = "running".into();
        handle_sync(&host, &sup, &mut marked).expect("sync");
        *sup.state.borrow_mut() = "stopped".into();
        handle_sync(&host, &sup, &mut marked).expect("sync");
        assert_eq!(
            surface_link::attention_of(&host, 1).unwrap().as_deref(),
            Some("needs_input"),
            "다시 잠들었는데 안 켰다"
        );
    }

    /// 물음을 기다리는 세션의 `needs_input` 표시는 sync 가 거두지 않는다 — 회수 표시가 아니다.
    #[test]
    fn sync_keeps_the_mark_of_a_session_waiting_on_a_prompt() {
        let sup = FakeSupervisor::new();
        let host = surface_link::tests_support::FakeHost::linked(1, "세션1");
        *sup.needs_input.borrow_mut() = Some(json!({ "request_id": "r", "kind": "permission" }));
        surface_link::mark_reclaimed(&host, 1).expect("표시");
        handle_sync(&host, &sup, &mut Default::default()).expect("sync");
        assert_eq!(
            surface_link::attention_of(&host, 1)
                .expect("조회")
                .as_deref(),
            Some("needs_input"),
            "물음을 기다리는데 표시를 거뒀다"
        );
    }

    /// `status` 는 턴이 도는가를 최상위 `turn` 으로도 낸다 — 작업 그래프의 완료 판정이 그 칸을 읽는다.
    #[test]
    fn status_carries_the_turn_state_at_the_top() {
        let sup = FakeSupervisor::new();
        let host = surface_link::tests_support::FakeHost::linked(1, "세션1");
        let p = json!({ "surface_id": 1 });
        assert_eq!(
            handle_status(&host, &sup, &p).expect("status")["turn"],
            "idle"
        );
        sup.turn_active.set(true);
        assert_eq!(
            handle_status(&host, &sup, &p).expect("status")["turn"],
            "running"
        );
        // 매니페스트의 완료 전략이 이 칸을 본다.
        let manifest = include_str!("../tasty-plugin.toml");
        assert!(
            manifest.contains(r#"state_field = "turn""#)
                && manifest.contains(r#"poll_method = "agent_session.status""#)
        );
    }

    /// `tell` 의 본문은 위치 인자(`message`)나 `--text` 중 하나다 — 둘 다 없거나 둘 다 있으면 거절한다.
    #[test]
    fn tell_takes_the_text_either_way_but_not_twice() {
        assert_eq!(
            ipc::tell_text(&json!({ "message": "가" })).expect("위치"),
            "가"
        );
        assert_eq!(
            ipc::tell_text(&json!({ "text": "나" })).expect("플래그"),
            "나"
        );
        let twice = ipc::tell_text(&json!({ "message": "가", "text": "나" })).expect_err("둘 다");
        assert!(twice.message.contains("--text"), "{}", twice.message);
        let none = ipc::tell_text(&json!({ "text": "" })).expect_err("없음");
        assert!(
            none.message.contains("agent-session tell"),
            "사용법이 없다: {}",
            none.message
        );
    }

    /// 탭이 가리키는 세션이 지워졌으면 **연결이 낡았다**고 말하고 끊는 법을 준다.
    #[test]
    fn telling_a_deleted_session_names_the_stale_link() {
        let mut sup = FakeSupervisor::new();
        sup.fail = Some(supervisor::ClientError::Daemon {
            kind: "not_found".into(),
            detail: "그런 세션이 없다".into(),
        });
        let host = surface_link::tests_support::FakeHost::linked(7, "지운세션");
        let e = handle_tell(&host, &sup, &json!({ "surface_id": 7, "text": "안녕" }))
            .expect_err("지워진 세션");
        let m = e.message;
        assert!(m.contains("지운세션") && m.contains("--surface 7"), "{m}");

        // 다른 거절은 그대로 올린다 — 낡은 연결로 둔갑시키지 않는다.
        let busy = FakeSupervisor::failing("소켓 없음");
        let e = handle_tell(&host, &busy, &json!({ "surface_id": 7, "text": "안녕" }))
            .expect_err("데몬 없음");
        assert!(!e.message.contains("link-remove"), "{}", e.message);
    }

    /// `tell` 이 거두는 것은 회수 표시뿐이다 — 그 턴이 켠 완료 표시는 남는다.
    #[test]
    fn telling_keeps_a_done_mark() {
        let sup = FakeSupervisor::new();
        let host = surface_link::tests_support::FakeHost::linked(1, "세션1");
        surface_link::mark_done(&host, 1).expect("표시");
        let out =
            handle_tell(&host, &sup, &json!({ "surface_id": 1, "text": "안녕" })).expect("tell");
        assert_eq!(out["cleared"], false);
        assert_eq!(
            surface_link::attention_of(&host, 1)
                .expect("조회")
                .as_deref(),
            Some("completion")
        );
    }

    /// `tell` 은 턴이 돌면 **표시를 거둔다**.
    #[test]
    fn telling_clears_the_sleep_mark() {
        let sup = FakeSupervisor::new();
        let host = surface_link::tests_support::FakeHost::linked(1, "세션1");
        surface_link::mark_reclaimed(&host, 1).expect("표시");

        let out =
            handle_tell(&host, &sup, &json!({ "surface_id": 1, "text": "안녕" })).expect("tell");

        assert_eq!(out["cleared"], true);
        assert_eq!(
            surface_link::attention_of(&host, 1).expect("조회"),
            None,
            "턴이 돌았는데 표시가 남았다"
        );
    }

    /// `output` 은 **이 탭의 세션**에게 묻는다 — 안 이어졌으면 오류다.
    ///
    /// 세션 id 를 손으로 옮기지 않는 것이 이 plugin 의 값이고, 그 값은
    /// 잇기가 서 있을 때만 난다.
    #[test]
    fn reading_output_asks_the_session_tied_to_this_surface() {
        let sup = FakeSupervisor::new();
        let host = surface_link::tests_support::FakeHost::linked(1, "세션1");

        let out =
            handle_output(&host, &sup, &json!({ "surface_id": 1, "lines": 5 })).expect("output");

        assert_eq!(out["session_id"], "세션1");
        assert_eq!(sup.methods(), vec!["output"], "데몬을 한 번만 부른다");
    }

    /// 안 이어진 탭에서 `output` 은 **빈 답이 아니라 오류다**.
    #[test]
    fn reading_output_on_an_unlinked_surface_is_an_error() {
        let sup = FakeSupervisor::new();
        let host = surface_link::tests_support::FakeHost::new();

        let r = handle_output(&host, &sup, &json!({ "surface_id": 1 }));

        assert!(r.is_err(), "안 이어졌는데 성공했다");
        assert!(sup.methods().is_empty(), "잇기도 안 됐는데 데몬을 불렀다");
    }

    /// **이미 다른 탭이 든 세션도 보여 준다 — 다만 못 고른다**
    /// (2026-10-02 에 뒤집혔다).
    ///
    /// 종전 규칙은 *"안 보여 준다"* 였다. surface 는 세션 하나만 들 수
    /// 있어(`surface.meta` 1:1) 물린 것을 고르면 앞 탭의 짝이 조용히
    /// 끊기기 때문이다. 그 걱정은 지금도 유효하다.
    ///
    /// 그런데 **빼 버리면 사용자 쪽에서 세션이 사라진 것처럼 보인다** —
    /// *"다른 탭에 있다"* 와 *"없다"* 가 같은 화면이 된다(사용자 보고).
    /// 규칙을 지우지 않고 뒤집어 적는다: 목록에 두되 `taken_by` 로
    /// 어느 탭인지 싣고, 화면이 붙기 링크를 안 낸다.
    #[test]
    fn a_session_another_tab_holds_is_shown_but_not_offered() {
        let rows = vec![
            supervisor::SessionRow::for_test("free-1", "running", Some("cc")),
            supervisor::SessionRow::for_test("taken-2", "running", Some("cc")),
        ];
        let taken = [("taken-2".to_string(), 7u32)].into_iter().collect();

        let (agents, all) = session_resolve::pick_for_form(&rows, &taken);

        // **둘 다 보인다** — 빼면 "어디 갔지" 가 된다.
        assert_eq!(all.len(), 2, "물린 세션이 목록에서 사라졌다");
        let taken_row = all
            .iter()
            .find(|a| a.id == "taken-2")
            .expect("물린 세션이 없다");
        assert_eq!(taken_row.taken_by, Some(7), "어느 탭이 쓰는지 안 싣는다");
        // 빈 것은 그대로 고를 수 있어야 한다(양성 대조 — 없으면
        // *"전부 물렸다"* 도 통과한다).
        let free_row = all
            .iter()
            .find(|a| a.id == "free-1")
            .expect("빈 세션이 없다");
        assert_eq!(free_row.taken_by, None, "빈 세션을 물렸다고 했다");
        // agent 단추는 물린 것도 포함한다 — 새로 띄울 때 쓰는 이름이라
        // 그 세션이 물렸는지와 무관하다.
        assert_eq!(agents, vec!["cc".to_string()]);
    }

    /// 폼이 `agent` 를 주면 **새로 띄우고 이 탭에 잇는다**.
    ///
    /// `session_id` 를 주면 그것에 붙고, 둘 다 없으면 이미 이어진 것을 쓴다 —
    /// 셋이 다른 길이라 하나로 뭉치면 사용자가 무엇이 일어날지 모른다.
    #[test]
    fn the_form_can_start_a_session_and_tie_it_to_the_tab() {
        let sup = FakeSupervisor::new();
        let host =
            surface_link::tests_support::FakeHost::new().with_surfaces(vec![json!({ "id": 1 })]);

        let p = SupervisorPlugin::default();
        let got = p.start_session_for(
            &host,
            &sup,
            1,
            "cc",
            &json!({ "params": { "cwd": "/tmp" } }),
        );

        // 가짜 데몬은 `새세션` 을 낸다.
        assert_eq!(
            got.as_ref().map(|s| s.id.as_str()),
            Ok("새세션"),
            "띄운 세션 id 가 안 돌아왔다"
        );
        // 그리고 **탭에 이어져야** 한다 — 안 이으면 아무도 못 찾는다.
        assert_eq!(
            surface_link::session_of_surface(&host, 1).ok().as_deref(),
            Some("새세션"),
            "띄우기만 하고 안 이었다"
        );
        // cwd 가 데몬까지 갔는지 — 폼이 받은 값이 새는 자리다.
        assert!(
            sup.methods().iter().any(|m| m == "spawn"),
            "데몬을 안 불렀다"
        );
    }

    /// `broadcast` 는 **surface 를 안 본다** — 안 이어진 탭에서도 선다.
    #[test]
    fn broadcasting_does_not_need_the_surface_to_be_linked() {
        let sup = FakeSupervisor::new();
        let out =
            handle_broadcast(&sup, &json!({ "text": "전체", "agent": "cc" })).expect("broadcast");
        assert_eq!(out["sent"].as_array().map(Vec::len), Some(1));
        assert_eq!(sup.methods(), vec!["broadcast"]);
    }
}

#[cfg(test)]
mod snapshot_wiring_tests {
    /// 두 표면 경로가 **세션을 실은 스냅샷**을 낸다 — 옛 `dashboard::snapshot()`
    /// (늘 `{}`)으로 되돌아가면 재시작 후 탭이 시작 폼으로 떨어진다.
    ///
    /// 소스를 본다: 실물 호스트 없이 `create_surface`·`restore_surface` 를
    /// 부를 수 없어(SDK ctx 를 만들 수 없다) **배선 자체**를 고정한다.
    #[test]
    fn both_surface_paths_snapshot_the_linked_session() {
        let src = include_str!("main.rs");
        // 이 시험 자신은 빼고 센다 — 안 그러면 여기 적힌 이름까지 세어
        // 계수가 어긋나고, 그 어긋남을 맞추려다 시험이 무의미해진다.
        let prod = src.split("mod snapshot_wiring_tests").next().unwrap_or(src);
        let code: Vec<&str> = prod
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .collect();
        // R4 — 저장과 복원이 **둘 다** 배선돼야 한다. 하나만 있으면
        // 저장은 되는데 화면에 안 나오거나(복원 누락), 복원이 늘 빈
        // 대화를 읽는다(저장 누락). 이 세션에서 배선 누락을 세 번 밟았다.
        assert!(
            code.iter().any(|l| l.contains("snapshot_with_turns(")),
            " 대화가 스냅샷에 안 실린다 — 닫으면 사라진다"
        );
        assert!(
            code.iter().any(|l| l.contains("turns_from_snapshot(")),
            " 복원이 대화를 안 읽는다 — 저장만 되고 화면에 안 나온다"
        );
        let wired = code.iter().filter(|l| l.contains("snapshot_for(")).count();
        // 정의 1 + 호출 2.
        assert_eq!(
            wired, 3,
            "create_surface·restore_surface 둘 다 `snapshot_for` 를 써야 한다"
        );
        assert!(
            !code.iter().any(|l| l.contains("dashboard::snapshot()")),
            "늘 빈 객체를 내던 옛 스냅샷으로 되돌아갔다"
        );
        // 상태줄 값은 스냅샷이 아니라 meta 로 저장 · 복원한다 — 짝이다(`surface_link::USAGE_META_KEY`).
        assert!(
            code.iter().any(|l| l.contains("surface_link::load_usage(")),
            "복원이 상태줄 값을 안 읽는다"
        );
    }
}

#[cfg(test)]
mod user_scenarios {
    //! 사용자가 **실제로 밟는 순서**를 한 줄로 관통한다.
    //!
    //! 계층별 단위 시험(`session_surface`·`surface_link`·`handler_tests`)은
    //! 각 조각이 맞는지 보지만, **조각들이 이어지는지**는 안 본다. 실물에서
    //! 난 사고는 대부분 이음매였다 — 폼은 맞는데 표식이 안 걸렸다거나,
    //! 잇기는 됐는데 복원이 그것을 안 읽었다거나.
    //!
    //! 여기서는 **데몬도 호스트도 가짜**다. 실물 GUI 없이 도는 것이 목적이다.

    use super::*;
    use crate::supervisor::fake::FakeSupervisor;
    use surface_link::tests_support::FakeHost;

    /// 폼이 내는 URL 을 **브라우저가 하듯** 되돌린다.
    ///
    /// HTML 이스케이프(`&amp;`)를 풀어야 실제 네비게이션 URL 이 된다 —
    /// 이 한 겹을 빼먹으면 시험이 폼과 다른 문자열을 보게 된다.
    fn href_from(html: &str, after: &str) -> String {
        let at = html
            .find(after)
            .unwrap_or_else(|| panic!("'{after}' 가 폼에 없다"));
        // ⚠️ **클래스를 건너뛰고 `href=` 를 찾는다.** 종전에는
        // `<a href="` 를 통째로 찾았는데, 단추 모양을 입히며
        // `<a class="btn" href="` 가 되자 **멀쩡한 코드가 빨개졌다**
        // (2026-10-02). 이 헬퍼가 알고 싶은 것은 **어디로 보내는가**지
        // 그 단추가 어떤 모양인가가 아니다.
        //
        let rel = html[at..].find(r##"href=""##).expect("href 가 없다");
        let i = at + rel + r##"href=""##.len();
        let raw = &html[i..][..html[i..].find('"').expect("href 가 안 닫혔다")];
        format!("about:blank{}", raw.replace("&amp;", "&"))
    }

    /// 시나리오 1 — **처음 온 사용자**: 빈 탭 → 폼 → agent 골라 시작 → 대화.
    #[test]
    fn a_new_user_starts_a_session_from_the_form_and_talks() {
        let sup = FakeSupervisor::new();
        let host = FakeHost::new();

        // 1) 이어진 것이 없으니 **시작 폼**이 나온다.
        let form = session_surface::render_start(&[], &[], &[], "", None);
        assert!(form.contains("에이전트 세션 시작"), "시작 폼이 아니다");

        // 2) agent 를 골라 제출한다 — 폼이 내는 URL 을 그대로 판다.
        let url = "about:blank?a=cc&agent-start=1";
        let form = session_surface::parse_start(url).expect("시작 요청으로 안 읽혔다");
        assert_eq!(form.agent, "cc");
        assert!(form.cwd.is_none(), "안 준 cwd 가 생겼다");

        // 3) 세션이 뜨고 **이 탭에 이어진다**.
        let plugin = SupervisorPlugin::default();
        let sid = plugin
            .start_session_for(&host, &sup, 7, &form.agent, &json!({}))
            .expect("세션이 안 떴다")
            .id;
        assert_eq!(
            surface_link::session_of_surface(&host, 7).ok(),
            Some(sid.clone()),
            "띄웠는데 탭에 안 이어졌다"
        );
    }

    /// **입력 한 번에 문서를 한 번만 다시 싣는다**(0.1.17).
    ///
    /// # 왜 세나
    ///
    /// 이 surface 는 갱신 수단이 `webview.set_url` **하나뿐**이다(JS off ·
    /// 부분 갱신 없음). 한 번 실을 때마다 문서가 통째로 다시 그려져
    /// **흰 바탕이 스친다** — 재적재 횟수가 곧 깜빡임 횟수다.
    ///
    /// 종전에는 보내기 경로가 `push` 를 **두 번** 불렀다(잠금 1 + 결과 1).
    /// 실측(2026-09-29)에 둘이 **3ms 차이**로 함께 났다 — `send` 가 동기
    /// 블로킹이라 그 사이 webview 가 그려지지 않는다. 잠금 화면은 **한 번도
    /// 보인 적이 없고** 깜빡임만 두 배였다.
    ///
    /// **횟수로 단언한다.** *"깜빡이지 않는다"* 는 화면을 봐야 알지만,
    /// 재적재 횟수는 여기서 셀 수 있다.
    #[test]
    fn sending_one_message_reloads_the_document_only_once() {
        let host = FakeHost::new();
        let sup = FakeSupervisor::new();
        let mut convo = session_surface::Convo {
            session_id: Some("s1".into()),
            ..Default::default()
        };

        let before = host.set_url_calls();
        // 보내기 경로가 하는 일 그대로 — 보내고, 결과를 싣는다.
        session_surface::send(&sup, &mut convo, "hi");
        session_surface::push(&host, 7, &convo, false);

        assert_eq!(
            host.set_url_calls() - before,
            1,
            "입력 한 번에 문서를 {}번 다시 실었다 — 그만큼 깜빡인다",
            host.set_url_calls() - before
        );
        // 보낸 것이 실제로 대화에 남았나 — 재적재를 줄이느라 갱신 자체를
        // 빼면 이 단언이 막는다(0 회도 통과하면 안 된다).
        assert_eq!(convo.turns.len(), 1, "보냈는데 대화에 안 남았다");
    }

    /// 시나리오 2 — **이미 도는 세션에 붙는다**: 목록에서 골라 이 탭에.
    #[test]
    fn a_user_attaches_this_tab_to_a_session_that_is_already_running() {
        let host = FakeHost::new();
        let att = session_surface::Attachable {
            id: "aaaaaaaa-1111".into(),
            agent: "cc".into(),
            state: "running".into(),
            reclaimed: false,
            cwd: Some("/w/proj".into()),
            // 아무 탭도 안 들었다 — 그래야 붙기 링크가 나온다.
            taken_by: None,
            agent_session_id: None,
            agent_session_name: None,
            remaining: Default::default(),
        };
        let form = session_surface::render_start(&[], std::slice::from_ref(&att), &[], "", None);

        // 목록에 그 세션이 보이고, 누르면 **붙기 요청**이 된다.
        assert!(form.contains("aaaaaaaa"), "세션이 목록에 없다");
        assert!(
            form.contains("/w/proj"),
            "폴더가 안 보여 어느 세션인지 못 가른다"
        );
        // **기준점을 그 링크로 잡는다.** 제목을 기준으로 두면
        // 제목과 표 사이에 생긴 새로고침·정리 단추를 먼저 집는다
        // (2026-10-02 에 실제로 그랬다).
        let url = href_from(&form, r##"href="#s=aaaaaaaa"##);
        let id = session_surface::parse_attach(&url).expect("붙기로 안 읽혔다");
        assert_eq!(id, att.id);

        // 붙기는 **시작이 아니다.** 이 단언이 없으면 두 표식이 같은 값이
        // 돼도 시나리오가 통과한다 — 폼과 파서가 같은 상수를 쓰므로
        // 자기들끼리는 계속 맞기 때문이다(변이로 드러났다).
        assert_eq!(
            session_surface::parse_start(&url),
            None,
            "붙기 요청이 새 세션을 띄운다 — 도는 세션이 둘로 늘어난다"
        );

        // 붙이면 그 탭이 그 세션을 든다.
        surface_link::link(&host, 9, &id).expect("잇기 실패");
        assert_eq!(
            surface_link::session_of_surface(&host, 9).ok(),
            Some(id),
            "붙였는데 안 이어졌다"
        );
    }

    /// 시나리오 3 — **작업 폴더를 고른다**: 찾기 단추 → 피커 → 칸에 실린다.
    #[test]
    fn a_user_picks_a_working_folder_and_it_lands_in_the_field() {
        let form = session_surface::render_start(&[], &[], &[], "", None);
        let url = href_from(&form, r##"class="with-btn""##);

        // 찾기는 **시작이 아니다** — 눌러도 세션이 안 뜬다.
        assert_eq!(
            session_surface::parse_browse(&url),
            Some(session_surface::PickField::Start)
        );
        assert_eq!(
            session_surface::parse_start(&url),
            None,
            "찾기가 세션을 띄웠다"
        );
        // 표식 자체가 시작과 **달라야** 한다. 위 단언만으로는 부족하다 —
        // 찾기 URL 에는 agent(`a=`)가 없어 표식이 겹쳐도 parse_start 가
        // 우연히 None 을 낸다(변이로 드러났다).
        assert!(
            !url.contains("agent-start="),
            "찾기가 시작 표식을 싣는다 — agent 가 함께 오면 세션이 떠 버린다: {url}"
        );

        // 피커가 고른 파일의 **부모 폴더**가 작업 디렉토리다.
        let mut pending = std::collections::HashMap::from([(42u64, 7u32)]);
        let wire = folder_pick::ResultWire {
            request_id: 42,
            paths: vec!["/w/proj/README.md".into()],
            cancelled: false,
        };
        let (sid, dir) = resolve_pick(&mut pending, &wire).expect("폴더가 안 정해졌다");
        assert_eq!((sid, dir.as_str()), (7, "/w/proj"));

        // 그 값이 **다시 그린 폼의 칸에** 실린다.
        let again = session_surface::render_start(&[], &[], &[], &dir, None);
        assert!(
            again.contains(r##"value="/w/proj""##),
            "고른 폴더가 칸에 안 실렸다"
        );
    }

    /// 시나리오 4 — **재시작**: 껐다 켜도 그 탭이 같은 세션으로 돌아온다.
    ///
    /// 이 자리가 조용히 깨지기 쉽다 — 스냅샷이 비어도 탭은 복원되므로
    /// **화면만 보면 정상**이고, 세션만 사라진다.
    #[test]
    fn a_tab_comes_back_to_the_same_session_after_a_restart() {
        let host = FakeHost::linked(3, "sess-keep");

        // 저장 — 이어진 세션이 스냅샷에 실린다.
        let linked = surface_link::session_of_surface(&host, 3).ok();
        let snap = session_surface::snapshot_of(linked.as_deref());
        assert_eq!(snap["session_id"], "sess-keep", "세션이 스냅샷에 안 실렸다");

        // 복원 — 호스트가 돌려준 `data` 를 그대로 읽으면 그 세션이 나온다.
        let back = snap
            .pointer("/session_id")
            .and_then(Value::as_str)
            .expect("복원이 세션을 못 읽었다");
        assert_eq!(back, "sess-keep");
    }

    /// 시나리오 5 — **데몬이 없다**: 사용자는 그것을 **알아야** 한다.
    ///
    /// 조용히 실패하면 사용자는 세션이 생긴 줄 알고 기다린다.
    #[test]
    fn when_the_daemon_is_down_the_user_is_told_and_nothing_is_linked() {
        let sup = FakeSupervisor::failing("데몬 없음");
        let host = FakeHost::new();
        let plugin = SupervisorPlugin::default();

        let got = plugin.start_session_for(&host, &sup, 7, "cc", &json!({}));

        assert!(got.is_err(), "데몬이 없는데 세션 id 를 냈다");
        assert_eq!(
            surface_link::session_of_surface(&host, 7).ok(),
            None,
            "실패했는데 탭에 뭔가 이어졌다"
        );
    }
}

#[cfg(test)]
mod failure_layers {
    //! 계층별 **실패**를 가른다 — 각 층이 아래층의 실패를 어떻게 다루나.
    //!
    //! | 층 | 실패 원인 | 사용자가 봐야 할 것 |
    //! |---|---|---|
    //! | 데몬 | 안 떠 있다 | *"세션을 못 띄웠다"* — 조용하면 안 된다 |
    //! | 호스트 | 잇기 거절 | 세션을 **되돌린다**(고아 방지) |
    //! | 폼 | 값이 모자람 | 아무 일도 안 일어난다 |
    //! | 피커 | 취소·빈 결과 | 쳐 둔 값이 **안 지워진다** |

    use super::*;
    use crate::supervisor::fake::FakeSupervisor;
    use surface_link::tests_support::FakeHost;

    /// 데몬 층 — 죽어 있으면 **세션도 잇기도 없다**.
    #[test]
    fn daemon_down_yields_no_session_and_no_link() {
        let plugin = SupervisorPlugin::default();
        let got = plugin.start_session_for(
            &FakeHost::new(),
            &FakeSupervisor::failing("소켓 없음"),
            5,
            "cc",
            &json!({}),
        );
        assert!(got.is_err(), "데몬이 죽었는데 세션이 생겼다");
    }

    /// 호스트 층 — 잇기를 거절하면 **띄운 세션을 되돌린다**.
    ///
    /// 안 되돌리면 데몬에 세션이 남는데 어느 탭도 그것을 모른다(고아).
    #[test]
    fn a_host_that_refuses_the_link_makes_us_roll_the_session_back() {
        let sup = FakeSupervisor::new();
        let plugin = SupervisorPlugin::default();

        let got =
            plugin.start_session_for(&FakeHost::write_only_failure(), &sup, 5, "cc", &json!({}));

        assert!(got.is_err(), "잇지도 못했는데 세션 id 를 냈다");
        assert!(
            sup.methods().iter().any(|m| m == "delete" || m == "stop"),
            "띄운 세션을 안 거뒀다 — 아무도 모르는 세션이 남는다: {:?}",
            sup.methods()
        );
    }

    /// 폼 층 — agent 가 없으면 **시작 요청이 아니다**.
    #[test]
    fn a_form_without_an_agent_is_not_a_start_request() {
        assert_eq!(session_surface::parse_start("x?agent-start=1"), None);
        assert_eq!(session_surface::parse_start("x?a=&agent-start=1"), None);
        assert_eq!(
            session_surface::parse_start("x?a=%20%20&agent-start=1"),
            None,
            "공백만 들어왔다"
        );
    }

    /// 피커 층 — 취소·빈 결과는 **아무것도 안 바꾼다**.
    ///
    /// 빈 값으로 덮으면 사용자가 이미 쳐 둔 경로가 사라진다.
    #[test]
    fn a_cancelled_or_empty_pick_changes_nothing() {
        for (paths, cancelled, what) in [
            (vec!["/w/a.md"], true, "취소"),
            (vec![], false, "빈 결과"),
            // `/` 는 빠졌다 — folder 모드에서 **고를 수 있는 폴더**다
            // (2026-09-28). 폴더도 부모도 아닌 것만 여기 남는다.
            (vec!["bare.txt"], false, "폴더도 부모도 아닌 경로"),
        ] {
            let mut pending = std::collections::HashMap::from([(1u64, 9u32)]);
            let w = folder_pick::ResultWire {
                request_id: 1,
                paths: paths.iter().map(|s| (*s).to_string()).collect(),
                cancelled,
            };
            assert!(
                resolve_pick(&mut pending, &w).is_none(),
                "{what} 인데 폴더를 정했다"
            );
            // 표는 비워야 한다 — 안 그러면 그 요청이 영영 남는다.
            assert!(pending.is_empty(), "{what} 뒤에 요청이 표에 남았다");
        }
    }

    /// 표면 층 — 이어진 세션이 없는 탭에서 출력을 읽으면 **오류**다.
    ///
    /// 빈 결과로 답하면 *"아직 답이 없다"* 와 구분되지 않는다.
    #[test]
    fn reading_output_without_a_link_is_an_error_not_an_empty_answer() {
        let sup = FakeSupervisor::new();
        let got = handle_output(&FakeHost::new(), &sup, &json!({ "surface_id": 4 }));
        assert!(got.is_err(), "이어진 것이 없는데 성공으로 답했다");
        assert!(sup.methods().is_empty(), "이어진 것도 없이 데몬을 불렀다");
    }
}

#[cfg(test)]
mod start_failure_tests {
    /// **시작 실패가 화면까지 간다** — 배선이 빠지면 spinner 가 안 걷힌다.
    ///
    /// 렌더가 사유를 그릴 줄 알아도 **아무도 안 채우면** 화면은 그대로다.
    /// 그리고 실패한 폼은 직전과 바이트까지 같아 호스트가 재적재를
    /// 건너뛰므로, 증상이 *"Starting... 에서 안 끝난다"* 로 나타난다
    /// (실사용 보고 2026-09-30).
    #[test]
    fn a_failed_start_puts_its_reason_on_the_convo() {
        // 시작 흐름은 `start.rs` 에 있다 — 앞에 붙여 아래 `split` 이 그 파일을 자르지 않게 한다.
        let src = concat!(include_str!("start.rs"), include_str!("main.rs"));
        let prod = src.split("mod start_failure_tests").next().unwrap_or(src);
        let body = prod
            .split("fn start_from_form")
            .nth(1)
            .expect("start_from_form 이 없다");
        let body = body.split("\n    fn ").next().unwrap_or(body);

        assert!(
            body.contains("start_error = Some("),
            "실패 사유를 대화에 안 싣는다 — 화면이 안 바뀌어 spinner 가 남는다"
        );
        // 사유는 **실제 오류**여야 한다. 고정 문구면 무엇이 잘못됐는지 모른다.
        assert!(body.contains("Some(why)"), "실패 사유가 실제 오류가 아니다");
    }
}

#[cfg(test)]
mod start_form_wiring_tests {
    /// **시작 폼의 값들이 실제로 쓰이는가**(0.1.51).
    ///
    /// 폼이 칸을 그리고 파서가 읽어도, `spawn` 에 안 실으면 아무 일도
    /// 없다. 이 저장소가 여러 번 밟은 형태라 배선을 값으로 고정한다.
    #[test]
    fn the_start_form_passes_model_and_name_to_spawn() {
        // 시작 흐름은 `start.rs` 에 있다 — 앞에 붙여 아래 `split` 이 그 파일을 자르지 않게 한다.
        let src = concat!(include_str!("start.rs"), include_str!("main.rs"));
        let prod = src
            .split("mod start_form_wiring_tests")
            .next()
            .unwrap_or(src);
        let body = prod
            .split("fn start_from_form")
            .nth(1)
            .expect("start_from_form 이 없다")
            .split("\n    fn ")
            .next()
            .unwrap_or_default()
            .to_string();
        for (needle, what) in [
            ("\"cwd\": form.cwd", "cwd"),
            ("\"model\": form.model", "model"),
            ("\"name\": form.name", "name"),
        ] {
            assert!(body.contains(needle), "{what} 를 spawn 에 안 싣는다");
        }
        // **첫 메시지 칸은 없다**(0.1.56 · 사용자 지정) — 대화창에서 바로
        // 치면 되고, 시작 폼에 두면 같은 일을 두 자리에서 하게 된다.
        //
        // `spawn` 의 `prompt` 로 싣지 않는 것은 **그대로 지킨다**:
        // 그쪽은 답을 안 기다려 출력이 다음 턴의 응답으로 밀린다.
        // 칸이 없어진 지금도 누가 그 자리를 채우면 같은 결함이 난다.
        assert!(
            !body.contains("\"prompt\":"),
            "첫 메시지를 spawn 에 실었다 — 그 답은 다음 턴으로 밀린다"
        );
    }
}

#[cfg(test)]
mod send_worker_tests {
    ///  **전송이 plugin 루프를 막지 않는다**(0.1.23).
    ///
    /// # 왜 소스를 읽어 단언하나
    ///
    /// 워커는 스레드라 시험이 그 순서를 못 본다. 그런데 이 배선이
    /// 빠지면 증상이 **"두 번째 메시지가 사라진다"** 로 나타나고, 그것은
    /// 화면을 봐야만 드러난다. 배선 자체를 값으로 고정한다.
    ///
    /// ⚠️ `send_input` 은 모델이 답을 다 낼 때까지 안 돌아온다
    /// (`client.rs` 의 `TURN_TIMEOUT`). 그것을 navigation 핸들러에서
    /// 직접 부르면 60초 뒤 호스트가 plugin 을 죽인다.
    #[test]
    fn the_navigation_handler_never_blocks_on_send_input() {
        let src = include_str!("main.rs");
        let prod = src.split("mod send_worker_tests").next().unwrap_or(src);
        // ⚠️ **전송이 `send_turn` 으로 빠졌다**(0.1.51) — 시작 폼의 첫
        // 메시지도 같은 길을 써야 해서다. 그래서 **두 자리를 본다**:
        // ①핸들러가 그것을 부르는가 ②그 함수가 워커에 넘기는가.
        // ①이 없으면 ②가 옳아도 아무 일도 안 일어난다(배선 가드).
        let nav = prod
            .split("fn on_webview_navigation_attempt")
            .nth(1)
            .expect("navigation 핸들러가 없다");
        let nav_body = nav.split("\n    fn ").next().unwrap_or(nav);
        assert!(
            nav_body.contains("self.send_turn("),
            "navigation 핸들러가 전송을 안 부른다 — 보낸 말이 아무 데도 안 간다"
        );

        let turn = prod
            .split("fn send_turn")
            .nth(1)
            .expect("send_turn 이 없다");
        let body = turn.split("\n    fn ").next().unwrap_or(turn);

        //  **동기 전송이 없어야 한다.**
        assert!(
            !body.contains("session_surface::send("),
            "navigation 핸들러가 동기 전송을 부른다 — 그 동안 두 번째 메시지가 유실된다"
        );
        // 스레드로 넘기고, 답은 정규 경로로 되던진다.
        assert!(
            body.contains("std::thread::Builder::new()"),
            "전송을 워커에 안 넘긴다"
        );
        assert!(
            body.contains(
                r#"self_invoke(
                    "agent_session.turn_done""#
            ) || body.contains(r#""agent_session.turn_done""#),
            "답을 되던지는 경로가 없다 — 화면이 영영 대기로 남는다"
        );
        // 보낸 말은 **즉시** 화면에 올린다(워커를 기다리지 않는다).
        assert!(body.contains("begin_turn"), "보낸 말을 즉시 안 올린다");
    }

    ///  **되던진 답을 받는 자리가 있다.** 워커가 불러도 라우팅이 없으면
    /// 그 답은 버려지고 화면은 대기로 남는다.
    #[test]
    fn the_answer_has_somewhere_to_land() {
        let src = include_str!("main.rs");
        let prod = src.split("mod send_worker_tests").next().unwrap_or(src);
        assert!(
            prod.contains(r#""agent_session.turn_done" =>"#),
            "turn_done 라우팅이 없다"
        );
        assert!(prod.contains("finish_turn"), "받은 답으로 턴을 안 닫는다");
    }
}

#[cfg(test)]
mod brief_tests {
    use super::*;

    /// **세 가지를 다 담는다** — surface·세션·agent.
    ///
    /// 하나라도 빠지면 에이전트가 자기 자리를 못 가리킨다.
    #[test]
    fn the_brief_tells_the_session_where_it_is() {
        let b = session_brief(7, "sess-abc", "cc", Some("/w/proj"));
        assert!(b.contains("surface id: 7"), "surface id 가 없다:\n{b}");
        assert!(b.contains("sess-abc"), "세션 id 가 없다:\n{b}");
        assert!(b.contains("cc"), "agent 이름이 없다:\n{b}");
        assert!(b.contains("/w/proj"), "작업 폴더가 없다:\n{b}");
    }

    /// 폴더가 없으면 **그 줄을 안 적는다** — 빈 값을 적으면 에이전트가
    /// 빈 경로를 실제 경로로 읽는다.
    #[test]
    fn a_missing_cwd_leaves_no_empty_line() {
        let b = session_brief(7, "sess-abc", "cc", None);
        let label = crate::i18n::t1("sup.brief.cwd", "");
        assert!(!b.contains(label.trim_end()), "없는 폴더를 적었다:\n{b}");
    }

    /// **확신할 수 없는 값은 적지 않는다.**
    ///
    /// 바이너리 경로·포트를 박아 주면 에이전트가 그것을 믿고 쓰다
    /// 실패한다 — 실측(2026-10-01)으로 PATH 의 `tasty` 가 7월 빌드라
    /// 명령 이름이 달랐다. 대신 `tasty --help` 로 **물어보게** 한다.
    #[test]
    fn the_brief_does_not_hardcode_a_binary_path_or_port() {
        let b = session_brief(7, "sess-abc", "cc", Some("/w/proj"));
        for bad in ["target/debug", "target/release", "127.0.0.1", ".port"] {
            assert!(
                !b.contains(bad),
                "확신할 수 없는 값 `{bad}` 를 적었다 — 틀리면 그대로 믿는다:\n{b}"
            );
        }
        // 대신 물어보는 길을 준다.
        assert!(b.contains("tasty list surfaces"), "확인하는 길이 없다");
    }

    /// **만들어 두고 안 보내면 아무 일도 없다.**
    ///
    /// 이 저장소에서 *"배선 ≠ 존재"* 로 여러 번 밟았다 — 함수가 있어도
    /// 호출부가 없으면 화면에서는 안 고쳐진 것과 같다.
    #[test]
    fn the_brief_is_actually_sent_on_start() {
        // 시작 흐름은 `start.rs` 에 있다 — 앞에 붙여 아래 `split` 이 그 파일을 자르지 않게 한다.
        let src = concat!(include_str!("start.rs"), include_str!("main.rs"));
        let prod = src.split("mod brief_tests").next().unwrap_or(src);
        let start = prod
            .split("fn start_session_for")
            .nth(1)
            .expect("시작 경로가 없다");
        let body: String = start
            .split("fn begin_started")
            .next()
            .unwrap_or(start)
            .to_string();
        assert!(
            body.contains("session_brief("),
            "맥락을 만들지 않는다 — 세션이 자기 자리를 모른다"
        );
        //  시작 경로에서 곧장 보내면 턴이 끝날 때까지 plugin 루프가 멈춘다.
        assert!(
            !body.contains(".send_input("),
            "시작 경로가 plugin 루프에서 send_input 을 부른다 — 다른 탭이 모두 멈춘다"
        );
        let begin = prod
            .split("fn begin_started")
            .nth(1)
            .expect("첫 턴을 보내는 자리가 없다");
        let begin: String = begin.chars().take(2500).collect();
        assert!(
            begin.contains("thread::Builder") && begin.contains("send_input(&session, &brief)"),
            "맥락을 만들고 **워커로 안 보낸다** — 만든 것만으로는 아무 일도 없다"
        );
        // 두 시작 경로(탭 만들기 · 시작 폼)가 모두 그 자리를 부른다.
        assert_eq!(
            prod.matches("self.begin_started(").count(),
            2,
            "시작 경로 중 첫 턴을 안 보내는 쪽이 있다"
        );
        //  `spawn` 의 `prompt` 에 실으면 답이 다음 턴으로 밀린다.
        let spawn_opts = body
            .split("SpawnOpts {")
            .nth(1)
            .expect("SpawnOpts 가 없다")
            .chars()
            .take(400)
            .collect::<String>();
        assert!(
            spawn_opts.contains("prompt: None"),
            "맥락을 spawn 의 prompt 에 실었다 — 출력이 다음 턴으로 밀린다"
        );
    }

    /// 안내에 **답하지 말라**고 적는다 — 안 적으면 첫 턴이 이 문면에
    /// 대한 답으로 차고, 사용자는 자기가 안 보낸 말의 답을 본다.
    #[test]
    fn the_brief_says_it_needs_no_reply() {
        let b = session_brief(7, "sess-abc", "cc", None);
        assert!(b.contains("답하지 않아도"), "답하지 말라는 말이 없다:\n{b}");
    }
}

#[cfg(test)]
mod delete_wiring_tests {
    use super::*;

    /// **탭을 닫으면 세션을 재운다** — 죽이지도, 그대로 두지도 않는다.
    ///
    /// 종전에는 `destroy_surface` 를 **구현하지 않아**(SDK 기본은 빈
    /// 몸통) 탭을 닫아도 세션이 `running` 으로 남았다(사용자 보고
    /// 2026-10-02). 훅은 있었고 구현이 없었다 — "수단이 없다" 와
    /// "안 쓰기로 했다" 는 다른데, 그 자리가 조용했다.
    #[test]
    fn closing_a_tab_puts_its_session_to_sleep() {
        let src = include_str!("main.rs");
        let prod = src.split("mod delete_wiring_tests").next().unwrap_or(src);
        let body = prod
            .split("fn destroy_surface")
            .nth(1)
            .expect("탭 닫힘을 안 듣는다 — 세션이 계속 돈다");
        let head: String = body.chars().take(900).collect();
        assert!(head.contains(".stop(&id)"), "닫아도 세션을 안 재운다");
        //  **`delete` 면 안 된다** — 좌표가 사라져 Ctrl+Shift+T 복원이
        // 빈 화면이 된다(실측: `stopped` 는 send 하면 자동 resume 되고
        // 대화도 이어진다).
        assert!(
            !head.contains(".delete("),
            "닫을 때 지운다 — 되살려도 대화가 없다"
        );
        // 실패를 삼키면 "왜 살아 있나" 를 다시 겪는다.
        assert!(head.contains("tracing::warn!"), "재우기 실패가 조용하다");
    }

    /// 되돌릴 수 없는 조작이 **배선돼 있고, 한 번 묻나**(2026-09-29 개정).
    ///
    /// #  이 가드는 뒤집혔다 — 근거가 바뀌었다
    ///
    /// 2026-09-28 판은 *"화면에 삭제 단추가 있으면 red"* 였다. 그때는
    /// 누르면 **즉시** 지워졌으므로, 실수로 누르는 것이 곧 좌표 소실이었다.
    ///
    /// 0.1.18 에 **확인 단계**가 생겼다(`parse_delete` 의 `confirmed`).
    /// 첫 클릭은 그 행을 *"지울까? [지운다] [취소]"* 로 바꿀 뿐 아무것도
    /// 지우지 않고, 실제 삭제는 `ok=1` 이 붙은 두 번째 링크만 낸다.
    ///
    /// ⇒ 그래서 이제 묻는 것이 다르다: *"단추가 있나"* 가 아니라
    /// **"확인 없이 지울 수 있나"** 다.
    ///
    /// **단추 금지로 되돌리지 않는다.** 그 규칙은 확인 단계가 없다는
    /// 전제 위에 섰고, 전제가 사라지면 규칙도 근거를 잃는다. 다만 확인을
    /// 없애면 **이 가드가 다시 red 가 되어야 한다** — 아래가 그 축이다.
    #[test]
    fn delete_is_reachable_and_never_fires_without_a_confirmation() {
        let src = include_str!("main.rs");
        let prod = src.split("mod delete_wiring_tests").next().unwrap_or(src);
        let code: Vec<&str> = prod
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .collect();

        assert!(
            code.iter()
                .any(|l| l.contains(r#""agent_session.delete" =>"#)),
            "IPC 라우팅이 없다 — 핸들러가 있어도 부를 수 없다"
        );
        assert!(
            include_str!("ipc.rs")
                .lines()
                .filter(|l| !l.trim_start().starts_with("//"))
                .any(|l| l.contains("sup.delete(")),
            "핸들러가 delete 를 안 부른다"
        );

        // **확인 없는 요청은 되돌려보낸다.** 이 두 줄이 사라지면 첫
        // 클릭이 곧 삭제가 된다.
        let nav = prod
            .split("fn on_webview_navigation_attempt")
            .nth(1)
            .expect("navigation 핸들러가 없다");
        let del_arm = nav
            .split("parse_delete_many")
            .nth(1)
            .expect("삭제 갈래가 배선되지 않았다");
        let head: String = del_arm.chars().take(400).collect();
        assert!(
            head.contains("if !confirmed") && head.contains("return"),
            "확인 없이 삭제가 나간다 — 첫 클릭으로 세션이 사라진다"
        );
    }

    /// **일괄 삭제는 하나가 실패해도 나머지를 보낸다**(`broadcast` 와
    /// 같은 축).
    ///
    /// 중간에 멈추면 사용자는 *"어디까지 지워졌나"* 를 알 수 없다 —
    /// 되돌릴 수 없는 조작이라 그 모름이 특히 나쁘다.
    #[test]
    fn a_bulk_delete_does_not_stop_at_the_first_failure() {
        let src = include_str!("main.rs");
        let prod = src.split("mod delete_wiring_tests").next().unwrap_or(src);
        let nav = prod
            .split("fn on_webview_navigation_attempt")
            .nth(1)
            .expect("navigation 핸들러가 없다");
        let del_arm = nav
            .split("parse_delete_many")
            .nth(1)
            .expect("삭제 갈래가 배선되지 않았다");
        let head: String = del_arm.chars().take(1200).collect();
        // 고른 것을 **전부** 넘겨야 한다 — 첫 건만 넘기면 나머지가 남는다.
        assert!(
            head.contains("delete_sessions(") && head.contains("&ids"),
            "고른 것을 전부 안 넘긴다 — 나머지가 남는다"
        );
    }

    /// 일괄 삭제가 **첫 실패에서 멈추지 않는다** — 가짜로 실제 호출을 센다.
    ///
    /// 소스 문자열이 아니라 **동작**을 잰다: 가운데가 실패해도 뒤가
    /// 호출돼야 한다.
    #[test]
    fn a_bulk_delete_keeps_going_after_a_failure() {
        use crate::supervisor::fake::FakeSupervisor;
        let sup = FakeSupervisor::new();
        sup.fail_delete_for("b");
        let ids = vec!["a".to_string(), "b".to_string(), "c".to_string()];
        let (done, failed) = delete_sessions(&sup, &ids);
        assert_eq!(done, 2, "실패 뒤가 안 지워졌다 — 첫 실패에서 멈췄다");
        assert_eq!(failed, 1, "실패를 안 셌다");
        assert_eq!(
            sup.deleted(),
            vec!["a", "b", "c"],
            "세 건을 다 시도하지 않았다"
        );
    }

    /// 빈 `session_id` 는 **요청 결함**이지 대상 없음이 아니다.
    #[test]
    fn an_empty_session_id_is_refused_before_the_daemon_sees_it() {
        use crate::supervisor::fake::FakeSupervisor;
        let sup = FakeSupervisor::default();
        for bad in [
            serde_json::json!({}),
            serde_json::json!({ "session_id": "   " }),
        ] {
            assert!(
                super::handle_delete(&sup, &bad).is_err(),
                "빈 id 가 통과했다 — 데몬까지 가서 엉뚱한 오류가 된다: {bad}"
            );
        }
        // 멀쩡한 것은 통과한다(양성 대조).
        let ok = super::handle_delete(&sup, &serde_json::json!({ "session_id": "s1" }));
        assert!(ok.is_ok(), "정상 id 가 거절됐다: {ok:?}");
    }
}

#[cfg(test)]
mod adopt_tests {
    //! 시작 화면의 세션 id 칸(이어받기) — 기록 대조와 작업 폴더.
    use super::*;
    use crate::supervisor::fake::FakeSupervisor;

    const CONVO: &str = "6d1d8650-fea4-4b93-8291-a73ba3b23d8b";

    fn host() -> surface_link::tests_support::FakeHost {
        surface_link::tests_support::FakeHost::new().with_surfaces(vec![json!({ "id": 1 })])
    }

    fn row(id: &str, state: &str, resumable: bool) -> Value {
        json!({ "id": id, "agent_session_id": CONVO, "state": state, "resumable": resumable })
    }

    fn adopt(input: &str) -> Value {
        json!({ "params": { "adopt": input } })
    }

    /// 끊긴 기록이 있으면 **새로 띄우지 않고** 그 supervisor id 를 탭에 잇는다.
    #[test]
    fn a_disconnected_record_is_tied_instead_of_spawning() {
        let sup = FakeSupervisor::new();
        sup.rows.borrow_mut().push(row("f2e706b0", "stopped", true));
        let host = host();

        let got =
            SupervisorPlugin::default().start_session_for(&host, &sup, 1, "dev", &adopt(CONVO));

        assert_eq!(got.map(|s| s.id).as_deref(), Ok("f2e706b0"));
        assert_eq!(
            surface_link::session_of_surface(&host, 1).ok().as_deref(),
            Some("f2e706b0"),
            "기존 기록을 탭에 안 이었다"
        );
        assert!(
            !sup.methods().iter().any(|m| m == "spawn"),
            "같은 대화에 기록을 또 만들었다: {:?}",
            sup.methods()
        );
    }

    /// 연결된 기록이 있으면 **새로 띄우지 않고** 그 기록에 합류한다 — 같은 에이전트 세션 id 는
    /// 같은 supervisor 세션이다.
    #[test]
    fn a_connected_record_is_joined_without_spawning() {
        let sup = FakeSupervisor::new();
        sup.rows
            .borrow_mut()
            .push(row("f2e706b0", "running", false));
        let host = host();

        let got =
            SupervisorPlugin::default().start_session_for(&host, &sup, 1, "dev", &adopt(CONVO));

        assert_eq!(got.map(|s| s.id).as_deref(), Ok("f2e706b0"));
        assert_eq!(
            surface_link::session_of_surface(&host, 1).ok().as_deref(),
            Some("f2e706b0"),
            "연결된 기록을 탭에 안 이었다"
        );
        assert!(
            !sup.methods().iter().any(|m| m == "spawn"),
            "연결된 대화에 프로세스를 또 띄웠다: {:?}",
            sup.methods()
        );
    }

    /// 기존 기록을 다시 잇다가 못 이으면 **그 기록을 멈추지 않는다** — 우리가 띄운 것이 아니다.
    #[test]
    fn a_reused_record_is_not_stopped_when_tying_fails() {
        let sup = FakeSupervisor::new();
        sup.rows.borrow_mut().push(row("f2e706b0", "stopped", true));
        let host = surface_link::tests_support::FakeHost::write_only_failure();

        let got =
            SupervisorPlugin::default().start_session_for(&host, &sup, 1, "dev", &adopt(CONVO));

        assert!(got.is_err(), "못 이었는데 성공했다");
        assert!(
            !sup.methods().iter().any(|m| m == "stop"),
            "남의 기록을 멈췄다: {:?}",
            sup.methods()
        );
    }

    /// 데몬이 기존 기록을 되살려 돌려줬으면(`reused`) 못 이어도 그 기록을 멈추지 않는다 —
    /// 우리 목록 대조가 못 본 기록(그 사이에 생긴 것 등)도 데몬은 본다.
    #[test]
    fn a_session_the_daemon_reused_is_not_stopped_when_tying_fails() {
        let sup = FakeSupervisor::new();
        sup.spawn_reused.set(true);
        let host = surface_link::tests_support::FakeHost::write_only_failure();

        let got =
            SupervisorPlugin::default().start_session_for(&host, &sup, 1, "dev", &adopt(CONVO));

        assert!(got.is_err(), "못 이었는데 성공했다");
        assert!(
            !sup.methods().iter().any(|m| m == "stop"),
            "데몬이 되살린 남의 기록을 멈췄다: {:?}",
            sup.methods()
        );
    }

    /// 기록이 없으면 이어받되, 작업 폴더를 안 정했으면 **그 대화가 시작된 폴더**를 준다.
    #[test]
    fn a_new_adoption_runs_where_the_conversation_began() {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("sup-adopt-{}-{n}", std::process::id()));
        let began = root.join("began");
        let project = root.join("config/projects/-began");
        std::fs::create_dir_all(&began).unwrap();
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(
            project.join(format!("{CONVO}.jsonl")),
            format!("{}\n", json!({ "cwd": began.to_string_lossy() })),
        )
        .unwrap();
        let sup = FakeSupervisor::new();
        sup.dev_env.borrow_mut().insert(
            "CLAUDE_CONFIG_DIR".into(),
            root.join("config").to_string_lossy().into_owned(),
        );
        let host = host();

        let got =
            SupervisorPlugin::default().start_session_for(&host, &sup, 1, "dev", &adopt(CONVO));

        assert!(got.as_ref().err().is_none(), "{:?}", got.err());
        let calls = sup.calls.borrow().clone();
        assert!(
            calls.contains(&format!("spawn:dev:{}", began.to_string_lossy())),
            "대화가 시작된 폴더를 안 줬다: {calls:?}"
        );
        assert!(calls.contains(&format!("adopt:{CONVO}")), "{calls:?}");
        // 폼에서 폴더를 정했으면 그것이 이긴다.
        let sup2 = FakeSupervisor::new();
        let host2 = self::host();
        let params = json!({ "params": { "adopt": CONVO, "cwd": "/tmp" } });
        // 결과는 안 본다 — 여기서 재는 것은 데몬에 넘긴 폴더다(아래 단언).
        let _ = SupervisorPlugin::default().start_session_for(&host2, &sup2, 1, "dev", &params);
        assert!(sup2.calls.borrow().contains(&"spawn:dev:/tmp".to_string()));
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// 목록이 주기마다 에이전트 세션 id 를 대화에 옮겨 적는다(상태줄이 그것을 보인다).
    #[test]
    fn the_poll_notes_the_agent_session_id() {
        let mut p = SupervisorPlugin::default();
        p.convos.insert(
            1,
            session_surface::Convo {
                session_id: Some("f2e706b0".into()),
                ..Default::default()
            },
        );
        let host = host();
        let rows = json!({ "rows": [ { "id": "f2e706b0", "agent_session_id": CONVO } ] });

        p.activity.note_agent_sessions(&host, &mut p.convos, &rows);

        assert_eq!(p.convos[&1].agent_session_id.as_deref(), Some(CONVO));
    }
}

#[cfg(test)]
mod agent_session_wiring_tests {
    /// 폴러의 주기 처리가 에이전트 세션 id 를 옮겨 적는가 — 함수만 시험하면 그것을 부르는
    /// 자리가 빠져도 초록이다(변이로 확인했다). 핸들러 갈래에서 부르는 것을 고정한다.
    #[test]
    fn the_poll_arm_notes_agent_sessions() {
        let src = include_str!("main.rs");
        let prod = src.split("#[cfg(test)]").next().unwrap_or(src);
        let arm = prod
            .split("activity::METHOD =>")
            .nth(1)
            .expect("폴러 갈래가 없다")
            .split("Ok(json!({}))")
            .next()
            .unwrap_or_default();
        assert!(
            arm.contains(".note_agent_sessions("),
            "폴러 갈래가 에이전트 세션 id 를 안 옮겨 적는다"
        );
    }
}
