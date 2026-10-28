//! 대화 탭 오른쪽의 **하위 에이전트 패널** — 이 대화가 띄운 서브에이전트의 진행과 답(읽기 전용).
//!
//! claude 는 서브에이전트 대화를 부모 대화 기록 옆 `<대화 id>/subagents/agent-*.jsonl` 에 따로
//! 남기고, 같은 이름의 `.meta.json` 에 설명 · 종류 · 끝났는지를 적는다(실측 2026-10-26,
//! Claude Code 2.1.308). 정본은 그 파일이다 — 탭은 복사해 두지 않고 다시 읽는다.
//!
//! # 언제 읽나
//!
//! - **원문 줄이 서브에이전트를 가리킬 때**(`signals`) — `Agent` 도구 호출 · 서브에이전트가 낸 줄
//!   (`parent_tool_use_id`) · 백그라운드 서브에이전트의 끝 알림 · 턴의 `result`. 표시만 해 두고
//!   읽기는 [`READ_GAP`] 에 한 번으로 묶는다 — 서브에이전트가 도는 동안 줄이 초당 여러 개 온다.
//! - **도는 스레드가 있는 동안 활동 폴링마다**([`RUNNING_GAP`]) — 백그라운드 서브에이전트는 부모
//!   턴이 끝난 뒤에도 돌고, 그동안 부모 쪽 원문 줄이 없다.
//! - 사람이 "하위 에이전트" 줄 · 패널의 "다시 읽기" 를 눌렀을 때.
//!
//! 기록은 덧붙기만 하므로 파일마다 읽은 자리를 기억해 **새로 붙은 줄만** 읽는다(실측 2026-10-27:
//! 7분 돈 서브에이전트 하나가 282줄 · 911KB).
//!
//! # 화면
//!
//! 새 서브에이전트가 보이면 패널이 열린다. 사람이 닫으면 다음 서브에이전트가 생길 때까지 닫혀
//! 있다. 문서를 다시 싣지 않고 대화 기록 맨 위 줄과 패널만 갈아 끼운다 — 다시 실으면 입력 중이던
//! 글이 지워진다. 갈아 끼울 때 사람이 펼친 카드와 스크롤 자리는 스크립트가 옮겨 심는다.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::{Read as _, Seek as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::session_surface::{Convo, escape};
use crate::supervisor::Supervisor;

/// "하위 에이전트" 줄의 링크 표지(패널 열기 · 닫기) — 다른 표지(`agent-older` 등)와 달라야 한다.
const MARK: &str = "agent-subs";
/// 패널 머리의 "다시 읽기".
const RELOAD_MARK: &str = "agent-subs-reload";
/// 패널 머리의 닫기.
const CLOSE_MARK: &str = "agent-subs-close";

/// 한 스레드에서 보여 줄 글의 상한(글자) — 긴 지시 · 답이 문서를 무겁게 하지 않게.
const TEXT_CAP: usize = 20_000;

/// 원문 줄이 알린 뒤 다시 읽기까지의 최소 간격 — 도는 동안 줄마다 읽지 않게 묶는다.
pub const READ_GAP: Duration = Duration::from_secs(2);
/// 도는 스레드가 있을 때 원문 줄 없이도 다시 읽는 간격 — 백그라운드 서브에이전트의 끝을 잡는다.
pub const RUNNING_GAP: Duration = Duration::from_secs(4);

/// 서브에이전트 하나.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Thread {
    pub description: String,
    pub agent_type: String,
    /// `.meta.json` 의 `finished` — 없으면 아직 도는 것으로 본다.
    pub finished: bool,
    /// 맡긴 지시(첫 user 줄).
    pub prompt: String,
    /// 마지막 assistant 글 — 서브에이전트가 돌려준 답이다.
    pub answer: String,
    /// 지금까지 부른 도구 수.
    pub tools: u32,
    /// 마지막으로 부른 도구 — 도는 동안 "지금 무엇을 하나" 로 보인다.
    pub last_tool: Option<String>,
    /// 첫 줄 · 마지막 줄의 시각(유닉스 초) — 걸린 시간.
    pub started: Option<i64>,
    pub updated: Option<i64>,
}

/// 기록 파일 하나를 어디까지 읽었나.
#[derive(Clone, Debug, Default, PartialEq)]
struct Tail {
    offset: u64,
    /// 아직 줄바꿈이 안 온 마지막 조각 — 쓰는 도중에 읽으면 줄이 반만 있다.
    partial: String,
    thread: Thread,
    prompt_seen: bool,
}

/// 탭이 들고 있는 하위 에이전트 화면의 상태.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum View {
    /// 아직 안 읽었다.
    #[default]
    Closed,
    /// 읽었다 — 비어 있을 수 있다.
    Loaded(Vec<Thread>),
    /// 기록 자리를 못 찾았다(claude 가 아닌 에이전트 · 데몬이 대화 id 를 모른다).
    Unavailable,
}

