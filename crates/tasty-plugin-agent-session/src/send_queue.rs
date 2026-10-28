//! 턴이 도는 동안 보낸 말을 **탭이 들고 있다가**, 턴이 끝나면 한 메시지로 합쳐 보낸다.
//!
//! # 왜 탭이 드나
//!
//! 종전에는 보낼 때마다 곧장 `session.send_input` 을 불렀다. 턴이 도는 세션에 하나를 더
//! 보내면 데몬이 전역 잠금을 쥔 채 앞 턴을 기다려, **데몬 전체**가 다른 요청에 답하지
//! 못했다(실측 2026-10-12: 잠금 보유 1305초). 세션에 요청이 겹치지 않게 하면 그 입구가
//! 닫힌다.
//!
//! 합쳐 보내는 모양은 Claude Code 의 동작을 따른다. 텍스트만 쓰는 턴 동안 쌓인 입력은
//! 그 턴이 끝난 뒤 **다음 턴 하나**로 함께 들어간다(실측 2026-10-13, 2.1.287 · TUI 와
//! stream-json 이 같았다). 도는 턴에 끼워 넣는 쪽(도구 턴에서의 동작)은 데몬이 잠금 없이
//! 입력을 쓰고 합쳐진 턴을 알려 줘야 해서 여기서 하지 않는다.
//!
//! # 화면의 짝
//!
//! 페이지는 제출한 말을 곧바로 대기 칸에 `staged` 로 올린다(번호 `n` 을 단다). 보낼지
//! 쌓을지는 plugin 이 정하고 [`settle_script`] 로 그 자리를 고친다 — 쌓으면 확정 항목이
//! 되고, 보내면 대기 칸에서 빠져 대화 끝의 진행 중 턴이 된다. 페이지가 판정을 흉내 내지
//! 않으므로 둘이 어긋날 수 없다.

use serde_json::Value;

use crate::session_surface::Convo;

/// 쌓인 말을 이을 때의 구분 — 빈 줄 하나.
const JOIN: &str = "\n\n";

/// 지금 보낼 말을 돌려준다 — 세션이 바쁘면 쌓고 `None`.
///
/// 이미 쌓인 것이 있으면 바쁘지 않아도 **그 뒤에 쌓고 모두 함께** 보낸다 — 먼저 친 말이
/// 나중 말보다 늦게 가면 안 된다.
pub fn take_or_queue(convo: &mut Convo, text: &str, busy: bool) -> Option<String> {
    if busy {
        convo.queued.push(text.to_string());
        return None;
    }
    if convo.queued.is_empty() {
        return Some(text.to_string());
    }
    convo.queued.push(text.to_string());
    take_batch(convo)
}

/// 쌓인 말을 한 메시지로 꺼낸다 — 비었으면 `None`.
pub fn take_batch(convo: &mut Convo) -> Option<String> {
    if convo.queued.is_empty() {
        return None;
    }
    Some(std::mem::take(&mut convo.queued).join(JOIN))
}

/// 제출 URL 의 번호(`agent-send=<n>`) — 페이지가 대기 칸에 단 것과 같은 값이다.
pub fn parse_nonce(url: &str) -> Option<u64> {
    let q = crate::session_surface::query_of(url)?;
    q.split('&').find_map(|kv| {
        let rest = kv.strip_prefix(crate::session_surface::FRAG_MARK)?;
        let v = rest
            .strip_prefix('=')
            .or_else(|| rest.strip_prefix("%3D"))
            .or_else(|| rest.strip_prefix("%3d"))?;
        v.parse().ok()
    })
}

/// 대기 칸 — 문서를 다시 실어도 쌓인 말이 보이게 서버가 같은 모양을 낸다.
pub fn queue_html(queued: &[String]) -> String {
    let items: String = queued
        .iter()
        .map(|q| {
            format!(
                r#"<div class="q">{}</div>"#,
                crate::session_surface::escape(q)
            )
        })
        .collect();
    format!(
        r#"<div id="queue"{hidden}><div class="qh">{label}</div>{items}</div>"#,
        hidden = if queued.is_empty() { " hidden" } else { "" },
        label = crate::session_surface::escape(&crate::i18n::t("sup.chat.queued_label")),
    )
}

