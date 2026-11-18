//! 세션이 없는 탭의 **시작 화면** — 연결 · 에이전트 관리 · 역할 관리 세 탭을 한 문서로 그린다.
//!
//! 대화창(`render`)과 독자가 다르다. 시작 화면은 세션을 고르기 전 한 번 그려지고, 대화창은
//! 턴마다 스크립트로 고쳐진다. 그래서 나눠 둔다.
//!
//! 세 탭의 목록(세션 · 에이전트 · 역할)은 같은 표([`super::table`])를 쓴다.

use super::table::{self, Col};
use super::*;
use crate::domain::convo::{Attachable, PickField};

/// 세션이 없는 탭 — agent 를 골라 시작하는 폼. 받아 둔 모델 없이 그린다 — 시험이 쓰는 모양이다.
#[cfg(test)]
pub fn render_start(
    known: &[String],
    attachable: &[Attachable],
    profiles: &[crate::adapters::driven::store::agents::AgentProfile],
    cwd: &str,
    start_error: Option<&str>,
) -> String {
    render_start_with(
        &Default::default(),
        known,
        attachable,
        profiles,
        cwd,
        start_error,
        &Extras::default(),
    )
}

/// 시작 화면에 덧붙는 것 — 역할 명부 · 관리 결과 · 이 탭의 surface id · 관리 칸에 고른 폴더.
#[derive(Default)]
pub struct Extras<'a> {
    pub roles: &'a [crate::adapters::driven::store::roles::Role],
    pub manage_note: Option<&'a crate::adapters::driving::manage::Note>,
    /// 이 탭의 surface id — 세션 표의 탭 칸이 "이 탭" 을 가른다.
    pub this_tab: Option<u32>,
    /// 관리 탭의 폴더 칸(`pw` · `rp` · `rs`)에 피커로 고른 값 — 한 번만 실린다.
    pub field_pick: Option<(PickField, &'a str)>,
    /// 유령 정리의 마지막 결과 — 세션 목록 위에 보인다.
    pub prune: Option<&'a Result<crate::domain::orphan::Pruned, String>>,
}

