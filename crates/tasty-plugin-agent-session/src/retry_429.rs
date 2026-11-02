//! 분당 한도(429)로 거절된 턴을 다시 보낸다(ADR-0376).
//!
//! 429 는 API 가 요청을 **처리하기 전에** 거절한 것이라, 같은 말을 다시 보내도 일이 두 번 되지
//! 않는다. 분당 입력 한도는 토큰 버킷이라 1분 뒤에는 다시 차 있다. 그래서 [`RETRY_AFTER`] 뒤에
//! 사용자가 보낸 말과 같은 길(`send_queue::take_or_queue` → `send_turn`)로 한 번 더 보내고,
//! [`MAX_RETRIES`] 번 막히면 멈추고 사용자에게 넘긴다 — 식은 큰 컨텍스트는 1분 뒤에도 같은 크기로
//! 나가 또 막힐 수 있다.
//!
//! 다시 보내지 않는 것: 중지한 턴 · 현행화 턴(compact 순서가 그 턴에 걸려 있다) · 429 가 아닌 실패.
//! 상한을 넘긴 턴(`overdue`)은 실패가 아니라 열린 턴이라 여기 오지 않는다.

use std::time::{Duration, Instant};

use crate::SdkHost;
use crate::session_surface;
use crate::{clear, i18n, send_queue};

/// 다시 보내기까지 기다리는 시간 — 분당 한도의 버킷이 다시 차는 폭.
pub const RETRY_AFTER: Duration = Duration::from_secs(60);

/// 한 말을 다시 보내는 최대 횟수 — 넘으면 사용자에게 넘긴다.
pub const MAX_RETRIES: u8 = 2;

/// 실패 사유에서 분당 한도 거절을 알아보는 표지 — Claude Code 가 내는 오류 문면이다.
const MARKER: &str = "Request rejected (429)";

/// 현행화 턴의 꼬리표 머리(ADR-0374) — 그 턴은 다시 보내지 않는다.
const SYNC_TAG: &str = "[sync-compact:";

/// 탭 하나의 재전송 상태. 저장하지 않는다 — plugin 이 다시 뜨면 예약도 사라진다.
#[derive(Debug, Default)]
pub struct State {
    /// 다시 보낼 말과 그 시각.
    pub pending: Option<Pending>,
    /// 지금 말을 몇 번 다시 보냈나 — 턴이 잘 끝나면 0 으로 돌아간다.
    pub tries: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pending {
    pub text: String,
    pub due: Instant,
}

/// 턴 하나가 끝난 뒤 할 일.
#[derive(Debug, PartialEq, Eq)]
pub enum Plan {
    Ignore,
    /// 다시 보낸다 — 몇 번째인가.
    Retry(u8),
    /// 다 써서 멈춘다.
    GiveUp,
}

/// 분당 한도 거절인가.
pub fn is_rate_limited(error: &str) -> bool {
    error.contains(MARKER)
}

/// 턴 끝을 반영한다 — 다시 보낼지 여기서 정한다.
pub fn after_turn(
    s: &mut State,
    sent: Option<&str>,
    got: &Result<String, String>,
    stopped: bool,
    syncing: bool,
    now: Instant,
) -> Plan {
    let error = match got {
        Ok(_) => {
            s.tries = 0;
            return Plan::Ignore;
        }
        Err(e) => e,
    };
    if stopped || syncing || !is_rate_limited(error) {
        return Plan::Ignore;
    }
    let Some(text) = sent.filter(|t| !t.trim().is_empty() && !t.contains(SYNC_TAG)) else {
        return Plan::Ignore;
    };
    if s.tries >= MAX_RETRIES {
        s.tries = 0;
        s.pending = None;
        return Plan::GiveUp;
    }
    s.tries += 1;
    s.pending = Some(Pending {
        text: text.to_string(),
        due: now + RETRY_AFTER,
    });
    Plan::Retry(s.tries)
}

/// 다시 보낼 때가 됐나.
pub fn due(s: &State, now: Instant) -> bool {
    s.pending.as_ref().is_some_and(|p| now >= p.due)
}

/// 대기 중 알림 문구.
fn waiting_note(attempt: u8) -> String {
    i18n::tn(
        "sup.retry.waiting",
        &[
            &RETRY_AFTER.as_secs().to_string(),
            &attempt.to_string(),
            &MAX_RETRIES.to_string(),
        ],
    )
}

impl crate::SupervisorPlugin {
    /// `agent_session.turn_done` 의 끝 — 429 로 막힌 턴이면 다시 보낼 말을 예약하고 입력칸 위에 알린다.
    pub(crate) fn note_turn_for_retry(
        &mut self,
        sid: u32,
        sent: Option<&str>,
        got: &Result<String, String>,
        stopped: bool,
    ) {
        let Some(host) = self.host.clone() else {
            return;
        };
        // 현행화 턴의 429 도 센다 — 다시 보내지는 않지만 한도가 찼다는 신호는 같다.
        if got.as_ref().is_err_and(|e| is_rate_limited(e)) {
            self.last_429 = Some(Instant::now());
        }
        let Some(c) = self.convos.get_mut(&sid) else {
            return;
        };
        let syncing = c.sync.running();
        let note = match after_turn(&mut c.retry, sent, got, stopped, syncing, Instant::now()) {
            Plan::Ignore => return,
            Plan::Retry(attempt) => {
                if let Err(e) = crate::surface_link::record_metric(
                    &SdkHost(&host),
                    sid,
                    "turn_429_retry",
                    f64::from(attempt),
                ) {
                    tracing::debug!("[agent_session] surface={sid}: 429 텔레메트리 실패: {e:?}");
                }
                tracing::info!(
                    "[agent_session] surface={sid}: 429 — {attempt}번째 재전송을 예약한다"
                );
                waiting_note(attempt)
            }
            Plan::GiveUp => {
                tracing::warn!("[agent_session] surface={sid}: 429 가 이어져 재전송을 멈춘다");
                i18n::t1("sup.retry.gave_up", &MAX_RETRIES.to_string())
            }
        };
        session_surface::patch(&SdkHost(&host), sid, &clear::note_script(Some(&note)));
    }

