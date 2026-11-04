//! `agent_session` surface — **탭 안에서 에이전트와 대화한다**.
//!
//! # 쉘 탭과 무엇이 같고 다른가
//!
//! 같은 것: 탭 하나가 살아 있는 자식 하나를 보고, 입력을 넣으면 답이 온다.
//! 다른 것: 자식이 쉘이 아니라 **stream-json 을 내는 에이전트 CLI** 다 —
//! TTY 가 없어 화면 격자도 커서도 키 입력도 없다(`ps -o tty` 가 `??`).
//! 그래서 80x24 를 흉내내지 않고 **턴 기록**을 쌓아 보여 준다.
//!
//! # 입력이 어떻게 들어오나 — navigation 을 신호로 쓴다
//!
//! webview 는 plugin 에게 직접 이벤트를 못 보낸다. 대신 페이지가 **navigation 을
//! 시도**하면 호스트가 `on_webview_navigation_attempt` 로 알려 준다
//! (`{surface_id, url}`). markdown plugin 이 링크 클릭을 받는 것과 같은 수단이다.
//!
//! 그래서 입력 폼은 `#agent-send:<percent-encoded>:<nonce>` 로 이동한다.
//!
//! nonce 가 필요한 이유: **같은 fragment 를 다시 대입하면 WebView 가 navigation 을
//! 아예 시도하지 않는다** — 같은 말을 두 번 보내면 두 번째가 사라진다
//! (markdown 이 같은 자리에 같은 주석을 달아 두었다).

mod start_form;
mod start_style;
pub(crate) mod table;

use std::collections::HashMap;

#[cfg(test)]
use crate::supervisor::Supervisor;
use crate::surface_link::HostCall;

#[cfg(test)]
pub use start_form::render_start;

/// 이 surface 가 낸 navigation 임을 가르는 fragment 표식.
///
/// 이것이 없으면 **다른 페이지의 `?t=` 까지** 입력으로 읽어, 사용자가 안 보낸
/// 말이 에이전트에게 간다.
pub(crate) const FRAG_MARK: &str = "agent-send";

/// 세션을 **시작**하는 폼의 표식. 보내기(`FRAG_MARK`)와 갈라야 한다 —
/// 같은 표식이면 시작 요청이 그대로 첫 메시지로 나간다.
const START_MARK: &str = "agent-start";

/// 기존 세션에 **붙는** 요청의 표식. 시작·보내기와 갈라야 한다.
const ATTACH_MARK: &str = "agent-attach";

/// 폴더 단추 — 값만 싣는다. 시작(`START_MARK`)과 **반드시 달라야 한다**:
/// 같으면 단추 한 번에 첫 프로필로 세션이 떠 버린다.
const PICK_MARK: &str = "agent-cwd";

/// 폴더 찾기 단추 — host 피커를 연다. 값을 안 싣는다(고르는 것은 피커다). `pf=` 는 고른 폴더를
/// 넣을 칸이다([`PickField`]).
pub(crate) const BROWSE_MARK: &str = "agent-browse";

/// 폴더 피커가 고른 값을 넣을 칸 — 연결 탭의 작업 폴더(기본) · 에이전트의 작업 폴더 · 역할 폴더 ·
/// 가져올 상위 폴더.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PickField {
    #[default]
    Start,
    AgentCwd,
    RolePath,
    RoleScan,
}

impl PickField {
    /// 폼 칸 이름 — 단추 주소의 `pf=` 값과 같다.
    pub fn param(self) -> &'static str {
        match self {
            PickField::Start => "c",
            PickField::AgentCwd => "pw",
            PickField::RolePath => "rp",
            PickField::RoleScan => "rs",
        }
    }

    fn of_param(v: &str) -> Self {
        [Self::AgentCwd, Self::RolePath, Self::RoleScan]
            .into_iter()
            .find(|f| f.param() == v)
            .unwrap_or_default()
    }
}

/// 세션 **삭제** 표식 — 되돌릴 수 없으므로 확인 단계를 거친다.
///
/// 붙기(`ATTACH_MARK`)와 **반드시 달라야 한다**: 같으면 붙으려다
/// 지운다. 두 링크가 같은 표에 나란히 있어 오조작이 쉬운 자리다.
const DELETE_MARK: &str = "agent-del";

/// 목록 새로고침 — 삭제(`DELETE_MARK`)와 **반드시 달라야 한다**:
/// 같으면 새로 받으려다 세션을 지운다.
const REFRESH_MARK: &str = "agent-refresh";

/// 도는 턴 **중지** — 중지 단추와 Esc 가 낸다. 보내기(`FRAG_MARK`)와 **반드시 달라야
/// 한다**: 같으면 멈추려다 빈 말을 보낸다.
const STOP_MARK: &str = "agent-stop";

/// 보관된 이전 대화를 펼친다 — 한 번 누를 때마다 [`crate::turn_archive::OLDER_PAGE`] 개씩.
pub(crate) const OLDER_MARK: &str = "agent-older";

/// 시작 폼이 보여 줄 기존 세션 하나.
#[derive(Clone)]
pub struct Attachable {
    pub id: String,
    pub state: String,
    pub agent: String,
    /// 회수(재워짐)인가 — `stopped` 하나로는 *"우리가 재웠다"* 와
    /// *"죽었다"* 가 안 갈린다.
    pub reclaimed: bool,
    /// 이 세션이 도는 폴더. `None` 은 **"agent 설정을 따른다"** 이지
    /// *"폴더가 없다"* 가 아니다 — 그래서 화면에도 그렇게 적는다.
    pub cwd: Option<String>,
    /// **이미 다른 탭이 쓰고 있나** — 그 탭의 surface id(2026-10-02).
    ///
    /// # 왜 목록에서 빼지 않나
    ///
    /// 종전에는 물린 세션을 **목록에서 통째로 뺐다**. surface 는 세션
    /// 하나만 들 수 있어(`surface.meta` 가 1:1) 고르면 앞 탭의 짝이
    /// 조용히 끊기기 때문이다. 그런데 그러면 사용자 쪽에서는 세션이
    /// **사라진 것처럼** 보인다 — *"다른 탭에 있다"* 와 *"없다"* 가
    /// 같은 화면이 된다(사용자 보고).
    ///
    /// ⇒ **보여주되 못 고르게** 한다. 어디 있는지 알면 그 탭으로 가면
    /// 된다. `None` 이면 비어 있어 붙을 수 있다.
    pub taken_by: Option<u32>,
    /// 그 세션이 붙든 에이전트 쪽 세션 id 와 이름 — 이어받은 대화는 supervisor id 와 다르다.
    /// 이름은 데몬 행의 `name`, 없으면 대화 기록의 이름 줄(`session_info::fill_names`).
    pub agent_session_id: Option<String>,
    pub agent_session_name: Option<String>,
    /// 남은 일 — 결정 대기 · 미커밋 · 마지막 활동(`remaining`).
    pub remaining: crate::remaining::Remaining,
}

/// 한 턴 — 사람이 넣은 것과 에이전트가 답한 것.
#[derive(Clone)]
pub struct Turn {
    pub sent: String,
    pub got: String,
    ///  **아직 답을 기다리는 중**(0.1.23).
    ///
    /// `got` 가 빈 것과 다르다 — 빈 답을 받은 턴도 `got` 가 비어 있다.
    /// 그 둘을 안 가르면 *"답이 없다"* 와 *"아직이다"* 가 같아 보인다.
    pub pending: bool,
    /// 실패면 사유. 성공이면 `None`.
    pub error: Option<String>,
    /// 턴이 열린 시각(유닉스 초) — 화면의 날짜 줄과 `[HH:MM:ss]` 가 쓴다(`turn_time`).
    /// 모르면(시각이 없던 스냅샷 · 기록) `None` 이고 그 턴에는 시각을 안 붙인다.
    pub at: Option<i64>,
}

/// surface 하나의 대화 상태.
#[derive(Default)]
pub struct Convo {
    pub session_id: Option<String>,
    /// plugin 설정이 보낸 제어 턴의 `[system]` 줄(`sys_note`).
    pub sys: Vec<crate::sys_note::Note>,
    /// 그 세션이 붙든 **에이전트 쪽 세션 id**(claude 면 Claude Code 의 세션 id) — 세션 목록이
    /// 주기마다 채운다(`activity::Activity::note_agent_sessions`). supervisor id 와 다를 때만
    /// 상태줄에 따로 보인다. 사용자가 이어받기 칸에 넣은 값이 이것이라, 안 보이면 탭이 그
    /// 대화를 이어받았는지 새로 띄웠는지 화면에서 가를 수 없다.
    pub agent_session_id: Option<String>,
    /// 시작 폼에 단추로 놓을 agent 이름 — 지금 도는 세션들에서 모은다.
    ///
    /// `profiles` 를 읽었으면 이것은 안 쓴다 — 명부가 더 정확하다.
    pub known_agents: Vec<String>,
    /// supervisor 설정의 agent 프로필 전수. 못 읽으면 비고, 그때는 직접 친다.
    pub profiles: Vec<crate::agents::AgentProfile>,
    /// 역할 폴더 명부 — 시작 폼의 역할 칸과 관리 절이 쓴다.
    pub roles: Vec<crate::roles::Role>,
    /// 관리 탭(에이전트 · 역할)의 마지막 결과 — 화면을 다시 그릴 때 그 탭 위에 보인다.
    pub manage_note: Option<crate::manage::Note>,
    /// 열린 폴더 피커의 답을 넣을 칸 — 찾기 단추가 정한다.
    pub pick_target: PickField,
    /// 관리 탭의 폴더 칸에 고른 값 — 한 번 그리고 비운다(`cwd_pick` 과 달리 연결 폼 칸이 아니다).
    pub field_pick: Option<(PickField, String)>,
    /// 이 탭의 surface id — 세션 표가 "이 탭" 을 가른다. 목록을 받을 때 채운다.
    pub tab_id: Option<u32>,
    /// 폴더 단추로 고른 값 — 폼을 다시 그릴 때 칸에 되싣는다.
    pub cwd_pick: String,
    /// 직전 시작이 **실패한 사유** — 화면에 남긴다.
    ///
    /// # 왜 상태로 두나
    ///
    /// 실패하면 폼을 다시 그리는데, 그 HTML 이 **직전과 바이트까지 같으면**
    /// 호스트가 재적재를 건너뛴다(`resync_webview_urls` 의 URL 비교).
    /// 그러면 스크립트가 씌운 spinner 가 그대로 남아 **영영 도는 것처럼**
    /// 보인다(실사용 보고 2026-09-30).
    ///
    /// 사유를 실으면 문서가 달라져 재적재가 일어나고, 사용자도 **왜**
    /// 안 됐는지 안다 — 두 문제가 한 값으로 풀린다.
    pub start_error: Option<String>,
    /// 붙을 수 있는 기존 세션 — 시작 폼이 목록으로 보여 준다.
    ///
    /// **이미 다른 탭이 든 세션은 빼고 준다**(호출부가 거른다) — surface 는
    /// 세션 하나만 들 수 있어(`surface.meta` 가 1:1), 이미 물린 것을 고르면
    /// 앞 탭의 짝이 조용히 끊긴다.
    pub attachable: Vec<Attachable>,
    pub turns: Vec<Turn>,
    /// 다음 nonce — 같은 입력을 두 번 보낼 수 있게 매번 올린다.
    pub nonce: u64,
    /// `send_input` 이 상한을 넘겨 **답을 구독으로 받기로 한** 턴의 자리(오래된 순).
    ///
    /// 상한을 넘겼다고 턴이 끝난 것이 아니다 — 데몬에서는 계속 돈다. 종전에는 그
    /// 자리를 실패로 닫아, 턴이 끝난 뒤의 답이 그 탭에 끝내 안 붙었다(`stream` 은
    /// 이 탭이 기다리던 턴의 답을 버린다). 저장하지 않는다 — 대기 중인 턴은
    /// 복원되지 않는다(`turns_from_snapshot`).
    pub overdue: Vec<usize>,
    /// 이 탭에서 **중지를 보냈다** — 다음에 실패로 끝나는 턴은 실패가 아니라 사용자가
    /// 멈춘 것이다. 턴이 끝나면(성공이든 실패든) 거둔다.
    pub stop_requested: bool,
    /// 사용자가 멈춘 턴의 자리 — 실패(`error`)와 따로 그린다. 멈춘 턴을 빨간 실패로
    /// 보이면 일부러 한 일이 오류처럼 읽힌다(실측 2026-10-16: 데몬의 실패 원문이
    /// 그대로 찍혔다). 저장하지 않는다 — 복원된 대화에서는 빈 답으로 보인다.
    pub stopped: Vec<usize>,
    /// 디스크로 옮긴 턴 수(`turn_archive`) — "이전 대화" 줄이 보여 준다. 0 이면 그 줄이 없다.
    pub archived: usize,
    /// "하위 에이전트" 줄 — 누르면 읽는다(`subagents`). 대화 기록이 정본이라 저장하지 않는다.
    pub subs: crate::subagents::Panel,
    /// 한도를 넘겨 **버린** 턴 수(스왑 꺼짐) — 주고받은 수에만 쓴다.
    pub dropped: usize,
    /// 이 탭이 연 턴의 표 — 구독이 본 턴이 이 탭의 것인지 가른다(`own_turns`).
    pub own_turns: crate::own_turns::OwnTurns,
    /// 사용자가 펼친 이전 대화 — 보관 파일에서 읽어 화면에 그린다(자리 index 를 안 받는다).
    /// 문서를 다시 실을 때까지 남는다.
    pub older: Vec<Turn>,
    /// 턴이 도는 동안 이 탭에서 보낸 말 — 턴이 끝나면 한 메시지로 합쳐 보낸다(`send_queue`).
    pub queued: Vec<String>,
    /// 띄운 세션에 자기 자리를 알리는 첫 턴이 도는 중 — 화면에 안 내는 턴이라 `turns` 에
    /// 없지만 세션은 바쁘다. 저장하지 않는다.
    pub briefing: bool,
    /// 대화를 비우는 `/clear` 턴이 도는 중(`clear`) — 맥락 턴처럼 화면에 안 내지만 세션은
    /// 바쁘다. 저장하지 않는다.
    pub clearing: bool,
    /// 복원된 탭 — 다음에 끝나는 턴 뒤에 대화 기록 꼬리를 한 번 더 읽는다(`catch_up`). 저장하지 않는다.
    pub catch_up_on_finish: bool,
    /// 데몬이 세션을 띄우며 남긴 경고(protocol 15) — 대화 위에 보인다. 저장하지 않는다.
    pub start_warning: Option<String>,
    /// 상태줄의 모델 · 컨텍스트 · 비용 · 사용률 — 원문 구독이 채운다(`stream`). 저장하지
    /// 않는다 — 다음 턴의 원문이 다시 채운다.
    pub usage: crate::usage::Usage,
    /// 세션 이름 — 데몬 행의 `name`(있을 때) · 대화 기록의 이름 줄(`session_info`). 저장하지 않는다.
    pub listed_name: Option<String>,
    pub transcript_name: Option<String>,
    /// 데몬 행의 프로세스 칸 — 살아 있는 세션에만 온다. 저장하지 않는다.
    pub process: Option<crate::session_info::Proc>,
    /// 마지막으로 그린 프로세스 칸 — 같은 값으로 매 주기 다시 그리지 않으려고 둔다.
    pub process_shown: String,
    /// 데몬 행의 agent 종류(`claude`·`pi`) — `claude-*` hook 은 claude 세션에서만 발사한다.
    pub agent_kind: Option<String>,
    /// 상태줄을 접었나 — 탭이 쥔다(문서를 다시 실어도 풀리지 않는다). 저장하지 않는다.
    pub status_folded: bool,
    /// 데몬 행의 agent 프로필 이름 · 작업 폴더 — 상태줄 첫 줄. 저장하지 않는다.
    pub agent_name: Option<String>,
    pub listed_cwd: Option<String>,
    /// 그 agent 프로필이 로그인한 계정 — 구독 워커가 프로필 설정에서 한 번 읽는다(`budget::account_email`).
    /// API 키 프로필 · claude 가 아닌 agent 는 없다. 저장하지 않는다.
    pub account_email: Option<String>,
    /// 이 탭의 surface id — 상태줄에 보이고 누르면 복사한다(`statusline::copy_surface`). 0 이면 모른다.
    pub surface_id: u32,
    /// 그 agent 프로필 전체의 최근 1분 사용(`rate_meter`) — 상태줄 넷째 줄. 저장하지 않는다.
    pub meter: Option<crate::rate_meter::Meter>,
    /// 그 프로필이 429 로 막힌 지 몇 초째인가(`rate_block`) — 막히지 않았으면 `None`. 저장하지 않는다.
    pub held_secs: Option<u64>,
    /// 시작 화면의 프로필별 모델 — 데몬에서 받은 것(`models`). 없는 프로필은 별칭을 보인다. 저장하지 않는다.
    pub models: std::collections::BTreeMap<String, crate::models::Choices>,
    /// 세션이 기다리는 물음 — 데몬 행의 `needs_input`(protocol 13). 저장하지 않는다.
    pub needs_input: Option<crate::prompts::Pending>,
    /// 이 턴에 `claude-error-stalled` 를 이미 냈나 · 마지막으로 낸 때(`activity::stall_event`).
    pub stall_fired: bool,
    pub last_stall: Option<std::time::Instant>,
    /// 현행화 → compact 진행 · 자동 수행 판정(`sync_compact`). 저장하지 않는다.
    pub sync: crate::sync_compact::SyncState,
    /// 메모리 절약 — 다시 실을 때 되살릴 화면 상태(`view_state`).
    pub view: crate::view_state::ViewState,
    /// 분당 한도(429)로 막힌 턴의 재전송 예약(`retry_429`). 저장하지 않는다.
    pub retry: crate::retry_429::State,
    /// 프롬프트 캐시 재작성 감지(`cache_watch`, ADR-0380). 저장하지 않는다.
    pub cache: crate::cache_watch::State,
    /// overdue 턴이 남았는데 데몬이 턴 없음이라 한 연속 주기 수(`overdue`). 저장하지 않는다.
    pub overdue_idle_polls: u8,
    /// hook 없이 응답 흐름에서 읽는 신호의 상태(`hookless`). 저장하지 않는다.
    pub hookless: crate::hookless::State,
    /// 체크리스트 게이트(`gate`) — 켬 상태만 스냅샷에 남는다.
    pub gate: crate::gate::GateState,
    /// 마지막으로 중지를 누른 때 — 두 번째 누름이면 탭에서 턴을 닫는다(`overdue::force_stop`). 저장하지 않는다.
    pub last_stop_at: Option<std::time::Instant>,
}

impl Convo {
    /// 상태줄에 보일 세션 이름 — 데몬이 낸 것이 이긴다.
    pub fn display_name(&self) -> Option<&str> {
        self.listed_name
            .as_deref()
            .or(self.transcript_name.as_deref())
    }
}

/// surface 별 대화. plugin 이 들고 있다.
pub type Convos = HashMap<u32, Convo>;

/// navigation URL 에서 보낼 텍스트를 꺼낸다.
///
/// 이 surface 가 낸 것이 아니면 `None` — 다른 링크 클릭까지 입력으로 읽으면
/// 사용자가 안 보낸 말이 에이전트에게 간다.
/// 시작 폼이 낸 값 — `(agent, cwd)`.
///
/// 세션이 없는 탭은 대화창 대신 이 폼을 그린다. tasty 의 팝업(`convert_input_popup`)
/// 은 plugin 이 egui-mesh 로 **직접 그려야** 해서(markdown 은 그 렌더에만 570줄)
/// 탭 본문에서 받는다 — 사용자가 보는 결과는 같고 비용이 훨씬 작다.
/// URL 에서 **질의 부분**을 꺼낸다 — `?` 와 fragment(`#`) 둘 다 받는다.
///
/// # 왜 둘 다인가
///
/// 폼 제출은 `?a=b` 로 오고, 단추 링크는 **fragment** 로 온다
/// (2026-09-28). fragment 를 쓰는 이유는 **화면이 안 깜빡이기** 때문
/// 이다 — `?` 로 가면 WebKit 이 문서를 버리고 새로 로드해(그 로드는
/// `about:blank?…` 라 실패한다) 페이지가 한 번 죽었다 살아난다.
/// fragment 는 **같은 문서 안 이동**이라 DOM 이 그대로 산다(실측:
/// `didFinish` 1회 · 클릭 후 DOM 생존).
///
/// **`#` 는 `%23` 으로 온다.** base 가 `about:blank` 라 WebKit 이
/// 합칠 때 인코딩한다(실측: `about:blank%23c=…`). 그래서 둘 다 본다.
///
/// **입력 폼(`?t=`)은 fragment 로 못 옮긴다** — 종전에 시도했다가
/// 되돌린 자리다. 브라우저가 제출 시 `#` 를 **쿼리 값 안에** `%23` 로
/// 넣어 사용자 텍스트에 섞였다(`"안녕#agent-send-0"`). 그것은 폼
/// 제출의 동작이고, 아래 단추 링크(`<a href>`)와는 다른 경로다.
pub(crate) fn query_of(url: &str) -> Option<&str> {
    // **쿼리가 먼저다.** `?` 가 있으면 그것이 값이고, fragment 는 꼬리다.
    //
    // 폼 제출은 `?a=…&agent-start=1%23` 로 온다 — 끝의 `%23` 는
    // `action="#"` 가 남긴 **종결자**이지 구분자가 아니다. fragment 를
    // 먼저 보면 그 뒤(빈 문자열)를 질의로 읽어 **시작 단추가 죽는다**
    // (실측 2026-09-28: 흰 화면).
    if let Some(q) = url.split('?').nth(1) {
        // 꼬리 fragment 를 떼어 낸다 — 날것과 인코딩된 것 둘 다.
        let q = q.split('#').next().unwrap_or(q);
        let q = q.split("%23").next().unwrap_or(q);
        return Some(q);
    }
    // `?` 가 없으면 단추 링크다 — fragment 자체가 질의다. 구분자는 `#` 과 `%23` 중 **먼저 나온
    // 것**이다. `%23` 을 늘 먼저 찾으면, 글 속 `#`(마크다운 제목 등)이 인코딩된 `%23` 을 구분자로
    // 잘라 표식이 빠지고 입력이 조용히 버려졌다(실측 2026-10-21).
    let raw = url.find('#').map(|i| (i, 1));
    let enc = url.find("%23").map(|i| (i, 3));
    let (i, len) = match (raw, enc) {
        (Some(a), Some(b)) => a.min(b),
        (a, b) => a.or(b)?,
    };
    Some(&url[i + len..])
}

/// **이 표식이 이 URL 에 있나** — 다섯 갈래가 **같은 판정**을 쓴다.
///
/// # 왜 함수인가
///
/// 종전에는 갈래마다 `fields.iter().any(|kv| kv.starts_with(MARK))` 를
/// 적었다. 한 곳만 고치면 나머지 넷이 낡고, 그 낡음은 **그 갈래를 쓸
/// 때만** 드러난다(0.1.16 에서 실제로 밟았다 — 아래).
///
/// #  이름이 인코딩된 형태도 받는다
///
/// 표식을 `<input name>` 으로 쓰면 **브라우저가 이름을 퍼센트
/// 인코딩한다**. 종전 이름은 `agent-send=` 였고, 그 `=` 가 `%3D` 가 되어
/// `agent-send%3D=0` 으로 왔다 — `starts_with("agent-send=")` 가 어긋나
/// **입력이 통째로 무시됐다**(흰 화면).
///
/// 이름에서 `=` 를 뺐지만 그것만으로는 부족하다. 다음에 다른 문자가
/// 인코딩될 수 있으므로 **구분자를 값 기준으로** 본다: 표식 뒤에 오는
/// 것은 `=`(정상) 또는 `%3D`(인코딩됨) 뿐이다.
pub(crate) fn has_mark(fields: &[&str], mark: &str) -> bool {
    fields.iter().any(|kv| {
        kv.strip_prefix(mark).is_some_and(|rest| {
            rest.starts_with('=') || rest.starts_with("%3D") || rest.starts_with("%3d")
        })
    })
}

/// 삭제 요청 — `(세션 id, 확인했나)`.
///
/// # 왜 두 값인가
///
/// 되돌릴 수 없는 조작이라 **한 번 묻는다**. 첫 클릭은 `confirmed=false`
/// 로 와서 그 행을 *"지울까? [지운다] [취소]"* 로 바꾸고, [지운다] 가
/// `confirmed=true` 로 온다.
///
/// 확인을 **URL 로** 나른다 — JS 의 `confirm()` 을 쓰지 않는다. 그쪽은
/// 이 webview 에서 모달이 뜨는지 보장이 없고, 뜨더라도 취소를 누른 것과
/// 아무 일도 안 일어난 것을 플러그인이 구분할 수 없다.
/// 여러 세션을 한 번에 지운다 — `s=` 가 **여러 개** 올 수 있다.
///
/// 단건(`parse_delete`)과 같은 표식·같은 확인 규칙을 쓴다. 그래야
/// *"어떤 것은 묻고 어떤 것은 안 묻는"* 갈래가 안 생긴다.
///
/// ⚠️ **빈 id 는 걸러내되 그것 때문에 전체를 버리지 않는다.** URL 이
/// `s=a&s=&s=b` 로 와도 a·b 는 지워져야 한다 — 하나가 비었다고 나머지를
/// 안 지우면 사용자는 **무엇이 지워졌는지 모른다**.
/// **목록을 다시 받아 달라는 요청인가.**
///
/// 읽기라서 확인 단계가 없다 — 되돌릴 것이 없다(삭제·정리와 다른 축).
pub fn parse_refresh(url: &str) -> bool {
    let Some(q) = query_of(url) else {
        return false;
    };
    has_mark(&q.split('&').collect::<Vec<_>>(), REFRESH_MARK)
}

/// **이전 대화를 더 펼쳐 달라는 요청인가.**
pub fn parse_older(url: &str) -> bool {
    let Some(q) = query_of(url) else {
        return false;
    };
    has_mark(&q.split('&').collect::<Vec<_>>(), OLDER_MARK)
}