/// [`render_start`] 에 데몬에서 받아 둔 프로필별 모델(`models`)을 함께 싣는다 — 없는 프로필은 별칭이다.
pub fn render_start_with(
    models: &std::collections::BTreeMap<String, crate::domain::models::Choices>,
    known: &[String],
    attachable: &[Attachable],
    profiles: &[crate::adapters::driven::store::agents::AgentProfile],
    cwd: &str,
    start_error: Option<&str>,
    extras: &Extras<'_>,
) -> String {
    let mut h = String::with_capacity(16 * 1024);
    // 관리 탭에서 한 일(저장 · 역할 추가)의 결과는 그 탭에서 보여야 한다 — 문서가 다시 그려져도
    // 그 탭으로 연다. 그 밖에는 스크립트가 마지막으로 고른 탭을 되살린다.
    //
    // **폴더를 고르면 그 칸이 있던 탭으로 연다**(사용자 보고). 고르기는 문서를 통째로 다시 싣고,
    // 새 문서의 `sessionStorage` 는 비어 있어 기본값인 연결 탭이 열렸다 — 관리 탭에서 폴더를
    // 고른 사람에게는 화면이 제멋대로 바뀐 것으로 보인다. 어느 칸의 답인지는 plugin 이 알고
    // 있으므로(`field_pick`) 여기서 그 탭을 못 박는다.
    let forced = extras
        .manage_note
        .map(|n| n.tab.id())
        .or_else(|| extras.field_pick.map(|(f, _)| tab_of(f)));
    let on = |tab: &str| match forced {
        Some(f) if f == tab => " on",
        None if tab == "connect" => " on",
        _ => "",
    };
    h.push_str(r#"<!doctype html><meta charset="utf-8">"#);
    h.push_str(super::start_style::CSS);
    h.push_str(r#"<nav class="seg" role="tablist">"#);
    for (tab, label) in [
        ("connect", crate::domain::i18n::t("sup.form.tab_connect")),
        ("agents", crate::domain::i18n::t("sup.form.tab_agents")),
        ("roles", crate::domain::i18n::t("sup.form.tab_roles")),
    ] {
        h.push_str(&format!(
            r#"<button type="button" class="tab{on}" data-tab="{tab}" role="tab">{label}</button>"#,
            on = on(tab),
            label = escape(&label),
        ));
    }
    h.push_str("</nav>\n");
    h.push_str(&format!(
        r##"<div id="starting"><div class="spin"></div><div class="starting-msg" id="starting-msg"></div></div>
<section class="pane{on}" id="tab-connect">
"##,
        on = on("connect"),
    ));
    // 시작 폼과 역할 표를 나란히 둔다 — 좁으면 표가 폼 아래로 내려간다(CSS `.connect-split`).
    // 제목은 **왼쪽 칸 안**에 둔다. 두 칸 바깥에 두면 오른쪽 역할 제목이 제목 · 설명 높이만큼
    // 내려가 두 칸의 머리가 어긋난다.
    h.push_str(r#"<div class="connect-split"><div class="connect-main">"#);
    h.push_str(&format!(
        r#"<h1>{title}</h1>
<p class="sub">{sub}</p>
"#,
        title = escape(&crate::domain::i18n::t("sup.form.title")),
        sub = escape(&crate::domain::i18n::t("sup.form.subtitle")),
    ));
    // 직전 시작이 실패했으면 **그 사유를 남긴다**. 이것이 없으면 화면이 직전과 똑같아 재적재가
    // 건너뛰어지고, spinner 가 영영 남는다.
    if let Some(e) = start_error {
        h.push_str(&format!(
            r##"<div class="start-err">{}: {}</div>"##,
            escape(&crate::domain::i18n::t("sup.form.start_failed")),
            escape(e)
        ));
    }
    h.push_str(&connect_form(profiles, cwd));
    h.push_str(&known_or_hint(profiles, known));
    h.push_str("</div>");
    h.push_str(&crate::adapters::driving::manage::role_table(extras.roles));
    h.push_str("</div>");
    h.push_str(&session_section(
        attachable,
        profiles,
        extras.this_tab,
        extras.prune,
    ));
    // 스크립트는 **요소 뒤에** 붙인다 — 앞에 있으면 `getElementById` 가 전부 `null` 이라 직접
    // 바인딩이 아무것도 안 붙는다(WKWebView 실측).
    h.push_str(&connect_script(profiles, models));
    h.push_str(crate::adapters::driving::manage::ROLE_SCRIPT);
    h.push_str("</section>");
    // 관리 탭 둘 — 자기 스크립트를 가지므로 연결 스크립트 **뒤**다. 연결 스크립트가 문서의 첫
    // 스크립트로 남는다(그 스크립트를 재는 시험들이 첫 `<script>` 를 본다).
    let pick_for = |f: PickField| extras.field_pick.filter(|(p, _)| *p == f).map(|(_, v)| v);
    h.push_str(&format!(
        r#"<section class="pane{}" id="tab-agents">"#,
        on("agents")
    ));
    h.push_str(&crate::adapters::driving::manage::render_agents(
        profiles,
        extras.manage_note,
        pick_for(PickField::AgentCwd),
    ));
    h.push_str("</section>");
    h.push_str(&format!(
        r#"<section class="pane{}" id="tab-roles">"#,
        on("roles")
    ));
    h.push_str(&crate::adapters::driving::manage::render_roles(
        extras.roles,
        extras.manage_note,
        pick_for(PickField::RolePath),
        pick_for(PickField::RoleScan),
    ));
    h.push_str("</section>");
    h.push_str(crate::adapters::driving::manage::FORM_SCRIPT);
    h.push_str(table::SCRIPT);
    // 쪽 넘김은 **맨 뒤**다 — 세 탭의 표가 모두 문서에 있어야 한 번에 맡는다. 먼저 돈 스크립트가
    // 표를 쓰려면 `supPagerReady` 에 줄을 선다(연결 탭의 폴더 거르기).
    h.push_str(&super::pager::script());
    h.push_str(&tab_script(forced));
    h
}

/// 연결 탭의 폼 — 작업 폴더 · 프로필 표 · 접힌 옵션 · 시작. 역할은 옆 표([`role_table`])에서 고른다.
///
/// [`role_table`]: crate::adapters::driving::manage::role_table
fn connect_form(
    profiles: &[crate::adapters::driven::store::agents::AgentProfile],
    cwd: &str,
) -> String {
    let t = |k: &'static str| escape(&crate::domain::i18n::t(k));
    // 작업 폴더가 프로필 위다(사용자 지정 2026-11-18) — 폴더를 먼저 정하면 아래 세션 목록이 그 폴더로
    // 걸러진다. 프로필 칸의 `label` 은 표의 검색 칸을 가리킨다(표에는 하나의 입력이 없다).
    let mut h = format!(
        r##"<form method="get" action="#" class="fgrid" id="sform">
 <label for="c">{cwd_label}</label><div class="ctl"><div class="with-btn"><input id="c" name="c" autocomplete="off" value="{cwd}" class="mono" placeholder="{cwd_hint}"><a class="btn" href="#{BROWSE_MARK}=1">{browse}</a></div><p class="help">{default_note}</p><p class="help">{browse_note}</p></div>
 <label for="{agent_for}">{agent}</label><div class="ctl">{field}</div>
"##,
        agent_for = if profiles.is_empty() { "a" } else { "pq" },
        agent = t("sup.form.profile_label"),
        default_note = t("sup.form.cwd_default_note"),
        field = agent_field(profiles),
        cwd_label = t("sup.form.cwd_label"),
        // 고른 폴더를 되싣는다 — 단추를 누르면 이 함수가 다시 돌고, 그때 칸이 비어 있으면 누른
        // 것이 사라진 것처럼 보인다.
        cwd = escape(cwd),
        cwd_hint = t("sup.form.cwd_hint"),
        browse = t("sup.form.browse"),
        browse_note = t("sup.form.browse_note"),
    );
    // 모델 · 권한 모드 · 이어받기는 접는다(사용자 지정). 모델과 권한 모드는 한 줄에 `모델 | 권한 모드`
    // 로 둔다 — 세션 이름 칸은 뺐다(사용자 지정 2026-11-18, CLI · 프리셋의 `n` 은 그대로 받는다).
    // 접는 블록에는 스타일이 같은 변경에 따라와야 한다 — 브라우저 기본 `summary` 는 어두운 바탕에서 안 보인다.
    h.push_str(&format!(
        r##" <details class="more"><summary>{options}</summary><div class="fgrid">
 <label for="m">{mpm_label}</label><div class="ctl"><div class="mpm">{model_pick}<input id="m" name="m" autocomplete="off" class="mono" placeholder="{model_hint}"><span class="sep" aria-hidden="true">|</span><select id="pm" name="pm" aria-label="{pm_label}">{pm_options}</select></div><p class="help">{default_note}</p><p class="help" id="mnote"></p><p class="help">{pm_note}</p></div>
 <label for="ad">{adopt_label}</label><div class="ctl"><input id="ad" name="ad" autocomplete="off" class="mono" placeholder="{adopt_hint}"><p class="help">{adopt_note}</p></div>
 </div></details>
 <input type="hidden" name="{START}" value="1">
 <div class="factions"><button type="submit" class="primary">{start}</button></div>
</form>
"##,
        options = t("sup.form.section_options"),
        default_note = t("sup.form.cwd_default_note"),
        mpm_label = t("sup.form.model_pm_label"),
        model_hint = t("sup.form.model_hint"),
        // 프로필을 고를 수 있을 때만 목록을 놓는다 — 직접 치는 프로필 칸이면 무엇을 보일지 모른다.
        model_pick = if profiles.is_empty() {
            ""
        } else {
            r#"<select id="ms" class="models"></select>"#
        },
        adopt_label = t("sup.form.adopt_label"),
        adopt_hint = t("sup.form.adopt_hint"),
        adopt_note = t("sup.form.adopt_note"),
        pm_label = t("sup.form.permission_label"),
        pm_options = permission_options(),
        pm_note = t("sup.form.permission_note"),
        START = START_MARK,
        start = t("sup.form.start"),
    ));
    h
}

/// 연결 탭 프로필 표의 한 쪽 행 수 — **5행 고정**이다(사용자 지정 2026-11-18).
pub const PROFILE_PAGE: u32 = 5;

/// 프로필 칸 — 명부를 읽었으면 고르기(라디오) · 프로필 · 에이전트 타입 · 모델 표(검색 · 쪽 넘김),
/// 못 읽었으면 직접 입력이다. 빈 표는 아무것도 못 고르게 만들어 폼 자체를 막는다.
///
/// 첫 행을 미리 고른다 — 종전 select 가 첫 항목을 고른 것과 같다. 쪽을 넘기거나 검색해도 고른 행은
/// 숨기만 하므로 제출에 실린다.
fn agent_field(profiles: &[crate::adapters::driven::store::agents::AgentProfile]) -> String {
    if profiles.is_empty() {
        return format!(
            r##"<input id="a" name="a" autofocus autocomplete="off" placeholder="{}">"##,
            escape(&crate::domain::i18n::t("sup.form.agent_hint"))
        );
    }
    let t = |k: &'static str| escape(&crate::domain::i18n::t(k));
    let mut rows = String::new();
    let mut first = true;
    for kind in crate::adapters::driven::store::agents::kinds(profiles) {
        for a in crate::adapters::driven::store::agents::of_kind(profiles, &kind) {
            let model = match a.model.as_deref().filter(|m| !m.is_empty()) {
                Some(m) => format!(r#"<span title="{m}">{m}</span>"#, m = escape(m)),
                None => format!(
                    r#"<span class="inherit">{}</span>"#,
                    t("sup.form.profile_model_default")
                ),
            };
            // cwd 를 라디오에 싣는다 — 고르면 스크립트가 그 값을 입력칸에 채운다. 별도 표를 두면
            // 프로필이 바뀔 때 한쪽만 고쳐져 **틀린 폴더로 세션이 뜬다**(실제 사고가 있던 축).
            rows.push_str(&format!(
                r##"<tr data-k="{key}"><td class="pickcol"><input type="radio" name="a" value="{name}" data-cwd="{cwd}" aria-label="{name}"{checked}></td><td title="{name}">{label}{exclude}</td><td>{kind}</td><td class="mono">{model}</td></tr>"##,
                key = escape(
                    &format!("{} {} {}", a.name, a.kind, a.model.as_deref().unwrap_or_default())
                        .to_lowercase()
                ),
                name = escape(&a.name),
                cwd = escape(a.cwd.as_deref().unwrap_or_default()),
                checked = if std::mem::take(&mut first) { " checked" } else { "" },
                label = escape(&a.label()),
                exclude = crate::adapters::driving::manage::exclude_label(a),
                kind = escape(&a.kind),
            ));
        }
    }
    let cols = [
        Col::raw(String::new(), "pickcol", "32px"),
        Col::new(
            &crate::domain::i18n::t("sup.form.profiles_col_name"),
            "",
            "",
        ),
        Col::new(
            &crate::domain::i18n::t("sup.form.profiles_col_type"),
            "",
            "96px",
        ),
        Col::new(
            &crate::domain::i18n::t("sup.form.profiles_col_model"),
            "",
            "160px",
        ),
    ];
    format!(
        r##"<div class="tools">
 <input id="pq" autocomplete="off" placeholder="{search}">
 <span class="count" id="pcount" data-fmt="{count}"></span>
</div>{table}<p class="none" id="pnomatch" hidden>{nomatch}</p>{pager}"##,
        search = t("sup.form.profiles_search"),
        count = t("sup.form.profiles_count"),
        table = table::paged(
            "ppick",
            &cols,
            &rows,
            360,
            &table::Pager {
                fixed: Some(PROFILE_PAGE),
                search: Some("pq"),
                fill: true,
                empty: Some("pnomatch"),
                count: Some("pcount"),
            },
        ),
        nomatch = t("sup.form.profiles_no_match"),
        pager = super::pager::controls("ppick", Some(PROFILE_PAGE)),
    )
}

/// 폴더 칸이 **어느 탭**에 있나 — 고른 값을 되싣는 문서는 그 탭을 연다.
fn tab_of(f: PickField) -> &'static str {
    match f {
        PickField::Start => "connect",
        PickField::AgentCwd => "agents",
        PickField::RolePath | PickField::RoleScan => "roles",
    }
}

/// 세션 목록 에이전트 칸의 **보이는 글** — `{프로필명}({에이전트 타입}/{모델})`(사용자 확정
/// 2026-11-18). 모델은 세션을 띄울 때 고른 것, 없으면 프로필의 기본 모델, 둘 다 없으면 "기본 모델"
/// 이다 — 칸을 비우면 `이름(claude/)` 가 되어 값이 빠진 것처럼 보인다. 명부에 없는 프로필(지웠다)은
/// 종류를 몰라 이름만 둔다.
fn session_agent_text(
    a: &Attachable,
    profile: Option<&crate::adapters::driven::store::agents::AgentProfile>,
) -> String {
    let Some(p) = profile else {
        return a.agent.clone();
    };
    let model = match a
        .model
        .as_deref()
        .or(p.model.as_deref())
        .filter(|m| !m.is_empty())
    {
        Some(m) => m.to_string(),
        None => crate::domain::i18n::t("sup.form.profile_model_default"),
    };
    format!("{}({}/{})", p.label(), p.kind, model)
}

/// 명부가 있으면 고치는 곳을 알리고, 없으면 지금 도는 세션의 agent 를 단추로 놓는다.
fn known_or_hint(
    profiles: &[crate::adapters::driven::store::agents::AgentProfile],
    known: &[String],
) -> String {
    if !profiles.is_empty() {
        return format!(
            r##"<p class="hint">{}</p>"##,
            crate::domain::i18n::t("sup.form.edit_profiles_hint")
        );
    }
    if known.is_empty() {
        return String::new();
    }
    let mut h = format!(
        r##"<p class="known">{}: "##,
        escape(&crate::domain::i18n::t("sup.form.running_now"))
    );
    for a in known {
        // 단추도 같은 폼 표식을 쓴다 — 누르면 그 agent 로 바로 시작한다.
        h.push_str(&format!(
            r##"<a href="#a={}&amp;{}=1">{}</a>"##,
            escape(a),
            START_MARK,
            escape(a)
        ));
    }
    h.push_str("</p>");
    h
}

/// 세션 상태 → (점 클래스, 화면 글) — **진행 · 종료 · 오류** 셋이다(사용자 지정 2026-11-18). 색으로
/// 가르되 글을 늘 함께 둔다(색만으로 가르지 않는다). 시작 중은 진행, 실패 · 전제 조건 막힘은 오류,
/// 그 밖(멈춤 · 재워짐 · 끝남 · 모르는 상태)은 종료다. 자세한 상태는 [`state_detail`] 이 툴팁에 둔다.
fn state_label(a: &Attachable) -> (&'static str, String) {
    let t = crate::domain::i18n::t;
    match a.state.as_str() {
        "running" | "starting" => ("run", t("sup.form.state_live")),
        "failed" | "blocked_precondition" => ("err", t("sup.form.state_error")),
        _ => ("dead", t("sup.form.state_ended")),
    }
}

/// 세 갈래로 접기 전의 상태 글 — 상태 칸 툴팁. 모르는 상태는 데몬이 준 글을 그대로 둔다.
fn state_detail(a: &Attachable) -> String {
    let t = crate::domain::i18n::t;
    match a.state.as_str() {
        "running" => t("sup.state.running"),
        "stopped" if a.reclaimed => t("sup.state.slept"),
        "stopped" => t("sup.state.stopped"),
        "starting" => t("sup.state.starting"),
        "finished" => t("sup.state.finished"),
        "failed" => t("sup.state.failed"),
        "blocked_precondition" => t("sup.state.blocked_precondition"),
        _ if a.reclaimed => t("sup.state.slept"),
        other => other.to_string(),
    }
}

/// 세션 목록 — 검색 · 새로고침 · 표 · 일괄 삭제 바.
fn session_section(
    attachable: &[Attachable],
    profiles: &[crate::adapters::driven::store::agents::AgentProfile],
    this_tab: Option<u32>,
    prune: Option<&Result<crate::domain::orphan::Pruned, String>>,
) -> String {
    let t = |k: &'static str| escape(&crate::domain::i18n::t(k));
    let mut h = format!(
        r##"<div class="sect"><h2>{}</h2>"##,
        t("sup.form.attach_title")
    );
    // 정리 결과는 목록이 비어도 보인다 — 마지막 유령을 지운 뒤가 그렇다.
    if let Some(p) = prune {
        h.push_str(&super::prune_panel::render(p));
    }
    if attachable.is_empty() {
        h.push_str(&format!(
            r##"<p class="none">{}</p></div>"##,
            t("sup.form.no_attachable")
        ));
        return h;
    }
    // 검색은 **클라이언트**가 한다 — 서버 왕복이 곧 문서 재적재이고, 그것이 깜빡임이다.
    h.push_str(&format!(
        r##"<div class="tools">
 <input id="q" autocomplete="off" placeholder="{search}">
 <span class="count" id="count"></span>
 <a class="btn refresh" id="refresh" href="#{REFRESH}=1">{refresh}</a>
 <a class="btn prune" id="prune" href="#{PRUNE}=1" title="{prune_tip}">{prune}</a>
</div>"##,
        search = t("sup.form.search_placeholder"),
        REFRESH = REFRESH_MARK,
        refresh = t("sup.form.refresh"),
        PRUNE = PRUNE_MARK,
        prune = t("sup.form.prune"),
        prune_tip = t("sup.form.prune_tip"),
    ));
    let rows: String = attachable
        .iter()
        .map(|a| session_row(a, profiles, this_tab))
        .collect();
    // 전체 선택은 머리글의 체크 칸이다 — **보이는 행만** 고른다(검색이 숨긴 것은 뺀다).
    let all = format!(
        r##"<input type="checkbox" id="allpick" aria-label="{s}" title="{s}">"##,
        s = t("sup.form.select_all")
    );
    // 머리글은 사용자가 정한 차례다(2026-11-18) — 상태 · 에이전트 · 세션 ID · 세션명 · 폴더 · 탭.
    // 폭을 정하지 않은 칸은 폴더 하나다 — 행을 가르는 것은 폴더 뒷부분이라 남는 폭을 몰아 준다.
    // 세션 ID 는 가운데 말줄임이 앞뒤를 남기므로 고정 폭이면 충분하다.
    let cols = [
        Col::raw(all, "pickcol", "32px"),
        Col::new(&crate::domain::i18n::t("sup.form.col_state"), "", "72px"),
        Col::new(&crate::domain::i18n::t("sup.form.col_agent"), "", "260px"),
        Col::new(
            &crate::domain::i18n::t("sup.form.col_session_id"),
            "",
            "160px",
        ),
        Col::new(
            &crate::domain::i18n::t("sup.form.col_session_name"),
            "",
            "140px",
        ),
        Col::new(&crate::domain::i18n::t("sup.form.col_folder"), "", ""),
        Col::new(&crate::domain::i18n::t("sup.form.col_tab"), "num", "48px"),
        Col::raw(String::new(), "acts", "184px"),
    ];
    h.push_str(&table::paged(
        "rows",
        &cols,
        &rows,
        960,
        &table::Pager {
            search: Some("q"),
            empty: Some("nomatch"),
            ..Default::default()
        },
    ));
    h.push_str(&super::pager::controls("rows", None));
    // 여러 개 고르기 — 고른 것은 스크립트의 집합(`picks`)이 쥔다. 검색은 행을 숨길 뿐이라 DOM
    // 질의로 뽑으면 숨은 행이 섞이거나 빠진다. 삭제는 단건과 같은 두 단계다.
    h.push_str(&format!(
        r##"<div class="bulk" id="bulk" style="display:none">
 <span id="picked"></span>
 <a class="btn danger del" id="delsel" href="#">{}</a>
</div>
<p class="none" id="nomatch" hidden>{}</p></div>"##,
        t("sup.form.delete_selected"),
        t("sup.form.no_match")
    ));
    h
}

/// 세션 한 행 — 고르기 · 상태 · 에이전트 · 세션 ID · 세션명 · 폴더 · 탭 · 조작.
fn session_row(
    a: &Attachable,
    profiles: &[crate::adapters::driven::store::agents::AgentProfile],
    this_tab: Option<u32>,
) -> String {
    let t = |k: &'static str| escape(&crate::domain::i18n::t(k));
    let (cls, label) = state_label(a);
    let profile = profiles.iter().find(|p| p.name == a.agent);
    let agent_text = session_agent_text(a, profile);
    let exclude = profile
        .map(crate::adapters::driving::manage::exclude_label)
        .unwrap_or_default();
    let running = a.state == "running";
    // 폴더 — 같은 agent 로 띄운 세션이 여럿이면 이것이 유일하게 가르는 값이다. `None` 은
    // "agent 설정을 따른다" 이지 *"폴더가 없다"* 가 아니다 — 빈 칸으로 두지 않는다.
    let cwd = match a.cwd.as_deref() {
        Some(c) => table::path(Some(c)),
        None => format!(
            r#"<span class="inherit">{}</span>"#,
            t("sup.form.inherit_cwd")
        ),
    };
    // 상태 칸 툴팁 — 세 갈래로 접기 전의 상태와 남은 일(결정 대기 · 미커밋 · 마지막 활동). 남은 일
    // 칸은 머리글에서 뺐다(사용자 지정 2026-11-18) — 값은 여기 남긴다.
    let rem = crate::adapters::driven::remaining::label(&a.remaining);
    let state_tip = if rem == "-" {
        state_detail(a)
    } else {
        format!("{} · {rem}", state_detail(a))
    };
    // 세션 ID 는 **에이전트 쪽** 세션 id 다(사용자 지정 2026-11-18) — 이어받은 대화는 supervisor id 와
    // 달라서, 다른 곳에서 쓰던 대화가 어느 행인지는 이 값으로 찾는다. supervisor id 는 검색 키에 남는다.
    let session_name = match a.agent_session_name.as_deref().filter(|n| !n.is_empty()) {
        Some(n) => format!(r#"<span title="{n}">{n}</span>"#, n = escape(n)),
        None => table::nil(),
    };
    // 탭 — 물린 세션은 surface 가 세션 하나만 들 수 있어(`surface.meta` 1:1) 고르면 앞 탭의 짝이
    // 조용히 끊긴다. 그래서 목록에 두되 **어느 탭에 있는지** 적고 열기 단추를 안 낸다.
    let tab = match a.taken_by {
        Some(n) if Some(n) == this_tab => t("sup.form.this_tab"),
        Some(n) => format!(
            r#"<span class="inuse" title="{}">{n}</span>"#,
            escape(&crate::domain::i18n::t1("sup.form.in_use", &n.to_string()))
        ),
        None => table::nil(),
    };
    let open = match a.taken_by {
        Some(_) => String::new(),
        None => format!(
            r##"<a class="btn" href="#s={}&amp;{}=1">{}</a>"##,
            escape(&a.id),
            ATTACH_MARK,
            t("sup.form.attach_here")
        ),
    };
    // 도는 세션은 삭제 링크를 안 낸다 — 데몬이 거부하고(`invalid_state`), 누를 수 있게 두면
    // 사용자는 눌러 보고 실패를 본다. 고르기 칸도 같은 규칙이다.
    let del = if running {
        format!(
            r##"<span class="btn danger off" aria-disabled="true" title="{}">{}</span>"##,
            t("sup.form.delete_running"),
            t("sup.form.delete")
        )
    } else {
        format!(
            r##"<a class="btn danger del" href="#s={}&amp;{}=1">{}</a>"##,
            escape(&a.id),
            DELETE_MARK,
            t("sup.form.delete")
        )
    };
    let pick = if running {
        String::new()
    } else {
        format!(
            r##"<input type="checkbox" class="pick" value="{}">"##,
            escape(&a.id)
        )
    };
    // 검색 키 — agent · 폴더 · id · 에이전트 세션 id · 이름을 한 줄로 모은다.
    let key = [
        Some(a.agent.as_str()),
        a.cwd.as_deref(),
        Some(a.id.as_str()),
        a.agent_session_id.as_deref(),
        a.agent_session_name.as_deref(),
    ]
    .into_iter()
    .flatten()
    .filter(|v| !v.is_empty())
    .collect::<Vec<_>>()
    .join(" ")
    .to_lowercase();
    // 세션 ID 는 **통째로** 싣는다(2026-10-02 · 상태줄과 같은 축). 오류 문면이 전체 id 로 오므로
    // 앞 8자만 보이면 대조하려고 CLI 를 따로 띄워야 한다. 칸이 좁으면 가운데만 줄인다.
    format!(
        r##"<tr data-k="{key}" data-cwd="{row_cwd}"><td class="pickcol">{pick}</td><td title="{state_tip}"><span class="dot {cls}"></span>{label}</td><td title="{agent}">{agent}{exclude}</td><td class="mono">{sid}</td><td>{session_name}</td><td class="path mono">{cwd}</td><td class="num">{tab}</td><td class="acts">{open}{del}</td></tr>"##,
        key = escape(&key),
        // 폴더 거르기(연결 탭)가 쓰는 값 — 비교는 스크립트가 끝 `/` 와 대소문자를 접고 한다.
        row_cwd = escape(a.cwd.as_deref().unwrap_or_default()),
        state_tip = escape(&state_tip),
        label = escape(&label),
        agent = escape(&agent_text),
        sid = table::id(a.agent_session_id.as_deref()),
    )
}

/// 연결 탭의 스크립트 — 에이전트 → 폴더 · 모델 채우기, 시작 가로채기(+spinner), 검색, 여러 개
/// 고르기, 두 단계 삭제. JS 가 꺼져도 제출 · 열기 · 삭제는 링크라 그대로 간다.
fn connect_script(
    profiles: &[crate::adapters::driven::store::agents::AgentProfile],
    models: &std::collections::BTreeMap<String, crate::domain::models::Choices>,
) -> String {
    format!(
        r##"<script>
(function(){{
var $=function(id){{return document.getElementById(id);}};

/* profile -> folder. The profile is a radio in the #ppick table, or a text box
   (#a) when the roster could not be read. */
var cwd=$('c');
function cur(){{return document.querySelector('#sform input[name=a]:checked')||$('a');}}
function curVal(){{var r=cur();return r&&r.value?r.value:'';}}
function fillCwd(){{
  if(!cwd)return;
  var o=cur();
  if(!o||o.type!=='radio')return;
  var d=o.getAttribute('data-cwd')||'';
  if(cwd.dataset.touched==='1')return;
  cwd.value=d;
  cwd.placeholder=d?d:'{ph}';
}}
if(cwd && !cwd.value) fillCwd();
if(cwd)cwd.addEventListener('input',function(){{cwd.dataset.touched='1';}});

/* agent -> models */
var ms=$('ms'), mi=$('m'), mn=$('mnote'), MODELS={models_json};
var CUSTOM='\u0001custom';
function showInput(on){{if(mi)mi.style.display=on?'':'none';}}
function fillModels(){{
  if(!ms)return;
  var e=MODELS[curVal()]||{{l:[],n:''}};
  var keep=mi?mi.value:'';
  ms.innerHTML='';
  var add=function(v,t){{var x=document.createElement('option');x.value=v;x.textContent=t;ms.appendChild(x);}};
  add('','{model_default}');
  for(var i=0;i<e.l.length;i++)add(e.l[i],e.l[i]);
  add(CUSTOM,'{model_custom}');
  if(!keep)ms.value='';
  else if(e.l.indexOf(keep)>=0)ms.value=keep;
  else ms.value=CUSTOM;
  showInput(ms.value===CUSTOM);
  if(mn)mn.textContent=e.n||'';
}}
if(ms){{
  ms.addEventListener('change',function(){{
    if(ms.value===CUSTOM){{showInput(true);if(mi){{mi.value='';mi.focus();}}}}
    else{{showInput(false);if(mi)mi.value=ms.value;}}
  }});
  fillModels();
}}
window.supSetModels=function(name,e){{
  MODELS[name]=e;
  if(curVal()===name)fillModels();
}};

/* start: GET submit leaves the page (white screen); a fragment stays in the document */
var f=$('sform'), ov=$('starting'), om=$('starting-msg');
if(f)f.addEventListener('submit',function(e){{
  e.preventDefault();
  if(om)om.textContent='{starting}';
  if(ov)ov.classList.add('on');
  var a=curVal();
  var c=cwd?cwd.value:'';
  var g=function(id){{var e=$(id);return e&&e.value?e.value.trim():'';}};
  var h='{START}=1&a='+encodeURIComponent(a)+'&c='+encodeURIComponent(c);
  var extra=[['m','m'],['ad','ad'],['pm','pm']];
  for(var i=0;i<extra.length;i++){{
    var v=g(extra[i][1]);
    if(v)h+='&'+extra[i][0]+'='+encodeURIComponent(v);
  }}
  var rs=document.querySelectorAll('input[name=r]:checked');
  for(var j=0;j<rs.length;j++)h+='&r='+encodeURIComponent(rs[j].value);
  location.hash=h;
}});
/* opening a session can take a while too: same cover */
document.addEventListener('click',function(e){{
  var t=e.target; if(!t||!t.closest)return;
  var a=t.closest('a[href^="#s="]');
  if(a&&ov&&!a.classList.contains('del')){{if(om)om.textContent='{starting}';ov.classList.add('on');}}
}});

/* search + folder filter: the pager owns which rows show. We only mark rows out
   with data-hidden (the folder filter) and redraw; the search box is wired to the
   pager by data-pager-q. */
var q=$('q'), tbl=$('rows');
function cwdKey(v){{return (v||'').trim().replace(/[\/\\]+$/,'').toLowerCase();}}
function folderFilter(){{
  if(!tbl)return;
  var want=cwdKey(cwd?cwd.value:'');
  var rows=window.supPageRows?window.supPageRows('rows'):[];
  for(var i=0;i<rows.length;i++){{
    var own=cwdKey(rows[i].getAttribute('data-cwd'));
    var out=want&&own!==want;
    rows[i].setAttribute('data-hidden',out?'1':'0');
  }}
  if(window.supPage)window.supPage('rows');
}}
function view(){{
  if(!tbl)return;
  var t=(q&&q.value||'').trim().toLowerCase();
  var rows=window.supPageRows?window.supPageRows('rows'):[];
  var n=0;
  for(var i=0;i<rows.length;i++){{
    if(rows[i].getAttribute('data-hidden')==='1')continue;
    if(!t||(rows[i].getAttribute('data-k')||'').indexOf(t)>=0)n++;
  }}
  var c=$('count'); if(c)c.textContent='{count}'.replace('{{n}}',n);
  syncAll();
}}
if(q)q.addEventListener('input',view);
/* picking a folder narrows the session list to that folder (B5) */
if(cwd){{
  cwd.addEventListener('input',function(){{folderFilter();view();}});
  cwd.addEventListener('change',function(){{folderFilter();view();}});
}}
/* picking a profile: folder, models and the session filter follow it */
function onProfile(){{
  fillCwd();
  if(ms){{if(mi&&ms.value!==CUSTOM)mi.value='';fillModels();}}
  folderFilter();view();
}}
document.addEventListener('change',function(e){{
  var t=e.target;
  if(t&&t.name==='a'&&t.type==='radio')onProfile();
}});
/* clicking a profile row picks it */
var pt=$('ppick');
if(pt)pt.addEventListener('click',function(e){{
  var r=e.target.closest&&e.target.closest('tbody tr'); if(!r||r.classList.contains('filler'))return;
  var c=r.querySelector('input[name=a]'); if(!c||c.checked)return;
  c.checked=true; onProfile();
}});
/* Enter in the profile search must not start a session */
var pq=$('pq');
if(pq)pq.addEventListener('keydown',function(e){{if(e.key==='Enter')e.preventDefault();}});
/* the pager script is the last one in the document (every pane's table must exist
   first), so the first pass waits for it instead of running on a table it cannot
   see yet. */
(window.supPagerReady=window.supPagerReady||[]).push(function(){{folderFilter();view();}});

/* multi-select. NOT `sel` - that name is the agent <select> above, in the same IIFE */
var picks={{}};
function picked(){{var k=[];for(var i in picks)if(picks[i])k.push(i);return k;}}
function bulkview(){{
  var k=picked(), b=$('bulk'), pk=$('picked');
  if(b)b.style.display=(k.length?'flex':'none');
  if(pk)pk.textContent='{picked_n}'.replace('{{n}}',k.length);
  var da=$('delsel'); if(da)da.textContent='{del_sel}';
}}
function mark(cb){{
  var tr=cb.closest('tr');
  if(tr)tr.classList.toggle('on',cb.checked);
}}
/* select-all acts on visible rows only: picking rows the user cannot see would delete sessions they never saw */
function visiblePicks(){{
  var out=[], rows=document.querySelectorAll('#rows tbody tr');
  for(var i=0;i<rows.length;i++){{
    if(rows[i].style.display==='none')continue;
    var cb=rows[i].querySelector('.pick');
    if(cb)out.push(cb);
  }}
  return out;
}}
function syncAll(){{
  var ap=$('allpick'); if(!ap)return;
  var v=visiblePicks();
  var on=0;
  for(var i=0;i<v.length;i++)if(v[i].checked)on++;
  ap.checked=(v.length>0&&on===v.length);
  ap.indeterminate=(on>0&&on<v.length);
  ap.disabled=(v.length===0);
}}
document.addEventListener('change',function(e){{
  var t=e.target;
  if(!t||!t.classList||!t.classList.contains('pick'))return;
  picks[t.value]=t.checked;
  mark(t);
  bulkview();
  syncAll();
}});
/* clicking the row toggles its checkbox */
document.addEventListener('click',function(e){{
  var t=e.target; if(!t||!t.closest)return;
  if(t.closest('a')||t.closest('button')||t.closest('.btn'))return;
  if(t.classList&&t.classList.contains('pick'))return;
  var tr=t.closest('#rows tr'); if(!tr||tr.parentNode.tagName!=='TBODY')return;
  var cb=tr.querySelector('.pick'); if(!cb)return;
  cb.checked=!cb.checked;
  picks[cb.value]=cb.checked;
  mark(cb);
  bulkview();
  syncAll();
}});
document.addEventListener('change',function(e){{
  var t=e.target;
  if(!t||t.id!=='allpick')return;
  var v=visiblePicks(), on=t.checked;
  for(var i=0;i<v.length;i++){{
    v[i].checked=on;
    picks[v[i].value]=on;
    mark(v[i]);
  }}
  bulkview();
  syncAll();
}});
syncAll();

/* bulk delete: ask first, then send with ok=1 */
var asked=false;
document.addEventListener('click',function(e){{
  var t=e.target; if(!t||!t.closest)return;
  var ds=t.closest('#delsel'); if(!ds)return;
  e.preventDefault();
  var k=picked(); if(!k.length)return;
  if(!asked){{
    asked=true;
    ds.textContent='{ask_many}'.replace('{{n}}',k.length);
    return;
  }}
  var qs=k.map(function(i){{return 's='+encodeURIComponent(i);}}).join('&');
  if(om)om.textContent='{starting}';
  if(ov)ov.classList.add('on');
  /* the host reads the query first and ignores the fragment when a `?` is present */
  history.replaceState(null,'','about:blank');
  location.hash=qs+'&{DEL}=1&ok=1';
}});

/* single delete (sessions, agents, roles): the first click asks in place, the second sends with ok=1 */
document.addEventListener('click',function(e){{
  var t=e.target; if(!t||!t.closest)return;
  var a=t.closest('a.del'); if(!a)return;
  /* the bulk button shares .del but has its own handler */
  if(a.id==='delsel')return;
  e.preventDefault();
  var td=a.parentNode, href=a.getAttribute('href'), saved=td.innerHTML;
  td.classList.add('asking');
  td.innerHTML='<span class="confirm">{ask}'
    +'<a class="yes" href="'+href+'&amp;ok=1">{yes}</a>'
    +'<a class="no" href="#">{no}</a></span>';
  td.querySelector('.no').addEventListener('click',function(ev){{
    ev.preventDefault(); td.innerHTML=saved; td.classList.remove('asking');
  }});
}});
}})();
</script>
"##,
        START = START_MARK,
        models_json = crate::domain::models::initial_json(profiles, models),
        model_default = escape(&crate::domain::i18n::t("sup.form.model_default")),
        model_custom = escape(&crate::domain::i18n::t("sup.form.model_custom")),
        ph = escape(&crate::domain::i18n::t("sup.form.inherit_cwd")),
        starting = escape(&crate::domain::i18n::t("sup.form.starting")),
        count = escape(&crate::domain::i18n::t("sup.form.count")),
        ask = escape(&crate::domain::i18n::t("sup.form.delete_confirm")),
        yes = escape(&crate::domain::i18n::t("sup.form.delete_yes")),
        no = escape(&crate::domain::i18n::t("sup.form.delete_no")),
        DEL = DELETE_MARK,
        picked_n = escape(&crate::domain::i18n::t("sup.form.picked")),
        del_sel = escape(&crate::domain::i18n::t("sup.form.delete_selected")),
        ask_many = escape(&crate::domain::i18n::t("sup.form.delete_ask_many")),
    )
}

/// 탭 전환 — 문서를 다시 받지 않는다. 주소의 `#` 은 plugin 으로 가는 신호라 탭은 단추로 바꾼다.
///
/// 고른 탭은 `sessionStorage` 에 둔다 — 열기 · 삭제 같은 조작마다 문서가 다시 그려져도 같은 탭이
/// 남는다. 저장소를 못 쓰면 서버가 정한 탭이다. 관리 결과(`forced`)가 있으면 그 탭이 이긴다.
/// `data-goto` 단추(연결 탭의 "역할 관리" 등)도 같은 전환을 쓴다.
fn tab_script(forced: Option<&str>) -> String {
    let forced = forced.map_or_else(|| "null".to_string(), |f| format!("'{f}'"));
    format!(
        r##"<script>(function(){{
var tabs=document.querySelectorAll('.seg .tab');
function show(name){{
  for(var i=0;i<tabs.length;i++){{
    var t=tabs[i], on=t.getAttribute('data-tab')===name;
    t.classList.toggle('on',on); t.setAttribute('aria-selected',on?'true':'false');
    var p=document.getElementById('tab-'+t.getAttribute('data-tab')); if(p)p.classList.toggle('on',on);
  }}
  try{{sessionStorage.setItem('agent-start-tab',name);}}catch(e){{}}
  if(window.supFit)window.supFit();
}}
for(var i=0;i<tabs.length;i++)tabs[i].addEventListener('click',function(){{show(this.getAttribute('data-tab'));}});
document.addEventListener('click',function(e){{
  var g=e.target&&e.target.closest&&e.target.closest('[data-goto]'); if(!g)return;
  e.preventDefault(); show(g.getAttribute('data-goto'));
}});
var forced={forced};
var kept=null; try{{kept=sessionStorage.getItem('agent-start-tab');}}catch(e){{}}
if(forced){{show(forced);}}else if(kept&&document.getElementById('tab-'+kept)){{show(kept);}}else{{show('connect');}}
}})();</script>"##
    )
}

/// 기동 권한 모드 — 데몬이 받는 6종(protocol 13 · consumer-contract §7-B). 맨 앞의 빈 값은 프로필의 모드다.
pub(super) const PERMISSION_MODES: [&str; 6] = [
    "acceptEdits",
    "auto",
    "bypassPermissions",
    "manual",
    "dontAsk",
    "plan",
];

/// 권한 모드 선택지 — 빈 값(프로필 기본)이 먼저다. 빈 값은 폼이 보내지 않는다(`parse_start` 가 거른다).
fn permission_options() -> String {
    let mut h = format!(
        r#"<option value="">{}</option>"#,
        escape(&crate::domain::i18n::t("sup.form.permission_default"))
    );
    for m in PERMISSION_MODES {
        h.push_str(&format!(r#"<option value="{m}">{m}</option>"#));
    }
    h
}