/// 탭 하나의 패널 — 화면 상태와 읽기 기억.
#[derive(Clone, Debug, Default)]
pub struct Panel {
    pub view: View,
    /// 패널이 열려 있나.
    pub open: bool,
    /// 사람이 마지막으로 본 스레드 수 — 이보다 늘면 패널을 연다.
    seen: usize,
    /// 원문 줄이 서브에이전트를 알렸다 — 다음 읽기 때 읽는다.
    pub dirty: bool,
    last_read: Option<Instant>,
    /// 찾아 둔 폴더와 그때의 대화 id — `/clear` 로 대화가 바뀌면 다시 찾는다.
    dir: Option<(String, PathBuf)>,
    files: HashMap<PathBuf, Tail>,
}

impl Panel {
    fn threads(&self) -> &[Thread] {
        match &self.view {
            View::Loaded(t) => t,
            _ => &[],
        }
    }

    fn running(&self) -> usize {
        self.threads().iter().filter(|t| !t.finished).count()
    }

    /// 지금 다시 읽을 때인가.
    pub fn due(&self, now: Instant) -> bool {
        let since = |gap| self.last_read.is_none_or(|t| now.duration_since(t) >= gap);
        (self.dirty && since(READ_GAP)) || (self.running() > 0 && since(RUNNING_GAP))
    }

    /// 새로 읽은 스레드를 싣는다 — 늘었으면 패널을 연다.
    fn settle(&mut self, view: View, now: Instant) {
        let n = match &view {
            View::Loaded(t) => t.len(),
            _ => 0,
        };
        if n > self.seen {
            self.open = true;
            self.seen = n;
        }
        self.view = view;
        self.dirty = false;
        self.last_read = Some(now);
    }
}

/// 링크가 무엇을 눌렀나.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Click {
    /// 대화 기록 맨 위의 줄 — 패널을 열고 닫는다.
    Toggle,
    Reload,
    Close,
}

/// **하위 에이전트 링크를 눌렀나.**
pub fn parse(url: &str) -> Option<Click> {
    let q = crate::session_surface::query_of(url)?;
    let fields: Vec<&str> = q.split('&').collect();
    let has = |m| crate::session_surface::has_mark(&fields, m);
    if has(RELOAD_MARK) {
        Some(Click::Reload)
    } else if has(CLOSE_MARK) {
        Some(Click::Close)
    } else if has(MARK) {
        Some(Click::Toggle)
    } else {
        None
    }
}

/// **이 원문 줄이 서브에이전트에 관한 것인가** — 그러면 패널을 다시 읽을 표시를 한다.
pub fn signals(format: &str, line: &str) -> bool {
    if format != crate::usage::CLAUDE_STREAM_JSON {
        return false;
    }
    // 대부분의 줄은 여기서 걸러진다 — 전부 파싱하지 않는다.
    if line.contains("<task-notification>") {
        return true;
    }
    if !(line.contains("\"Agent\"")
        || line.contains("parent_tool_use_id\":\"")
        || line.contains("\"type\":\"result\""))
    {
        return false;
    }
    let Ok(v) = serde_json::from_str::<Value>(line) else {
        return false;
    };
    if v.get("parent_tool_use_id").is_some_and(Value::is_string) {
        return true;
    }
    if v.get("type").and_then(Value::as_str) == Some("result") {
        return true;
    }
    v.pointer("/message/content")
        .and_then(Value::as_array)
        .is_some_and(|blocks| {
            blocks.iter().any(|b| {
                b.get("type").and_then(Value::as_str) == Some("tool_use")
                    && b.get("name").and_then(Value::as_str) == Some("Agent")
            })
        })
}

/// 그 세션이 붙든 대화의 서브에이전트 폴더와 대화 id — `history::fill` 과 같은 길로 대화 기록을 찾는다.
pub fn dir_for<S: Supervisor>(sup: &S, session: &str) -> Option<(String, PathBuf)> {
    let st = sup.status(session).ok()?;
    let agent = st.get("agent_name").and_then(Value::as_str)?;
    let convo = st.get("agent_session_id").and_then(Value::as_str)?;
    let profile = sup
        .agent_list()
        .ok()?
        .into_iter()
        .find(|p| p.name == agent && p.kind == "claude")?;
    let dir = crate::budget::config_dir(&profile.env)?;
    let transcript = crate::budget::find_transcript(&dir, convo)?;
    Some((
        convo.to_string(),
        transcript.with_extension("").join("subagents"),
    ))
}