/// **도는 턴을 멈춰 달라는 요청인가.**
///
/// 확인 단계가 없다 — 세션은 남고 다음 말을 받는다(`agent_session.abort` 와 같은 축).
/// 도는 턴이 없을 때 와도 해가 없다.
pub fn parse_stop(url: &str) -> bool {
    let Some(q) = query_of(url) else {
        return false;
    };
    has_mark(&q.split('&').collect::<Vec<_>>(), STOP_MARK)
}

pub fn parse_delete_many(url: &str) -> Option<(Vec<String>, bool)> {
    let q = query_of(url)?;
    let fields: Vec<&str> = q.split('&').collect();
    if !has_mark(&fields, DELETE_MARK) {
        return None;
    }
    let mut ids: Vec<String> = Vec::new();
    for kv in &fields {
        let Some(raw) = kv.strip_prefix("s=") else {
            continue;
        };
        let id = percent_decode(raw);
        if id.trim().is_empty() {
            continue;
        }
        // 같은 id 가 두 번 오면 한 번만 — 두 번째는 `not_found` 가 되어
        // **성공한 삭제가 실패로 보고**된다.
        if !ids.iter().any(|x| x == &id) {
            ids.push(id);
        }
    }
    if ids.is_empty() {
        return None;
    }
    // `ok=1` 이 확인이다. 없으면 **묻는 단계**다.
    let confirmed = fields.contains(&"ok=1");
    Some((ids, confirmed))
}

pub fn parse_attach(url: &str) -> Option<String> {
    let q = query_of(url)?;
    let fields: Vec<&str> = q.split('&').collect();
    if !has_mark(&fields, ATTACH_MARK) {
        return None;
    }
    let id = fields.iter().find_map(|kv| kv.strip_prefix("s="))?;
    let id = percent_decode(id);
    (!id.trim().is_empty()).then_some(id)
}

/// 폴더 찾기 단추를 눌렀나 — 고른 값을 넣을 칸을 돌려준다(`pf=`, 없으면 연결 탭의 작업 폴더).
pub fn parse_browse(url: &str) -> Option<PickField> {
    let q = query_of(url)?;
    let fields: Vec<&str> = q.split('&').collect();
    if !has_mark(&fields, BROWSE_MARK) {
        return None;
    }
    Some(
        fields
            .iter()
            .find_map(|kv| kv.strip_prefix("pf="))
            .map(PickField::of_param)
            .unwrap_or_default(),
    )
}

/// 폴더 단추 — 값만 싣고 **시작하지는 않는다**.
///
/// 표식을 따로 두는 이유: 이것이 없으면 `?c=…` 는 어느 갈래에도 안 걸려
/// 조용히 무시되고, webview 는 이미 폼에서 **떠나 있다**(빈 화면). 값을
/// 받아 폼을 다시 그리는 갈래가 반드시 있어야 한다.
pub fn parse_cwd_pick(url: &str) -> Option<String> {
    let q = query_of(url)?;
    let fields: Vec<&str> = q.split('&').collect();
    if !has_mark(&fields, PICK_MARK) {
        return None;
    }
    fields
        .iter()
        .find_map(|kv| kv.strip_prefix("c="))
        .map(percent_decode)
        .filter(|v| !v.trim().is_empty())
}

/// 시작 폼이 보낸 것.
///
/// **튜플이 아니라 구조체다.** 칸이 넷이 되면 전부 `Option<String>` 이라
/// 순서를 바꿔 넣어도 컴파일된다 — `SpawnOpts` 가 이미 같은 이유로 구조체다.
/// 그 자리를 여기서도 없앤다.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct StartForm {
    /// 띄울 agent 프로필. 이것만 필수다.
    pub agent: String,
    /// 작업 디렉토리. 비우면 agent 설정을 따른다.
    pub cwd: Option<String>,
    /// 모델 이름. 비우면 agent 기본값.
    pub model: Option<String>,
    /// 세션 이름 — 목록에서 알아보기 위한 것.
    pub name: Option<String>,
    /// **이어받을 좌표** — supervisor 가 모르는, agent 프로필이 쓰던 id.
    ///
    /// 데몬의 `spawn --adopt` 로 간다. `session_id`(이미 아는 세션에
    /// 붙기)와 **다른 축이다**: 저쪽은 우리 레코드가 있고, 이쪽은
    /// **레코드가 없는 대화**를 끌어온다.
    pub adopt: Option<String>,
    /// 기동 권한 모드(protocol 13) — 비우면 agent 프로필의 모드.
    pub permission_mode: Option<String>,
    /// 고른 역할 폴더 이름 — 체크 칸 `r` 이 여럿 온다.
    pub roles: Vec<String>,
}

pub fn parse_start(url: &str) -> Option<StartForm> {
    let q = query_of(url)?;
    let fields: Vec<&str> = q.split('&').collect();
    if !has_mark(&fields, START_MARK) {
        return None;
    }
    let get = |k: &str| -> Option<String> {
        fields
            .iter()
            .find_map(|kv| kv.strip_prefix(k))
            .map(percent_decode)
            .filter(|v| !v.trim().is_empty())
    };
    // agent 가 없으면 띄울 수 없다 — 빈 요청은 무시한다.
    let agent = get("a=")?;
    Some(StartForm {
        agent,
        cwd: get("c="),
        model: get("m="),
        name: get("n="),
        adopt: get("ad="),
        permission_mode: get("pm="),
        roles: fields
            .iter()
            .filter_map(|kv| kv.strip_prefix("r="))
            .map(percent_decode)
            .filter(|v| !v.trim().is_empty())
            .collect(),
    })
}

pub fn parse_input(url: &str) -> Option<String> {
    // 제출하면 `about:blank?t=<encoded>&agent-send=<nonce>` 가 된다.
    //
    // 표식을 **필드 이름**으로 찾는다. 종전에는 fragment 로 보냈는데, 브라우저가
    // 그것을 쿼리 값 안에 `%23` 로 인코딩해 넣어 **사용자 텍스트에 섞였다**
    // (실측: `?t=%EC%95%88%EB%85%95%23agent-send-0` → "안녕#agent-send-0").
    let q = query_of(url)?;
    let fields: Vec<&str> = q.split('&').collect();
    // 우리 폼이 아니면 무시한다 — 남의 `?t=` 까지 읽으면 사용자가 안 보낸
    // 말이 에이전트에게 간다.
    if !has_mark(&fields, FRAG_MARK) {
        return None;
    }
    let raw = fields.iter().find_map(|kv| kv.strip_prefix("t="))?;
    let text = percent_decode(raw);
    (!text.trim().is_empty()).then_some(text)
}