/// 판정을 화면에 옮기는 스크립트.
///
/// - `staged`: 이번 판정의 대상인 페이지 쪽 임시 항목 번호(없으면 plugin 이 스스로 보낸 것).
/// - `queued`: 판정 뒤 쌓여 있는 말 — 확정 항목을 이것으로 다시 그린다. 아직 판정을 못 받은
///   다른 임시 항목은 건드리지 않는다(그 판정은 뒤따라 온다).
/// - `sent`: 지금 보낸 말 — 대화 끝에 진행 중 턴으로 붙인다.
///
/// 텍스트는 `textContent` 로 넣는다 — `innerHTML` 이면 사용자 입력의 태그가 실행된다.
pub fn settle_script(staged: Option<u64>, queued: &[String], sent: Option<&str>) -> String {
    let js = |s: &str| {
        Value::String(s.to_string())
            .to_string()
            .replace("</", r"<\/")
    };
    let queued_js = format!(
        "[{}]",
        queued.iter().map(|q| js(q)).collect::<Vec<_>>().join(",")
    );
    format!(
        r#"(function(){{
var q=document.getElementById('queue'), log=document.getElementById('log');
if(q){{
  var s={staged}; if(s!==null){{var e=q.querySelector('.q.staged[data-n="'+s+'"]'); if(e)e.remove();}}
  Array.prototype.slice.call(q.querySelectorAll('.q:not(.staged)')).forEach(function(e){{e.remove();}});
  var first=q.querySelector('.q.staged');
  {queued}.forEach(function(v){{var d=document.createElement('div'); d.className='q'; d.textContent=v; q.insertBefore(d, first);}});
  q.hidden=!q.querySelector('.q');
}}
var sent={sent};
if(sent!==null&&log){{
  var em=log.querySelector('.empty'); if(em)em.remove();
  var act=document.getElementById('act'); if(act)act.hidden=true;
  var d=document.createElement('div'); d.className='turn pending';
  var a=document.createElement('div'); a.className='sent'; a.textContent=sent;
  var g=document.createElement('div'); g.className='got';
  g.innerHTML='<span class="spin"></span><span class="think">'+{thinking}+'</span>';
  d.appendChild(a); d.appendChild(g); log.appendChild(d);
  log.scrollTop=log.scrollHeight;
}}
}})();"#,
        staged = staged.map_or_else(|| "null".to_string(), |n| n.to_string()),
        queued = queued_js,
        sent = sent.map_or_else(|| "null".to_string(), js),
        thinking = js(&(crate::i18n::t("sup.chat.thinking") + "…")),
    )
}

/// 스냅샷에 쌓인 말을 싣는다 — 재시작으로 사용자가 친 말이 사라지면 안 된다.
pub fn with_queued(mut snap: Value, queued: &[String]) -> Value {
    if !queued.is_empty()
        && let Some(o) = snap.as_object_mut()
    {
        o.insert("queued".to_string(), serde_json::json!(queued));
    }
    snap
}

/// 스냅샷에서 쌓인 말을 되읽는다 — 모양이 틀리면 비운다.
pub fn queued_from_snapshot(snap: &Value) -> Vec<String> {
    snap.get("queued")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_busy_session_queues_and_an_idle_one_sends() {
        let mut c = Convo::default();
        assert_eq!(take_or_queue(&mut c, "a", false).as_deref(), Some("a"));
        assert_eq!(take_or_queue(&mut c, "b", true), None);
        assert_eq!(take_or_queue(&mut c, "c", true), None);
        assert_eq!(c.queued, vec!["b", "c"]);
        assert_eq!(take_batch(&mut c).as_deref(), Some("b\n\nc"));
        assert!(c.queued.is_empty());
        assert_eq!(take_batch(&mut c), None);
    }

    /// 쌓인 것이 있으면 한가해도 새 말을 앞질러 보내지 않는다 — 친 순서대로 함께 간다.
    #[test]
    fn a_new_message_does_not_overtake_the_queue() {
        let mut c = Convo::default();
        take_or_queue(&mut c, "first", true);
        assert_eq!(
            take_or_queue(&mut c, "second", false).as_deref(),
            Some("first\n\nsecond")
        );
        assert!(c.queued.is_empty());
    }

    #[test]
    fn the_nonce_is_read_from_the_submit_url() {
        assert_eq!(parse_nonce("about:blank%23agent-send=7&t=PING"), Some(7));
        assert_eq!(parse_nonce("about:blank?t=x&agent-send=12%23"), Some(12));
        assert_eq!(parse_nonce("about:blank#other=1"), None);
    }

    #[test]
    fn queued_messages_survive_a_snapshot() {
        let q = vec!["a".to_string(), "b".to_string()];
        let snap = with_queued(serde_json::json!({ "session_id": "s" }), &q);
        assert_eq!(queued_from_snapshot(&snap), q);
        let empty = with_queued(serde_json::json!({}), &[]);
        assert!(empty.get("queued").is_none(), "빈 대기열이 칸을 만든다");
        assert!(queued_from_snapshot(&serde_json::json!({ "queued": 3 })).is_empty());
    }

    /// 사용자 텍스트는 스크립트 문자열로 갇힌다 — `</script>` 로 빠져나가지 못한다.
    #[test]
    fn user_text_cannot_break_out_of_the_script() {
        let s = settle_script(Some(1), &["</script><b>x".into()], Some("</script>"));
        assert!(!s.contains("</script>"), "{s}");
        assert!(s.contains("textContent"));
    }

    #[test]
    fn the_queue_box_hides_when_empty() {
        assert!(queue_html(&[]).contains(" hidden>"));
        let h = queue_html(&["<i>x</i>".into()]);
        assert!(!h.contains(" hidden>") && h.contains("&lt;i&gt;"));
    }
}