    /// `flush_queues` 의 끝 — 때가 된 재전송을 사용자의 말과 같은 길로 보낸다.
    pub(crate) fn run_pending_retries(&mut self) {
        let Some(host) = self.host.clone() else {
            return;
        };
        let now = Instant::now();
        let ready: Vec<(u32, String)> = self
            .convos
            .iter_mut()
            .filter(|(_, c)| due(&c.retry, now))
            .filter(|(_, c)| !c.clearing && c.needs_input.is_none() && !c.sync.running())
            .filter_map(|(&sid, c)| {
                let busy = self.activity.turn_busy(c);
                let text = c.retry.pending.take()?.text;
                send_queue::take_or_queue(c, &text, busy).map(|t| (sid, t))
            })
            .collect();
        for (sid, text) in ready {
            session_surface::patch(&SdkHost(&host), sid, &clear::note_script(None));
            tracing::info!("[agent_session] surface={sid}: 429 로 막혔던 말을 다시 보낸다");
            self.send_turn(&host, sid, &text, None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session_surface::Convo;

    const REJECTED: &str = "턴이 실패로 끝났다: success (출력: 먼저 경로를 모읍니다.\n\nAPI Error: Request rejected (429) · This request would exceed your account's rate limit. Please try again later.)";

    fn at(secs: u64) -> Instant {
        thread_local!(static BASE: Instant = Instant::now());
        BASE.with(|b| *b + Duration::from_secs(secs))
    }

    #[test]
    fn only_a_rate_limit_rejection_counts() {
        assert!(is_rate_limited(REJECTED));
        assert!(!is_rate_limited("socket closed"));
        assert!(!is_rate_limited("API Error: 500 Internal Server Error"));
    }

    #[test]
    fn a_rejected_turn_is_retried_twice_then_handed_back() {
        let mut s = State::default();
        let err = Err(REJECTED.to_string());
        assert_eq!(
            after_turn(&mut s, Some("일"), &err, false, false, at(0)),
            Plan::Retry(1)
        );
        assert_eq!(
            s.pending,
            Some(Pending {
                text: "일".into(),
                due: at(0) + RETRY_AFTER
            })
        );
        assert_eq!(
            after_turn(&mut s, Some("일"), &err, false, false, at(61)),
            Plan::Retry(2)
        );
        assert_eq!(
            after_turn(&mut s, Some("일"), &err, false, false, at(122)),
            Plan::GiveUp
        );
        assert_eq!(s.pending, None);
        assert_eq!(s.tries, 0);
    }

    #[test]
    fn a_turn_that_ends_well_resets_the_count() {
        let mut s = State::default();
        let err = Err(REJECTED.to_string());
        after_turn(&mut s, Some("일"), &err, false, false, at(0));
        assert_eq!(s.tries, 1);
        after_turn(&mut s, Some("일"), &Ok("답".into()), false, false, at(61));
        assert_eq!(s.tries, 0);
    }

    #[test]
    fn stopped_sync_and_other_failures_are_not_retried() {
        let err = Err(REJECTED.to_string());
        let mut s = State::default();
        assert_eq!(
            after_turn(&mut s, Some("일"), &err, true, false, at(0)),
            Plan::Ignore
        );
        assert_eq!(
            after_turn(&mut s, Some("일"), &err, false, true, at(0)),
            Plan::Ignore
        );
        let tagged = "프로젝트 현행화\n\n[sync-compact:idle] …";
        assert_eq!(
            after_turn(&mut s, Some(tagged), &err, false, false, at(0)),
            Plan::Ignore
        );
        let other = Err("socket closed".to_string());
        assert_eq!(
            after_turn(&mut s, Some("일"), &other, false, false, at(0)),
            Plan::Ignore
        );
        assert_eq!(
            after_turn(&mut s, None, &err, false, false, at(0)),
            Plan::Ignore
        );
        assert_eq!(s.pending, None);
    }

    #[test]
    fn the_retry_waits_the_full_minute() {
        let mut s = State::default();
        after_turn(
            &mut s,
            Some("일"),
            &Err(REJECTED.into()),
            false,
            false,
            at(0),
        );
        assert!(!due(&s, at(59)));
        assert!(due(&s, at(60)));
    }

    /// 사람이 새 말을 보내면 예약을 버린다 — 직접 다시 보냈을 수 있다.
    #[test]
    fn a_new_message_cancels_the_pending_retry() {
        let mut c = Convo::default();
        after_turn(
            &mut c.retry,
            Some("일"),
            &Err(REJECTED.into()),
            false,
            false,
            at(0),
        );
        session_surface::begin_turn(&mut c, "다시 쓴 말");
        assert_eq!(c.retry.pending, None);
    }

    /// 턴 끝이 예약을 부르고, 폴링이 사용자의 말과 같은 길로 보낸다.
    #[test]
    fn the_turn_end_and_the_poll_are_wired() {
        let main = include_str!("main.rs");
        let prod = main.split("#[cfg(test)]").next().unwrap_or(main);
        assert!(prod.contains("self.note_turn_for_retry(sid, sent.as_deref(), &got, stopped);"));
        assert!(prod.contains("self.run_pending_retries();"));
        // 429 시각은 탭을 찾기 전에, 현행화 턴의 것까지 남긴다 — 백그라운드 현행화가 그것을 보고 미룬다.
        let src = include_str!("retry_429.rs");
        let note = src
            .split("fn note_turn_for_retry(")
            .nth(1)
            .and_then(|s| s.split("\n    }\n").next())
            .expect("note_turn_for_retry 가 없다");
        let stamp = note
            .find("self.last_429 = Some(Instant::now());")
            .expect("429 시각을 안 남긴다");
        assert!(
            stamp < note.find("let syncing").unwrap_or(0),
            "현행화 턴의 429 를 뺀다"
        );
        let src = include_str!("retry_429.rs");
        let body = src
            .split("fn run_pending_retries(")
            .nth(1)
            .and_then(|s| s.split("\n    }\n").next())
            .expect("run_pending_retries 가 없다");
        assert!(
            body.contains("send_queue::take_or_queue("),
            "대기열 길을 안 거친다"
        );
        assert!(body.contains("self.send_turn(&host, sid, &text, None);"));
        assert!(body.contains("!c.sync.running()"), "현행화 중에 끼어든다");
    }
}