pub(crate) fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16)
        {
            out.push(v);
            i += 3;
            continue;
        }
        // `+` 는 폼 인코딩의 공백이다.
        out.push(if b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// 스크립트 안에 넣을 JS 문자열 리터럴 — JSON 문자열로 쓰고 `</` 를 끊어 `</script>` 가 글 안에서
/// 스크립트를 닫지 못하게 한다.
pub(crate) fn js_str(s: &str) -> String {
    serde_json::to_string(s)
        .unwrap_or_else(|_| "\"\"".to_string())
        .replace("</", "<\\/")
}

pub fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// 대화를 HTML 로 만든다.
///
/// 입력 폼은 JS 로 fragment 를 만들어 이동한다 — 그 이동이 곧 plugin 에게
/// 가는 신호다.
pub fn render(convo: &Convo, busy: bool) -> String {
    // 이어진 세션이 없으면 **대화창 대신 시작 폼**이다. 빈 대화창을 주면
    // 입력해도 "세션이 없다" 만 나와, 사용자가 무엇을 해야 할지 모른다.
    if convo.session_id.is_none() {
        return start_form::render_start_with(
            &convo.models,
            &convo.known_agents,
            &convo.attachable,
            &convo.profiles,
            &convo.cwd_pick,
            convo.start_error.as_deref(),
            &start_form::Extras {
                roles: &convo.roles,
                manage_note: convo.manage_note.as_ref(),
                this_tab: convo.tab_id,
                field_pick: convo.field_pick.as_ref().map(|(f, v)| (*f, v.as_str())),
            },
        );
    }
    let mut h = String::with_capacity(4096);
    h.push_str(
        r#"<!doctype html><meta charset="utf-8">
<style>
 :root{color-scheme:dark light}
 /* 줄 높이는 터미널의 Claude Code 와 맞춘다 — 터미널 셀은 글자 크기의 약 1.2 배다. 1.6 이면
    답의 빈 줄(문단 · 표 · 목록 사이)마다 한 줄씩 더 벌어져 같은 답이 터미널보다 1/3 성기게
    보였다(사용자 보고 2026-10-21). */
 body{font:13px/1.3 ui-monospace,SFMono-Regular,Menlo,monospace;margin:0;
      background:#16181d;color:#c8ccd4;display:flex;flex-direction:column;height:100vh}
 #log{flex:1;overflow-y:auto;padding:16px}
 /* ── 턴 ──────────────────────────────────────────────────
    TUI 벤치마킹(2026-10-02 · opencode 211k·gemini-cli 107k·goose 55k·
    crush 28k·gum 24k 의 **렌더 코드 리터럴** 실측):
      · `> ` 사용자 프롬프트 — 5개 중 4개 공통
      · 좌측 세로줄로 블록 구분 — opencode `┃`·crush `▌` (다수파)
      · 응답 마커는 소수파(opencode `▣`·gemini-cli `✦`). 여기서는
        기준점을 Claude Code 로 잡아 `⏺` 를 쓴다(사용자 지정). */
 .turn{margin-bottom:16px;border-left:2px solid #2a2e37;padding-left:12px}
 .turn.pending{border-left-color:#5ac17d}
 .sent{color:#9aa3b2;white-space:pre-wrap;margin-bottom:8px}
 .sent::before{content:"> ";color:#5ac17d}
 /* 응답은 마커 열(2ch)을 비워 두고 그 자리에 `⏺` 를 건다 — 줄이
    넘어가도 본문이 마커 아래로 흐르지 않는다(hanging indent). */
 .got{color:#e6e9ef;white-space:pre-wrap;padding-left:2ch;text-indent:-2ch}
 .got::before{content:"\23FA  ";color:#5ac17d}
 .err{color:#e06c75;white-space:pre-wrap;padding-left:2ch;text-indent:-2ch}
 .err::before{content:"\00D7  ";color:#e06c75}
 .empty{color:#5a6070;padding:24px 0}
 .empty::before{content:"\23FA  ";color:#3a4150}
 /* 대기 칸 — 턴이 도는 동안 보낸 말. 입력창 바로 위에 쌓인다(Claude Code 와 같은 자리). */
 /* 대기 칸은 높이에 상한을 두고 그 안에서 스크롤한다 — 상한이 없으면 긴 말이 쌓일 때 대화 로그가
    0 까지 줄고 상태줄이 화면 위로 밀려 나갔다(사용자 보고 2026-10-21). 상태줄 · 입력칸은 줄지 않는다. */
 #queue{padding:6px 16px;border-top:1px solid #2a2e37;color:#9aa3b2;
        max-height:30vh;overflow-y:auto;flex-shrink:0}
 #log{min-height:0}
 .status,form{flex-shrink:0}
 #queue .qh{color:#5a6070;margin-bottom:4px}
 #queue .q{white-space:pre-wrap;padding-left:2ch;text-indent:-2ch}
 #queue .q::before{content:"\203A ";color:#d8a33c}
 #queue .q.staged{opacity:.6}
 /* ── 입력창 ───────────────────────────────────────────────
    **좌측 세로줄**(다수파). 둥근 박스 `╭─╮` 는 gemini-cli 하나뿐이라
    관행이 아니다 — 담백하고 긴 대화에서 시선을 덜 빼앗는다. */
 form{display:flex;align-items:center;gap:0;padding:10px 16px;
      border-top:1px solid #2a2e37;background:#1a1d23}
 .bar{color:#5ac17d;padding-right:10px;user-select:none;font-weight:700}
 .caret{color:#5ac17d;padding-right:6px;user-select:none}
 /* 입력은 `textarea` 다 — `input` 은 줄바꿈을 **담지 못한다**.
    Enter=전송 / Shift+Enter=줄바꿈(TUI·채팅 공통 관행).
    높이는 내용에 맞춰 스크립트가 늘린다(최대 10줄). */
 textarea{flex:1;background:transparent;border:0;color:#e6e9ef;
       padding:4px 0;font:inherit;resize:none;overflow-y:auto;
       line-height:1.3;max-height:13em;cursor:text}
 textarea:focus{outline:none}
 /* 입력칸 위에서는 **텍스트 커서**를 보여 준다 — 어디를 눌러야 쓸 수
    있는지가 모양으로 드러난다. 폼 전체에 걸어 캐럿·세로줄 위에서도
    같은 커서가 나온다(그쪽을 눌러도 입력으로 들어간다). */
 form{cursor:text}
 form button{cursor:pointer}
 textarea::placeholder{color:#4a515e}
 /* 여러 줄이 되면 세로줄·캐럿이 가운데 뜨지 않게 위로 붙인다. */
 form{align-items:flex-start}
 .bar,.caret{padding-top:4px}
 button{background:transparent;border:0;color:#5a6070;padding:4px 8px;
        font:inherit;cursor:pointer}
 button:hover:not(:disabled){color:#c8ccd4}
 button:disabled{opacity:.3;cursor:default}
 .got.stopped{color:#7d8694}
 .got.stopped::before{content:"\25A0  ";color:#525a68}
 button#send.loop{color:#d8a33c}
 button.stop{color:#e06c75;display:none}
 button.stop:hover{color:#ff8a94}
 body:has(.turn.pending) button.stop,body:has(#act:not([hidden])) button.stop{display:inline-block}
 .busy{color:#d8a33c;padding:0 16px 10px}
 .startwarn{color:#d8a33c;padding:0 16px 8px;white-space:pre-wrap}
 /* 보낸 직후의 **낙관적 턴** — 아직 답이 없다.
    보낸 말은 확정된 턴과 같은 모양으로 두고, 답 자리에만 진행 표시를
    둔다. 그래야 답이 오면 그 자리가 그대로 채워진 것처럼 이어진다. */
 /* ── 진행 표시 ────────────────────────────────────────────
    **Claude Code 실물 4프레임**(`·|·` `·/·` `·—·` `·\·`).

    **바이너리에서 실측했다**(2026-10-06 · `claude` 2.1.285):
    `["\xB7|\xB7","\xB7/\xB7","\xB7\u2014\xB7","\xB7\\\xB7"]` — 가운데 글자만
    돌고 양옆 `·` 는 고정이다. 완료 표시는 `·✔︎·` 로 같은 자리를 쓴다.

    ⚠️ **종전엔 브레일 10프레임이었다** — opencode·gemini-cli·gum 의
    공통 관행이라 골랐으나, 기준점을 **Claude Code 로 잡으면 틀린
    선택**이다(사용자 지정). 관행이 둘일 때는 *누구를 닮을 것인가* 가
    먼저고, 그 답이 정해지면 다수결은 근거가 아니다.

    ⚠️ JS 없이 돈다 — 키프레임이 `content` 를 프레임마다 갈아 끼운다
    (문서를 다시 실어도 서버가 같은 모양을 내므로 이어진다).

    ⚠️ **글리프 폭에 기대지 않는다.** 종전에는 네 프레임을 한 줄로 이어
    `translateX(-3ch)` 씩 밀었는데, `·`·`—` 가 이 폰트에서 1ch 가 아니라
    창이 글리프와 어긋났다 — 점 하나만 깜빡이거나 비어 보였다(실측
    2026-10-12 · WKWebView). `content` 교체는 폭과 무관하게 한 프레임을
    통째로 보인다(같은 날 같은 webview 에서 4프레임이 도는 것을 확인). */
 .pending .got{color:#7d8694}
 .pending .got::before{content:"\23FA  ";color:#3a4150}
 .spin{color:#5ac17d}
 .spin::before{content:"\B7|\B7";animation:spinframes .64s infinite}
 @keyframes spinframes{0%{content:"\B7|\B7"}25%{content:"\B7/\B7"}
       50%{content:"\B7\2014\B7"}75%{content:"\B7\\\B7"}}
 .think{color:#5a6070;margin-left:6px}
 /* 하단 상태줄 — 폼 바로 위에 붙는다. 대화가 길어져도 늘 보인다(`#log` 만 스크롤한다).
    모양은 `statusline::script_html` 이 문서 끝에 싣는다. */
 .older{color:#5a6070;margin-bottom:16px}
 .older .oturn{opacity:.7;margin-bottom:12px;border-left:2px solid #2a2e37;padding-left:12px}
 .older .more{color:#8b93a1;display:inline-block;margin-bottom:12px}
 /* `hidden` 속성은 위 display 에 진다 — 다 펼친 뒤 (0) 링크가 남았다(실측 2026-10-16). */
 .older .more[hidden]{display:none}
</style>
<div id="log">
"#,
    );
    // 로그는 페이지 앱(`client`)이 상태 JSON 으로 그린다.
    h.push_str("</div>");
    h.push_str(&crate::activity::row_html());
    // 세션이 기다리는 물음(권한 확인 · 질문) — 답하는 카드. 없으면 숨긴 자리만 둔다(`prompts`).
    h.push_str(r#"<div id="askbar"></div>"#);

    // **상태줄** — 대화창 하단, 입력 폼 바로 위.
    //
    // 여기 싣는 것은 전부 `Convo` 가 **이미 들고 있는 값**이다. 데몬에
    // 물어보면 매 렌더마다 왕복이 생기고, 이 surface 는 문서를 통째로
    // 다시 실어야 갱신되므로(`webview.set_url` 이 유일한 수단) 그 비용이
    // 화면 깜빡임으로 나타난다.
    h.push_str(r#"<div id="statusbar"></div>"#);
    h.push_str(&crate::send_queue::queue_html(&convo.queued));
    h.push_str(&crate::clear::note_html());
    if let Some(w) = convo.start_warning.as_deref() {
        // 위와 같은 축 — `String` 쓰기는 실패하지 않는다.
        h.push_str(&format!(
            r#"<div class="startwarn">{}</div>"#,
            escape(&crate::i18n::t1("sup.chat.start_warning", w))
        ));
    }
    h.push_str(&crate::commands::menu_html());
    // 하위 에이전트 패널 — 창 오른쪽에 붙고, 새 서브에이전트가 보이면 열린다(`subagents`).
    h.push_str(crate::subagents::STYLE);
    h.push_str(crate::sys_note::STYLE);
    h.push_str(r#"<div id="subpanelbar"></div>"#);

    // JS 를 쓰지 않는다 — 이 kind 의 webview 는 **기본이 sandbox(JS off)** 이고
    // 그 설정은 html·markdown kind 만 바꿀 수 있다(`webview_settings_plugin_id`).
    //
    //  **GET 제출은 페이지를 떠난다** — `action="#"` 이어도 그렇다.
    //
    // 종전 주석은 *"빈 fragment 로 두면 제자리에 머물면서 쿼리만
    // 바뀐다"* 고 적었는데 **틀렸다**(실측 2026-09-30). 브라우저는 그것을
    // `formSubmitted` 로 처리해 `about:blank?t=…` 로 **실제 이동**하고,
    // 그 빈 URL 이 곧 흰 화면이다.
    //
    // ⇒ **스크립트가 제출을 가로채 `location.hash` 로 보낸다**. fragment
    // 변경은 같은 문서 안이라 페이지를 안 떠난다 — markdown 이 링크를
    // `#tasty-nav:` 로 보내는 것과 같은 길이다(실측: type 이
    // `formSubmitted` 가 아니라 `other` 로 오고 문서가 살아 있다).
    //
    // ⚠️ **JS 가 없으면 폼이 그대로 제출된다**(깜빡이되 동작은 한다).
    // 스크립트가 없으면 아무것도 안 되는 화면은 만들지 않는다.
    h.push_str(&format!(
        r##"<form id="f" method="get" action="#">
 <span class="bar">&#x2503;</span><span class="caret">&gt;</span>
 <textarea name="t" id="t" rows="1" autofocus autocomplete="off" placeholder="{ph}">{draft}</textarea>
 <input type="hidden" name="{MARK}" value="{nonce}">
 <button type="submit" id="send" title="{send_hint}">{send}</button>{stop_button}{clear_button}
</form>
<script>
(function(){{
var f=document.getElementById('f'), t=document.getElementById('t');
if(!f||!t)return;
var log=document.getElementById('log');

/* 보낸 말을 **즉시** 대기 칸에 올린다(번호를 단 임시 항목).

   보낼지 쌓을지는 plugin 이 정한다 — 세션이 한가하면 그 항목을 빼고 대화 끝에
   진행 중 턴을 붙이고, 턴이 돌고 있으면 확정 항목으로 남긴다(`send_queue`).
   여기서 판정을 흉내 내지 않는 이유는 둘이 어긋나면 화면의 턴 자리와 plugin 의
   턴 자리가 갈리기 때문이다. plugin 루프가 밀려 판정이 늦어도, 친 말은 바로 보인다. */
function stage(v,n){{
  var q=document.getElementById('queue');
  if(!q)return;
  var d=document.createElement('div');
  d.className='q staged'; d.setAttribute('data-n',n);
  d.textContent=v;   /* textContent — 이스케이프는 브라우저가 */
  q.appendChild(d); q.hidden=false;
}}

/*  **nonce 를 여기서 올린다**(0.1.24).

   서버가 박아 준 값은 문서를 다시 실어야 바뀐다. 그런데 연달아 보내면
   그 사이 재적재가 없어 **같은 값으로 두 번** 간다 — 그리고
   `location.hash` 는 **완전히 같은 값이면 통지를 안 낸다**(실측: 3번
   설정에 2번만 왔다). 즉 같은 말을 두 번 보내면 둘째가 사라진다.

   서버 값을 **시작점**으로만 쓰고, 보낼 때마다 여기서 올린다. */
var n = {nonce};

/* **입력 히스토리** — ↑ 는 이전에 보낸 말, ↓ 는 다음 말(셸과 같다). 목록은 서버가 그릴 때
   이 탭의 보낸 말로 싣는다(`input_history`) — 문서를 다시 실으면 스크립트 상태가 지워지므로
   여기에만 두면 재적재마다 사라진다. 그 사이에 보낸 말은 여기서 덧붙인다.

   커서가 **첫 줄**일 때만 ↑ 를, **마지막 줄**일 때만 ↓ 를 가로챈다 — 여러 줄 글 안에서는
   화살표가 줄을 옮겨야 한다. 끝을 지나 내려오면 쓰던 글(`draft`)로 돌아간다. */
var hist = {hist}, hi = hist.length, draft = '';
function recall(v){{ t.value=v; autosize(); t.selectionStart=t.selectionEnd=v.length; keepView(); }}

/* **메모리 절약**(`view_state`) — 켜져 있으면 가려진 탭의 WebView 가 내려가 입력칸이 사라진다. 쓰던 글을
   300ms 묶어 plugin 에 보내 두면 다시 실은 문서가 그 글로 입력칸을 채운다. 켜고 끄기는 `view.save`
   메시지가 이 값을 바꾼다. 보낼 때 비운 칸은 plugin 이 보내기 표식을 보고 비운다. */
window.__asSaveView = {save};
var vn = 0, vt = null, kept = t.value;
function keepView(){{
  if(!window.__asSaveView)return;
  clearTimeout(vt);
  vt = setTimeout(function(){{
    if(t.value===kept)return;
    kept = t.value; vn = vn + 1;
    location.hash='{VIEW}='+vn+'&d='+encodeURIComponent(kept);
  }}, 300);
}}
t.addEventListener('input',keepView);
t.addEventListener('keydown',function(e){{
  if(e.key!=='ArrowUp'&&e.key!=='ArrowDown')return;
  if(e.shiftKey||e.altKey||e.metaKey||e.ctrlKey)return;
  if(e.isComposing||e.keyCode===229)return;   /* IME 후보 고르기의 화살표다 */
  if(e.key==='ArrowUp'){{
    if(t.value.lastIndexOf('\n',t.selectionStart-1)!==-1||hi===0)return;
    if(hi===hist.length)draft=t.value;
    hi=hi-1; e.preventDefault(); recall(hist[hi]);
  }}else{{
    if(t.value.indexOf('\n',t.selectionEnd)!==-1||hi>=hist.length)return;
    hi=hi+1; e.preventDefault(); recall(hi===hist.length?draft:hist[hi]);
  }}
}});

/* **쉘과 같은 편집 키** — 터미널 서피스는 Home/End(fn+←/→)를 줄 처음·끝으로, PageUp/PageDown
   (fn+↑/↓)을 스크롤로 쓴다. macOS 의 textarea 는 Home/End 로 커서를 옮기지 않고, 이 webview 에서는 그
   키의 기능 문자가 깨진 글자로 들어갔다(실측 2026-10-22). 같은 뜻으로 맞춘다 — Home/End 는 커서가 있는
   줄의 처음·끝(Shift 면 선택을 늘린다, ⌘·Ctrl 이면 글 전체의 처음·끝), PageUp/PageDown 은 대화를 한
   화면씩 넘긴다. 나머지 편집 키(⌥·⌘+화살표 · ⌥·⌘+⌫ · fn+⌫)는 textarea 가 이미 같은 뜻으로 한다. */
t.addEventListener('keydown',function(e){{
  if(e.isComposing||e.keyCode===229)return;
  var k=e.key;
  if(k==='PageUp'||k==='PageDown'){{
    var lg=document.getElementById('log');
    if(!lg)return;
    e.preventDefault();
    lg.scrollTop+=(k==='PageUp'?-1:1)*Math.max(40,lg.clientHeight-40);
    return;
  }}
  if((k!=='Home'&&k!=='End')||e.altKey)return;
  e.preventDefault();
  var v=t.value, back=t.selectionDirection==='backward';
  var head=back?t.selectionStart:t.selectionEnd, anchor=back?t.selectionEnd:t.selectionStart;
  var pos;
  if(e.metaKey||e.ctrlKey)pos=k==='Home'?0:v.length;
  else if(k==='Home')pos=v.lastIndexOf('\n',head-1)+1;
  else{{ var i=v.indexOf('\n',head); pos=i===-1?v.length:i; }}
  if(!e.shiftKey)t.setSelectionRange(pos,pos);
  else if(pos<anchor)t.setSelectionRange(pos,anchor,'backward');
  else t.setSelectionRange(anchor,pos,'forward');
}});

/* **Send / Loop** — Alt 를 누르는 동안 보내기 단추가 Loop 로 바뀐다. Loop 로 보낸 말은 체크리스트
   게이트를 켠 채 간다(답에 완료 표지가 나올 때까지 점검 문구를 이어 보낸다, `gate`). 그냥 보내면
   게이트가 꺼진다 — 상시 켜 두는 체크 옵션 대신 **보낼 때마다 고른다**.
   Alt 를 뗐는데 keyup 이 안 오는 경우(누른 채 다른 창으로 감)를 위해 blur 에서도 되돌린다. */
var sb0=document.getElementById('send'), loopNext=false;
var SEND_LABEL={send_js}, LOOP_LABEL={loop_js}, SEND_HINT={send_hint_js}, LOOP_HINT={loop_hint_js};
function loopMode(on){{
  if(!sb0)return;
  sb0.textContent=on?LOOP_LABEL:SEND_LABEL;
  sb0.title=on?LOOP_HINT:SEND_HINT;
  sb0.classList.toggle('loop',on);
}}
document.addEventListener('keydown',function(e){{ if(e.key==='Alt')loopMode(true); }});
document.addEventListener('keyup',function(e){{ if(e.key==='Alt')loopMode(false); }});
window.addEventListener('blur',function(){{ loopMode(false); }});
if(sb0)sb0.addEventListener('click',function(e){{ loopNext=e.altKey; }});

/* Enter = send · Alt+Enter = loop · Shift+Enter = newline (chat/TUI convention).
   A textarea inserts a newline on Enter by default, so submission has to
   be wired explicitly — otherwise the box only ever grows. */
t.addEventListener('keydown',function(e){{
  if(e.key!=='Enter'||e.shiftKey)return;
  if(e.isComposing||e.keyCode===229)return;   /* IME 조합 중은 확정 키다 */
  e.preventDefault();
  loopNext=e.altKey;
  if(typeof f.requestSubmit==='function')f.requestSubmit();
  else f.dispatchEvent(new Event('submit',{{cancelable:true}}));
}});
/* **중지** — 단추와 Esc 가 같은 일을 한다. 번호는 보내기(`n`)와 따로 센다: `n` 은
   대기 칸의 임시 항목과 짝을 맞추는 값이라 여기서 올리면 짝이 어긋난다. 같은 hash 는
   통지가 안 나가므로 누를 때마다 올린다.

   `도는 중` 은 **누르는 순간의 문서**로 판정한다 — 진행 중 턴(`.turn.pending`)이나 진행
   표시(`#act`, 이 탭에서 보내지 않은 턴)가 있으면 돈다. 그릴 때의 값으로 정하면 안 된다:
   턴은 문서를 다시 싣지 않고 스크립트로 붙으므로 그 값이 곧 낡는다(실측: 보낸 직후
   단추가 안 보였다). 단추의 보이기도 같은 두 신호를 CSS `:has()` 로 본다.

   Esc 는 턴이 도는 동안에만 먹는다 — 한가할 때 가로채면 IME·다른 용도의 Esc 를
   이유 없이 빼앗는다. IME 조합 중인 Esc 는 조합 취소라 건드리지 않는다. */
var sn = 0;
function running(){{
  var a=document.getElementById('act');
  return !!document.querySelector('.turn.pending') || !!(a && !a.hidden);
}}
/* 멈춘 뒤 입력칸으로 돌아간다 — 단추를 누르면 포커스가 단추로 옮겨, 이어 친 말이
   갈 곳 없이 사라졌다(실측 2026-10-16: 중지 뒤 두 말이 화면에 안 남았다). */
function stop(){{ sn = sn + 1; location.hash='{STOP}='+sn; t.focus(); }}
var sb=document.getElementById('stop');
if(sb)sb.addEventListener('click',function(e){{ e.preventDefault(); stop(); }});
document.addEventListener('keydown',function(e){{
  if(e.key!=='Escape'||!running())return;
  if(e.isComposing||e.keyCode===229)return;
  e.preventDefault();
  stop();
}});
/* grow with content, up to the CSS max-height */
function autosize(){{
  t.style.height='auto';
  t.style.height=t.scrollHeight+'px';
}}
t.addEventListener('input',autosize);
autosize();

f.addEventListener('submit',function(e){{
  var v=t.value, lp=loopNext;
  loopNext=false;
  if(!v||!v.trim())return e.preventDefault();
  e.preventDefault();
  //  **보낸 뒤 칸을 비운다.** 제출이 페이지를 안 떠나므로 브라우저가
  // 칸을 지워 주지 않는다 — 안 비우면 다음 입력이 앞의 말에 이어붙는다.
  t.value='';
  autosize();   /* 비웠으면 한 줄로 되돌린다 */
  /*  **입력칸을 막지 않는다**(0.1.23). 답을 기다리는 동안에도 다음 말을 칠 수
     있다 — 그 말은 plugin 이 쌓았다가 턴이 끝나면 함께 보낸다(`send_queue`). */
  if(hist[hist.length-1]!==v)hist.push(v);
  hi = hist.length; draft = '';
  clearTimeout(vt); kept = '';
  n = n + 1;
  stage(v, n);
  location.hash='{MARK}='+n+'&t='+encodeURIComponent(v)+(lp?'&{LOOP}':'');
}});

/* 이미 쌓인 대화가 있으면 **바닥에서 시작한다** — 매번 문서를 통째로
   다시 싣기 때문에 스크롤이 위로 돌아간다. */
if(log)log.scrollTop=log.scrollHeight;
}})();
</script>"##,
        MARK = FRAG_MARK,
        STOP = STOP_MARK,
        nonce = convo.nonce,
        draft = escape(&convo.view.draft),
        save = convo.view.save,
        VIEW = crate::view_state::VIEW_MARK,
        hist = input_history(convo),
        ph = crate::i18n::t("sup.chat.input_placeholder"),
        LOOP = crate::gate::LOOP_FIELD,
        send = crate::i18n::t("sup.chat.send_button"),
        send_hint = escape(&crate::i18n::t("sup.chat.send_hint")),
        send_js = js_str(&crate::i18n::t("sup.chat.send_button")),
        loop_js = js_str(&crate::i18n::t("sup.chat.loop_button")),
        send_hint_js = js_str(&crate::i18n::t("sup.chat.send_hint")),
        loop_hint_js = js_str(&crate::i18n::t("sup.chat.loop_hint")),
        stop_button = stop_button(),
        clear_button = crate::clear::button_html(),
    ));
    h.push_str(crate::messages::script_html());
    h.push_str(&crate::prompts::script_html());
    h.push_str(&crate::clear::script_html());
    h.push_str(&crate::md_table::script_html());
    let skills = convo
        .session_id
        .as_deref()
        .map(crate::skills::cached)
        .unwrap_or_default();
    h.push_str(&crate::commands::script_html(
        convo.agent_kind.as_deref(),
        &skills,
    ));
    h.push_str(crate::statusline::style_html());
    h.push_str(crate::turn_time::style_html());
    h.push_str(&crate::client::script_html(convo, busy));
    h
}

/// 입력 히스토리 — 이 탭에서 보낸 말을 오래된 순으로, 스크립트에 실을 JSON 배열로.
///
/// 이어진 같은 말은 하나로 접고(셸 히스토리와 같다), 최근 [`HISTORY_MAX`] 개만 싣는다. 에이전트가
/// 스스로 이어 간 턴은 보낸 말이 비어 있어 빠진다. 대기 칸에 쌓인 말도 보낸 말이다.
fn input_history(convo: &Convo) -> String {
    let mut out: Vec<&str> = Vec::new();
    let sent = convo
        .turns
        .iter()
        .map(|t| t.sent.as_str())
        .chain(convo.queued.iter().map(String::as_str))
        .filter(|v| !v.trim().is_empty());
    for v in sent {
        if out.last() != Some(&v) {
            out.push(v);
        }
    }
    let from = out.len().saturating_sub(HISTORY_MAX);
    // `<` 를 전부 `\u003c` 로 — 이 값은 `<script>` 안에 그대로 실린다. `</` 만 끊으면
    // `<!--<script` 같은 말이 HTML 의 script 이중 이스케이프 상태를 열어 문서를 깬다.
    // JSON 과 JS 둘 다 같은 글자로 읽는다.
    serde_json::Value::from(&out[from..])
        .to_string()
        .replace('<', r"\u003c")
}

/// 입력 히스토리에 싣는 말의 수 — 문서마다 실리므로 상한을 둔다.
const HISTORY_MAX: usize = 200;

/// 중지 단추 — 늘 문서에 두고 **턴이 도는 동안만 보인다**(CSS `:has()`). 그릴 때 넣고
/// 빼면 스크립트로 붙는 턴을 못 따라간다 — 턴 시작은 문서를 다시 싣지 않는다.
fn stop_button() -> String {
    format!(
        r#"<button type="button" id="stop" class="stop" title="{}">{}</button>"#,
        escape(&crate::i18n::t("sup.chat.stop_hint")),
        escape(&crate::i18n::t("sup.chat.stop_button")),
    )
}

/// 대화창 하단 상태줄 — **`Convo` 가 이미 아는 것만** 싣는다.
///
/// # 왜 조회하지 않나
///
/// 상태(`running`/`stopped`)를 데몬에 물으면 더 정확하지만, 이 surface 는
/// 갱신이 **문서 전체 재적재**라 렌더마다 왕복이 붙는다. 그 비용이 곧
/// 깜빡임이다(0.1.17 이 `push` 하나를 줄인 것과 같은 축).
///
/// 그래서 여기 값은 *"이 탭이 관측한 것"* 이지 데몬의 현재 상태가
/// 아니다 — 세션이 바깥에서 죽어도 이 줄은 모른다. 대시보드가 그 축을
/// 맡는다.
pub fn status_line(convo: &Convo, busy: bool) -> serde_json::Value {
    crate::statusline::render(convo, busy)
}

/// surface 별 문서 세대 — [`push`] 가 문서를 통째로 갈아끼울 때마다 오른다.
///
/// 문서를 다시 실으면 메시지로 고쳐 둔 것(진행 표시 · 바쁨 상태줄)이 처음 모양으로
/// 돌아간다. 고친 쪽(`activity`)은 그 사실을 이 값으로 안다 — 같은 세대면 이미 그린 것을
/// 다시 보내지 않는다. 실을 자리가 열다섯 곳이라 그 자리마다 알리는 대신 여기 하나에 둔다.
static DOC_GENERATION: std::sync::Mutex<Option<std::collections::HashMap<u32, u64>>> =
    std::sync::Mutex::new(None);

/// 이 surface 문서의 세대 — 한 번도 안 실었으면 0.
///
/// 잠금이 poison 돼도(다른 스레드가 쥔 채 죽었다) 값을 되찾아 쓴다 — 표는 정수 몇 개라 반쯤 쓴
/// 상태가 없고, 세대를 잃으면 재적재를 못 알아채 표시가 처음 모양으로 남는다.
pub fn doc_generation(surface_id: u32) -> u64 {
    let g = DOC_GENERATION
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    g.as_ref()
        .and_then(|m| m.get(&surface_id))
        .copied()
        .unwrap_or(0)
}

fn bump_doc_generation(surface_id: u32) {
    let mut g = DOC_GENERATION
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    *g.get_or_insert_with(Default::default)
        .entry(surface_id)
        .or_insert(0) += 1;
}

/// 이 surface 의 지금 대화를 webview 에 싣는다.
pub fn push<H: HostCall>(host: &H, surface_id: u32, convo: &Convo, busy: bool) {
    bump_doc_generation(surface_id);
    if let Some(session) = convo.session_id.as_deref() {
        crate::skills::on_document(
            &crate::supervisor::LocalSupervisor::new(),
            surface_id,
            session,
            convo.agent_kind.as_deref(),
        );
    }
    // 우클릭 처리기는 모든 화면(시작 · 대화)에 붙인다. 문서 끝에 둬 첫 `<script>` 를 재는 시험과 겹치지 않는다.
    let doc = render(convo, busy) + &crate::context_menu::script();
    if let Err(e) = host.call(
        "webview.set_url",
        serde_json::json!({ "surface_id": surface_id, "url": doc }),
    ) {
        tracing::warn!("agent_session surface {surface_id}: webview.set_url 실패: {e}");
    }
}

///  **문서를 다시 싣지 않고 대화만 고친다**(0.1.24).
///
/// # 왜 `push` 로 안 되나
///
/// `push` 는 `webview.set_url` 로 문서를 통째로 갈아끼운다. 답이 올 때마다
/// 부르면 (1) 흰 바탕이 스치고 (2) **사용자가 입력 중이던 텍스트가 사라지고**
/// (3) 스크롤이 위로 튄다. 실사용에서 셋 다 보고됐다(2026-09-30).
///
/// 실측(Swift 프로브): `about:blank` 문서에도 스크립트가 닿고, DOM 을 고쳐도
/// **입력칸 값이 살아남는다**.
///
/// ⚠️ **`push` 를 없애지 않는다.** 첫 적재와 구조가 통째로 바뀌는 전환
/// (시작 폼 → 대화창)은 여전히 문서를 새로 실어야 한다. 이 함수는 **이미
/// 대화창이 떠 있을 때의 증분**만 맡는다.
pub fn patch<H: HostCall>(host: &H, surface_id: u32, msg: &serde_json::Value) {
    if let Err(e) = host.call(
        "webview.post_message",
        serde_json::json!({ "surface_id": surface_id, "data": msg }),
    ) {
        // 실패를 삼키지 않는다 — 화면이 안 바뀌는 이유가 로그에만 남아도 갈린다.
        tracing::warn!("agent_session surface {surface_id}: webview.post_message 실패: {e}");
    }
}

/// 그 턴의 답이 도착했을 때 화면에 반영할 **스크립트**를 만든다.
///
/// 대기 표시를 지우고 답을 그 자리에 넣는다 — `finish_turn` 이 모델에 한 것을
/// DOM 에도 그대로 한다.
///
///  **자리를 index 로 찾는다.** 마지막 턴을 고치면 여러 개를 연속으로
/// 보냈을 때 **엉뚱한 질문에 답이 붙는다**.
pub fn finish_msg(at: usize, got: &Result<String, String>) -> serde_json::Value {
    let (cls, body) = match got {
        Ok(t) => ("got", t.as_str()),
        Err(e) => ("err", e.as_str()),
    };
    settle_turn_msg(at, cls, body)
}

/// 사용자가 멈춘 턴을 그 자리에 닫는다 — 실패 색이 아니라 흐린 "중지했다".
pub fn stopped_msg(at: usize) -> serde_json::Value {
    settle_turn_msg(at, "got stopped", &crate::i18n::t("sup.chat.stopped"))
}

/// 턴 하나를 닫는 스크립트 — 답 · 실패 · 중지가 같은 자리 찾기를 쓴다.
fn settle_turn_msg(at: usize, cls: &str, body: &str) -> serde_json::Value {
    serde_json::json!({ "type": "turn.settle", "at": at, "cls": cls, "text": body })
}

/// 턴을 **연다** — 보낸 말을 대화에 붙이고 답을 기다리는 표시를 남긴다.
///
/// # 왜 보내기와 갈랐나(0.1.23)
///
/// `send_input` 은 **모델이 답을 다 낼 때까지 안 돌아온다**
/// (`client.rs` 의 `TURN_TIMEOUT` 주석). 그것을 plugin 루프에서 부르면
/// 그 동안 **아무 요청도 못 받는다** — 두 번째 메시지가 유실되고,
/// 60초를 넘으면 호스트가 plugin 을 죽인다(실측 기록).
///
/// ⇒ 전송은 워커가 맡고, 이 함수는 **화면에 보일 것만** 만든다.
/// 돌려주는 값은 그 턴의 자리(index)다 — 답이 오면 [`finish_turn`] 이
/// 그 자리를 채운다.
///
/// ⚠️ **자리를 index 로 들고 다닌다.** 답이 도착 순서대로 오지 않을 수
/// 있고(여러 개를 연속으로 보내면), 그때 마지막 턴을 채우면 **엉뚱한
/// 질문에 답이 붙는다**.
pub fn begin_turn(convo: &mut Convo, text: &str) -> usize {
    // nonce 를 먼저 올린다 — 실패해도 다음 입력이 막히면 안 된다.
    convo.nonce = convo.nonce.wrapping_add(1);
    convo.own_turns.opened();
    // 사람이(또는 `tell` 이) 보낸 말이면 새 쉼이 시작된다 — 유휴 현행화를 다시 열어 둔다. 현행화 턴
    // 자신은 진행 중(`running`)이라 풀지 않는다.
    if !convo.sync.running() {
        convo.sync.idle_spent = false;
        convo.sync.touch(std::time::Instant::now());
    }
    // 새 말이 나간다 — 429 재전송 예약은 버린다(사람이 직접 다시 보냈을 수 있다). 재전송 자신은
    // 예약을 꺼낸 뒤 여기 오므로 상관없다.
    convo.retry.pending = None;
    // 이 턴을 연 슬래시 명령 — 캐시 재작성의 원인 짐작에 쓴다(`cache_watch`).
    convo.cache.command = crate::cache_watch::command_of(text);
    convo.turns.push(Turn {
        sent: text.to_string(),
        got: String::new(),
        error: None,
        pending: true,
        at: Some(crate::budget::now()),
    });
    convo.turns.len() - 1
}

/// 그 턴의 답이 왔다 — 자리를 채운다.
///
/// ⚠️ **자리가 없으면 조용히 버린다.** 탭이 닫혔거나 대화가 새로
/// 그려졌을 수 있다 — 그때 패닉하면 워커가 죽어 다음 답도 못 받는다.
pub fn finish_turn(convo: &mut Convo, at: usize, got: Result<String, String>) {
    convo.own_turns.closed(std::time::Instant::now());
    let stop = std::mem::take(&mut convo.stop_requested);
    let Some(t) = convo.turns.get_mut(at) else {
        return;
    };
    t.pending = false;
    let stopped = match got {
        Ok(text) => {
            t.got = text;
            false
        }
        // 중지를 보낸 뒤의 실패는 실패가 아니다 — 데몬은 끊긴 턴을 실패로 닫는다.
        Err(_) if stop => true,
        Err(e) => {
            t.error = Some(e);
            false
        }
    };
    if stopped && !convo.stopped.contains(&at) {
        convo.stopped.push(at);
    }
    convo.overdue.retain(|&i| i != at);
}

/// `send_input` 이 상한을 넘겼다 — 그 턴을 **열어 둔 채** 답을 구독에 맡긴다.
///
/// 이미 닫힌 자리(다른 길로 답이 온 턴)는 표시하지 않는다.
pub fn mark_overdue(convo: &mut Convo, at: usize) -> bool {
    if !convo.turns.get(at).is_some_and(|t| t.pending) || convo.overdue.contains(&at) {
        return false;
    }
    convo.overdue.push(at);
    true
}

/// 이 탭이 답을 기다리는 턴이 있나 — **overdue 턴은 빼고** 본다.
///
/// overdue 턴은 그 턴의 `started` 때 이미 이 탭의 것으로 열렸다. 그 뒤에 시작하는 턴(task-notification 등)을
/// 이 탭의 것으로 치면 그 끝이 overdue 자리를 엉뚱한 답으로 닫는다(B37, surface 93 실측).
pub fn waits_for_own_turn(convo: &Convo) -> bool {
    convo
        .turns
        .iter()
        .enumerate()
        .any(|(i, t)| t.pending && !convo.overdue.contains(&i))
}

/// 구독이 기다리던 턴의 끝을 봤다 — **가장 오래 기다린** 자리를 그 답으로 닫는다.
///
/// 돌려주는 값은 닫은 자리다. 기다리는 자리가 없으면 `None`.
pub fn settle_overdue(convo: &mut Convo, got: Result<String, String>) -> Option<usize> {
    let at = *convo.overdue.first()?;
    finish_turn(convo, at, got);
    Some(at)
}

/// 상한을 넘긴 턴의 대기 문구를 바꾸는 스크립트 — 점 셋은 그대로 돈다.
pub fn overdue_msg(at: usize) -> serde_json::Value {
    serde_json::json!({
        "type": "turn.overdue",
        "at": at,
        "text": crate::i18n::t("sup.chat.overdue") + "…",
    })
}

/// 데몬 응답에서 답 텍스트를 꺼낸다 — 워커와 동기 경로가 **같은 곳**을 본다.
pub fn answer_of(v: &serde_json::Value) -> String {
    v.pointer("/output/text")
        .and_then(|t| t.as_str())
        .unwrap_or_default()
        .to_string()
}

/// 입력 하나를 에이전트에게 보내고 대화에 붙인다(**동기**).
///
/// 회수된 세션이면 그쪽이 자동 재개하므로 여기서 `resume` 을 먼저 부르지
/// 않는다 — 같은 검사를 두 곳에 두면 한쪽이 죽은 조건이 된다.
///
/// ⚠️ **화면 경로는 이것을 안 쓴다**(0.1.23 부터 워커가 맡는다) — 그래서
/// `cfg(test)` 다. 제품에 두면 `-D dead-code` 가 잡고, 그 린트를 끄면
/// 진짜 죽은 코드가 묻힌다.
///
/// 남기는 이유: `begin_turn` → 왕복 → `finish_turn` 이 **한 줄로** 맞물리는지
/// 보는 자리가 있어야 한다. 워커 경로는 스레드라 시험이 그 순서를 못 본다.
#[cfg(test)]
pub fn send<S: Supervisor>(sup: &S, convo: &mut Convo, text: &str) {
    let Some(session) = convo.session_id.clone() else {
        convo.turns.push(Turn {
            sent: text.to_string(),
            got: String::new(),
            error: Some(crate::i18n::t("sup.err.tab_has_no_session")),
            pending: false,
            at: None,
        });
        return;
    };
    let at = begin_turn(convo, text);
    let got = sup
        .send_input(&session, text)
        .map(|v| answer_of(&v))
        .map_err(|e| e.to_string());
    finish_turn(convo, at, got);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::supervisor::fake::FakeSupervisor;

    /// 스피너 키프레임 블록 — 프레임은 여기에만 있다(선언이 여러 줄로 접힌다).
    fn spin_keyframes(h: &str) -> String {
        let at = h
            .find("@keyframes spinframes")
            .expect("스피너 키프레임이 없다 — 진행 표시가 안 움직인다");
        let rest = &h[at..];
        let end = rest.find("}}").expect("키프레임 블록이 안 닫혔다") + 2;
        rest[..end].to_string()
    }

    /// **폼 제출 뒤에도 일괄 삭제가 읽힌다**(실사용 결함 · 2026-10-01).
    ///
    /// 세션 목록은 시작 폼이라 제출하면 주소에 `?a=…&agent-start=1` 이
    /// 남는다. `query_of` 는 **쿼리를 먼저 읽고 fragment 를 버리므로**
    /// (시작 단추를 살리려는 의도된 규칙), `location.hash` 만 바꾸면
    /// 삭제 표식이 **영영 안 보인다** — 눌러도 아무 일이 없었다.
    ///
    /// 보내는 쪽이 `?` 를 지운 뒤 fragment 를 싣는다. 아래는 그 결과로
    /// 호스트가 실제로 받는 URL 이다(WKWebView 실측 — `#` 는 `%23` 로 온다).
    #[test]
    fn a_bulk_delete_survives_a_leftover_query() {
        // 고치기 전: `?` 가 남아 삭제가 안 보였다.
        let before = "about:blank?a=cc&agent-start=1%23s=aaa&s=bbb&agent-del=1&ok=1";
        assert!(
            parse_delete_many(before).is_none(),
            "이 모양이 읽히면 이 시험의 전제가 바뀐 것이다 — 보내는 쪽을 되돌려도 된다"
        );
        // 고친 뒤: `?` 를 지우고 보내므로 읽힌다.
        let after = "about:blank%23s=aaa&s=bbb&agent-del=1&ok=1";
        let (ids, confirmed) = parse_delete_many(after).expect("일괄 삭제가 안 읽힌다");
        assert_eq!(ids, vec!["aaa", "bbb"]);
        assert!(confirmed);
    }

    /// **입력칸이 여러 줄을 담는다** — `input` 은 줄바꿈을 못 담는다.
    ///
    /// Enter=전송 / Shift+Enter=줄바꿈. textarea 는 **기본이 줄바꿈**이라
    /// 전송을 명시로 걸지 않으면 칸만 늘어나고 아무것도 안 보내진다.
    #[test]
    fn the_composer_accepts_multiple_lines() {
        let c = Convo {
            session_id: Some("s1".into()),
            ..Default::default()
        };
        let h = render(&c, false);
        assert!(
            h.contains(r##"<textarea name="t" id="t""##),
            "입력칸이 textarea 가 아니다 — 줄바꿈을 못 담는다"
        );
        // Enter 로 보내는 배선 — 없으면 칸만 늘어난다.
        let script = h.split("<script").nth(1).expect("스크립트가 없다");
        assert!(
            script.contains("e.key!=='Enter'||e.shiftKey"),
            "Enter 전송·Shift+Enter 줄바꿈 배선이 없다"
        );
        // IME 조합 중 Enter 는 **확정**이다 — 가로채면 한글 입력이 깨진다.
        assert!(
            script.contains("isComposing"),
            "IME 조합 중 Enter 를 안 비킨다 — 한글 입력이 깨진다"
        );
        // 높이가 안 늘면 두 번째 줄이 안 보인다.
        assert!(script.contains("function autosize()"), "자동 높이가 없다");
    }

    /// **세션 id 가 통째로 보인다** — 오류 문면과 맞춰 보려면 전체가 필요하다.
    ///
    /// 실측(2026-10-02): *"No conversation found with session ID:
    /// e827f3ec-cd50-4700-a827-147bb044d223"* 처럼 오류는 **전체 id** 로
    /// 온다. 화면이 앞 8자만 보이면 사용자가 CLI 를 따로 띄워 맞춰야 한다.
    #[test]
    fn the_status_line_carries_the_whole_session_id() {
        let full = "e827f3ec-cd50-4700-a827-147bb044d223";
        let c = Convo {
            session_id: Some(full.into()),
            ..Default::default()
        };
        let line = crate::statusline::render_html(&c, false);
        assert!(line.contains(full), "세션 id 가 잘렸다: {line}");
    }

    /// 에이전트 쪽 세션 id 는 supervisor id 와 **다를 때만** 따로 싣는다 — 이어받은 세션은
    /// 사용자가 넣은 값이 이것이라, 안 보이면 이어받았는지 새로 띄웠는지 못 가른다.
    #[test]
    fn the_status_line_shows_the_agent_session_id_when_it_differs() {
        let mut c = Convo {
            session_id: Some("f2e706b0-eaec".into()),
            agent_session_id: Some("6d1d8650-fea4".into()),
            ..Default::default()
        };
        let line = crate::statusline::render_html(&c, false);
        assert!(
            line.contains("6d1d8650-fea4"),
            "에이전트 세션 id 가 빠졌다: {line}"
        );
        assert!(
            line.contains("f2e706b0-eaec"),
            "이 탭의 세션 id 가 빠졌다: {line}"
        );
        c.agent_session_id = c.session_id.clone();
        let line = crate::statusline::render_html(&c, false);
        assert_eq!(
            line.matches("f2e706b0-eaec").count(),
            1,
            "같은 id 를 두 번 실었다: {line}"
        );
    }

    /// **TUI 요소가 화면에 실린다** — 입력창 세로줄·캐럿·응답 마커.
    ///
    /// 벤치마킹(2026-10-02 · 5개 저장소 렌더 코드 실측)으로 고른 규격이다:
    /// 좌측 세로줄 `┃`(opencode·crush 등 다수파) · `> ` 캐럿(5개 중 4개) ·
    /// `⏺` 응답 마커(기준점을 Claude Code 로 잡음).
    ///
    /// ⚠️ CSS 만 고치고 마크업이 빠지면 **조용히 사라진다** — 둘 다 본다.
    #[test]
    fn the_chat_is_drawn_like_a_terminal() {
        let c = Convo {
            session_id: Some("s1".into()),
            turns: vec![Turn {
                sent: "hi".into(),
                got: "hello".into(),
                error: None,
                pending: false,
                at: None,
            }],
            ..Default::default()
        };
        let h = render(&c, false);
        // 입력창 — 세로줄과 캐럿이 **마크업에** 있어야 한다.
        assert!(h.contains(r##"class="bar""##), "입력창 세로줄이 없다");
        assert!(h.contains("&#x2503;"), "세로줄 글리프(┃)가 없다");
        assert!(h.contains(r##"class="caret""##), "입력 캐럿이 없다");
        // 응답 마커 — CSS content 로 건다(본문 텍스트를 오염시키지 않는다).
        //
        // **그 한 줄을 짚는다.** `.got::before` 와 `\23FA` 는 `.empty`·
        // `.pending .got` 에도 있어, 문서 전체에서 찾으면 **이 규칙을
        // 지워도 통과한다**(변이로 밟았다 — 이 저장소가 여러 번 겪은 형태).
        let got_rule = h
            .lines()
            .find(|l| l.trim_start().starts_with(".got::before"))
            .expect("응답 마커 규칙이 없다 — 답에 ⏺ 가 안 붙는다");
        assert!(
            got_rule.contains(r##"\23FA"##),
            "응답 마커가 ⏺ 가 아니다: {got_rule}"
        );
        // 스피너도 같은 축 — 애니메이션 줄을 직접 본다.
        //
        // ⚠️ **종전엔 찾아 놓고 `let _` 로 버렸다** — 줄이 있는지만 보고
        // **무엇인지는 안 봤다**. 이름만 바꿔도 통과하는 자리였다.
        let kf = spin_keyframes(&h);
        assert_eq!(
            kf.matches("content:").count(),
            4,
            "스피너가 4프레임이 아니다(Claude Code 실물): {kf}"
        );
        // 턴 블록의 좌측 경계 — 다수파 방식.
        assert!(h.contains("border-left"), "턴 좌측 경계가 없다");
    }

    /// **스크립트 안에서 같은 이름을 두 번 선언하지 않는다.**
    ///
    /// 실사용 결함(2026-10-02 · 0.1.38): 전체선택을 넣으며 `var sel={}`
    /// 를 추가했는데, 위쪽에 **`var sel=$('a')`(agent 선택 요소)** 가
    /// 이미 있었다. 같은 IIFE 라 덮어썼고 `var` 는 함수 스코프라 선언이
    /// 끌어올려져, 제출 시점에 `sel.value` 가 `undefined` 였다:
    ///
    /// ```text
    /// session.spawn failed: undefined (unknown_agent)
    /// ```
    ///
    /// ⚠️ 빌드도 테스트도 안 잡는다 — **JS 는 컴파일되지 않는다**.
    #[test]
    fn the_script_declares_each_name_once() {
        let a = Attachable {
            id: "aaaaaaaa-1111".into(),
            agent: "cc".into(),
            state: "stopped".into(),
            reclaimed: false,
            cwd: Some("/w".into()),
            taken_by: None,
            agent_session_id: None,
            agent_session_name: None,
            remaining: Default::default(),
        };
        let h = render_start(&[], std::slice::from_ref(&a), &[], "", None);
        let script = h.split("<script").nth(1).expect("스크립트가 없다");
        // **IIFE 최상위 선언만 센다.** 함수 안의 `var t`·`var k` 는
        // 각자 스코프라 겹쳐도 무해하다 — 전부 세면 오탐이 10건 넘는다.
        // 최상위는 **들여쓰기가 없는** 줄로 가른다(이 스크립트의 관행).
        let mut names: Vec<&str> = Vec::new();
        for line in script.lines() {
            // 들여쓴 줄 = 블록 안 → 건너뛴다.
            if line.starts_with(' ') || line.starts_with('\t') {
                continue;
            }
            let t = line;
            let Some(rest) = t.strip_prefix("var ") else {
                continue;
            };
            // `var a=1, b=2;` 를 쉼표로 가른다.
            for part in rest.split(',') {
                let n = part.trim().split(['=', ';', ' ']).next().unwrap_or("");
                if !n.is_empty() {
                    names.push(n);
                }
            }
        }
        let mut seen = std::collections::BTreeMap::<&str, usize>::new();
        for n in &names {
            *seen.entry(n).or_default() += 1;
        }
        let dup: Vec<_> = seen.iter().filter(|(_, c)| **c > 1).collect();
        assert!(
            dup.is_empty(),
            "같은 이름을 두 번 선언했다 — 뒤의 것이 앞을 덮는다: {dup:?}"
        );
        // 분모 — 하나도 못 찾았으면 이 시험이 공허하다.
        assert!(
            names.len() >= 4,
            "최상위 변수 선언을 {}개만 봤다",
            names.len()
        );
    }

    /// **목록도 세션 id 를 통째로 보여 준다** — 상태줄과 같은 축.
    ///
    /// 오류 문면이 전체 id 로 오므로 앞 8자만 보이면 대조하려고 CLI 를
    /// 따로 띄워야 한다(사용자 요청 2026-10-02).
    #[test]
    fn the_list_shows_the_whole_session_id() {
        let full = "e827f3ec-cd50-4700-a827-147bb044d223";
        let a = Attachable {
            id: full.into(),
            agent: "cc".into(),
            state: "stopped".into(),
            reclaimed: false,
            cwd: None,
            taken_by: None,
            agent_session_id: None,
            agent_session_name: None,
            remaining: Default::default(),
        };
        let h = render_start(&[], std::slice::from_ref(&a), &[], "", None);
        // 표의 id 칸에 통째로 있어야 한다(링크 href 말고 **본문**에).
        assert!(h.contains(&format!(">{full}<")), "목록의 세션 id 가 잘렸다");
    }

    /// **누를 수 있는 것은 단추로 보인다.**
    ///
    /// 종전에는 `<a>` 를 색만 바꿔 썼더니 글자처럼 보여 누를 수 있는
    /// 줄 몰랐다(사용자 보고 2026-10-02). 테두리·배경·여백이 다 있어야
    /// 단추로 읽힌다 — 색만 바꾸면 여전히 링크다.
    #[test]
    fn the_actions_look_like_buttons() {
        let a = Attachable {
            id: "aaaaaaaa-1111".into(),
            agent: "cc".into(),
            state: "stopped".into(),
            reclaimed: false,
            cwd: None,
            taken_by: None,
            agent_session_id: None,
            agent_session_name: None,
            remaining: Default::default(),
        };
        let h = render_start(&[], std::slice::from_ref(&a), &[], "", None);
        let css = h.split("<style").nth(1).expect("CSS 가 없다");
        // ⚠️ 규칙이 **여러 줄**이라 첫 줄만 보면 안 된다 — 닫는 `}` 까지
        // 본다(변이로 밟았다: `border:` 가 둘째 줄에 있어 빨개졌다).
        // **`td .btn{` 을 먼저 잡으면 안 된다** — 그쪽은 색만 바꾸는
        // 보정 규칙이라 테두리가 없다(변이로 밟았다). 공백 뒤가 아니라
        // **줄이 그것으로 시작하는** 자리를 찾는다.
        let start = css
            .find("\n .btn{")
            .map(|i| i + 1)
            .expect("단추 규칙이 없다");
        let end = start + css[start..].find('}').expect("단추 규칙이 안 닫혔다");
        let btn = &css[start..end];
        for prop in ["border:", "background:", "padding:"] {
            assert!(
                btn.contains(prop),
                "단추에 `{prop}` 가 없다 — 글자처럼 보인다: {btn}"
            );
        }
        // 조작들이 **실제로 그 클래스를 쓴다** — 규칙만 있고 안 붙이면
        // 아무것도 안 바뀐다.
        for (what, needle) in [
            ("새로고침", r##"class="btn refresh""##),
            ("붙기", r##"class="btn" href="#s="##),
        ] {
            assert!(h.contains(needle), "{what}이 단추가 아니다");
        }
    }

    /// 입력칸 위에서는 **텍스트 커서**가 나온다 — 어디를 눌러야 쓸 수
    /// 있는지가 모양으로 드러난다.
    #[test]
    fn input_areas_show_a_text_cursor() {
        let c = Convo {
            session_id: Some("s1".into()),
            ..Default::default()
        };
        let h = render(&c, false);
        let css = h.split("<style").nth(1).expect("CSS 가 없다");
        // **그 규칙을 짚는다.** `cursor:text` 는 시작 폼 CSS 에도 있어,
        // 문서 전체에서 찾으면 대화창 쪽을 지워도 통과한다(변이로 밟았다).
        // ⚠️ 규칙이 **여러 줄**이라 `.lines()` 로는 못 본다(`.btn` 과 같은
        // 축 — 그때도 첫 줄만 보다 빨개졌다). 닫는 `}` 까지 읽는다.
        let start = css
            .find("\n textarea{")
            .map(|i| i + 1)
            .expect("입력칸 규칙이 없다");
        let end = start + css[start..].find('}').expect("입력칸 규칙이 안 닫혔다");
        let rule = &css[start..end];
        assert!(
            rule.contains("cursor:text"),
            "입력칸에 텍스트 커서가 없다: {rule}"
        );
    }

    /// **물린 세션은 보이되 붙기 링크가 없다.**
    ///
    /// 빼 버리면 *"다른 탭에 있다"* 와 *"없다"* 가 같은 화면이 된다
    /// (사용자 보고 2026-10-02). 보여주되 못 고르게 한다.
    #[test]
    fn a_session_in_another_tab_shows_where_it_is_instead_of_a_link() {
        let taken = Attachable {
            id: "taken-1".into(),
            agent: "cc".into(),
            state: "running".into(),
            reclaimed: false,
            cwd: None,
            taken_by: Some(7),
            agent_session_id: None,
            agent_session_name: None,
            remaining: Default::default(),
        };
        let free = Attachable {
            id: "free-2".into(),
            taken_by: None,
            agent_session_id: None,
            agent_session_name: None,
            remaining: Default::default(),
            ..taken.clone()
        };
        let h = render_start(&[], &[taken, free], &[], "", None);

        // 물린 것: 어디 있는지 적고 붙기 링크는 없다.
        assert!(h.contains(r##"class="inuse""##), "어느 탭인지 안 적는다");
        assert!(
            !h.contains(r##"href="#s=taken-1"##),
            "물린 세션에 붙기 링크가 있다 — 누르면 앞 탭의 짝이 끊긴다"
        );
        // **양성 대조** — 빈 것은 여전히 고를 수 있어야 한다.
        // 없으면 *"링크를 아예 안 낸다"* 도 통과한다.
        assert!(
            h.contains(r##"href="#s=free-2"##),
            "빈 세션까지 못 고르게 됐다"
        );
        // 둘 다 목록에는 있다.
        assert!(
            h.contains("taken-1") && h.contains("free-2"),
            "세션이 빠졌다"
        );
    }

    /// 새로고침 단추가 **화면에 실린다** — 파서만 있고 단추가 없으면
    /// 사용자는 부를 길이 없다.
    #[test]
    fn the_refresh_button_is_on_the_list() {
        let a = Attachable {
            id: "aaaaaaaa-1111".into(),
            agent: "cc".into(),
            state: "stopped".into(),
            reclaimed: false,
            cwd: Some("/w".into()),
            taken_by: None,
            agent_session_id: None,
            agent_session_name: None,
            remaining: Default::default(),
        };
        let h = render_start(&[], std::slice::from_ref(&a), &[], "", None);
        assert!(h.contains(r##"id="refresh""##), "새로고침 단추가 없다");
        // 그 단추가 **그 표식으로** 보내야 한다.
        assert!(
            h.contains(&format!("#{REFRESH_MARK}=1")),
            "새로고침 단추가 다른 곳으로 보낸다"
        );
    }

    /// **새로고침은 다른 표식을 쓴다** — 읽기가 파괴로 새면 안 된다.
    ///
    /// 표식이 겹치면 목록을 다시 받으려다 **세션이 지워진다**.
    #[test]
    fn refresh_never_shares_a_mark_with_a_destructive_action() {
        assert_ne!(REFRESH_MARK, DELETE_MARK, "새로고침과 삭제가 같은 표식이다");

        // 새로고침 URL 이 파괴 갈래로 읽히면 안 된다.
        let rf = format!("about:blank?{REFRESH_MARK}=1");
        assert!(parse_delete_many(&rf).is_none(), "새로고침을 삭제로 읽었다");

        // 반대도 — 파괴 URL 을 새로고침으로 읽으면 그 조작이 **조용히 사라진다**.
        let del = format!("about:blank?s=aaa&{DELETE_MARK}=1&ok=1");
        assert!(!parse_refresh(&del), "삭제를 새로고침으로 읽었다");

        // 양성 대조 — 없으면 *"항상 false"* 도 통과한다.
        assert!(parse_refresh(&rf), "새로고침을 못 읽는다");
    }

    /// **여러 세션을 한 번에 지운다** — `s=` 가 여러 개 온다.
    #[test]
    fn several_sessions_delete_in_one_go() {
        let url = format!("about:blank?s=aaa&s=bbb&s=ccc&{DELETE_MARK}=1&ok=1");
        let (ids, confirmed) = parse_delete_many(&url).expect("골랐어야 한다");
        assert_eq!(ids, vec!["aaa", "bbb", "ccc"], "세 건을 다 안 모았다");
        assert!(confirmed, "ok=1 인데 확인이 아니라고 했다");
    }

    /// `ok=1` 이 없으면 **묻는 단계** — 다중도 단건과 같은 규칙이다.
    #[test]
    fn a_multi_delete_without_ok_is_still_the_asking_step() {
        let url = format!("about:blank?s=aaa&s=bbb&{DELETE_MARK}=1");
        let (ids, confirmed) = parse_delete_many(&url).expect("골랐어야 한다");
        assert_eq!(ids.len(), 2);
        assert!(
            !confirmed,
            "확인 없이 지우려 한다 — 되돌릴 수 없는 조작이다"
        );
    }

    /// 빈 값 하나가 **나머지를 버리게 하면 안 된다**.
    ///
    /// 사용자는 무엇이 지워졌는지 모르게 된다.
    #[test]
    fn one_blank_id_does_not_throw_away_the_rest() {
        let url = format!("about:blank?s=aaa&s=&s=bbb&{DELETE_MARK}=1&ok=1");
        let (ids, _) = parse_delete_many(&url).expect("골랐어야 한다");
        assert_eq!(ids, vec!["aaa", "bbb"], "빈 값 때문에 나머지를 잃었다");
    }

    /// 같은 id 가 두 번 오면 **한 번만** — 두 번째는 `not_found` 라
    /// 성공한 삭제가 실패로 보고된다.
    #[test]
    fn a_repeated_id_is_deleted_once() {
        let url = format!("about:blank?s=aaa&s=aaa&{DELETE_MARK}=1&ok=1");
        let (ids, _) = parse_delete_many(&url).expect("골랐어야 한다");
        assert_eq!(ids, vec!["aaa"], "중복을 안 접었다");
    }

    /// 전부 비면 **고르지 않는다** — 빈 삭제는 조작이 아니다.
    #[test]
    fn all_blank_selects_nothing() {
        let url = format!("about:blank?s=&s=%20&{DELETE_MARK}=1&ok=1");
        assert!(
            parse_delete_many(&url).is_none(),
            "빈 것만 왔는데 지우려 한다"
        );
    }

    /// 표식이 없으면 **이 surface 의 것이 아니다**(단건과 같은 축).
    #[test]
    fn a_multi_delete_needs_the_delete_mark() {
        assert!(parse_delete_many("about:blank?s=aaa&s=bbb&ok=1").is_none());
    }

    /// 단건도 **같은 경로로** 돈다 — 갈래를 둘로 두지 않는다.
    #[test]
    fn a_single_delete_goes_through_the_same_path() {
        let url = format!("about:blank?s=aaa&{DELETE_MARK}=1&ok=1");
        let (ids, confirmed) = parse_delete_many(&url).expect("골랐어야 한다");
        assert_eq!(ids, vec!["aaa"]);
        assert!(confirmed);
    }

    /// 폼이 보낸 fragment 에서 **원문 그대로** 꺼낸다.
    #[test]
    fn the_form_payload_comes_back_as_typed() {
        let url = "about:blank?t=%EC%95%88%EB%85%95%20%ED%95%98%EC%84%B8%EC%9A%94&agent-send=7";
        assert_eq!(parse_input(url).as_deref(), Some("안녕 하세요"));
    }

    /// 이 surface 가 낸 것이 **아니면 무시한다**.
    ///
    /// 다른 링크 클릭까지 입력으로 읽으면 사용자가 **안 보낸 말**이 에이전트에게 간다.
    #[test]
    fn a_navigation_we_did_not_emit_is_ignored() {
        assert_eq!(parse_input("https://example.com/page#section"), None);
        // `?t=` 가 있어도 `n=` 이 없으면 우리 폼이 아니다.
        // 표식이 없으면 남의 `?t=` 다.
        assert_eq!(parse_input("https://example.com/s?t=검색어"), None);

        // **실측 회귀** — fragment 로 보내던 시절 브라우저가 `#` 를 `%23` 로
        // 인코딩해 값에 넣었다. 그 모양은 표식 필드가 없으므로 이제 거절된다.
        assert_eq!(
            parse_input("about:blank?t=%EC%95%88%EB%85%95%23agent-send-0"),
            None,
            "표식이 값에 섞인 옛 모양을 입력으로 받았다"
        );
    }

    /// **글에 `#` 이 든 입력도 간다** — 마크다운 제목·해시태그. 글 속 `#` 은 `%23` 으로 인코딩돼
    /// fragment 안에 들어오는데, 그것을 구분자로 잘라 읽으면 표식이 잘려 입력이 조용히 버려졌다
    /// (실측 2026-10-21: 한 탭에서 `%23` 이 든 전송 5건이 모두 무시됐다).
    #[test]
    fn a_message_with_a_hash_sign_is_sent() {
        let url = "about:blank#agent-send=7&t=%23%23%20%EC%A0%9C%EB%AA%A9%0A-%20a";
        assert_eq!(parse_input(url).as_deref(), Some("## 제목\n- a"));
        // 단추 링크처럼 fragment 자체가 `%23` 으로 오는 모양도 그대로 읽는다.
        let url = "about:blank%23agent-send=8&t=%23tag";
        assert_eq!(parse_input(url).as_deref(), Some("#tag"));
    }

    /// 빈 입력은 보내지 않는다 — 공백만 쳐도 턴이 돌면 안 된다.
    #[test]
    fn blank_input_is_not_a_message() {
        assert_eq!(parse_input("x?t=%20%20&agent-send=1"), None);
        assert_eq!(parse_input("x?t=&agent-send=1"), None);
    }

    /// `+` 는 공백이다(폼 인코딩).
    #[test]
    fn plus_decodes_to_a_space() {
        assert_eq!(parse_input("x?t=a+b&agent-send=1").as_deref(), Some("a b"));
    }

    /// **nonce 가 매번 올라간다** — 같은 말을 두 번 보낼 수 있어야 한다.
    ///
    /// fragment 가 같으면 WebView 가 navigation 을 **아예 시도하지 않아**
    /// 두 번째 입력이 사라진다.
    #[test]
    fn the_nonce_advances_so_the_same_text_can_be_sent_twice() {
        let sup = FakeSupervisor::new();
        let mut c = Convo {
            session_id: Some("s1".into()),
            ..Default::default()
        };

        send(&sup, &mut c, "같은 말");
        let first = c.nonce;
        send(&sup, &mut c, "같은 말");

        assert_ne!(first, c.nonce, "nonce 가 안 올라가 두 번째가 사라진다");
        assert_eq!(c.turns.len(), 2, "두 턴이 다 남아야 한다");
    }

    /// 실패를 **조용히 삼키지 않는다** — 답이 안 온 것과 실패한 것은 다르다.
    #[test]
    fn a_failed_turn_keeps_its_reason() {
        let sup = FakeSupervisor::failing("데몬 없음");
        let mut c = Convo {
            session_id: Some("s1".into()),
            ..Default::default()
        };

        send(&sup, &mut c, "안녕");

        let t = c.turns.last().expect("턴이 남아야 한다");
        assert!(
            t.error.as_deref().is_some_and(|e| e.contains("데몬 없음")),
            "사유가 사라졌다"
        );
        let h = render(&c, false);
        assert!(h.contains("데몬 없음"), "화면에 사유가 안 보인다");
    }

    /// 세션이 안 이어진 탭에서 보내면 **그렇다고 답한다**.
    #[test]
    fn sending_without_a_session_says_so() {
        let sup = FakeSupervisor::new();
        let mut c = Convo::default();

        send(&sup, &mut c, "안녕");

        assert!(
            c.turns[0]
                .error
                .as_deref()
                .is_some_and(|e| e.contains("이어진 세션이 없다"))
        );
        assert!(sup.methods().is_empty(), "세션도 없는데 데몬을 불렀다");
    }

    /// 사용자 입력이 **문서를 깨지 못한다**.
    #[test]
    fn user_text_cannot_break_the_document() {
        let c = Convo {
            session_id: Some("s1".into()),
            turns: vec![Turn {
                sent: "<script>alert(1)</script>".into(),
                got: "<b>bold</b>".into(),
                error: None,
                pending: false,
                at: None,
            }],
            nonce: 0,
            ..Default::default()
        };
        let h = render(&c, false);
        assert!(!h.contains("<script>alert"), "태그가 그대로 들어갔다");
        assert!(
            h.contains(r"\u003cscript>alert(1)"),
            "상태 JSON 이 `<` 를 안 바꿨다"
        );
    }

    /// **브라우저가 실제로 만든 URL** 을 파서가 읽나 (0.1.16 회귀).
    ///
    /// # 왜 이 시험이 없어서 뚫렸나
    ///
    /// 종전 시험은 전부 URL 을 **손으로 적었다**(`?t=hi&agent-send=1`).
    /// 그런데 표식을 `<input name>` 으로 쓰면 브라우저가 그 이름을
    /// 퍼센트 인코딩한다 — 이름이 `agent-send=` 였으므로 `=` 가 `%3D` 가
    /// 되어 **`agent-send%3D=0`** 이 왔다. 손으로 적은 모양과 달라
    /// 판정이 어긋났고, 입력이 통째로 무시돼 **흰 화면**이 났다.
    ///
    /// 아래 URL 은 실측 로그에서 그대로 옮긴 것이다.
    /// **다시 손으로 예쁘게 적지 않는다** — 그러면 이 시험이 원래
    /// 막으려던 것을 도로 못 보게 된다.
    #[test]
    fn the_parser_reads_the_url_a_browser_actually_submits() {
        // 실측(2026-09-29 · plugins-logs): 보내기 · 시작 둘 다.
        assert_eq!(
            parse_input("about:blank?t=hi&agent-send%3D=0%23").as_deref(),
            Some("hi"),
            "브라우저가 보낸 모양을 못 읽는다 — 입력이 사라진다(흰 화면)"
        );
        assert_eq!(
            parse_start("about:blank?a=cc&c=&agent-start=1%23").map(|f| f.agent),
            Some("cc".to_string()),
            "시작 URL 을 못 읽는다"
        );

        // 인코딩 안 된 형태도 계속 받는다 — 링크(`<a href>`)는 우리가 쓴
        // 문자열 그대로 온다. 둘 다 서야 한다.
        assert_eq!(parse_input("x?t=hi&agent-send=1").as_deref(), Some("hi"));

        // **남의 폼은 여전히 무시한다.** 표식을 느슨하게 보다가 이것이
        // 열리면 사용자가 안 보낸 말이 에이전트에게 간다.
        assert_eq!(parse_input("x?t=hi&other=1"), None, "남의 폼을 읽었다");
        assert_eq!(
            parse_input("x?t=hi&agent-sendx=1"),
            None,
            "접두사만 같은 필드를 표식으로 읽었다"
        );
    }

    ///  **보낸 말이 즉시 보이고 답 자리에 진행 표시가 뜬다**(0.1.22).
    ///
    /// # 왜 페이지가 그리나
    ///
    /// `send` 가 plugin 쪽에서 **동기 블로킹**이라, 답이 올 때까지 화면을
    /// 다시 실을 수 없다(0.1.17 실측: 두 `push` 가 3ms 차이로 함께 났고
    /// 제출과는 3.7초 떨어져 있었다). 그 사이를 **페이지가 스스로** 메운다.
    ///
    /// ⚠️ 스크립트는 시험이 실행하지 못한다. 그래서 **걸이와 재료**가
    /// 있는지를 값으로 단언한다 — 없으면 스크립트가 잡을 것이 없다.
    #[test]
    fn the_chat_can_show_a_pending_turn_before_the_answer_arrives() {
        let c = Convo {
            session_id: Some("s1".into()),
            ..Default::default()
        };
        let h = render(&c, false);

        // 스크립트가 붙일 자리 + 붙일 모양.
        assert!(h.contains(r#"id="log""#), "대화 걸이가 없다");
        // 진행 중 턴은 plugin 이 판정한 뒤 스크립트로 붙인다(`send_queue`) — 그 모양을 본다.
        let s = crate::send_queue::settle_msg(Some(1), &[], Some("x"));
        let page = include_str!("../assets/app.js");
        assert!(
            page.contains("'turn' + (t.pending ? ' pending' : '')"),
            "진행 중 턴의 class 가 없다"
        );
        assert!(
            page.contains(r#"<span class="spin"></span>"#),
            "진행 표시가 없다"
        );
        // 문구는 **번역**돼야 한다 — 박아 두면 영어 로케일에서 한국어가 뜬다.
        assert_eq!(
            s["thinking"],
            crate::i18n::t("sup.chat.thinking") + "…",
            "진행 문구가 없다"
        );
        assert!(
            h.contains(r#"id="queue""#),
            "대기 칸이 없다 — 친 말을 올릴 자리가 없다"
        );
        // CSS 가 없으면 스피너가 안 움직인다(정지한 글리프는 오류처럼 보인다).
        assert!(
            h.contains("@keyframes spinframes"),
            "진행 표시가 안 움직인다"
        );
        // **Claude Code 실물 4프레임**(바이너리 실측 · 2.1.285):
        // 가운데 글자만 `| / — \` 로 돌고 양옆 `·` 는 고정이다.
        // **스피너 `content` 그 줄에서** 센다 — 문서 전체에서 찾으면
        // 가드 자신의 문자열에 걸려 통과한다(변이로 밟았다).
        let frames = spin_keyframes(&h);
        for g in ["\\B7|", "/\\B7", "\\2014", "\\\\\\B7"] {
            assert!(frames.contains(g), "진행 프레임 {g} 가 없다: {frames}");
        }
        // **프레임을 폭으로 밀지 않는다.** `·`·`—` 는 이 폰트에서 1ch 가
        // 아니라, 한 줄로 이어 `translateX` 로 밀면 창이 글리프와 어긋나
        // 점 하나만 보였다(실측 2026-10-12). 프레임은 `content` 로 갈아 낀다.
        // 주석에도 그 낱말이 있으므로 **규칙 줄**에서만 본다.
        let spin_rules: String = h
            .lines()
            .filter(|l| l.trim_start().starts_with(".spin"))
            .collect();
        assert!(
            !frames.contains("transform") && !spin_rules.contains("transform"),
            "스피너가 다시 폭 이동으로 돌아갔다 — 글리프가 어긋나 안 보인다"
        );

        //  **배선을 본다** — 함수가 있어도 **안 부르면** 아무 일도 없다.
        // 처음에 재료만 세다가 `optimistic(v);` 를 지우는 변이가 통과했다
        // (2026-09-30). 이 저장소가 여러 번 밟은 형태다.
        assert!(h.contains("function stage("), "그리는 함수가 없다");
        let called = h
            .lines()
            .any(|l| l.contains("stage(v, n)") && !l.trim_start().starts_with("function"));
        assert!(called, "그리는 함수를 아무도 안 부른다 — 화면은 그대로다");
    }

    ///  **보낸 말은 이스케이프 없이 넣는다** — `textContent` 가 맡는다.
    ///
    /// 스크립트가 `innerHTML` 로 사용자 텍스트를 넣으면 `<script>` 가 든
    /// 입력이 그대로 실행된다. 이 가드는 그 실수를 잡는다.
    /// 중지를 보낸 뒤 실패로 끝난 턴은 **멈춘 턴**이다 — 실패 사유를 안 남기고 따로 센다.
    /// 중지 없이 실패하면 그대로 실패다(아래 짝). 표시는 턴 하나에만 쓰이고 거둬진다.
    #[test]
    fn a_turn_failed_after_stop_is_stopped_not_failed() {
        let mut c = Convo {
            session_id: Some("s1".into()),
            ..Default::default()
        };
        let a = begin_turn(&mut c, "slow");
        c.stop_requested = true;
        finish_turn(
            &mut c,
            a,
            Err("턴이 실패로 끝났다: error_during_execution".into()),
        );
        assert!(c.stopped.contains(&a), "멈춘 턴으로 안 셌다");
        assert!(c.turns[a].error.is_none(), "멈춘 턴에 실패 사유가 남았다");
        assert!(!c.stop_requested, "중지 표시를 안 거뒀다");
        // 문서에는 앱 코드가 함께 실려 마크업 낱말로는 가를 수 없다 — 그릴 값을 본다.
        let st = crate::client::log_state(&c);
        assert_eq!(st["turns"][a]["stopped"], true, "멈춘 턴을 따로 안 그린다");
        assert!(st["turns"][a]["error"].is_null(), "멈춘 턴을 실패로 그린다");
        assert!(
            crate::statusline::render_html(&c, false)
                .contains(&crate::i18n::t("sup.status.last_stopped"))
        );
        assert_eq!(stopped_msg(a)["cls"], "got stopped");

        // 짝 — 중지 없이 실패하면 실패다.
        let b = begin_turn(&mut c, "x");
        finish_turn(&mut c, b, Err("소켓 없음".into()));
        assert_eq!(c.turns[b].error.as_deref(), Some("소켓 없음"));
        assert!(!c.stopped.contains(&b));
        assert!(
            crate::statusline::render_html(&c, false)
                .contains(&crate::i18n::t("sup.status.last_err"))
        );

        // 중지를 보냈는데 턴이 먼저 성공으로 끝나면 답이 남고 표시는 거둬진다.
        let d = begin_turn(&mut c, "y");
        c.stop_requested = true;
        finish_turn(&mut c, d, Ok("다 했다".into()));
        assert_eq!(c.turns[d].got, "다 했다");
        assert!(!c.stopped.contains(&d) && !c.stop_requested);
    }

    /// 이전 대화 줄 — 보관이 없으면 숨고, 남은 수를 싣고, 다 펼치면 링크만 숨는다.
    /// 링크의 `hidden` 은 CSS 가 이기지 못하게 `[hidden]` 규칙을 둔다(그 규칙 없이 (0) 이 남았다).
    #[test]
    fn the_older_row_counts_what_is_left_and_hides_when_done() {
        let mut c = Convo {
            session_id: Some("s1".into()),
            ..Default::default()
        };
        assert_eq!(crate::client::log_state(&c)["older"]["archived"], 0);
        c.archived = 3;
        c.older = (0..2)
            .map(|i| Turn {
                sent: format!("old {i}"),
                got: String::new(),
                pending: false,
                at: None,
                error: None,
            })
            .collect();
        let st = crate::client::log_state(&c);
        assert_eq!(st["older"]["archived"], 3);
        assert_eq!(st["older"]["items"].as_array().map(Vec::len), Some(2));
        // 숨김 · 남은 수 · 다음 번호는 앱이 그 값으로 낸다(jsdom 검사).
        let app = include_str!("../assets/app.js");
        assert!(app.contains("hidden=${o.archived === 0}"));
        assert!(app.contains("remaining = Math.max(0, o.archived - o.items.length)"));
        assert!(app.contains("hidden=${remaining === 0}"));
        assert!(render(&c, false).contains(".older .more[hidden]{display:none}"));
    }

    /// 중지는 단추 링크(`#agent-stop=<n>`)로 온다 — 보내기·새로고침과 갈린다.
    #[test]
    fn a_stop_request_is_told_apart_from_sending() {
        assert_ne!(STOP_MARK, FRAG_MARK, "중지와 보내기가 같은 표식이다");
        assert_ne!(STOP_MARK, REFRESH_MARK, "중지와 새로고침이 같은 표식이다");
        assert!(parse_stop("about:blank%23agent-stop=3"));
        assert!(parse_stop("about:blank?agent-stop=1"));
        assert!(!parse_stop("about:blank?t=stop&agent-send=4"));
        assert!(!parse_stop("about:blank?agent-stopx=1"));
        assert_eq!(
            parse_input("about:blank%23agent-stop=3"),
            None,
            "중지가 말로 나간다"
        );
    }

    /// 중지 단추는 **늘 문서에 있고** 도는 턴이 있을 때만 보인다. 판정은 그릴 때의 값이
    /// 아니라 누르는 순간의 문서다 — 보낸 턴은 스크립트로 붙어 문서를 다시 싣지 않는다
    /// (실측 2026-10-16: 그릴 때 값으로 정했더니 보낸 직후 단추가 없었다).
    #[test]
    fn the_stop_button_follows_the_document_not_the_render() {
        let c = Convo {
            session_id: Some("s1".into()),
            ..Default::default()
        };
        for busy in [false, true] {
            let h = render(&c, busy);
            assert!(h.contains(r#"id="stop""#), "busy={busy}: 중지 단추가 없다");
            assert!(h.contains("'agent-stop='+sn"), "중지가 표식을 안 낸다");
            assert!(
                h.contains("e.key!=='Escape'||!running()"),
                "Esc 가 도는 턴을 안 본다"
            );
            assert!(
                h.contains("location.hash='agent-stop='+sn; t.focus();"),
                "멈춘 뒤 입력칸으로 안 돌아간다"
            );
            assert!(!h.contains("var busy"), "그릴 때의 값으로 판정한다");
        }
        let h = render(&c, false);
        // 보이기는 두 신호(보낸 턴 · 다른 곳에서 시작된 턴)를 CSS 가 본다.
        assert!(
            h.contains("button.stop{color:#e06c75;display:none}"),
            "늘 보인다"
        );
        assert!(
            h.contains("body:has(.turn.pending) button.stop"),
            "보낸 턴에 안 보인다"
        );
        assert!(
            h.contains("body:has(#act:not([hidden])) button.stop"),
            "바깥 턴에 안 보인다"
        );
        // 그 두 신호를 실제로 만드는 쪽과 이름이 같아야 한다.
        assert!(
            include_str!("../assets/app.js").contains("'turn' + (t.pending ? ' pending' : '')")
        );
        assert_eq!(crate::activity::show_msg(true)["type"], "activity.show");
    }

    /// 대화의 줄 높이는 터미널의 Claude Code 에 맞춘 1.3 이다 — 1.6 이면 같은 답이 1/3 성기다.
    /// 입력칸의 최대 높이(`em`)도 같은 값으로 10 줄을 잰다.
    #[test]
    fn chat_text_is_set_as_tight_as_the_terminal() {
        let c = Convo {
            session_id: Some("s".into()),
            ..Default::default()
        };
        let h = render(&c, false);
        assert!(
            h.contains("body{font:13px/1.3 "),
            "대화 줄 높이가 터미널보다 넓다"
        );
        assert!(
            h.contains("line-height:1.3;max-height:13em;"),
            "입력칸 줄 높이와 10 줄 상한이 어긋난다"
        );
    }

    #[test]
    fn the_pending_turn_puts_user_text_through_text_content() {
        let c = Convo {
            session_id: Some("s1".into()),
            ..Default::default()
        };
        let h = render(&c, false);
        assert!(
            h.contains("d.textContent=v"),
            "친 말을 textContent 로 안 넣는다 — 입력이 HTML 로 실행될 수 있다"
        );
        let s = crate::messages::script_html();
        let app = include_str!("../assets/app.js");
        assert!(
            app.contains("${auto ? L.auto : t.sent}</div>") && s.contains("d.textContent=v"),
            "보낸 말·쌓인 말을 텍스트로 안 넣는다"
        );
        // 사용자 값이 HTML 로 해석되는 경로가 없어야 한다.
        assert!(
            !s.contains("innerHTML=m.sent")
                && !s.contains("innerHTML=v")
                && !app.contains("innerHTML"),
            "사용자 값이 innerHTML 로 들어간다"
        );
    }

    /// 표식 이름에 `=` 를 넣지 않는다 — 폼 필드 이름은 브라우저가
    /// **퍼센트 인코딩**해서 보낸다(`agent-send=` → `agent-send%3D=`).
    /// 0.1.15 가 그것으로 입력을 통째로 잃었다(흰 화면).
    #[test]
    fn the_send_mark_survives_the_browser() {
        let c = Convo {
            session_id: Some("s1".into()),
            ..Default::default()
        };
        assert!(
            render(&c, true).contains(r#"name="agent-send""#),
            "표식 필드가 없다"
        );
        assert!(
            !render(&c, true).contains(r#"name="agent-send=""#),
            "표식 이름에 `=` 가 들어 있다 — 브라우저가 %3D 로 보낸다"
        );
    }

    ///  **답은 그 자리만 고친다 — 문서를 다시 싣지 않는다**(0.1.24).
    ///
    /// 재적재는 (1) 깜빡이고 (2) **입력 중이던 텍스트를 지우고** (3) 스크롤을
    /// 되돌린다. 실사용에서 셋 다 보고됐다.
    #[test]
    fn the_finish_script_touches_only_that_turn() {
        let ok = finish_msg(2, &Ok("반가워".into()));
        assert_eq!(
            ok,
            serde_json::json!({ "type": "turn.settle", "at": 2, "cls": "got", "text": "반가워" })
        );
        let page = include_str!("../assets/app.js");
        // 자리를 index 로 찾는다 — 마지막 턴을 고치면 답이 엉뚱한 질문에 붙는다.
        assert!(
            page.contains("t = log.turns[m.at];"),
            "자리를 index 로 안 찾는다"
        );
        //  **문서를 다시 싣는 흔적이 없어야 한다.**
        assert!(!page.contains("document.write"), "문서를 다시 쓴다");
        // 텍스트는 textContent 로 — 답에 든 태그가 실행되면 안 된다.
        assert!(
            page.contains("g.textContent = props.text;"),
            "답을 textContent 로 안 넣는다"
        );
        // 대기 표시를 지운다.
        assert!(
            page.contains("t.pending = false;"),
            "대기 class 를 안 지운다"
        );
    }

    ///  **실패도 그 자리에 보인다** — 조용히 삼키면 답이 안 온 것과 같아진다.
    #[test]
    fn a_failed_turn_shows_its_reason_in_place() {
        let err = finish_msg(0, &Err("소켓 없음".into()));
        assert_eq!(err["cls"], "err", "실패인데 오류 class 가 아니다");
        assert_eq!(err["text"], "소켓 없음", "사유가 없다");
    }

    ///  **답에 든 따옴표·태그는 데이터로 간다** — 호스트가 JSON 으로 싣고 처리기가 글로 넣는다.
    #[test]
    fn an_answer_with_quotes_or_tags_stays_safe() {
        for nasty in [
            "it's \"quoted\"",
            "</script><script>alert(1)</script>",
            "line1\nline2",
        ] {
            assert_eq!(finish_msg(1, &Ok(nasty.into()))["text"], nasty);
        }
    }

    ///  **턴을 열면 대기, 답이 오면 그 자리가 채워진다**(0.1.23).
    ///
    /// 워커 경로는 스레드라 시험이 순서를 못 본다. 그 대신 **두 함수가
    /// 맞물리는지**를 여기서 본다 — 배선이 빠지면 화면이 영영 대기다.
    /// 상한을 넘긴 턴은 **열린 채** 문구만 바뀐다 — 닫힌 턴은 표시하지 않는다.
    #[test]
    fn an_overdue_turn_stays_open_with_its_own_label() {
        let mut c = Convo {
            session_id: Some("s1".into()),
            ..Default::default()
        };
        let a = begin_turn(&mut c, "a");
        let b = begin_turn(&mut c, "b");
        finish_turn(&mut c, b, Ok("done".into()));
        assert!(!mark_overdue(&mut c, b), "닫힌 턴을 기다리게 했다");
        assert!(mark_overdue(&mut c, a));
        assert!(!mark_overdue(&mut c, a), "같은 자리를 두 번 올렸다");
        assert!(c.turns[a].pending, "상한을 넘겼다고 닫았다");
        let h = render(&c, true);
        assert!(
            h.contains(&escape(&crate::i18n::t("sup.chat.overdue"))),
            "다시 그리면 대기 문구가 사라진다"
        );
        assert_eq!(settle_overdue(&mut c, Ok("late".into())), Some(a));
        assert_eq!(c.turns[a].got, "late");
        assert!(c.overdue.is_empty());
        assert_eq!(settle_overdue(&mut c, Ok("x".into())), None);
    }

    #[test]
    fn a_turn_opens_pending_and_closes_when_the_answer_lands() {
        let mut c = Convo {
            session_id: Some("s1".into()),
            ..Default::default()
        };

        let a = begin_turn(&mut c, "첫 말");
        let b = begin_turn(&mut c, "둘째 말");
        //  **연달아 열 수 있다** — 답을 기다리는 동안에도.
        assert_eq!(c.turns.len(), 2, "두 번째를 못 열었다");
        assert!(
            c.turns[a].pending && c.turns[b].pending,
            "열자마자 대기가 아니다"
        );
        assert_ne!(a, b, "두 턴이 같은 자리를 쓴다 — 답이 덮어쓴다");

        //  **도착 순서가 보낸 순서와 달라도** 각자 자리에 붙는다.
        finish_turn(&mut c, b, Ok("둘째 답".into()));
        assert!(!c.turns[b].pending, "닫히지 않았다");
        assert!(c.turns[a].pending, "안 온 답까지 닫혔다");
        assert_eq!(c.turns[b].got, "둘째 답");
        assert_eq!(c.turns[a].got, "", "엉뚱한 턴에 답이 붙었다");

        finish_turn(&mut c, a, Err("소켓 없음".into()));
        assert_eq!(c.turns[a].error.as_deref(), Some("소켓 없음"));
        assert!(!c.turns[a].pending);
    }

    /// 대기 중인 턴은 **문서를 다시 실어도** 진행 표시가 남는다.
    ///
    ///  스크립트가 그린 것은 재적재에 사라진다. 서버가 같은 모양을
    /// 내야 이어진다 — 안 그러면 답을 기다리는 동안 표시가 깜빡 사라진다.
    #[test]
    fn a_pending_turn_keeps_its_indicator_across_a_reload() {
        let mut c = Convo {
            session_id: Some("s1".into()),
            ..Default::default()
        };
        begin_turn(&mut c, "안녕");
        //  **낱말이 아니라 속성 자리를 본다.** 스크립트가 같은 낱말을
        // 늘 담고 있어, 문자열만 세면 어느 쪽이든 통과한다(이 시험을
        // 처음 그렇게 적었다가 헛통과했다 — `disabled` 때와 같은 함정).
        let st = crate::client::log_state(&c);
        assert_eq!(
            st["turns"][0]["pending"], true,
            "다시 실으니 대기 표시가 사라졌다"
        );
        assert_eq!(st["turns"][0]["sent"], "안녕", "보낸 말이 사라졌다");
        let app = include_str!("../assets/app.js");
        assert!(
            app.contains(r#"if (t.pending) {"#) && app.contains(r#"<span class="spin"></span>"#),
            "진행 표시가 없다"
        );
        assert!(
            render(&c, false).contains(r#""pending":true"#),
            "문서 상태에 대기가 안 실렸다"
        );

        // 답이 오면 그 자리가 **평범한 턴**이 된다.
        finish_turn(&mut c, 0, Ok("반가워".into()));
        let h2 = render(&c, false);
        assert!(
            !h2.contains(r#"class="turn pending">"#),
            "답이 왔는데 대기 표시가 남았다"
        );
        assert!(h2.contains("반가워"), "답이 안 보인다");
    }

    ///  **입력칸은 답을 기다리는 동안에도 열려 있다**(0.1.23 에 뒤집혔다).
    ///
    /// # 왜 뒤집혔나
    ///
    /// 종전에는 *"겹쳐 보내면 줄을 선다"* 며 막았다. 그 전제는
    /// `send_input` 이 plugin 루프에서 **동기로** 돌던 것이었다 — 그때는
    /// 두 번째 메시지를 받을 수단 자체가 없었다.
    ///
    /// 0.1.23 이 전송을 워커로 옮겨 루프가 안 막힌다. 데몬도 턴 중
    /// 주입을 허용한다(`inject_while_streaming: true` — claude 는 stdin 이
    /// 열려 있다). ⇒ 막을 이유가 양쪽 다 사라졌다.
    ///
    /// ⚠️ **`busy` 인자는 남겨 둔다** — 상태줄이 그것으로 *"기다리는 중"* 을
    /// 말한다. 입력 잠금과 진행 표시는 다른 축이다.
    #[test]
    fn the_input_stays_open_while_an_answer_is_pending() {
        let c = Convo {
            session_id: Some("s1".into()),
            ..Default::default()
        };
        for busy in [true, false] {
            let h = render(&c, busy);
            //  `disabled` 낱말만 세면 안 된다 — 종전 스크립트가 그것을
            // 늘 담고 있어 헛통과했다(그때 기록). **속성 자리**를 본다.
            assert!(
                !h.contains(r#"placeholder="메시지를 입력한다" disabled"#),
                "busy={busy} 인데 입력이 막혀 있다 — 채팅처럼 연달아 못 쓴다"
            );
            // 스크립트도 막으면 안 된다.
            assert!(
                !h.contains("t.disabled=true"),
                "busy={busy}: 스크립트가 입력을 잠근다"
            );
        }
    }

    /// 나머지 축은 그대로다 — 상태줄이 기다림을 말한다.
    #[test]
    fn the_status_line_still_says_when_it_waits() {
        let c = Convo {
            session_id: Some("s1".into()),
            ..Default::default()
        };
        // 도는 중 표시는 **상태줄**이 맡는다(0.1.17). 종전에는 폼 위
        // 별도 div 였는데, 상태줄이 같은 것을 말하므로 한 곳으로 모았다.
        assert!(
            crate::statusline::render_html(&c, true).contains(r#"<span class="wait">"#),
            "도는 중 표시가 없다"
        );
        assert!(
            !render(&c, false).contains(r#"<span class="wait">"#),
            "한가한데 기다린다고 한다"
        );
    }

    /// 상태줄에 사용량 칸이 있다 — 본 값이 없어도 자리는 둔다(나중에 그 칸만 갈아 끼운다).
    #[test]
    fn the_status_line_carries_the_usage_slot() {
        let mut c = Convo {
            session_id: Some("s1".into()),
            ..Default::default()
        };
        assert!(
            crate::statusline::render_html(&c, false).contains(r#"class="lines""#),
            "상태줄이 없다"
        );
        c.usage.model = Some("claude-haiku-4-5-20251001".into());
        assert!(render(&c, false).contains("claude-haiku-4-5-20251001"));
    }

    /// **상태줄은 대화가 없어도 나온다** — 세션 id 를 늘 보여야
    /// 사용자가 *"이 탭이 무엇에 붙었나"* 를 물을 자리가 생긴다.
    #[test]
    fn the_status_line_shows_what_this_tab_is_attached_to() {
        let c = Convo {
            session_id: Some("abcdef0123456789".into()),
            known_agents: vec!["cc".into()],
            ..Default::default()
        };
        let doc = render(&c, false);
        assert!(
            doc.contains(r#"<div id="statusbar"></div>"#),
            "상태줄 자리가 없다"
        );
        let h = crate::statusline::render_html(&c, false);
        assert!(h.contains(r#"class="status""#), "상태줄이 없다");
        // 세션 id 는 **통째로** 싣는다(2026-10-02 에 뒤집혔다).
        //
        // 종전 규칙은 *"앞 8자만 — 대시보드와 같은 폭"* 이었다. 그런데
        // 오류 문면이 전체 id 로 오므로(실측: *"No conversation found
        // with session ID: e827f3ec-…"*), 8자만 보이면 사용자가 둘을
        // 맞춰 보려고 CLI 를 따로 띄워야 했다. 규칙을 지우지 않고 뒤집어
        // 적는다 — 뒤집은 사실 자체가 기록이다.
        assert!(h.contains("abcdef0123456789"), "세션 id 가 잘렸다");
        assert!(doc.contains("cc"), "agent 이름이 없다");
        // 대화가 비면 `idle` 이다 — 성공/실패 어느 쪽도 아니다.
        assert!(h.contains("대기"), "빈 대화인데 대기 표시가 없다");
    }

    /// 마지막 턴이 **실패면 그렇게 말한다** — 오류가 대화에 묻히면
    /// 사용자는 답이 안 온 것과 실패를 구분 못 한다.
    #[test]
    fn the_status_line_tells_a_failed_turn_from_a_good_one() {
        let ok = Convo {
            session_id: Some("s1".into()),
            turns: vec![Turn {
                sent: "hi".into(),
                got: "yo".into(),
                error: None,
                pending: false,
                at: None,
            }],
            ..Default::default()
        };
        let bad = Convo {
            session_id: Some("s1".into()),
            turns: vec![Turn {
                sent: "hi".into(),
                got: String::new(),
                error: Some("소켓 없음".into()),
                pending: false,
                at: None,
            }],
            ..Default::default()
        };
        assert!(
            crate::statusline::render_html(&ok, false).contains(r#"<span class="ok">"#),
            "정상인데 표시가 없다"
        );
        assert!(
            crate::statusline::render_html(&bad, false).contains(r#"<span class="bad">"#),
            "실패인데 정상으로 보인다"
        );
        // 둘이 **같은 표시를 내면** 이 줄은 아무것도 안 말한다.
        assert_ne!(
            render(&ok, false).contains(r#"<span class="bad">"#),
            crate::statusline::render_html(&bad, false).contains(r#"<span class="bad">"#),
            "정상과 실패가 같은 표시다"
        );
    }
}

#[cfg(test)]
mod start_form_tests {
    use super::*;

    /// 시작 화면은 세 탭이다 — 연결(선택 · 옵션 · 세션 목록) · 에이전트 관리(폼 · 표) · 역할 관리(폼 ·
    /// 가져오기 · 표). 평소에는 연결 탭이 열리고, 관리 결과가 있으면 그 결과의 탭이 열린다.
    #[test]
    fn the_start_form_is_split_into_three_tabs() {
        let plain = render(&Convo::default(), false);
        let connect = plain.find(r#"id="tab-connect""#).expect("연결 탭이 없다");
        let agents = plain
            .find(r#"id="tab-agents""#)
            .expect("에이전트 관리 탭이 없다");
        let roles = plain
            .find(r#"id="tab-roles""#)
            .expect("역할 관리 탭이 없다");
        assert!(connect < agents && agents < roles);
        assert!(
            plain[connect..agents].contains(r#"name="a""#),
            "에이전트 선택이 연결 탭 밖이다"
        );
        assert!(
            plain[connect..agents].contains(r#"id="pm""#),
            "옵션이 연결 탭 밖이다"
        );
        assert!(
            plain[agents..roles].contains(r#"id="pform""#),
            "에이전트 폼이 에이전트 관리 탭 밖이다"
        );
        assert!(
            plain[roles..].contains(r#"id="rform""#),
            "역할 폼이 역할 관리 탭 밖이다"
        );
        assert!(
            !plain[agents..roles].contains(r#"name="rn""#),
            "역할 칸이 에이전트 관리 탭에 남았다"
        );
        assert!(plain.contains(r#"class="pane on" id="tab-connect""#));
        assert!(plain.contains(r#"class="pane" id="tab-agents""#));
        assert!(
            plain.contains(r#"class="seg" role="tablist""#),
            "세그먼트 컨트롤이 아니다"
        );
        assert!(
            plain.contains("sessionStorage"),
            "고른 탭을 기억하지 않는다"
        );

        let note = |tab| crate::manage::Note {
            text: "saved".into(),
            ok: true,
            tab,
        };
        let after = render(
            &Convo {
                manage_note: Some(note(crate::manage::Tab::Agents)),
                ..Default::default()
            },
            false,
        );
        assert!(after.contains(r#"class="pane" id="tab-connect""#));
        assert!(after.contains(r#"class="pane on" id="tab-agents""#));
        assert!(after.contains("var forced='agents';"));
        let role = render(
            &Convo {
                manage_note: Some(note(crate::manage::Tab::Roles)),
                ..Default::default()
            },
            false,
        );
        assert!(role.contains(r#"class="pane on" id="tab-roles""#));
        assert!(role.contains("var forced='roles';"));
        assert!(plain.contains("var forced=null;"));
    }

    /// 폭이 좁으면 표 상자가 가로로 스크롤한다 — 행을 카드로 접지 않는다. 행이 많으면 세로로도
    /// 스크롤한다(쪽 나눔이 없다).
    #[test]
    fn the_session_table_scrolls_instead_of_folding_or_paging() {
        let h = render_start(&[], &many(25, "stopped"), &[], "", None);
        let css = &h[..h.find("</style>").expect("CSS 가 없다")];
        let wrap = css
            .split(" .tbl-wrap{")
            .nth(1)
            .and_then(|r| r.split('}').next())
            .expect("표 상자 규칙이 없다");
        assert!(
            wrap.contains("overflow:auto") && wrap.contains("max-height"),
            "{wrap}"
        );
        assert!(
            h.contains(r#"<div class="tbl-wrap"><table class="tbl" id="rows" style="min-width:"#)
        );
        assert!(
            !css.contains("@media (max-width:760px)"),
            "좁은 폭에서 카드로 접는다"
        );
        for gone in [r#"id="pager""#, r#"id="prev""#, "PER=", "page_of"] {
            assert!(!h.contains(gone), "쪽 나눔이 남았다: {gone}");
        }
        let td = css
            .split(" .tbl th,.tbl td{")
            .nth(1)
            .and_then(|r| r.split('}').next())
            .expect("칸 규칙이 없다");
        for want in [
            "white-space:nowrap",
            "text-overflow:ellipsis",
            "overflow:hidden",
        ] {
            assert!(td.contains(want), "칸이 한 줄이 아니다: {want}");
        }
    }

    /// 표는 머리글 줄이 있고 열마다 이름이 있다. 조작 칸은 맨 오른쪽이고 마우스를 올리거나 포커스가
    /// 들어올 때 보인다 — 키보드로도 닿게 `visibility` 로 숨기지 않는다.
    #[test]
    fn the_session_table_has_a_header_and_hover_revealed_actions() {
        let h = render_start(&[], &many(2, "stopped"), &[], "", None);
        let head = h
            .split("<thead>")
            .nth(1)
            .and_then(|r| r.split("</thead>").next())
            .expect("머리글이 없다");
        for col in [
            "상태",
            "에이전트",
            "폴더",
            "변경",
            "세션 ID",
            "에이전트 세션",
            "탭",
        ] {
            assert!(
                head.contains(&format!(">{col}</th>")),
                "머리글에 {col} 이 없다"
            );
        }
        assert!(
            head.contains(r#"id="allpick""#),
            "전체 선택이 머리글에 없다"
        );
        assert_eq!(head.matches("<th").count(), 9, "{head}");
        assert!(
            head.ends_with(r#"<th class="acts" scope="col"></th></tr>"#),
            "조작 칸이 맨 오른쪽이 아니다"
        );
        let css = &h[..h.find("</style>").expect("CSS")];
        assert!(css.contains(".tbl td.acts>*{opacity:0}"));
        assert!(
            css.contains(".tbl tbody tr:focus-within td.acts>*"),
            "키보드 포커스로 안 보인다"
        );
        assert!(
            !css.contains("visibility:hidden"),
            "숨긴 단추는 탭 키가 못 닿는다"
        );
    }

    /// 세션이 없으면 **시작 폼**이다 — 빈 대화창이 아니다.
    ///
    /// 빈 대화창을 주면 입력해도 "세션이 없다" 만 나와, 사용자가 무엇을
    /// 해야 할지 모른다.
    #[test]
    fn a_tab_with_no_session_shows_the_start_form() {
        let h = render(&Convo::default(), false);
        assert!(h.contains("에이전트 세션 시작"), "시작 폼이 아니다");
        assert!(h.contains(r#"name="a""#), "agent 칸이 없다");
        assert!(!h.contains("메시지를 입력한다"), "대화 입력창이 섞였다");
    }

    /// 입력 줄은 보내기 · 중지 · 비우기뿐이다 — 현행화 단추와 체크리스트 체크 옵션은 없앴고, 게이트는
    /// 보낼 때 고른다: Alt 를 누르면 보내기가 Loop 로 바뀌고, Alt+Enter · Alt+클릭은 보내기 주소에
    /// Loop 칸을 싣는다.
    #[test]
    fn the_input_row_sends_or_loops_and_has_no_sync_button_or_gate_box() {
        let c = Convo {
            session_id: Some("s1".into()),
            ..Default::default()
        };
        let h = render(&c, false);
        assert!(
            h.contains(r#"<button type="submit" id="send""#),
            "보내기 단추에 id 가 없다"
        );
        assert!(!h.contains("syncbtn"), "현행화 단추가 남았다");
        assert!(!h.contains(r#"id="gate""#), "체크 옵션이 남았다");
        assert!(
            h.contains("if(e.key==='Alt')loopMode(true)"),
            "Alt 로 Loop 가 안 된다"
        );
        assert!(
            h.contains("e.preventDefault();\n  loopNext=e.altKey;"),
            "Alt+Enter 를 안 본다"
        );
        assert!(
            h.contains("addEventListener('click',function(e){ loopNext=e.altKey; })"),
            "Alt+클릭을 안 본다"
        );
        assert!(
            h.contains(&format!("(lp?'&{}':'')", crate::gate::LOOP_FIELD)),
            "Loop 칸을 보내기 주소에 안 싣는다"
        );
        // Loop 칸이 붙어도 보낸 글은 그대로다.
        assert_eq!(
            parse_input("about:blank#agent-send=3&t=%EC%95%88%EB%85%95&lp=1").as_deref(),
            Some("안녕")
        );
    }

    /// 세션이 있으면 **대화창**이다.
    #[test]
    fn a_tab_with_a_session_shows_the_chat() {
        let c = Convo {
            session_id: Some("s1".into()),
            ..Default::default()
        };
        let h = render(&c, false);
        assert!(h.contains("메시지를 입력한다"), "대화 입력창이 없다");
        assert!(!h.contains("에이전트 세션 시작"), "시작 폼이 섞였다");
    }

    /// 시작 폼이 낸 값을 읽는다 — agent 와 cwd.
    #[test]
    fn the_start_form_carries_agent_and_cwd() {
        let url = "about:blank?a=cc&c=%2Ftmp&agent-start=1";
        assert_eq!(
            parse_start(url),
            Some(StartForm {
                agent: "cc".into(),
                cwd: Some("/tmp".into()),
                ..Default::default()
            })
        );
    }

    /// cwd 는 비워도 된다 — agent 설정을 따른다.
    #[test]
    fn the_start_form_works_without_a_directory() {
        assert_eq!(
            parse_start("x?a=cc&agent-start=1"),
            Some(StartForm {
                agent: "cc".into(),
                ..Default::default()
            })
        );
    }

    /// agent 가 없으면 **시작하지 않는다** — 띄울 대상이 없다.
    #[test]
    fn a_start_without_an_agent_is_ignored() {
        assert_eq!(parse_start("x?c=%2Ftmp&agent-start=1"), None);
        assert_eq!(parse_start("x?a=&agent-start=1"), None);
    }

    /// **시작과 보내기를 가른다.** 같은 표식이면 시작 요청이 그대로 첫
    /// 메시지로 나간다.
    #[test]
    fn a_start_is_not_read_as_a_message() {
        let start = "x?a=cc&agent-start=1";
        assert!(parse_start(start).is_some());
        assert_eq!(parse_input(start), None, "시작 요청을 메시지로 읽었다");

        let send = "x?t=%EC%95%88%EB%85%95&agent-send=1";
        assert!(parse_input(send).is_some());
        assert_eq!(parse_start(send), None, "메시지를 시작 요청으로 읽었다");
    }

    fn att(id: &str, state: &str, reclaimed: bool) -> Attachable {
        Attachable {
            id: id.into(),
            state: state.into(),
            agent: "cc".into(),
            reclaimed,
            cwd: None,
            taken_by: None,
            agent_session_id: None,
            agent_session_name: None,
            remaining: Default::default(),
        }
    }

    fn prof(name: &str, kind: &str, env: &[(&str, &str)]) -> crate::agents::AgentProfile {
        crate::agents::AgentProfile {
            name: name.into(),
            kind: kind.into(),
            cwd: None,
            env: env
                .iter()
                .map(|(k, v)| ((*k).into(), (*v).into()))
                .collect(),
            ..Default::default()
        }
    }

    /// 프로필은 **고르는 것**이다 — select 에 전부 들어가고 kind 로 묶인다.
    #[test]
    fn profiles_are_selectable_and_grouped_by_kind() {
        let h = render_start(
            &[],
            &[],
            &[prof("cc", "claude", &[]), prof("pi-dev", "pi", &[])],
            "",
            None,
        );
        assert!(h.contains(r##"<select id="a" name="a""##), "select 가 없다");
        assert!(
            h.contains(r##"<optgroup label="claude">"##),
            "claude 묶음이 없다"
        );
        assert!(h.contains(r##"<optgroup label="pi">"##), "pi 묶음이 없다");
        assert!(h.contains(r##"<option value="cc""##), "cc 항목이 없다");
        assert!(
            h.contains(r##"<option value="pi-dev""##),
            "pi-dev 항목이 없다"
        );
        // 명부가 있으면 직접 입력칸은 **없다** — 둘이 같이 뜨면 어느 쪽이
        // 쓰이는지 알 수 없다.
        assert!(
            !h.contains(r##"<input id="a""##),
            "select 와 입력칸이 같이 떴다"
        );
    }

    /// 명부에 **없는 kind 는 안 만든다** — 빈 optgroup 이 생기면 고를 것이
    /// 없는 묶음이 화면에 남는다.
    #[test]
    fn only_kinds_present_in_the_roster_get_a_group() {
        let h = render_start(&[], &[], &[prof("cc", "claude", &[])], "", None);
        assert!(h.contains(r##"<optgroup label="claude">"##));
        assert!(!h.contains(r##"label="pi""##), "없는 kind 묶음이 생겼다");
    }

    /// **시작 spinner 의 걸이가 있다**(0.1.18).
    ///
    /// 종전에는 시작을 누르면 응답까지 **흰 화면**이었다(폼 제출이 곧
    /// navigation 이고, 그 처리는 동기라 그 사이 아무것도 안 그려진다).
    /// 이제 스크립트가 덮개를 씌운다 — 마크업이 없으면 씌울 것이 없다.
    #[test]
    fn the_start_form_can_cover_itself_while_it_waits() {
        let h = render_start(&[], &[], &[prof("cc", "claude", &[])], "", None);
        assert!(h.contains(r##"id="starting""##), "덮개가 없다");
        assert!(h.contains(r##"id="starting-msg""##), "문구 자리가 없다");
        assert!(h.contains("class=\"spin\""), "회전자가 없다");
        // 기본은 **숨김** — `on` 이 붙어야 보인다. 처음부터 보이면 폼을
        // 아예 못 쓴다.
        assert!(h.contains("#starting{"), "덮개 스타일이 없다");
        assert!(h.contains("display:none"), "덮개가 처음부터 보인다");
    }

    /// **목록 도구가 다 나온다** — 검색·페이저·삭제(0.1.18).
    ///
    /// 이 셋은 스크립트가 움직이지만, **마크업이 없으면 스크립트가 잡을
    /// 것이 없다**. 스크립트는 시험이 실행하지 못하므로 최소한 그 걸이가
    /// 있는지는 값으로 단언한다.
    /// 세션을 N 건 만든다 — 페이징·선택을 재려면 **10건을 넘겨야** 한다.
    fn many(n: usize, state: &str) -> Vec<Attachable> {
        (0..n)
            .map(|i| Attachable {
                id: format!("sess-{i:04}"),
                agent: "cc".into(),
                state: state.into(),
                reclaimed: false,
                cwd: Some(format!("/w/p{i}")),
                taken_by: None,
                agent_session_id: None,
                agent_session_name: None,
                remaining: Default::default(),
            })
            .collect()
    }

    /// **행이 전수 실린다** — 페이징은 JS 가 숨기는 것이지 서버가 자르는
    /// 것이 아니다.
    ///
    /// 서버가 10건만 실으면 2쪽으로 넘겨도 **빈 화면**이 된다. 종전
    /// 가드는 `id="pager"` 가 있는지만 봐서 이것을 못 잡았다.
    #[test]
    fn every_row_is_in_the_document_even_past_the_first_page() {
        let a = many(25, "stopped");
        let h = render_start(&[], &a, &[], "", None);
        let rows = h.matches("<tr data-k=").count();
        assert_eq!(rows, 25, "행이 25건이 아니다 — 서버가 잘랐으면 2쪽이 빈다");
        // 끝 쪽에만 있는 것도 실려야 한다.
        assert!(h.contains("sess-0024"), "마지막 세션이 문서에 없다");
    }

    /// **고를 수 있는 것은 `stopped` 뿐이다** — `running` 은 체크박스가
    /// 아예 없다(단건 삭제 링크를 안 내는 것과 같은 규칙).
    #[test]
    fn only_stopped_sessions_can_be_picked() {
        let stopped = render_start(&[], &many(3, "stopped"), &[], "", None);
        assert_eq!(
            stopped.matches(r##"class="pick""##).count(),
            3,
            "stopped 인데 고를 수 없다"
        );
        let running = render_start(&[], &many(3, "running"), &[], "", None);
        assert_eq!(
            running.matches(r##"class="pick""##).count(),
            0,
            "도는 세션을 고를 수 있다 — 데몬이 거부해 일부만 지워진다"
        );
    }

    /// 일괄 삭제 바가 **있고**, 단건과 **같은 표식**을 쓴다.
    #[test]
    fn the_bulk_delete_bar_uses_the_same_mark_as_the_single_one() {
        let h = render_start(&[], &many(12, "stopped"), &[], "", None);
        for (needle, what) in [
            (r##"id="bulk""##, "일괄 바"),
            (r##"id="delsel""##, "고른 것 지우기"),
            (r##"id="picked""##, "고른 개수"),
        ] {
            assert!(h.contains(needle), "{what}이 없다");
        }
        // **일괄이 보내는 줄 자체를 본다.** 종전에는 문서에
        // `&agent-del=1&ok=1` 이 있는지만 봤는데, **단건 확인 링크가
        // 같은 문자열을 낸다** — 일괄 쪽 표식을 바꿔도 통과했다(변이로
        // 밟았다). 보내는 그 한 줄을 짚어야 갈린다.
        // 보내기 **직전에 `?` 를 지운다** — 안 지우면 호스트가 쿼리를
        // 먼저 읽어 삭제 표식을 못 본다(실사용 결함 ·
        // `a_bulk_delete_survives_a_leftover_query` 가 그 축이다).
        let script = h.split("<script").nth(1).expect("스크립트가 없다");
        assert!(
            script.contains("history.replaceState(null,'','about:blank')"),
            "보내기 전에 `?` 를 안 지운다 — 눌러도 아무 일이 없다"
        );
        let send_line = h
            .lines()
            .find(|l| l.contains("location.hash=qs+"))
            .expect("일괄 삭제가 보내는 줄이 없다");
        assert!(
            send_line.contains(&format!("&{DELETE_MARK}=1")),
            "일괄 삭제가 단건과 다른 표식을 쓴다: {send_line}"
        );
        assert!(
            send_line.contains("ok=1"),
            "일괄 삭제가 확인 없이 나간다: {send_line}"
        );
    }

    /// **스크립트는 요소보다 뒤에 온다** — 앞에 오면 아무것도 안 붙는다.
    ///
    /// 실측(WKWebView): 스크립트가 먼저 돌면 `getElementById` 가 전부
    /// `null` 이라 **직접 바인딩이 하나도 안 붙는다**. 검색·페이저·일괄
    /// 삭제가 그래서 조용히 죽어 있었다 — 눌러도 아무 일이 없었다.
    /// 위임(`document.addEventListener`)만 살아남아 행 클릭은 됐고,
    /// 그 차이가 *"단건은 되는데 일괄만 안 된다"* 로 보였다.
    #[test]
    fn the_script_comes_after_everything_it_binds_to() {
        let h = render_start(&[], &many(3, "stopped"), &[], "", None);
        let script_at = h.find("<script").expect("스크립트가 없다");
        for id in [
            "id=\"q\"",
            "id=\"rows\"",
            "id=\"allpick\"",
            "id=\"delsel\"",
            "id=\"bulk\"",
        ] {
            let at = h.find(id).unwrap_or_else(|| panic!("{id} 가 없다"));
            assert!(
                at < script_at,
                "{id} 가 스크립트보다 뒤에 있다 — 그 바인딩은 안 붙는다"
            );
        }
    }

    /// **일괄 단추를 단건 핸들러가 집어가면 안 된다**(실사용 결함).
    ///
    /// 일괄 단추는 `class="del"` 을 쓰는데(모양을 맞추려고), 단건 삭제
    /// 핸들러가 `closest('a.del')` 로 **문서 전체의 클릭**을 받는다.
    /// 그래서 "고른 것 지우기" 를 눌러도 단건 쪽이 먼저 `preventDefault`
    /// 하고 그 자리를 확인 UI 로 바꿔 **아무것도 안 지워졌다**.
    ///
    /// 종전 가드는 마크업과 보내는 줄만 봐서 이것을 못 잡았다 — 둘 다
    /// 멀쩡했고 **핸들러끼리 부딪힌 것**이라, 사용자가 쓰기 전까지
    /// 조용했다.
    #[test]
    fn the_single_delete_handler_lets_the_bulk_button_through() {
        let h = render_start(&[], &many(3, "stopped"), &[], "", None);
        let single = h.split("a.del").nth(1).expect("단건 삭제 핸들러가 없다");
        let head: String = single.chars().take(300).collect();
        assert!(
            head.contains("delsel"),
            "단건 핸들러가 일괄 단추를 비켜주지 않는다 — 눌러도 안 지워진다"
        );
    }

    /// **행을 눌러도 골라진다** — 체크박스만 누르게 하면 과녁이 작다.
    #[test]
    fn clicking_the_row_picks_it() {
        let h = render_start(&[], &many(3, "stopped"), &[], "", None);
        // **스크립트 쪽을 짚는다.** `#rows tr` 는 CSS 에도 있어
        // 그것만 보면 JS 를 지워도 통과한다(변이로 밟았다).
        let script = h.split("<script").nth(1).expect("스크립트가 없다");
        assert!(
            script.contains("t.closest('#rows tr')"),
            "행 클릭을 안 받는다 — 체크박스만 과녁이 된다"
        );
        // 링크·단추를 누른 것은 **선택이 아니다** — 안 비키면 "붙기" 를
        // 누를 때마다 선택이 토글된다.
        assert!(
            h.contains("t.closest('a')") && h.contains("t.closest('button')"),
            "행 안의 링크·단추를 안 비킨다 — 누를 때마다 선택이 바뀐다"
        );
    }

    /// **고른 행은 색이 다르다** — 체크박스만으로는 눈에 안 들어온다.
    #[test]
    fn a_picked_row_is_marked() {
        let h = render_start(&[], &many(3, "stopped"), &[], "", None);
        // 색은 **CSS 에**, 켜는 것은 **스크립트에** 있어야 한다 — 한쪽만
        // 있으면 아무 표시도 안 난다. 두 자리를 따로 짚는다.
        let css = h.split("<style").nth(1).expect("CSS 가 없다");
        // ⚠️ **이 창(4000자)은 약점이다**(2026-10-06 실측). 규칙을 위쪽에
        // 더하면 찾던 것이 창 밖으로 밀려 **멀쩡한데 빨간불**이 난다 —
        // 실제로 `details.more` 를 넣었다가 그랬고, 규칙을 아래로 옮겨
        // 풀었다. 고치려면 `</style>` 까지 전부 보는 쪽이 맞다.
        let css_head = &css[..css.find("</style>").expect("CSS 가 안 닫혔다")];
        assert!(
            css_head.contains("#rows tr.on{"),
            "고른 행에 줄 색이 없다 — 켜도 안 보인다"
        );
        let script = h.split("<script").nth(1).expect("스크립트가 없다");
        assert!(
            script.contains("classList.toggle('on'"),
            "고른 행에 표시를 안 켠다 — 색이 있어도 안 붙는다"
        );
    }

    /// 고른 것은 **집합이 쥔다** — 페이징이 숨긴 행의 선택이 날아가면
    /// 사용자는 *"고른 것 중 보이는 것만"* 지우게 된다.
    #[test]
    fn the_selection_is_held_outside_the_dom() {
        let h = render_start(&[], &many(25, "stopped"), &[], "", None);
        assert!(h.contains("var picks={}"), "선택을 담는 집합이 없다");
        // 보내는 쪽은 그 집합에서 뽑아야 한다 — DOM 질의면 숨은 행을 놓친다.
        assert!(
            h.contains("function picked()"),
            "고른 것을 집합에서 안 뽑는다"
        );
        assert!(
            !h.contains("querySelectorAll('.pick:checked')"),
            "DOM 에서 고른 것을 뽑는다 — 페이징이 숨긴 행을 놓친다"
        );
    }

    #[test]
    fn the_session_list_has_search_paging_and_delete() {
        let a = Attachable {
            id: "aaaaaaaa-1111".into(),
            agent: "cc".into(),
            state: "stopped".into(),
            reclaimed: false,
            cwd: Some("/w/proj".into()),
            taken_by: None,
            agent_session_id: None,
            agent_session_name: None,
            remaining: Default::default(),
        };
        let h = render_start(&[], std::slice::from_ref(&a), &[], "", None);

        for (needle, what) in [
            (r##"id="q""##, "검색칸"),
            (r##"id="rows""##, "표 걸이"),
            (r##"<thead>"##, "머리글"),
            (r##"id="count""##, "건수"),
            (r##"id="nomatch""##, "없음 문구"),
        ] {
            assert!(h.contains(needle), "{what}이 없다");
        }
        // 검색 키 — agent·폴더·id 를 **소문자로** 모은다. 없으면 필터가
        // 아무것도 못 거른다(=전부 보인다 = 검색이 없는 것과 같다).
        assert!(
            h.contains(r##"data-k="cc /w/proj aaaaaaaa-1111""##),
            "검색 키가 없거나 모양이 다르다"
        );
        // 삭제 링크 — 표식이 붙기와 **달라야** 한다.
        assert!(h.contains(DELETE_MARK), "삭제 링크가 없다");
        assert_ne!(DELETE_MARK, ATTACH_MARK, "삭제와 붙기가 같은 표식이다");
    }

    /// **도는 세션에는 삭제 링크를 안 낸다.**
    ///
    /// 데몬도 거부하지만(`invalid_state`), 누를 수 있게 두면 사용자는
    /// 눌러 보고 실패한다 — 그 실패가 화면에 안 나타나면 *"안 지워졌다"*
    /// 로만 남는다.
    #[test]
    fn a_running_session_offers_no_delete_link() {
        let mk = |state: &str| Attachable {
            id: "bbbbbbbb-2222".into(),
            agent: "cc".into(),
            state: state.into(),
            reclaimed: false,
            cwd: None,
            taken_by: None,
            agent_session_id: None,
            agent_session_name: None,
            remaining: Default::default(),
        };
        let running = render_start(&[], &[mk("running")], &[], "", None);
        let stopped = render_start(&[], &[mk("stopped")], &[], "", None);

        // ⚠️ **클래스가 아니라 `href` 로 본다.** 종전에는
        // `class="del" href=…` 를 통째로 찾았는데, 단추 모양을 입히며
        // `class="btn danger del"` 이 되자 **멀쩡한 코드가 빨개졌다**
        // (2026-10-02). 보이는 모양은 바뀌어도 **어디로 보내는가**는
        // 그대로다 — 그쪽이 이 시험이 지키려는 것이다.
        let del_link = format!(r##"href="#s=bbbbbbbb-2222&amp;{DELETE_MARK}"##);
        assert!(!running.contains(&del_link), "도는 세션에 삭제 링크가 있다");
        // **양성 대조** — 없는 것만 보면 링크가 아예 안 나가도 통과한다.
        assert!(
            stopped.contains(&del_link),
            "재운 세션에도 삭제 링크가 없다"
        );
    }

    /// **고른 폴더가 프로필 기본값에 안 덮인다**(2026-09-30 실사용 결함).
    ///
    /// # 무슨 일이 있었나
    ///
    /// 스크립트가 로드 직후 `fillCwd()` 를 불러 입력칸을 프로필의
    /// `data-cwd` 로 채웠다. 그런데 폴더 피커로 고른 뒤 다시 그릴 때는
    /// **서버가 이미 그 값을 실어 준다** — 그것을 덮어써 고른 폴더가
    /// 사라졌다. 피커는 제대로 돌았는데(로그로 확인) 화면만 안 바뀌어
    /// *"선택이 입력 안 된다"* 로 보였다.
    ///
    /// 서버가 실어 준 값이 **정본**이다. 비었을 때만 채운다.
    ///
    /// **시작이 실패하면 사유가 화면에 남는다**(2026-09-30 실사용 결함).
    ///
    /// # 왜 이것이 spinner 를 푸나
    ///
    /// 실패하면 폼을 다시 그리는데, 그 HTML 이 **직전과 바이트까지 같으면**
    /// 호스트가 재적재를 건너뛴다(`resync_webview_urls` 의 URL 비교).
    /// 그러면 스크립트가 씌운 spinner 가 그대로 남아 **영영 도는 것처럼**
    /// 보인다 — 실사용에서 `Resource temporarily unavailable` 로 spawn 이
    /// 실패했는데 화면은 계속 "Starting the session..." 이었다.
    ///
    /// 사유를 실으면 문서가 달라져 재적재가 일어나고, 사용자도 **왜**
    /// 안 됐는지 안다 — 두 문제가 한 값으로 풀린다.
    #[test]
    fn a_failed_start_leaves_its_reason_on_the_form() {
        let ok = render_start(&[], &[], &[prof("cc", "claude", &[])], "", None);
        let bad = render_start(
            &[],
            &[],
            &[prof("cc", "claude", &[])],
            "",
            Some("소켓 응답 없음"),
        );

        assert!(bad.contains("소켓 응답 없음"), "사유가 화면에 없다");
        // **낱말이 아니라 속성 자리를 본다** — CSS 규칙이 그 이름을 늘
        // 담고 있어, 문자열만 세면 어느 쪽이든 통과한다.
        assert!(
            bad.contains(r#"<div class="start-err">"#),
            "사유 자리가 없다"
        );
        assert!(
            !ok.contains(r#"<div class="start-err">"#),
            "실패가 아닌데 오류 칸이 있다"
        );

        // **문서가 달라야 재적재가 일어난다.** 같으면 spinner 가 남는다.
        assert_ne!(
            ok, bad,
            "실패해도 HTML 이 같다 — 호스트가 재적재를 건너뛰어 spinner 가 안 걷힌다"
        );
    }

    #[test]
    fn a_picked_folder_is_not_overwritten_by_the_profile_default() {
        let mut a = prof("cc", "claude", &[]);
        a.cwd = Some("/profile/default".into());
        // 피커로 고른 값을 서버가 실어 준 상태.
        let h = render_start(&[], &[], &[a], "/picked/by/user", None);

        assert!(
            h.contains(r##"value="/picked/by/user""##),
            "고른 폴더가 칸에 안 실렸다"
        );
        // **채우기는 조건부여야 한다.** 무조건 부르면 프로필 값이 이긴다.
        assert!(
            h.contains("!cwd.value"),
            "로드 직후 무조건 채운다 — 고른 폴더가 프로필 기본값에 덮인다"
        );
    }

    /// **프로필의 폴더가 화면에 실린다** — 고르면 칸이 채워지게.
    ///
    /// # 이 축은 옮겨졌다(0.1.18)
    ///
    /// 종전에는 폴더 찾기 아래에 프로필들의 폴더를 **단추로** 늘어놓고,
    /// 누르면 `?c=…&agent-cwd=1` 로 폼을 다시 그렸다(서버 왕복 = 문서
    /// 재적재). 지금은 각 `option` 이 자기 폴더를 싣고 **스크립트가**
    /// 칸을 채운다 — 왕복이 없다.
    ///
    /// 축 자체는 같다: *"프로필이 아는 폴더를 사용자가 다시 치지
    /// 않는다"*. 단추 목록만 지우고 이 시험을 없애면 그 축이 통째로 빈다.
    #[test]
    fn each_profile_carries_its_folder_into_the_form() {
        let mut a = prof("cc", "claude", &[]);
        a.cwd = Some("/w/one".into());
        let mut b = prof("cc2", "claude", &[]);
        b.cwd = None;
        let h = render_start(&[], &[], &[a, b], "", None);

        assert!(
            h.contains(r##"data-cwd="/w/one""##),
            "프로필의 폴더가 option 에 안 실렸다 — 고를 방법이 사라진다"
        );
        // 폴더가 없는 프로필은 **빈 값**이다. 없는 것을 빠뜨리면 스크립트가
        // 앞 프로필의 값을 그대로 남겨 **엉뚱한 폴더로 뜬다**.
        assert!(
            h.contains(r##"data-cwd=""##),
            "폴더 없는 프로필에 빈 data-cwd 가 없다"
        );
        // 단추 목록은 **없어야 한다** — 같은 것을 두 군데서 주면
        // 어느 쪽이 정본인지 흐려진다(이것이 이번에 지운 이유다).
        assert!(
            !h.contains("known-cwds"),
            "폴더 단추 목록이 남아 있다 — 채움과 단추가 둘 다 있다"
        );
    }

    /// 경로에 `&`·공백이 있어도 **그 경로 그대로** option 에 실린다.
    ///
    /// HTML 속성이라 `escape` 만 하면 된다(종전에는 URL 이라
    /// `query_encode` 가 필요했다 — 층이 달라졌다).
    #[test]
    fn odd_paths_survive_the_attribute() {
        let mut a = prof("cc", "claude", &[]);
        a.cwd = Some("/w/a b&c".into());
        let h = render_start(&[], &[], &[a], "", None);
        assert!(
            h.contains(r##"data-cwd="/w/a b&amp;c""##),
            "이상한 경로가 속성에서 깨졌다: {}",
            &h[..200.min(h.len())]
        );
    }

    /// 고른 폴더가 **칸에 되실린다** — 안 그러면 누른 것이 사라져 보인다.
    #[test]
    fn the_picked_folder_comes_back_in_the_field() {
        let h = render_start(&[], &[], &[prof("cc", "claude", &[])], "/w/picked", None);
        assert!(
            h.contains(r##"<input id="c" name="c" autocomplete="off" value="/w/picked""##),
            "고른 폴더가 칸에 안 실렸다"
        );
    }

    /// 찾기 단추는 **네 갈래 중 자기 것만** 켠다. 다섯 표식이 한 URL 위에
    /// 있으니 서로 섞이면 엉뚱한 일이 난다(시작·붙기·보내기·고르기·찾기).
    #[test]
    fn browsing_is_its_own_branch() {
        let url = "x?agent-browse=1";
        assert_eq!(parse_browse(url), Some(PickField::Start));
        // 관리 탭의 폴더 칸 — 어느 칸에 넣을지가 함께 온다. 모르는 칸은 연결 탭의 칸이다.
        assert_eq!(
            parse_browse("x?agent-browse=1&pf=pw"),
            Some(PickField::AgentCwd)
        );
        assert_eq!(
            parse_browse("x?agent-browse=1&pf=rp"),
            Some(PickField::RolePath)
        );
        assert_eq!(
            parse_browse("x?agent-browse=1&pf=rs"),
            Some(PickField::RoleScan)
        );
        assert_eq!(
            parse_browse("x?agent-browse=1&pf=zz"),
            Some(PickField::Start)
        );
        assert_eq!(parse_start(url), None, "찾기를 시작으로 읽었다");
        assert_eq!(parse_cwd_pick(url), None, "찾기를 고르기로 읽었다");
        assert_eq!(parse_input(url), None, "찾기를 메시지로 읽었다");
        assert_eq!(parse_attach(url), None, "찾기를 붙기로 읽었다");
    }

    /// 거꾸로도 갈린다 — 다른 갈래를 찾기로 읽으면 피커가 헛되이 열린다.
    #[test]
    fn other_branches_are_not_browsing() {
        for url in [
            "x?a=cc&agent-start=1",
            "x?c=%2Ftmp&agent-cwd=1",
            "x?t=hi&agent-send=1",
        ] {
            assert_eq!(parse_browse(url), None, "{url} 을 찾기로 읽었다");
        }
    }

    /// **무엇을 눌러야 끝나는지 화면에 적는다.**
    ///
    /// 피커를 열어 놓고 확정하는 법을 모르면 그 자리에서 막힌다 —
    /// 파일을 고르려 해도 안 골리기 때문이다(폴더 모드).
    ///
    /// 종전 문구는 *"그 폴더의 파일을 하나 고르면 된다"* 였다. 그때는
    /// 디렉토리 모드가 없어 **파일의 부모**를 썼기 때문인데, 0.1.9 에서
    /// 폴더를 직접 고르게 되면서 거짓이 됐다.
    ///
    /// **가드가 옛 문구를 붙들고 있었다** — 화면을 고쳐도 이 시험이
    /// 빨간불이 되어 되돌리게 만든다. 문구를 바꿀 때 가드도 같이 본다.
    #[test]
    fn the_browse_button_says_how_to_finish() {
        let h = render_start(&[], &[], &[], "", None);
        assert!(h.contains("이 폴더 선택"), "확정하는 법 안내가 없다");
        // 옛 우회 문구가 되살아나면 red — 그것은 더 이상 사실이 아니다.
        assert!(
            !h.contains("파일을 하나 고르면"),
            "폴더 모드인데 *파일을 고르라* 고 안내한다"
        );
    }

    /// 찾기 단추는 **명부가 비어도** 있다 — 단추가 하나도 없을 때
    /// 폴더를 정할 유일한 길이다.
    #[test]
    fn the_browse_button_is_there_even_without_a_roster() {
        let h = render_start(&[], &[], &[], "", None);
        assert!(h.contains("선택…"), "명부가 비니 찾기 단추가 사라졌다");
        assert!(h.contains(BROWSE_MARK), "찾기 표식이 없다");
    }

    /// 폴더 단추는 **시작 요청이 아니다** — 눌러도 세션이 안 뜬다.
    #[test]
    fn a_folder_pick_is_not_a_start_request() {
        let url = "x?c=%2Fw%2Fone&agent-cwd=1";
        assert_eq!(parse_cwd_pick(url), Some("/w/one".into()));
        assert_eq!(parse_start(url), None, "폴더 고르기를 시작으로 읽었다");
        assert_eq!(parse_input(url), None, "폴더 고르기를 메시지로 읽었다");
        assert_eq!(parse_attach(url), None, "폴더 고르기를 붙기로 읽었다");
    }

    /// 거꾸로도 갈린다 — 시작 요청을 폴더 고르기로 읽으면 폼만 다시 그리고
    /// **세션이 안 뜬다**.
    #[test]
    fn a_start_request_is_not_a_folder_pick() {
        assert_eq!(parse_cwd_pick("x?a=cc&c=%2Ftmp&agent-start=1"), None);
        assert_eq!(parse_cwd_pick("x?c=%2Ftmp"), None, "표식 없이 읽혔다");
        assert_eq!(parse_cwd_pick("x?c=&agent-cwd=1"), None, "빈 폴더가 읽혔다");
    }

    /// **env 를 함께 적는다** — 이름만으로는 `cc` 와 `cc-sdk` 가 무엇이
    /// 다른지 알 수 없다. 그 둘을 가르는 것이 env 다.
    #[test]
    fn each_profile_shows_the_env_it_carries() {
        let h = render_start(
            &[],
            &[],
            &[prof("cc", "claude", &[("CLAUDE_CONFIG_DIR", "/p/dev")])],
            "",
            None,
        );
        assert!(h.contains("CLAUDE_CONFIG_DIR"), "env 이름이 없다");
        assert!(
            h.contains("/p/dev"),
            "env 값이 없다 — 어느 프로필인지 못 가른다"
        );
    }

    /// 명부를 못 읽으면 **직접 입력으로 돌아간다** — 화면이 비지 않는다.
    #[test]
    fn without_a_roster_the_form_still_works() {
        let h = render_start(&["cc".to_string()], &[], &[], "", None);
        assert!(h.contains(r#"name="a""#), "직접 입력칸이 사라졌다");
        assert!(h.contains(">cc</a>"), "도는 세션에서 모은 단추도 없다");
    }

    /// 입력칸이 쉘과 같은 편집 키를 받는다 — Home/End 는 줄 처음·끝, PageUp/PageDown 은 대화 스크롤.
    /// 빠지면 macOS 에서 그 키의 기능 문자가 깨진 글자로 들어간다(실측 2026-10-22).
    #[test]
    fn the_input_takes_the_shell_editing_keys() {
        let c = Convo {
            session_id: Some("s".into()),
            ..Default::default()
        };
        let h = render(&c, false);
        for want in [
            "k==='Home'",
            "k!=='End'",
            "k==='PageUp'",
            "setSelectionRange",
            "lg.scrollTop+=",
        ] {
            assert!(h.contains(want), "입력칸 키 처리에 {want} 가 없다");
        }
    }

    /// 입력 히스토리 — 보낸 말을 오래된 순으로, 이어진 같은 말은 하나로, 빈 말은 빼고, 대기 칸까지.
    #[test]
    fn the_input_history_is_what_this_tab_sent() {
        let turn = |sent: &str| Turn {
            sent: sent.into(),
            got: String::new(),
            error: None,
            pending: false,
            at: None,
        };
        let c = Convo {
            turns: vec![
                turn("ls"),
                turn("ls"),
                turn(""),
                turn("</script>x"),
                turn("ls"),
            ],
            queued: vec!["다음 말".into()],
            ..Default::default()
        };
        let h = input_history(&c);
        // `<` 는 하나도 남지 않는다 — 전부 유니코드 이스케이프로 바뀐다.
        assert!(!h.contains('<') && h.contains("u003c/script>x"), "{h}");
        let v: Vec<String> = serde_json::from_str(&h).expect("JSON");
        assert_eq!(v, vec!["ls", "</script>x", "ls", "다음 말"]);
        let many = Convo {
            turns: (0..HISTORY_MAX + 5).map(|i| turn(&i.to_string())).collect(),
            ..Default::default()
        };
        let v: Vec<String> = serde_json::from_str(&input_history(&many)).expect("JSON");
        assert_eq!(v.len(), HISTORY_MAX);
        assert_eq!(v[0], "5", "오래된 것부터 버려야 한다");
        // 대화창 문서에 실린다.
        assert!(
            render(
                &Convo {
                    session_id: Some("s".into()),
                    ..c
                },
                false
            )
            .contains(r#"var hist = ["ls""#)
        );
    }

    /// 접힌 칸은 **전부** 제출에 실린다 — 칸만 더하고 제출 목록에 빠뜨리면 파서에만 있고 전송은 안 된다
    /// (모델 · 이름이 그랬고, 권한 모드도 처음에 그랬다).
    #[test]
    fn every_folded_start_field_is_submitted() {
        let h = render_start(&[], &[], &[], "", None);
        let extra = h
            .split("var extra=[")
            .nth(1)
            .and_then(|s| s.split("];").next())
            .expect("제출 목록");
        for id in ["m", "n", "ad", "pm"] {
            assert!(h.contains(&format!(r#"name="{id}""#)), "{id} 칸이 없다");
            assert!(
                extra.contains(&format!("['{id}','{id}']")),
                "{id} 칸이 제출에 안 실린다"
            );
        }
        assert_eq!(
            parse_start("x?a=cc&pm=plan&agent-start=1")
                .and_then(|f| f.permission_mode)
                .as_deref(),
            Some("plan")
        );
    }

    /// 행의 칸 순서 — 상태 · 프로필 · 폴더 · 남은 일 · supervisor id · 에이전트 세션 id(이름) · 붙기/삭제(한 칸).
    #[test]
    fn a_row_shows_the_agent_session_and_one_action_cell() {
        let a = Attachable {
            id: "sup-1111".into(),
            state: "stopped".into(),
            agent: "dev".into(),
            reclaimed: true,
            cwd: Some("/w/proj".into()),
            taken_by: None,
            agent_session_id: Some("conv-2222".into()),
            agent_session_name: Some("ideabank-33".into()),
            remaining: Default::default(),
        };
        let h = render_start(&[], std::slice::from_ref(&a), &[], "", None);
        let row = h
            .split("<tr data-k=")
            .nth(1)
            .and_then(|r| r.split("</tr>").next())
            .expect("행이 없다");
        let at = |needle: &str| {
            row.find(needle)
                .unwrap_or_else(|| panic!("{needle} 이 없다: {row}"))
        };
        assert!(at("dev") < at("/w/proj") && at("/w/proj") < at("sup-1111"));
        assert!(at("sup-1111") < at("conv-2222") && at("conv-2222") < at("(ideabank-33)"));
        assert_eq!(row.matches("<td").count(), 9, "칸 수가 다르다: {row}");
        let acts = &row[at(r#"<td class="acts">"#)..];
        assert!(
            acts.contains("agent-attach=1") && acts.contains("agent-del=1"),
            "붙기·삭제가 한 칸에 없다: {acts}"
        );
        // 검색은 에이전트 세션 id 와 이름으로도 걸린다.
        assert!(
            row.starts_with(r#""dev /w/proj sup-1111 conv-2222 ideabank-33""#),
            "{row}"
        );
        // 이름을 모르면 id 만, id 도 없으면 `-`.
        let bare = Attachable {
            agent_session_name: None,
            remaining: Default::default(),
            ..a.clone()
        };
        let h = render_start(&[], std::slice::from_ref(&bare), &[], "", None);
        assert!(h.contains("conv-2222") && !h.contains("class=\"aname\""));
    }

    /// 기존 세션이 **목록으로** 보인다 — id 를 손으로 옮겨 적지 않는다.
    #[test]
    fn existing_sessions_are_listed_to_attach() {
        let h = render_start(&[], &[att("aaaaaaaa-1", "running", false)], &[], "", None);
        assert!(h.contains("세션 목록"), "목록 절이 없다");
        assert!(h.contains("aaaaaaaa"), "세션 id 가 없다");
        assert!(h.contains("이 탭에서 열기"), "여는 길이 없다");
    }

    /// 폴더를 함께 보여 준다 — 같은 agent 로 띄운 세션이 여럿이면 **이것이
    /// 유일하게 가르는 값**이다(id 8자리는 안 외워진다).
    #[test]
    fn the_list_shows_which_folder_each_session_runs_in() {
        let mut a = att("aaaaaaaa-1", "running", false);
        a.cwd = Some("/Users/me/project".into());
        let h = render_start(&[], &[a], &[], "", None);
        assert!(h.contains("/Users/me/project"), "폴더가 안 보인다");
    }

    /// **폴더 없음과 "agent 설정을 따른다" 는 다르다.**
    ///
    /// 그쪽은 오버라이드가 있을 때만 `cwd` 를 싣는다(키 자체가 없다). 빈 칸으로
    /// 두면 *"폴더가 없다"* 로 읽혀, 사용자가 어디서 도는지 모른다고 여긴다.
    #[test]
    fn a_session_without_an_override_says_it_follows_the_agent() {
        let h = render_start(&[], &[att("bbbbbbbb-2", "running", false)], &[], "", None);
        // **가르는 낱말로 단언한다.** `"agent 설정"` 만 세면 위쪽 입력칸의
        // placeholder("비우면 agent 설정을 따른다")가 늘 담고 있어 **변이가
        // 통과한다**(실제로 그랬다). 그 칸에만 붙는 class 를 본다.
        assert!(
            h.contains(r#"<span class="inherit">"#),
            "설정을 따른다는 표시가 없다 — 빈 칸이면 '폴더가 없다' 로 읽힌다"
        );
    }

    /// 목록도 **세 상태를 가른다** — 도는 중 / 재워짐 / 죽음.
    #[test]
    fn the_list_tells_the_three_states_apart() {
        let h = render_start(
            &[],
            &[
                att("a1", "running", false),
                att("b2", "stopped", true),
                att("c3", "failed", false),
                att("d4", "stopped", false),
                att("e5", "weird_state", false),
            ],
            &[],
            "",
            None,
        );
        // 상태는 색만으로 가르지 않는다 — 글이 늘 함께 있고, 데몬 값은 화면 언어로 옮긴다.
        assert!(h.contains(r#"<span class="dot run"></span>실행 중"#));
        assert!(h.contains(r#"<span class="dot slept"></span>재워짐"#));
        assert!(
            h.contains(r#"<span class="dot dead"></span>실패"#),
            "죽은 것의 사유가 사라졌다"
        );
        assert!(
            h.contains(r#"<span class="dot dead"></span>중지됨"#),
            "stopped 가 번역되지 않았다"
        );
        assert!(!h.contains(">stopped<"), "영어 상태가 남았다");
        assert!(
            h.contains("weird_state"),
            "모르는 상태를 지웠다 — 데몬 값을 그대로 보여야 한다"
        );
    }

    /// 목록 한 줄에 **남은 일**이 보인다 — 결정 대기 · 응답 대기 · 미커밋 · 마지막 활동.
    #[test]
    fn the_list_shows_what_is_left_per_session() {
        let mut busy = att("a1", "stopped", false);
        busy.remaining = crate::remaining::Remaining {
            questions: Some(2),
            asking: true,
            dirty: Some(3),
            idle_secs: Some(7200),
        };
        let h = render_start(&[], &[busy, att("b2", "stopped", false)], &[], "", None);
        for want in ["결정 2", "응답 대기", "미커밋 3", "2시간 전"] {
            assert!(h.contains(want), "{want} 가 목록에 없다");
        }
        assert_eq!(
            h.matches(r#"<td class="rem">"#).count(),
            2,
            "모르는 행도 칸은 낸다(`-`) — 칸이 빠지면 열이 어긋난다"
        );
    }

    /// 붙을 것이 없으면 **그렇다고 적는다** — 빈 표를 주지 않는다.
    #[test]
    fn an_empty_list_says_so() {
        let h = render_start(&[], &[], &[], "", None);
        assert!(h.contains("열 수 있는 세션이 없습니다"));
    }

    /// 붙기 요청을 읽는다.
    #[test]
    fn an_attach_request_carries_the_session_id() {
        assert_eq!(
            parse_attach("about:blank?s=abc-123&agent-attach=1").as_deref(),
            Some("abc-123")
        );
    }

    /// 붙기·시작·보내기가 **서로 안 섞인다**.
    ///
    /// 표식이 같으면 붙기가 새 세션을 띄우거나 첫 메시지로 나간다.
    #[test]
    fn attach_start_and_send_do_not_overlap() {
        let attach = "x?s=abc&agent-attach=1";
        let start = "x?a=cc&agent-start=1";
        let send = "x?t=hi&agent-send=1";

        assert!(parse_attach(attach).is_some());
        assert_eq!(parse_start(attach), None, "붙기를 시작으로 읽었다");
        assert_eq!(parse_input(attach), None, "붙기를 메시지로 읽었다");

        assert_eq!(parse_attach(start), None, "시작을 붙기로 읽었다");
        assert_eq!(parse_attach(send), None, "메시지를 붙기로 읽었다");
    }

    /// 아는 agent 는 단추로 놓는다 — 흔한 경우를 덜어 준다.
    #[test]
    fn known_agents_become_shortcuts() {
        let h = render_start(
            &["cc".to_string(), "pi-dev".to_string()],
            &[],
            &[],
            "",
            None,
        );
        assert!(h.contains(">cc</a>"), "단추가 없다");
        assert!(h.contains(">pi-dev</a>"));
    }
}

/// 재시작을 건너 이 표면을 되살릴 **최소 정보**.
///
/// # 왜 필요한가
///
/// 탭과 세션의 짝은 `surface.meta` 에 있는데, 호스트는 복원 직후
/// **live 가 아닌 Surface scope 를 전부 지운다**(`impl_workspace.rs:383`
/// `purge_dead_surfaces`). `surface_id` 는 **매 실행 재발급**되므로
/// (같은 파일 348행) 옛 id 에 달린 짝은 살아남지 못한다.
///
/// 그래서 짝을 **레이아웃 스냅샷에도** 싣는다 — 이것은 호스트가
/// 레이아웃 파일로 영속하고 복원 때 `restore_surface` 의 `data` 로
/// 돌려준다.
///
/// **대화 내용은 안 싣는다.** 그것은 데몬이 들고 있고
/// (`session.output`), 여기 실으면 레이아웃 파일이 턴마다 커진다.
/// 실어야 할 것은 *"어느 세션이었나"* 하나다.
pub fn snapshot_of(session_id: Option<&str>) -> serde_json::Value {
    match session_id {
        // `open_session_surface` 가 읽는 이름과 **같은 키**여야 한다 —
        // 그쪽이 `session_id` 로 기존 세션에 붙는 갈래를 이미 갖고 있다.
        Some(id) => serde_json::json!({ "session_id": id }),
        // 짝이 없으면 빈 채로 둔다 — 복원이 시작 폼을 그린다.
        None => serde_json::json!({}),
    }
}

/// 스냅샷에 **대화까지** 싣는다(R4 · 2026-09-25).
///
/// # 왜 데몬에 안 맡기나
///
/// 실측: `session.output` 은 **답만** 들고 질문이 없고, 그 꼬리는
/// 메모리 맵이라 데몬 재기동에 사라진다(200줄 상한). 대화를 재구성할
/// 수 없다 — 이 탭이 무엇을 보여 주고 있었는지는 **우리만 안다**.
///
/// **좌표와 다른 축이다.** 좌표(`session_id`)는 *"어느 세션인가"* 라
/// 데몬이 정본이고, 턴은 *"이 탭의 화면"* 이라 plugin 이 정본이다.
///
/// **빈 대화는 칸을 안 만든다** — 레이아웃 파일에 빈 배열이 쌓이는
/// 것을 막는다.
pub fn snapshot_with_turns(session_id: Option<&str>, turns: &[Turn]) -> serde_json::Value {
    let mut v = snapshot_of(session_id);
    if turns.is_empty() {
        return v;
    }
    let rows: Vec<serde_json::Value> = turns
        .iter()
        .map(|t| {
            serde_json::json!({
                "sent": t.sent,
                "got": t.got,
                // 실패를 삼키지 않는다 — 답이 안 온 것과 실패한 것은 다르다.
                "error": t.error,
                "at": t.at,
            })
        })
        .collect();
    if let Some(o) = v.as_object_mut() {
        o.insert("turns".to_string(), serde_json::Value::Array(rows));
    }
    v
}

/// 스냅샷에서 대화를 되읽는다.
///
/// **모양이 틀리면 빈 대화다** — 크래시가 아니라. 레이아웃 파일은
/// 옛 판이 남아 있을 수 있고(턴이 없던 시절), 거기서 죽으면 **탭이
/// 통째로 안 열린다**.
pub fn turns_from_snapshot(snap: &serde_json::Value) -> Vec<Turn> {
    let Some(rows) = snap.get("turns").and_then(serde_json::Value::as_array) else {
        return Vec::new();
    };
    rows.iter()
        .filter_map(|r| {
            Some(Turn {
                // `sent` 가 없으면 그 턴은 못 그린다 — 통째로 버린다.
                sent: r.get("sent")?.as_str()?.to_string(),
                got: r
                    .get("got")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                //  **복원된 턴은 대기 중이 아니다.** 그 워커는 이미
                // 사라졌으므로, 대기로 두면 영영 도는 점 셋이 남는다.
                pending: false,
                at: r.get("at").and_then(serde_json::Value::as_i64),
                error: r
                    .get("error")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_string),
            })
        })
        .collect()
}

#[cfg(test)]
mod snapshot_tests {
    use super::*;

    /// 이어진 세션은 **스냅샷에 실린다** — 안 실으면 재시작 후 그 탭이
    /// 시작 폼으로 떨어진다.
    #[test]
    fn a_linked_session_is_carried_in_the_snapshot() {
        let v = snapshot_of(Some("abc-123"));
        assert_eq!(v["session_id"], "abc-123");
    }

    /// **키 이름이 `open_session_surface` 와 같아야 한다.** 다르면
    /// 복원이 그 값을 못 읽고 **조용히 시작 폼**을 그린다 — 오류가 없다.
    #[test]
    fn the_key_is_the_one_the_restore_path_reads() {
        let v = snapshot_of(Some("x"));
        let keys: Vec<&str> = v
            .as_object()
            .expect("객체")
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(keys, vec!["session_id"], "복원이 읽는 키와 다르다");
    }

    /// 짝이 없으면 **빈 객체** — 복원이 시작 폼을 그린다.
    #[test]
    fn without_a_session_the_snapshot_is_empty() {
        let v = snapshot_of(None);
        assert_eq!(v, serde_json::json!({}));
        assert!(v.get("session_id").is_none(), "없는 짝을 실었다");
    }
}

#[cfg(test)]
mod spec_conformance {
    //! 사용자 문서(agent-supervisor 저장소의 supervisor plugin 가이드,
    //! "탭에서 직접" 절)가 **약속한 것**이 실제로 나오는지 대조한다.
    //!
    //! 단위 시험은 각 조각을 보지만, 그 조각이 **문서가 말한 대로인지**는
    //! 안 본다. 문서가 먼저 늙는 것이 이 프로젝트의 반복 함정이라
    //! (`spec-figures-aged-out-of-source` 5회), 약속을 코드로 고정한다.

    use super::*;

    fn prof(
        name: &str,
        kind: &str,
        cwd: Option<&str>,
        env: &[(&str, &str)],
    ) -> crate::agents::AgentProfile {
        crate::agents::AgentProfile {
            name: name.into(),
            kind: kind.into(),
            cwd: cwd.map(str::to_string),
            env: env
                .iter()
                .map(|(k, v)| ((*k).into(), (*v).into()))
                .collect(),
            ..Default::default()
        }
    }

    /// 문서: *"agent 프로필 — select box, 등록된 프로필이 kind 로 묶여
    /// **전부** 나온다. 각 항목에 그 프로필의 **환경변수가 함께** 적힌다"*
    #[test]
    fn the_agent_field_is_a_select_grouped_by_kind_with_env() {
        let roster = [
            prof("cc", "claude", None, &[("CLAUDE_CONFIG_DIR", "/p/dev")]),
            prof("cc-sdk", "claude", None, &[("CLAUDE_CONFIG_DIR", "/p/sdk")]),
            prof("pi-dev", "pi", None, &[]),
        ];
        let h = render_start(&[], &[], &roster, "", None);

        assert!(
            h.contains(r##"<select id="a" name="a""##),
            "select 가 아니다"
        );
        assert!(
            h.contains(r##"<optgroup label="claude">"##),
            "claude 묶음이 없다"
        );
        assert!(h.contains(r##"<optgroup label="pi">"##), "pi 묶음이 없다");
        // **전부** — 하나라도 빠지면 고를 수 없다.
        for p in &roster {
            assert!(
                // **끝을 단정하지 않는다** — `option` 에 속성이 더 붙을 수
                // 있다(0.1.18 이 `data-cwd` 를 더했고 이 단정이 깨졌다).
                h.contains(&format!(r##"<option value="{}""##, p.name)),
                "프로필 {} 이 목록에 없다",
                p.name
            );
        }
        // env 가 라벨에 있어야 cc 와 cc-sdk 를 가른다.
        assert!(
            h.contains("/p/dev") && h.contains("/p/sdk"),
            "env 가 안 적혀 둘을 못 가른다"
        );
    }

    /// 문서: *"작업 디렉토리 — 직접 치거나, 프로필이 쓰는 폴더를 눌러
    /// 넣거나, 폴더 찾기… 로 고른다. **비우면 agent 설정을 따른다**"*
    #[test]
    fn the_cwd_field_offers_all_three_ways_the_doc_promises() {
        let roster = [prof("cc", "claude", Some("/w/one"), &[])];
        let h = render_start(&[], &[], &roster, "", None);

        assert!(
            h.contains(r##"<input id="c" name="c""##),
            "직접 치는 칸이 없다"
        );
        assert!(h.contains("/w/one"), "프로필이 쓰는 폴더 단추가 없다");
        assert!(h.contains("선택…"), "찾기가 없다");
        assert!(
            h.contains("비우면 에이전트 설정을 따릅니다"),
            "비웠을 때의 뜻이 안 적혀 있다"
        );
    }

    /// 문서: *"그 아래에 **이미 있는 세션에 붙기** 목록이 나란히 있다 —
    /// 세션 id 를 **손으로 옮겨 적지 않아도** 된다"*
    #[test]
    fn running_sessions_are_listed_so_no_id_is_typed_by_hand() {
        let att = Attachable {
            id: "aaaaaaaa-1111".into(),
            agent: "cc".into(),
            state: "running".into(),
            reclaimed: false,
            cwd: Some("/w/proj".into()),
            taken_by: None,
            agent_session_id: None,
            agent_session_name: None,
            remaining: Default::default(),
        };
        let h = render_start(&[], &[att], &[], "", None);
        assert!(h.contains("세션 목록"), "그 절이 없다");
        assert!(h.contains("aaaaaaaa"), "세션이 안 보인다");
        assert!(h.contains("이 탭에서 열기"), "누를 자리가 없다");
    }

    /// 문서: *"확장자 필터를 **안 걸어 둔 것도 그래서다** — 걸면 그 확장자
    /// 파일이 없는 폴더를 고를 수 없다"*
    #[test]
    fn the_picker_asks_for_no_extension_filter_as_documented() {
        let p = crate::folder_pick::trigger_params(1, None, "");
        assert_eq!(
            p["filters"].as_array().map(Vec::len),
            Some(0),
            "필터를 걸면 그 확장자가 없는 폴더를 못 고른다"
        );
    }

    /// 문서: *"프로필은 **고르기만** 한다. 추가·수정은 CLI 의 몫이다"*
    ///
    /// 폼에 편집 수단이 생기면 같은 설정을 두 곳에서 관리하게 된다.
    ///
    /// ⚠️ **세는 것을 바꿨다**(0.1.51). 종전에는 *"입력칸이 하나뿐"* 으로
    /// 셌는데, 그러면 **세션당 값**을 더해도 걸린다(model·name·첫 메시지 —
    /// 그 셋은 프로필을 고치지 않는다). 숫자를 올리면 가드가 헐거워지니,
    /// **허용 목록**으로 바꾼다 — 모르는 칸이 생기면 그때 걸린다.
    ///
    /// 프로필 편집은 **관리 절**(`manage`, 문서 끝의 `id="manage"`)에만 있다 — 사용자가 시작 화면에서
    /// 프로필 · 역할을 관리하기로 정했다(2026-10-30). 시작 폼 자체(관리 절 앞)는 여전히 세션당 값만 받는다.
    #[test]
    fn the_form_offers_no_way_to_edit_profiles() {
        let page = render_start(&[], &[], &[prof("cc", "claude", None, &[])], "", None);
        let cut = page
            .find(r#"id="manage""#)
            .expect("관리 절이 없다 — 프로필을 고칠 자리가 화면에 없다");
        assert!(
            page[cut..].contains(crate::manage::PROFILE_SAVE),
            "관리 절에 프로필 저장이 없다"
        );
        let h = &page[..cut];
        // 이 폼이 받는 것은 **세션당 값**뿐이다. 프로필에 속한 것
        // (env·kind·바이너리 경로)은 여기서 못 고친다.
        // `ad`(이어받을 좌표)도 **세션당 값**이다 — 어느 대화를 이어서
        // 띄울지는 그 세션 하나의 성질이고, 프로필(env·kind·경로)은
        // 그대로다. 목록에 더할 때는 **그것이 왜 세션당 값인지**를
        // 적는다. 안 적으면 다음 사람이 프로필 칸도 같은 자리에 넣는다.
        let allowed = ["c", "m", "n", "p", "ad"];
        let ids: Vec<&str> = h
            .match_indices(r##"<input id=""##)
            .map(|(i, m)| {
                let rest = &h[i + m.len()..];
                &rest[..rest.find('"').unwrap_or(0)]
            })
            .collect();
        // 분모를 단언한다 — 칸을 하나도 못 찾았으면 "모르는 칸 0건" 은
        // 통과가 아니라 아무것도 안 본 것이다.
        assert!(
            !ids.is_empty(),
            "입력칸을 하나도 못 찾았다 — 세는 방식이 깨졌다"
        );
        let unknown: Vec<&&str> = ids.iter().filter(|i| !allowed.contains(i)).collect();
        assert!(
            unknown.is_empty(),
            "모르는 입력칸이 생겼다(프로필 편집?): {unknown:?} / 전체 {ids:?}"
        );
        assert!(h.contains("profile-set"), "고치는 법 안내가 없다");
    }
}

#[cfg(test)]
mod reopen_tests {
    //! **닫은 탭 되살리기**(Ctrl+Shift+T · R3)와 **재시작 복원**(N26)은
    //! 호스트 쪽 경로가 다르다 — `ClosedItem` vs 레이아웃 파일.
    //!
    //! 그런데 **우리 쪽 진입점은 같다**: 호스트가 둘 다
    //! `(def.snapshot)` 으로 담고 `(def.restore)` 로 되돌린다
    //! (`snapshot_fn_for` · `rebuild_surface` 의 `ClosedPanel::Generic` 갈래).
    //!
    //! ⇒ 스냅샷이 세션을 실으면 **두 경로가 함께 산다**. 그 불변식을
    //! 여기서 고정한다 — 한쪽만 고치면 다른 쪽이 조용히 빠진다.

    use super::*;

    /// **대화가 스냅샷을 타고 돌아온다**(R4).
    ///
    /// # 왜 데몬에 안 맡기나
    ///
    /// 실측(2026-09-25): `session.output` 은 **답만** 들고 질문이 없다
    /// (두 턴 뒤 `["2","6"]` — 내가 보낸 `1+1`·`3+3` 이 없다). 게다가
    /// `output_tail` 은 **메모리 맵**이라 데몬 재기동에 사라지고 200줄
    /// 상한이 있다. ⇒ 대화 재구성이 불가능하다.
    ///
    /// **좌표와 다른 축이다** — 좌표는 *"어느 세션인가"*(데몬이 안다)
    /// 이고 턴은 *"이 탭이 무엇을 보여 주고 있었나"*(우리만 안다)다.
    #[test]
    fn the_conversation_rides_the_snapshot() {
        let turns = vec![
            Turn {
                sent: "안녕".into(),
                got: "반가워".into(),
                error: None,
                pending: false,
                at: None,
            },
            Turn {
                sent: "1+1".into(),
                got: String::new(),
                error: Some("데몬 없음".into()),
                pending: false,
                at: None,
            },
        ];
        let snap = snapshot_with_turns(Some("s-1"), &turns);

        let back = turns_from_snapshot(&snap);
        assert_eq!(back.len(), 2, "턴이 사라졌다");
        assert_eq!(back[0].sent, "안녕");
        assert_eq!(back[0].got, "반가워");
        // **실패도 남는다** — 답이 안 온 것과 실패한 것은 다르다.
        assert_eq!(back[1].error.as_deref(), Some("데몬 없음"));
        // 세션은 그대로 실린다(N26 계약).
        assert_eq!(snap["session_id"], "s-1");
    }

    /// 턴이 없으면 **칸을 안 만든다** — 빈 배열도 안 싣는다.
    #[test]
    fn an_empty_conversation_adds_no_field() {
        let snap = snapshot_with_turns(Some("s-1"), &[]);
        assert!(snap.get("turns").is_none(), "빈 대화가 칸을 만들었다");
        assert!(turns_from_snapshot(&snap).is_empty());
    }

    /// 모양이 틀린 스냅샷은 **빈 대화**로 읽는다 — 화면이 비지 않게.
    #[test]
    fn a_malformed_snapshot_yields_no_turns_not_a_crash() {
        for bad in [
            serde_json::json!({}),
            serde_json::json!({ "turns": "문자열" }),
            serde_json::json!({ "turns": [ { "sent": 1 } ] }),
        ] {
            assert!(
                turns_from_snapshot(&bad).is_empty(),
                "{bad} 에서 턴이 나왔다"
            );
        }
    }

    /// 되살리기와 재시작이 **같은 값**을 받는다.
    #[test]
    fn reopen_and_restart_carry_the_same_session() {
        let snap = snapshot_of(Some("sess-keep"));
        // 호스트는 이 값을 `ClosedPanel::Generic.snapshot` 에도,
        // 레이아웃 파일에도 **그대로** 넣는다. 우리가 갈라 담지 않는다.
        assert_eq!(snap["session_id"], "sess-keep");

        // 복원 쪽이 읽는 키와 같아야 한다(`open_session_surface` 의 `field`).
        let back = snap.get("session_id").and_then(serde_json::Value::as_str);
        assert_eq!(back, Some("sess-keep"), "되살리기가 세션을 못 읽는다");
    }

    /// **세션이 없으면 빈 스냅샷** — 되살린 탭이 시작 폼을 그린다.
    ///
    /// 그 경우 `ClosedPanel::Generic` 은 여전히 만들어진다(kind 가 있으므로).
    /// 빈 객체를 내는 것과 `None` 을 내는 것은 다르다 — `None` 이면 호스트가
    /// **그 탭을 되살릴 수 없는 것**으로 보고 버린다.
    #[test]
    fn a_tab_with_no_session_is_still_restorable() {
        let snap = snapshot_of(None);
        assert!(snap.is_object(), "빈 스냅샷이 객체가 아니면 탭이 버려진다");
        assert!(snap.get("session_id").is_none());
    }
    /// WebKit 이 주는 **실물 모양**을 읽는다 — `%23`(2026-09-28 실측).
    ///
    /// base 가 `about:blank` 라 WebKit 이 fragment 를 합칠 때 인코딩한다:
    /// `about:blank%23c=%2Ftmp&agent-cwd=1`. `#` 로만 가르면 이 모양을
    /// 못 읽고 단추가 **조용히 아무 일도 안 한다**.
    /// **폼 제출 URL 끝의 `%23` 는 종결자다** — 구분자가 아니다(2026-09-28).
    ///
    /// 폼이 `action="#"` 라 제출하면 `?a=…&agent-start=1%23` 로 온다.
    /// fragment 를 먼저 보면 그 뒤(빈 문자열)를 질의로 읽어 **시작 단추가
    /// 죽는다** — 실측으로 흰 화면을 밟았다.
    #[test]
    fn a_submitted_form_url_is_read_even_with_a_trailing_fragment() {
        let submit = "about:blank?a=cc&c=%2FUsers%2Fme%2Fdev&agent-start=1%23";
        assert_eq!(
            parse_start(submit),
            Some(StartForm {
                agent: "cc".into(),
                cwd: Some("/Users/me/dev".into()),
                ..Default::default()
            }),
            "제출이 안 읽힌다 — 시작 단추가 죽고 화면이 하얘진다"
        );
        // 날것 `#` 꼬리도 같다.
        assert!(parse_start("x?a=cc&agent-start=1#").is_some());
    }

    #[test]
    fn the_encoded_fragment_webkit_actually_sends_is_read() {
        let real = "about:blank%23c=%2FUsers%2Fme%2Fdev%20x&agent-cwd=1";
        assert_eq!(
            parse_cwd_pick(real),
            Some("/Users/me/dev x".to_string()),
            "WebKit 실물 모양(%23)을 못 읽는다 — 단추가 조용히 죽는다"
        );
        // 날것 `#` 도 받는다(다른 백엔드·미래 대비).
        assert_eq!(
            parse_cwd_pick("about:blank#c=%2Ftmp&agent-cwd=1"),
            Some("/tmp".to_string())
        );
        // 종전 `?` 모양도 계속 읽는다 — 폼 제출이 그 모양이다.
        assert_eq!(
            parse_cwd_pick("x?c=%2Ftmp&agent-cwd=1"),
            Some("/tmp".to_string())
        );
    }

    /// **단추는 fragment 로 간다** — `?` 로 되돌아가면 화면이 깜빡인다.
    #[test]
    fn the_buttons_use_fragments_so_the_page_is_not_reloaded() {
        let h = render_start(&[], &[], &[], "", None);
        assert!(h.contains(r##"href="#"##), "단추가 fragment 를 안 쓴다");
        assert!(
            !h.contains(r##"<a href="?"##),
            "단추가 쿼리로 간다 — WebKit 이 문서를 버려 페이지가 깜빡인다"
        );
    }
}

#[cfg(test)]
mod start_fields_tests {
    use super::{StartForm, parse_start, render_start};

    fn prof(name: &str) -> crate::agents::AgentProfile {
        crate::agents::AgentProfile {
            name: name.into(),
            kind: "claude".into(),
            cwd: None,
            env: Default::default(),
            ..Default::default()
        }
    }

    /// **폼이 세션당 값 둘을 받는다**(모델·이름 · 0.1.56).
    ///
    /// 매니페스트는 `preset_fields` 로 이 셋을 처음부터 선언했고 데몬도
    /// 받는데, **이 폼만 안 냈다**. 선언·배선이 있어도 입력칸이 없으면
    /// 사용자에게는 **없는 기능**이다.
    #[test]
    fn the_start_form_offers_model_and_name() {
        let h = render_start(&[], &[], &[prof("cc")], "", None);
        for (id, what) in [
            (r##"<input id="m""##, "모델"),
            (r##"<input id="n""##, "세션 이름"),
        ] {
            assert!(h.contains(id), "{what} 칸이 없다 — 값을 줄 자리가 없다");
        }
    }

    /// **접은 칸이 눌러 보이는가** — 마크업만으로는 안 보인다.
    ///
    /// 0.1.51 이 `<details>` 를 넣고 **스타일을 안 붙였다**. 어두운 바탕에
    /// 브라우저 기본 `summary` 는 거의 안 보여, 사용자에게는 *"필드가 없는
    /// 화면"* 이었다 — 그때 시험은 `input id="m"` 을 찾아 **통과하고
    /// 있었다**. *"마크업이 있다"* 와 *"보인다"* 는 다른 질문이다.
    #[test]
    fn the_folded_fields_look_clickable() {
        let h = render_start(&[], &[], &[prof("cc")], "", None);
        assert!(h.contains("<details"), "접는 블록이 없다");
        // ⚠️ `contains("details.more>summary")` 로는 못 가른다 — 아래
        // `::before` 규칙이 같은 접두를 가져 **그 줄만 지워도 통과했다**
        // (변이로 밟았다). **규칙 자체**가 있는지 본다.
        assert!(
            h.contains("details.more>summary{"),
            "`summary` 스타일 규칙이 없다 — 어두운 바탕에서 안 보인다"
        );
        assert!(
            h.contains("details.more>summary::before"),
            "접힘 표시가 없다 — 누를 수 있는지 모른다"
        );
        assert!(
            h.contains("details.more[open]>summary::before"),
            "펼침 표시가 없다 — 접힘과 같은 모양이 된다"
        );
        assert!(h.contains("cursor:pointer"), "손 모양 커서가 없다");
    }

    /// **첫 메시지 칸은 없다**(0.1.56 · 사용자 지정).
    ///
    /// 대화창에서 바로 치면 되고, 시작 폼에 두면 같은 일을 두 자리에서
    /// 하게 된다. 양성 대조이기도 하다 — 위 시험이 *"칸이 있다"* 만
    /// 보므로, 없어야 할 것이 생겨도 거기선 안 걸린다.
    #[test]
    fn there_is_no_first_message_field() {
        let h = render_start(&[], &[], &[prof("cc")], "", None);
        assert!(
            !h.contains(r##"<input id="p""##),
            "첫 메시지 칸이 남아 있다"
        );
    }

    /// **그 칸이 실제로 읽힌다** — 그려 놓고 안 읽으면 같은 일이다.
    #[test]
    fn what_the_form_sends_is_read_back() {
        let url = "about:blank?a=cc&c=%2Ftmp&m=sonnet&n=%EC%9D%BC&ad=f395ed9e&r=builder&r=bdd-reviewer&agent-start=1";
        assert_eq!(
            parse_start(url),
            Some(StartForm {
                agent: "cc".into(),
                cwd: Some("/tmp".into()),
                model: Some("sonnet".into()),
                name: Some("일".into()),
                adopt: Some("f395ed9e".into()),
                permission_mode: None,
                roles: vec!["builder".into(), "bdd-reviewer".into()],
            })
        );
    }

    ///  **제출 스크립트가 그 칸들을 실제로 싣는가** — 손으로 적은 URL 로는
    /// 안 갈린다.
    ///
    /// 위 시험은 **파서**만 본다. 그래서 `m=`·`n=` 이 파서에는 있고 제출에는
    /// 없는 상태가 **0.1.51~56 내내 통과**했다(모델·이름 칸이 죽어 있었다).
    /// 같은 함정을 0.1.16 에서 이미 밟았다 — *"시험 13건이 URL 을 손으로
    /// 적어 브라우저가 만드는 문자열을 한 번도 안 봤다"*.
    ///
    /// ⇒ **렌더된 스크립트에서** 그 칸을 싣는 코드를 찾는다.
    #[test]
    fn the_submit_script_carries_every_folded_field() {
        let html = render_start(&[], &[], &[], "", None);
        // 제출 핸들러가 읽는 id 목록 — 하나라도 빠지면 그 칸은 죽는다.
        for id in ["m", "n", "ad"] {
            assert!(
                html.contains(&format!("['{id}','{id}']")),
                "제출이 `{id}` 칸을 안 싣는다 — 그리기만 하고 전송은 안 된다"
            );
            assert!(
                html.contains(&format!("id=\"{id}\"")),
                "`{id}` 입력칸 자체가 없다"
            );
        }
        // 분모 — 셋을 실제로 셌다.
        assert!(html.contains("extra.length"), "추가 칸을 도는 루프가 없다");
    }

    /// **양성 대조** — 안 준 칸은 `None` 이다.
    ///
    /// 이것이 없으면 위 시험은 파서가 **아무 값이나 채워도** 통과하고,
    /// 그러면 빈 칸이 빈 문자열로 가서 데몬이 그것을 값으로 받는다.
    #[test]
    fn fields_left_empty_do_not_become_values() {
        let form = parse_start("about:blank?a=cc&m=&n=&agent-start=1")
            .expect("agent 만 있어도 읽혀야 한다");
        assert_eq!(form.agent, "cc");
        for (got, what) in [
            (&form.cwd, "cwd"),
            (&form.model, "model"),
            (&form.name, "name"),
        ] {
            assert!(got.is_none(), "빈 {what} 가 값이 됐다: {got:?}");
        }
    }
}