/// 폴더의 스레드 전부를 새로 붙은 줄만 읽어 맞춘다 — 오래된 것부터. 폴더가 없으면(띄운 적 없다) 빈 목록이다.
fn read_threads(dir: &Path, files: &mut HashMap<PathBuf, Tail>) -> Vec<Thread> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        files.clear();
        return Vec::new();
    };
    let mut found: Vec<(std::time::SystemTime, PathBuf)> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "jsonl"))
        .filter_map(|p| {
            let at = std::fs::metadata(&p)
                .and_then(|m| m.created().or_else(|_| m.modified()))
                .ok()?;
            Some((at, p))
        })
        .collect();
    found.sort_by_key(|(at, _)| *at);
    files.retain(|p, _| found.iter().any(|(_, f)| f == p));
    found
        .into_iter()
        .map(|(_, p)| {
            let tail = files.entry(p.clone()).or_default();
            read_tail(&p, tail);
            tail.thread.clone()
        })
        .collect()
}

/// 파일 하나 — 지난번 자리부터 읽고, meta 는 매번 다시 읽는다(작고, `finished` 가 바뀐다).
fn read_tail(jsonl: &Path, tail: &mut Tail) {
    let meta: Value = std::fs::read_to_string(jsonl.with_extension("meta.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(Value::Null);
    let s = |k: &str| {
        meta.get(k)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    tail.thread.description = s("description");
    tail.thread.agent_type = s("agentType");
    tail.thread.finished = meta.get("finished").and_then(Value::as_bool) == Some(true);

    let len = std::fs::metadata(jsonl).map(|m| m.len()).unwrap_or(0);
    if len < tail.offset {
        // 줄어들었다 — 다른 파일로 바뀌었다. 처음부터.
        *tail = Tail {
            thread: tail.thread.clone(),
            ..Tail::default()
        };
        tail.thread.prompt.clear();
        tail.thread.answer.clear();
        tail.thread.tools = 0;
        tail.thread.last_tool = None;
        tail.thread.started = None;
        tail.thread.updated = None;
    }
    let mut buf = String::new();
    let read = std::fs::File::open(jsonl).and_then(|mut f| {
        f.seek(std::io::SeekFrom::Start(tail.offset))?;
        f.read_to_string(&mut buf)
    });
    if let Err(e) = read {
        tracing::warn!("[agent_session] 하위 에이전트 기록을 못 읽었다 {jsonl:?}: {e}");
        return;
    }
    tail.offset += buf.len() as u64;
    let text = std::mem::take(&mut tail.partial) + &buf;
    let (whole, rest) = match text.rfind('\n') {
        Some(i) => (&text[..=i], &text[i + 1..]),
        None => ("", text.as_str()),
    };
    for line in whole.lines() {
        apply_line(tail, line);
    }
    tail.partial = rest.to_string();
}

/// 한 줄을 스레드에 반영한다 — 첫 user 글은 지시, 마지막 assistant 글은 답, 도구 호출은 센다. 깨진 줄은 건너뛴다.
fn apply_line(tail: &mut Tail, line: &str) {
    let Ok(v) = serde_json::from_str::<Value>(line) else {
        return;
    };
    let t = &mut tail.thread;
    if let Some(at) = v
        .get("timestamp")
        .and_then(Value::as_str)
        .and_then(crate::budget::epoch)
    {
        t.started.get_or_insert(at);
        t.updated = Some(at);
    }
    let content = v.pointer("/message/content");
    match v.get("type").and_then(Value::as_str) {
        Some("user") if !tail.prompt_seen => {
            let p = content.map(text_of).unwrap_or_default();
            if !p.is_empty() {
                t.prompt = cap(p);
                tail.prompt_seen = true;
            }
        }
        Some("assistant") => {
            let a = content.map(text_of).unwrap_or_default();
            if !a.is_empty() {
                t.answer = cap(a);
            }
            for b in content.and_then(Value::as_array).into_iter().flatten() {
                if b.get("type").and_then(Value::as_str) == Some("tool_use") {
                    t.tools += 1;
                    t.last_tool = b.get("name").and_then(Value::as_str).map(str::to_string);
                }
            }
        }
        _ => {}
    }
}

/// 내용이 글 하나면 그대로, 블록 배열이면 text 블록만 잇는다(도구 호출 · 결과는 뺀다).
fn text_of(content: &Value) -> String {
    match content {
        Value::String(s) => s.trim().to_string(),
        Value::Array(blocks) => blocks
            .iter()
            .filter(|b| b.get("type").and_then(Value::as_str) == Some("text"))
            .filter_map(|b| b.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n\n")
            .trim()
            .to_string(),
        _ => String::new(),
    }
}

fn cap(mut s: String) -> String {
    if s.chars().count() > TEXT_CAP {
        s = s.chars().take(TEXT_CAP).collect();
        s.push('…');
    }
    s
}

/// 걸린 시간을 짧게 — `42초` · `3분 20초` · `1시간 5분`.
fn elapsed(secs: i64) -> String {
    let s = secs.max(0);
    let (h, m, sec) = (s / 3600, s % 3600 / 60, s % 60);
    if h > 0 {
        crate::i18n::tn("sup.chat.subs_hm", &[&h.to_string(), &m.to_string()])
    } else if m > 0 {
        crate::i18n::tn("sup.chat.subs_ms", &[&m.to_string(), &sec.to_string()])
    } else {
        crate::i18n::t1("sup.chat.subs_s", &sec.to_string())
    }
}

/// 패널 모양 — 문서에 한 번 싣는다(`session_surface::render`).
///
/// 패널은 창 오른쪽에 붙고, 열려 있는 동안 본문이 그 너비만큼 비켜선다 — 덮으면 대화의 오른쪽
/// 끝과 입력칸이 가린다. 좁은 창에서는 본문을 너무 깎지 않게 너비를 창의 40% 로 묶는다.
pub const STYLE: &str = r#"<style>
 #subpanel{position:fixed;top:0;right:0;bottom:0;width:min(380px,40vw);display:flex;
   flex-direction:column;background:#1a1d23;border-left:1px solid #2a2e37;z-index:5}
 #subpanel[hidden]{display:none}
 body:has(#subpanel:not([hidden])){padding-right:min(380px,40vw)}
 #subpanel .sph{display:flex;align-items:center;gap:8px;padding:10px 12px;
   border-bottom:1px solid #2a2e37;color:#c8ccd4}
 #subpanel .sph b{font-weight:700}
 #subpanel .sph .cnt{color:#5a6070;flex:1}
 #subpanel .sph a{color:#8b93a1;text-decoration:none}
 #subpanel .sph a:hover{color:#c8ccd4}
 #subpanel .spl{flex:1;overflow-y:auto;padding:8px 12px}
 #subpanel .spe{color:#5a6070;padding:12px 0;white-space:pre-wrap}
 #subpanel details.sa{border-left:2px solid #2a2e37;padding:4px 0 4px 10px;margin-bottom:10px}
 #subpanel details.sa.run{border-left-color:#5ac17d}
 #subpanel summary{cursor:pointer;list-style:none;display:flex;flex-direction:column;gap:2px}
 #subpanel summary::-webkit-details-marker{display:none}
 #subpanel .sat{display:flex;gap:6px;align-items:baseline}
 #subpanel .sad{color:#e6e9ef;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;flex:1}
 #subpanel .sas{color:#5ac17d;flex-shrink:0}
 #subpanel .done .sas{color:#5a6070}
 #subpanel .sam{color:#5a6070;font-size:12px}
 #subpanel .sab{color:#8b93a1;font-size:12px;margin-top:8px}
 #subpanel .sax{white-space:pre-wrap;color:#c8ccd4;max-height:40vh;overflow-y:auto;
   margin-top:2px;padding-left:2ch;overflow-wrap:anywhere}
 #subpanel .sax.none{color:#5a6070}
</style>"#;

/// "하위 에이전트" 줄 — 이어진 세션이 없으면 숨긴다. 누르면 패널을 열고 닫는다.
pub fn html(convo: &Convo) -> String {
    let p = &convo.subs;
    let mut h = String::new();
    // `String` 쓰기는 실패하지 않는다(`session_surface` 의 다른 `write!` 와 같은 축).
    let _ = write!(
        h,
        r#"<div id="subs" class="older"{}>"#,
        if convo.session_id.is_none() {
            " hidden"
        } else {
            ""
        }
    );
    let label = match &p.view {
        View::Loaded(t) if p.open => {
            crate::i18n::t1("sup.chat.subs_link_open", &t.len().to_string())
        }
        View::Loaded(t) => crate::i18n::t1("sup.chat.subs_link_n", &t.len().to_string()),
        _ => crate::i18n::t("sup.chat.subs_link"),
    };
    // 위와 같은 축.
    let _ = write!(
        h,
        r##"<a class="more" href="#{MARK}=1">{}</a></div>"##,
        escape(&label)
    );
    h
}

/// 오른쪽 패널 — 도는 것이 먼저, 그다음 최근에 시작한 것부터.
pub fn panel_html(convo: &Convo) -> String {
    let p = &convo.subs;
    let mut h = String::new();
    // `String` 쓰기는 실패하지 않는다(`session_surface` 의 다른 `write!` 와 같은 축).
    let _ = write!(
        h,
        r##"<aside id="subpanel"{}><div class="sph"><b>{}</b><span class="cnt">{}</span><a href="#{RELOAD_MARK}=1" title="{}">&#x21BB;</a><a href="#{CLOSE_MARK}=1" title="{}">&#x2715;</a></div><div class="spl">"##,
        if convo.session_id.is_some() && p.open {
            ""
        } else {
            " hidden"
        },
        escape(&crate::i18n::t("sup.chat.subs_link")),
        escape(&crate::i18n::tn(
            "sup.chat.subs_count",
            &[&p.threads().len().to_string(), &p.running().to_string()]
        )),
        escape(&crate::i18n::t("sup.chat.subs_reload")),
        escape(&crate::i18n::t("sup.chat.subs_close")),
    );
    match &p.view {
        View::Closed => {}
        View::Unavailable => {
            // 위와 같은 축.
            let _ = write!(
                h,
                r#"<div class="spe">{}</div>"#,
                escape(&crate::i18n::t("sup.chat.subs_unavailable"))
            );
        }
        View::Loaded(threads) if threads.is_empty() => {
            // 위와 같은 축.
            let _ = write!(
                h,
                r#"<div class="spe">{}</div>"#,
                escape(&crate::i18n::t("sup.chat.subs_none"))
            );
        }
        View::Loaded(threads) => {
            let mut order: Vec<usize> = (0..threads.len()).collect();
            order.sort_by_key(|&i| (threads[i].finished, std::cmp::Reverse(i)));
            for i in order {
                h.push_str(&card(i, &threads[i]));
            }
        }
    }
    h.push_str("</div></aside>");
    h
}

/// 스레드 카드 하나 — 머리는 상태 · 설명 · 종류 · 도구 수 · 걸린 시간, 펼치면 지시와 답.
fn card(i: usize, t: &Thread) -> String {
    let (cls, mark) = if t.finished {
        ("done", "\u{2714}")
    } else {
        ("run", "\u{25CF}")
    };
    let mut meta = vec![t.agent_type.clone()];
    if t.tools > 0 {
        meta.push(crate::i18n::t1("sup.chat.subs_tools", &t.tools.to_string()));
    }
    if let (Some(a), Some(b)) = (t.started, t.updated) {
        meta.push(elapsed(b - a));
    }
    if !t.finished
        && let Some(tool) = &t.last_tool
    {
        meta.push(crate::i18n::t1("sup.chat.subs_now", tool));
    }
    let meta = meta
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    let answer = if t.answer.is_empty() {
        format!(
            r#"<div class="sax none">{}</div>"#,
            escape(&crate::i18n::t("sup.chat.subs_no_answer"))
        )
    } else {
        format!(r#"<div class="sax">{}</div>"#, escape(&t.answer))
    };
    let desc = if t.description.is_empty() {
        crate::i18n::t("sup.chat.subs_link")
    } else {
        t.description.clone()
    };
    format!(
        r#"<details class="sa {cls}" data-i="{i}"><summary><span class="sat"><span class="sas">{mark}</span><span class="sad" title="{d}">{d}</span></span><span class="sam">{m}</span></summary><div class="sab">{pl}</div><div class="sax">{p}</div><div class="sab">{al}</div>{answer}</details>"#,
        d = escape(&desc),
        m = escape(&meta),
        pl = escape(&crate::i18n::t("sup.chat.subs_prompt")),
        p = escape(&t.prompt),
        al = escape(&crate::i18n::t("sup.chat.subs_answer")),
    )
}

/// 줄과 패널을 갈아 끼우는 스크립트 — 문서를 다시 싣지 않는다. 사람이 펼친 카드와 스크롤 자리를 옮겨 심는다.
pub fn script(convo: &Convo) -> String {
    // `</` 를 끊는다 — 상태줄 스크립트와 같은 이유(`<script>` 안에 실리면 끊긴다).
    let row = Value::String(html(convo)).to_string().replace("</", r"<\/");
    let panel = Value::String(panel_html(convo))
        .to_string()
        .replace("</", r"<\/");
    format!(
        "(function(){{var s=document.getElementById('subs');if(s)s.outerHTML={row};\
var p=document.getElementById('subpanel');if(!p)return;\
var o={{}};p.querySelectorAll('details.sa').forEach(function(d){{o[d.dataset.i]=d.open}});\
var l=p.querySelector('.spl'),y=l?l.scrollTop:0;p.outerHTML={panel};\
p=document.getElementById('subpanel');p.querySelectorAll('details.sa').forEach(function(d){{if(d.dataset.i in o)d.open=o[d.dataset.i]}});\
l=p.querySelector('.spl');if(l)l.scrollTop=y;}})();"
    )
}

/// 다시 읽는다 — 대화 id 가 바뀌었으면 폴더를 다시 찾는다. 화면이 달라졌으면 `true`.
pub fn refresh<S: Supervisor>(sup: &S, c: &mut Convo, now: Instant) -> bool {
    let before = (html(c), panel_html(c));
    let Some(session) = c.session_id.clone() else {
        return false;
    };
    let stale = match (&c.subs.dir, &c.agent_session_id) {
        (Some((convo, _)), Some(now_convo)) => convo != now_convo,
        (Some(_), None) => false,
        (None, _) => true,
    };
    if stale {
        c.subs.dir = dir_for(sup, &session);
        c.subs.files.clear();
    }
    let view = match &c.subs.dir {
        Some((_, dir)) => View::Loaded(read_threads(dir, &mut c.subs.files)),
        None => View::Unavailable,
    };
    c.subs.settle(view, now);
    before != (html(c), panel_html(c))
}

/// 눌렀다 — 다시 읽고 줄과 패널을 갈아 끼운다.
pub fn click<H: crate::surface_link::HostCall, S: Supervisor>(
    host: &H,
    sup: &S,
    sid: u32,
    c: &mut Convo,
    what: Click,
) {
    match what {
        Click::Close => c.subs.open = false,
        Click::Toggle if c.subs.open => c.subs.open = false,
        Click::Toggle | Click::Reload => {
            refresh(sup, c, Instant::now());
            c.subs.open = true;
        }
    }
    crate::session_surface::patch(host, sid, &script(c));
}

/// 읽을 때가 된 탭의 패널을 다시 읽고, 화면이 달라진 탭만 갈아 끼운다 — 같으면 안 건드린다(깜빡임 · 스크롤).
pub fn refresh_due<H: crate::surface_link::HostCall, S: Supervisor>(
    host: &H,
    sup: &S,
    convos: &mut crate::session_surface::Convos,
    now: Instant,
) {
    for (&sid, c) in convos.iter_mut() {
        if c.session_id.is_none() || !c.subs.due(now) {
            continue;
        }
        if refresh(sup, c, now) {
            crate::session_surface::patch(host, sid, &script(c));
        }
    }
}

/// 탭 쪽 처리 — 대화를 만지므로 plugin 의 메서드로 둔다.
impl crate::SupervisorPlugin {
    /// 원문 줄 뒤 · 활동 폴링마다 부른다.
    pub(crate) fn refresh_subagents(&mut self, host: &crate::SdkHost<'_>) {
        refresh_due(
            host,
            &crate::supervisor::LocalSupervisor::new(),
            &mut self.convos,
            Instant::now(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(v: Value) -> String {
        format!("{v}\n")
    }

    fn scratch() -> PathBuf {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("sup-subs-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn fed(jsonl: &str) -> Thread {
        let mut t = Tail::default();
        for l in jsonl.lines() {
            apply_line(&mut t, l);
        }
        t.thread
    }

    #[test]
    fn the_prompt_is_the_first_user_text_and_the_answer_the_last_assistant_text() {
        let jsonl = [
            line(
                serde_json::json!({"type":"user","message":{"content":"찾아라"},
                "timestamp":"2026-10-27T00:17:13.761Z"}),
            ),
            line(serde_json::json!({"type":"attachment"})),
            "깨진 줄\n".to_string(),
            line(serde_json::json!({"type":"assistant","message":{"content":[
                {"type":"text","text":"보는 중"},{"type":"tool_use","name":"Grep"}]}})),
            line(serde_json::json!({"type":"user","message":{"content":[
                {"type":"tool_result","content":"결과"}]}})),
            line(serde_json::json!({"type":"assistant","message":{"content":[
                {"type":"text","text":"찾았다: a.rs"}]}})),
            line(serde_json::json!({"type":"assistant","message":{"content":[
                {"type":"tool_use","name":"Read"}]},"timestamp":"2026-10-27T00:20:33.000Z"})),
        ]
        .concat();
        let t = fed(&jsonl);
        assert_eq!(t.prompt, "찾아라");
        assert_eq!(t.answer, "찾았다: a.rs", "도구만 쓴 줄이 답을 지웠다");
        assert_eq!(t.tools, 2);
        assert_eq!(t.last_tool.as_deref(), Some("Read"));
        assert_eq!(t.updated.unwrap() - t.started.unwrap(), 200);
    }

    #[test]
    fn threads_read_meta_and_come_oldest_first() {
        let dir = scratch();
        for (name, desc, finished) in [("agent-b", "둘째", false), ("agent-a", "첫째", true)] {
            std::fs::write(
                dir.join(format!("{name}.jsonl")),
                line(serde_json::json!({"type":"user","message":{"content":desc}})),
            )
            .unwrap();
            std::fs::write(
                dir.join(format!("{name}.meta.json")),
                serde_json::json!({"description":desc,"agentType":"Explore","finished":finished})
                    .to_string(),
            )
            .unwrap();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let t = read_threads(&dir, &mut HashMap::new());
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(t.len(), 2, "meta 파일을 스레드로 셌다");
        assert_eq!(t[0].description, "둘째", "오래된 것이 먼저다");
        assert!(!t[0].finished && t[1].finished);
        assert_eq!(t[1].prompt, "첫째");
    }

    /// 덧붙은 줄만 읽는다 — 반만 쓰인 줄은 다음에 이어 읽고, 두 번 세지 않는다.
    #[test]
    fn a_growing_file_is_read_from_where_it_stopped() {
        let dir = scratch();
        let f = dir.join("agent-x.jsonl");
        let first = line(serde_json::json!({"type":"user","message":{"content":"맡김"}}));
        let tool = line(serde_json::json!({"type":"assistant","message":{"content":[
            {"type":"tool_use","name":"Bash"}]}}));
        let (head, rest) = tool.split_at(10);
        std::fs::write(&f, format!("{first}{head}")).unwrap();
        let mut files = HashMap::new();
        let t = read_threads(&dir, &mut files);
        assert_eq!((t[0].prompt.as_str(), t[0].tools), ("맡김", 0));
        let mut more = std::fs::OpenOptions::new().append(true).open(&f).unwrap();
        std::io::Write::write_all(&mut more, rest.as_bytes()).unwrap();
        let t = read_threads(&dir, &mut files);
        assert_eq!(t[0].tools, 1, "반쪽 줄을 이어 붙여 읽지 못했다");
        let t = read_threads(&dir, &mut files);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(t[0].tools, 1, "읽은 줄을 다시 셌다");
    }

    #[test]
    fn a_missing_folder_is_no_threads() {
        assert!(read_threads(Path::new("/nonexistent/sup-subs"), &mut HashMap::new()).is_empty());
    }

    fn running(desc: &str) -> Thread {
        Thread {
            description: desc.into(),
            agent_type: "Explore".into(),
            ..Thread::default()
        }
    }

    #[test]
    fn a_new_thread_opens_the_panel_and_a_closed_panel_stays_closed_until_the_next() {
        let mut p = Panel::default();
        let now = Instant::now();
        p.settle(View::Loaded(vec![]), now);
        assert!(!p.open, "빈 목록이 패널을 열었다");
        p.settle(View::Loaded(vec![running("a")]), now);
        assert!(p.open, "새 서브에이전트가 패널을 안 열었다");
        p.open = false;
        p.settle(View::Loaded(vec![running("a")]), now);
        assert!(!p.open, "사람이 닫은 패널을 같은 목록이 다시 열었다");
        p.settle(View::Loaded(vec![running("a"), running("b")]), now);
        assert!(p.open);
    }

    #[test]
    fn reading_waits_for_the_gap_and_keeps_going_while_a_thread_runs() {
        let mut p = Panel::default();
        let t0 = Instant::now();
        assert!(!p.due(t0), "알림도 도는 것도 없는데 읽는다");
        p.dirty = true;
        assert!(p.due(t0), "처음 알림을 바로 안 읽는다");
        p.settle(View::Loaded(vec![running("a")]), t0);
        p.dirty = true;
        assert!(!p.due(t0 + READ_GAP / 2), "간격 안에 다시 읽는다");
        assert!(p.due(t0 + READ_GAP));
        p.dirty = false;
        assert!(!p.due(t0 + READ_GAP));
        assert!(p.due(t0 + RUNNING_GAP), "도는 스레드를 다시 안 읽는다");
        let mut done = running("a");
        done.finished = true;
        p.settle(View::Loaded(vec![done]), t0);
        assert!(!p.due(t0 + RUNNING_GAP * 10), "다 끝났는데 계속 읽는다");
    }

    #[test]
    fn subagent_lines_are_told_apart_from_the_rest() {
        let f = crate::usage::CLAUDE_STREAM_JSON;
        let agent = serde_json::json!({"type":"assistant","message":{"content":[
            {"type":"tool_use","name":"Agent","input":{}}]}})
        .to_string();
        let child = serde_json::json!({"type":"assistant","parent_tool_use_id":"toolu_1",
            "message":{"content":[]}})
        .to_string();
        let top = serde_json::json!({"type":"assistant","parent_tool_use_id":null,
            "message":{"content":[{"type":"text","text":"Agent"}]}})
        .to_string();
        assert!(signals(f, &agent));
        assert!(signals(f, &child));
        assert!(signals(f, r#"{"type":"result","subtype":"success"}"#));
        assert!(signals(f, "<task-notification> done"));
        assert!(
            top.contains("\"Agent\""),
            "시험 줄이 앞단 거르기를 못 지나 판정까지 안 간다"
        );
        assert!(
            !signals(f, &top),
            "글 속의 낱말이나 빈 부모 칸을 서브에이전트 줄로 셌다"
        );
        assert!(!signals("other", &agent), "모르는 형식을 읽었다");
    }

    #[test]
    fn the_row_and_panel_hide_without_a_session_and_escape_what_they_show() {
        let mut c = Convo::default();
        assert!(html(&c).contains(r#"id="subs" class="older" hidden"#));
        assert!(panel_html(&c).contains(r#"<aside id="subpanel" hidden>"#));
        c.session_id = Some("s".into());
        assert!(!html(&c).contains(" hidden"));
        c.subs
            .settle(View::Loaded(vec![running("<b>")]), Instant::now());
        let h = panel_html(&c);
        assert!(
            h.contains(r#"<aside id="subpanel">"#),
            "새 스레드에 패널이 안 열렸다"
        );
        assert!(h.contains("&lt;b&gt;") && !h.contains("<b><"));
        assert!(
            script(&c).contains(r"<\/details>"),
            "스크립트 안의 닫는 태그를 안 끊었다"
        );
    }

    #[test]
    fn running_threads_come_first_then_the_newest() {
        let mut c = Convo {
            session_id: Some("s".into()),
            ..Convo::default()
        };
        let mut old = running("old-done");
        old.finished = true;
        let mut new = running("new-done");
        new.finished = true;
        c.subs.settle(
            View::Loaded(vec![old, running("mid-run"), new]),
            Instant::now(),
        );
        let h = panel_html(&c);
        let at = |s| h.find(s).unwrap();
        assert!(at("mid-run") < at("new-done") && at("new-done") < at("old-done"));
    }

    #[test]
    fn the_three_links_are_told_apart() {
        assert_eq!(parse("about:blank#agent-subs=1"), Some(Click::Toggle));
        assert_eq!(
            parse("about:blank#agent-subs-reload=1"),
            Some(Click::Reload)
        );
        assert_eq!(parse("about:blank#agent-subs-close=1"), Some(Click::Close));
        assert_eq!(parse("about:blank#agent-older=1"), None);
    }

    /// 기록하는 호스트 — 갈아 끼운 탭을 센다.
    #[derive(Default)]
    struct Patches(std::cell::RefCell<Vec<u32>>);
    impl crate::surface_link::HostCall for Patches {
        fn call(&self, method: &str, params: Value) -> Result<Value, String> {
            assert_eq!(method, "webview.eval_js");
            let sid = params["surface_id"].as_u64().unwrap() as u32;
            self.0.borrow_mut().push(sid);
            Ok(Value::Null)
        }
    }

    /// 새 스레드는 패널을 열며 갈아 끼우고, 아무것도 안 바뀐 다시 읽기는 화면을 안 건드리며, 때가 안 된 탭은 안 읽는다.
    #[test]
    fn only_a_due_tab_whose_view_changed_is_patched() {
        let dir = scratch();
        let mut convos = crate::session_surface::Convos::new();
        for sid in [1, 2] {
            let mut c = Convo {
                session_id: Some(format!("s{sid}")),
                ..Convo::default()
            };
            c.subs.dir = Some(("convo".into(), dir.clone()));
            convos.insert(sid, c);
        }
        convos.get_mut(&1).unwrap().subs.dirty = true;
        std::fs::write(
            dir.join("agent-a.jsonl"),
            line(serde_json::json!({"type":"user","message":{"content":"맡김"}})),
        )
        .unwrap();
        let host = Patches::default();
        let sup = crate::supervisor::fake::FakeSupervisor::default();
        let t0 = Instant::now();
        refresh_due(&host, &sup, &mut convos, t0);
        assert_eq!(
            *host.0.borrow(),
            vec![1],
            "알림 없는 탭까지 읽었거나 새 스레드를 안 그렸다"
        );
        assert!(convos[&1].subs.open, "새 스레드가 패널을 안 열었다");
        // 도는 스레드라 4초 뒤 다시 읽지만 바뀐 것이 없다 — 화면을 갈아 끼우지 않는다.
        refresh_due(&host, &sup, &mut convos, t0 + RUNNING_GAP);
        assert_eq!(host.0.borrow().len(), 1, "같은 화면을 다시 갈아 끼웠다");
        std::fs::write(
            dir.join("agent-a.meta.json"),
            serde_json::json!({"description":"끝","finished":true}).to_string(),
        )
        .unwrap();
        refresh_due(&host, &sup, &mut convos, t0 + RUNNING_GAP * 2);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(*host.0.borrow(), vec![1, 1], "끝난 것을 화면에 안 옮겼다");
        assert!(
            sup.calls.borrow().is_empty(),
            "찾아 둔 폴더를 두고 데몬에 다시 물었다"
        );
    }

    #[test]
    fn a_long_text_is_capped() {
        let s = cap("가".repeat(TEXT_CAP + 5));
        assert_eq!(s.chars().count(), TEXT_CAP + 1);
    }

    /// 링크를 누르면 이 모듈이 받고, 원문 줄과 활동 폴링이 다시 읽기를 부르며, 문서를 그릴 때 줄 · 모양 · 패널이
    /// 실린다 — 하나만 빠져도 패널이 죽거나 저절로 안 열린다.
    #[test]
    fn the_panel_is_drawn_fed_and_routed_here() {
        let shipped = |src: &'static str| &src[..src.find("#[cfg(test)]").unwrap_or(src.len())];
        let main = shipped(include_str!("main.rs"));
        assert!(main.contains("subagents::parse(url)"));
        assert!(main.contains("subagents::click("));
        let surface = include_str!("session_surface.rs");
        let render = &surface[surface.find("fn render(").unwrap()..];
        assert!(render.contains("crate::subagents::html(convo)"));
        assert!(render.contains("crate::subagents::STYLE"));
        assert!(render.contains("crate::subagents::panel_html(convo)"));
        let stream = shipped(include_str!("stream.rs"));
        assert!(stream.contains("convo.subs.dirty |= crate::subagents::signals(format, line)"));
        let catch_up = shipped(include_str!("catch_up.rs"));
        assert!(catch_up.contains("self.refresh_subagents(host)"));
        let tick = &main[main.find("activity::METHOD =>").unwrap()..];
        let tick = &tick[..tick.find("Ok(json!({}))").unwrap()];
        assert!(tick.contains("self.refresh_subagents(&host)"));
    }
}
