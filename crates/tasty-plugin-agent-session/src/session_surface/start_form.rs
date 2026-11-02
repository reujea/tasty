//! 세션이 없는 탭의 **시작 폼** — 새로 띄우기 · 붙기 · 지우기를 한 문서로 그린다.
//!
//! 대화창(`render`)과 독자가 다르다. 폼은 세션을 고르기 전 한 번 그려지고, 대화창은
//! 턴마다 스크립트로 고쳐진다. 그래서 나눠 둔다.

use super::*;

/// 세션이 없는 탭 — agent 를 골라 시작하는 폼.
///
/// agent 이름은 **직접 친다**. 데몬이 소켓으로 설정을 안 내주기 때문이다
/// (`config` 는 `--socket` 을 거부한다 — 그쪽의 명시적 결정). 대신 지금 도는
/// 세션들의 agent 를 단추로 놓아 흔한 경우를 덜어 준다.
/// 받아 둔 모델 없이 그린다 — 시험이 쓰는 모양이다.
#[cfg(test)]
pub fn render_start(
    known: &[String],
    attachable: &[Attachable],
    profiles: &[crate::agents::AgentProfile],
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

/// 시작 폼에 덧붙는 것 — 역할 칸과 관리 절.
#[derive(Default)]
pub struct Extras<'a> {
    pub roles: &'a [crate::roles::Role],
    pub manage_note: Option<&'a str>,
}

/// [`render_start`] 에 데몬에서 받아 둔 프로필별 모델(`models`)을 함께 싣는다 — 없는 프로필은 별칭이다.
pub fn render_start_with(
    models: &std::collections::BTreeMap<String, crate::models::Choices>,
    known: &[String],
    attachable: &[Attachable],
    profiles: &[crate::agents::AgentProfile],
    cwd: &str,
    start_error: Option<&str>,
    extras: &Extras<'_>,
) -> String {
    let mut h = String::with_capacity(2048);
    // 관리 탭에서 한 일(프로필 저장 · 역할 추가)의 결과는 그 탭에서 보여야 한다 — 문서가 다시 그려져도
    // 관리 탭으로 연다. 그 밖에는 스크립트가 탭이 마지막으로 고른 탭을 되살린다.
    let manage_first = extras.manage_note.is_some();
    let (on_connect, on_manage) = if manage_first {
        ("", " on")
    } else {
        (" on", "")
    };
    h.push_str(
        // `r##` — 본문에 `action="#"` 가 있어 `r#` 는 거기서 끝난다.
        r##"<!doctype html><meta charset="utf-8">
<style>
 :root{color-scheme:dark light}
 body{font:13px/1.6 ui-monospace,SFMono-Regular,Menlo,monospace;margin:0;padding:28px 24px;
      background:#16181d;color:#c8ccd4}
 h1{font-size:14px;font-weight:600;margin:0 0 6px;color:#e6e9ef}
 p.sub{color:#7d8694;margin:0 0 20px}
 label{display:block;color:#7d8694;margin:14px 0 5px}
 input,select{width:100%;box-sizing:border-box;background:#0f1114;border:1px solid #2a2e37;
       color:#c8ccd4;padding:8px 10px;border-radius:4px;font:inherit}
 input:focus,select:focus{outline:none;border-color:#5ac17d}
 optgroup{color:#7d8694} option{color:#c8ccd4;background:#0f1114}
 .picks{margin-top:7px}
 .picks a{color:#5ac17d;text-decoration:none;margin-right:12px;font-size:12px}
 .picks .note{color:#5a6070;font-size:12px}
 .browse{margin-top:7px}
 .browse .note{color:#5a6070;font-size:12px}
 .browse a{display:inline-block;background:#2a2e37;border:1px solid #3a3f4a;
       text-decoration:none;font-size:12px;margin-right:10px;
       color:#c8ccd4;padding:6px 12px;border-radius:4px}
 .browse a:hover{border-color:#5ac17d;color:#e6e9ef}
 .row{display:flex;gap:8px;margin-top:20px}
 button{background:#5ac17d;border:0;color:#0f1114;padding:9px 18px;border-radius:4px;
        font:inherit;font-weight:600;cursor:pointer}
 .known{margin-top:10px;color:#7d8694}
 .known a{color:#5ac17d;text-decoration:none;margin-right:10px}
 .hint{color:#5a6070;margin-top:18px;font-size:12px}
 .sect{margin:26px 0 0;padding-top:20px;border-top:1px solid #2a2e37}
 table{border-collapse:collapse;width:100%;margin-top:8px}
 td{padding:6px 10px 6px 0;border-bottom:1px solid #21242b}
 /* 표 안의 조작(붙기·지우기)도 단추다 — 같은 규칙을 쓴다. */
 td a{color:#5ac17d;text-decoration:none}
 td .btn{color:#8fd5a8}
 .dot{display:inline-block;width:7px;height:7px;border-radius:50%;margin-right:7px}
 .run{background:#5ac17d} .slept{background:#d8a33c} .dead{background:#5a6070}
 .mono{color:#7d8694}
 .none{color:#5a6070;font-style:italic;margin-top:8px}
 .path{color:#c8ccd4;max-width:320px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
 .inherit{color:#5a6070;font-style:italic}
 .kind{margin:16px 0 6px;color:#e6e9ef;font-weight:600}
 .prof{border:1px solid #2a2e37;border-radius:4px;padding:10px 12px;margin-bottom:8px}
 .prof a{color:#5ac17d;text-decoration:none;font-weight:600}
 .prof .env{color:#7d8694;margin-top:4px;font-size:12px}
 .prof .env code{color:#c8ccd4}
 /* 검색·페이징 — 목록이 길어지면 고르는 것이 일이 된다. */
 .tools{display:flex;gap:8px;align-items:center;margin-top:12px}
 /* select-all: visible rows only (see the Rust comment at its markup) */
 .all{display:flex;align-items:center;gap:5px;color:#8b93a1;font-size:12px;
      cursor:pointer;user-select:none;white-space:nowrap}
 .all input{cursor:pointer;margin:0;width:auto}
 .all input:disabled{cursor:default;opacity:.4}
 /* ── 단추 ────────────────────────────────────────────────
    누를 수 있는 것은 **눌러 보이게** 한다. 종전에는 `<a>` 를 색만
    바꿔 썼더니 글자처럼 보여 누를 수 있는 줄 몰랐다(사용자 보고
    2026-10-02).

    ⚠️ 테두리·배경·여백 셋이 다 있어야 단추로 읽힌다 — 색만 바꾸면
    여전히 링크다. 역할은 **색**으로 가른다(읽기/파괴). */
 .btn{display:inline-flex;align-items:center;gap:4px;
      padding:4px 10px;border:1px solid #2a2e37;border-radius:4px;
      background:#1f232b;color:#c8ccd4;font-size:12px;line-height:1.4;
      text-decoration:none;white-space:nowrap;cursor:pointer}
 .btn:hover{background:#262b34;border-color:#3a4150;color:#e6e9ef}
 .btn:active{background:#1a1d23}
 /* 파괴 — 되돌릴 수 없으니 색으로 구분한다(앞서지는 않게). */
 .btn.danger{color:#c99a5b;border-color:#3a332a}
 .btn.danger:hover{background:#2b2520;border-color:#5a4a33;color:#e0b06a}
 /* 다른 탭이 쓰는 세션 — 고를 수 없으니 **단추로 보이면 안 된다**. */
 .inuse{color:#5a6070;font-size:12px;white-space:nowrap}
 .refresh{margin-left:auto}
 .tools input{flex:1;cursor:text}
 .prof input,.sect input{cursor:text}
 .count{color:#5a6070;font-size:12px;white-space:nowrap}
 .bulk{display:flex;gap:10px;align-items:center;margin-top:10px;font-size:12px;color:#5a6070}
 .pick{cursor:pointer}
 #rows tr{cursor:pointer}
 #rows tr.on{background:#2b3444}
 .aname{color:#c8ccd4}
 td.acts{white-space:nowrap}
 #rows tr.on td{color:#e8ecf4}
 .pager{display:flex;gap:8px;align-items:center;margin-top:10px;color:#5a6070;font-size:12px}
 /* 페이저도 같은 단추 규칙을 쓴다 — 한 화면에 두 모양이 섞이면
    어느 것이 눌리는지 다시 배워야 한다. */
 .pager button{background:#1f232b;border:1px solid #2a2e37;border-radius:4px;
               color:#c8ccd4;font-weight:400;padding:4px 10px;font-size:12px;
               cursor:pointer}
 .pager button:hover:not(:disabled){background:#262b34;border-color:#3a4150}
 .pager button:disabled{opacity:.35;cursor:default}
 /* ⚠️ `!important` 를 뺐다 — `.btn.danger` 의 색을 덮어 단추가
    글자처럼 보였다. 파괴 색은 그쪽이 맡는다. */
 .del{color:#c99a5b}
 .del:hover{color:#e06c75 !important}
 .confirm{color:#d8a33c}
 .confirm a{margin-left:8px}
 .confirm .yes{color:#e06c75 !important}
 .confirm .no{color:#7d8694 !important}
 /* more option — folded model/name fields. */
 details.more{margin-top:16px;border-top:1px solid #2a2e37;padding-top:12px}
 details.more>summary{color:#8b93a1;cursor:pointer;user-select:none;
       font-size:12px;list-style:none;padding:2px 0}
 details.more>summary::-webkit-details-marker{display:none}
 details.more>summary::before{content:"\25B8  ";color:#5ac17d}
 details.more[open]>summary::before{content:"\25BE  "}
 details.more>summary:hover{color:#c8ccd4}
 /* 시작 spinner — 누른 뒤 응답까지 화면이 비지 않게 한다. */
 #starting{position:fixed;inset:0;background:rgba(22,24,29,.92);display:none;
           flex-direction:column;align-items:center;justify-content:center;gap:16px;z-index:9}
 #starting.on{display:flex}
 .spin{width:26px;height:26px;border:3px solid #2a2e37;border-top-color:#5ac17d;
       border-radius:50%;animation:sp .8s linear infinite}
 @keyframes sp{to{transform:rotate(360deg)}}
 .starting-msg{color:#7d8694}
 /* 시작 실패 — 폼 위에 남긴다. 사용자가 무엇이 잘못됐는지 알아야 한다. */
 .start-err{background:#2a1f21;border:1px solid #5a3438;color:#e06c75;
            border-radius:4px;padding:9px 12px;margin:12px 0}
 .rem{color:#d8a33c;white-space:nowrap}
 .tabs{display:flex;gap:4px;border-bottom:1px solid #2a2e37;margin:-8px 0 20px}
 .tabs .tab{background:none;border:0;border-bottom:2px solid transparent;border-radius:0;
            color:#7d8694;font-weight:400;padding:8px 14px;margin-bottom:-1px;cursor:pointer}
 .tabs .tab:hover{color:#c8ccd4}
 .tabs .tab.on{color:#e6e9ef;border-bottom-color:#5ac17d;font-weight:600}
 .pane{display:none} .pane.on{display:block}
 h2{font-size:13px;font-weight:600;margin:22px 0 4px;color:#e6e9ef}
 h2:first-child{margin-top:0}
 td.mono,td.path{overflow-wrap:anywhere}
 .tools,.row,.bulk,.pager{flex-wrap:wrap}
 .tools input{min-width:140px}
 @media (max-width:760px){
  #rows,#rows tbody,#rows tr{display:block}
  #rows tr{border-bottom:1px solid #21242b;padding:6px 0}
  #rows td{display:inline-block;border:0;padding:2px 10px 2px 0;vertical-align:middle}
  #rows td.path{display:block;max-width:none;white-space:normal}
 }
 @media (max-width:480px){body{padding:20px 12px}}
</style>
"##,
    );
    // 머리말·라벨은 **번역한다**. 0.1.15 가 53건을 옮길 때 이 절은 빠져
    // 있었고, 그래서 영어 로케일에서 한국어와 섞여 나왔다(실물 확인
    // 2026-09-30 — 화면 절반이 영어, 절반이 한국어였다).
    h.push_str(&format!(
        r##"<nav class="tabs" role="tablist">
 <button type="button" class="tab{on_connect}" data-tab="connect" role="tab">{tab_connect}</button>
 <button type="button" class="tab{on_manage}" data-tab="manage" role="tab">{tab_manage}</button>
</nav>
<div id="starting"><div class="spin"></div><div class="starting-msg" id="starting-msg"></div></div>
<section class="pane{on_connect}" id="tab-connect">
<h1>{title}</h1>
<p class="sub">{sub}</p>
<form method="get" action="#">
 <h2>{section_agent}</h2>
 <label for="a">{agent}</label>
"##,
        tab_connect = escape(&crate::i18n::t("sup.form.tab_connect")),
        tab_manage = escape(&crate::i18n::t("sup.form.tab_manage")),
        section_agent = escape(&crate::i18n::t("sup.form.section_agent")),
        title = escape(&crate::i18n::t("sup.form.title")),
        sub = escape(&crate::i18n::t("sup.form.subtitle")),
        agent = escape(&crate::i18n::t("sup.form.agent_label")),
    ));
    // 직전 시작이 실패했으면 **그 사유를 남긴다**. 이것이 없으면 화면이
    // 직전과 똑같아 재적재가 건너뛰어지고, spinner 가 영영 남는다.
    if let Some(e) = start_error {
        // `String` 쓰기는 실패하지 않는다(이 파일의 다른 `write!` 와 같은 축).
        h.push_str(&format!(
            r##"<div class="start-err">{}: {}</div>"##,
            escape(&crate::i18n::t("sup.form.start_failed")),
            escape(e)
        ));
    }

    // agent 는 **고르는 것**이다. 명부를 읽었으면 select 로 전부 나열하고,
    // 못 읽었으면(데몬을 안 띄웠거나 DB 가 없다) 직접 입력으로 물러선다 —
    // 빈 select 는 아무것도 못 고르게 만들어 폼 자체를 막는다.
    if profiles.is_empty() {
        // `String` 쓰기는 실패하지 않는다(이 파일의 다른 `write!` 와 같은 축).
        h.push_str(&format!(
            r##" <input id="a" name="a" autofocus autocomplete="off" placeholder="{}">"##,
            escape(&crate::i18n::t("sup.form.agent_hint"))
        ));
    } else {
        h.push_str(r##" <select id="a" name="a" autofocus>"##);
        for kind in crate::agents::kinds(profiles) {
            // kind 로 묶는다 — claude 와 pi 를 한 줄에 섞으면 고르기 어렵다.
            // `String` 쓰기는 실패하지 않는다(이 함수의 `write!` 전부 같은 축).
            h.push_str(&format!(r##"<optgroup label="{}">"##, escape(&kind)));
            for a in crate::agents::of_kind(profiles, &kind) {
                // env 를 라벨에 싣는다 — 이름만으로는 `cc` 와 `cc-sdk` 가
                // 무엇이 다른지 알 수 없다.
                let env: Vec<String> = a.env.iter().map(|(k, v)| format!("{k}={v}")).collect();
                let tail = if env.is_empty() {
                    String::new()
                } else {
                    format!("  ({})", env.join(" "))
                };
                // `String` 쓰기는 실패하지 않는다(위 `optgroup` 과 같은 축).
                // **cwd 를 option 에 싣는다** — 고르면 스크립트가 그
                // 값을 입력칸에 채운다(사용자가 다시 치지 않게).
                //
                // 별도 표를 만들지 않는다. 표를 따로 두면 프로필이 바뀔 때
                // 한쪽만 고쳐지고, 그 낡음은 **틀린 폴더로 세션이 뜨는**
                // 형태로 나타난다(실제 사고가 있던 축이다 — 에이전트 셋이
                // 남의 `CLAUDE.md` 를 읽었다).
                h.push_str(&format!(
                    r##"<option value="{}" data-cwd="{}">{}{}</option>"##,
                    escape(&a.name),
                    escape(a.cwd.as_deref().unwrap_or_default()),
                    escape(&a.name),
                    escape(&tail)
                ));
            }
            h.push_str("</optgroup>");
        }
        h.push_str("</select>");
    }

    // `String` 쓰기는 실패하지 않는다(이 파일의 다른 `write!` 와 같은 축).
    h.push_str(&format!(
        r##"
 <label for="c">{}</label>"##,
        escape(&crate::i18n::t("sup.form.cwd_label"))
    ));
    // 고른 폴더를 되싣는다 — 단추를 누르면 이 함수가 다시 돌고, 그때
    // 칸이 비어 있으면 누른 것이 사라진 것처럼 보인다.
    h.push_str(&format!(
        r##" <input id="c" name="c" autocomplete="off" value="{}" placeholder="{}">"##,
        escape(cwd),
        escape(&crate::i18n::t("sup.form.cwd_hint"))
    ));

    // 폴더 찾기는 폴더 칸 바로 아래다 — 같은 값을 정하는 두 길이다.
    h.push_str(&format!(
        r##" <div class="browse"><a href="#{BROWSE_MARK}=1">{browse}</a>
 <span class="note">{note}</span></div>"##,
        browse = escape(&crate::i18n::t("sup.form.browse")),
        note = escape(&crate::i18n::t("sup.form.browse_note"))
    ));

    // 역할 폴더 — 여럿을 고른다(프로필은 위 select 하나). 명부가 비면 칸을 안 그린다 — 관리 절이
    // 더하는 법을 보인다.
    h.push_str(&crate::manage::role_picker(extras.roles));

    // **모델·이름·첫 입력** — 셋 다 선택이다(0.1.51 · 사용자 보고).
    //
    // **매니페스트는 처음부터 이 셋을 선언했다**(`preset_fields` 6개) —
    // 탭 만들기 쪽은 받는데 **이 폼만 안 냈다**. 데몬도 플러그인도 배선은
    // 다 돼 있었다(`SpawnOpts` 에 칸이 있고 `session.spawn` 이 받는다).
    // ⚠️ **선언·배선이 있어도 입력칸이 없으면 사용자에게는 없는 기능이다.**
    //
    // CSS 의 `details.more` 규칙에 대하여(화면에 나가는 주석에는 못 적는다 —
    // CSS 주석은 문서에 그대로 실려 로케일 고정 문구가 된다):
    //   · 마크업만 넣으면 **안 보인다**(0.1.51 실측). 어두운 바탕에 브라우저
    //     기본 `summary` 는 거의 안 보여 *"필드가 없는 화면"* 으로 보고됐다.
    //     접는 블록을 더할 때는 스타일이 **같은 변경에** 따라와야 한다.
    //   · 그 규칙은 **목록 CSS 아래**에 둔다 — 위에 넣으면
    //     `a_picked_row_is_marked` 가 보는 앞 4000자 창 밖으로
    //     `#rows tr.on` 이 밀린다(실측으로 밟았다).
    //
    // **모델·이름을 `more option` 안에 접는다**(0.1.56 · 사용자 지정).
    //
    // 경위: 0.1.51 이 접었고(근거는 내 추정이었다) → 0.1.55 가 폈고 →
    // 여기서 **사용자가 접기로 정했다**. 그때 폈던 이유는 *"접으라고 한
    // 적 없다"* 였지 *"접으면 안 된다"* 가 아니다 — 정해 주면 접는다.
    //
    // ⚠️ 접을 때는 **스타일이 반드시 따라와야 한다**. 0.1.51 이 마크업만
    // 넣고 CSS 를 빠뜨려 어두운 바탕에서 `summary` 가 안 보였고, 그것이
    // *"필드가 없는 화면"* 으로 보고됐다.
    //
    // **첫 메시지 칸은 뺀다**(사용자 지정) — 대화창에서 바로 치면 되고,
    // 시작 폼에 두면 같은 일을 두 자리에서 하게 된다.
    h.push_str(&format!(
        r##"
 <h2>{section_options}</h2>
 <details class="more"><summary>{more}</summary>
 <label for="m">{model_label}</label>
 {model_pick}<input id="m" name="m" autocomplete="off" placeholder="{model_hint}">
 <div class="note" id="mnote"></div>
 <label for="n">{name_label}</label>
 <input id="n" name="n" autocomplete="off" placeholder="{name_hint}">
 <label for="ad">{adopt_label}</label>
 <input id="ad" name="ad" autocomplete="off" placeholder="{adopt_hint}">
 <div class="note">{adopt_note}</div>
 <label for="pm">{pm_label}</label>
 <select id="pm" name="pm">{pm_options}</select>
 <div class="note">{pm_note}</div>
 </details>"##,
        section_options = escape(&crate::i18n::t("sup.form.section_options")),
        more = escape(&crate::i18n::t("sup.form.more")),
        model_label = escape(&crate::i18n::t("sup.form.model_label")),
        model_hint = escape(&crate::i18n::t("sup.form.model_hint")),
        // 프로필을 고를 수 있을 때만 목록을 놓는다 — 직접 치는 프로필 칸이면 무엇을 보일지 모른다.
        model_pick = if profiles.is_empty() {
            ""
        } else {
            r#"<select id="ms" class="models"></select>"#
        },
        name_label = escape(&crate::i18n::t("sup.form.name_label")),
        name_hint = escape(&crate::i18n::t("sup.form.name_hint")),
        adopt_label = escape(&crate::i18n::t("sup.form.adopt_label")),
        adopt_hint = escape(&crate::i18n::t("sup.form.adopt_hint")),
        adopt_note = escape(&crate::i18n::t("sup.form.adopt_note")),
        pm_label = escape(&crate::i18n::t("sup.form.permission_label")),
        pm_options = permission_options(),
        pm_note = escape(&crate::i18n::t("sup.form.permission_note")),
    ));

    // 폴더는 **치거나 고른다**. 다만 고르는 쪽은 OS 다이얼로그가 아니다 —
    // 호스트의 `file_picker.trigger` 는 확장자 필터를 받는 **파일** 피커라
    // 디렉토리 전용 모드가 없고, popup 인스턴스에 매여 비동기
    // `file_picker.result` 왕복을 전제한다. 대신 **이미 프로필이 쓰는
    // 폴더**를 단추로 놓는다 — 새 세션의 cwd 는 대개 그중 하나다.
    // 찾기는 늘 있다 — 명부가 비어도(단추가 하나도 없어도) 폴더를 정할
    // 길이 있어야 한다.
    // `String` 쓰기는 실패하지 않는다(이 함수의 다른 `write!` 와 같은 축).
    // **프로필 경로 단추 목록을 없앴다**(0.1.18).
    //
    // 종전에는 폴더 찾기 아래에 프로필들이 쓰는 경로를 단추로 늘어놓았다.
    // 그런데 그 값은 이제 **프로필을 고르면 자동으로 채워진다**(아래
    // `PROFILE_CWDS` + `select` 의 change) — 같은 것을 두 군데서 주면
    // 화면만 길어지고, 어느 쪽이 정본인지 흐려진다.
    //
    // `PICK_MARK` 는 **남겨 둔다** — 폴더 피커 결과가 그 표식으로 온다.

    // **표식을 상수에서 쓴다** — 종전에는 `name="agent-start"` 가
    // 리터럴로 박혀 있었다. 상수를 고쳐도 폼은 안 따라오므로 판정과
    // 렌더가 조용히 갈린다(이 파일이 실제로 밟은 결함의 이웃 자리다).
    h.push_str(&format!(
        r##"
 <input type="hidden" name="{START}" value="1">
 <div class="row"><button type="submit">{start}</button></div>
</form>
"##,
        START = START_MARK,
        start = escape(&crate::i18n::t("sup.form.start")),
    ));
    // **자체 trusted 스크립트**(0.1.18 · JS on 이후).
    //
    // 이 surface 는 `webview_settings_plugin_id` 에 슬롯이 생겨 JS 가
    // 돈다(markdown 과 같은 근거 — 자기가 만든 문서만 싣는다). 검침으로
    // 실제 실행을 확인하고 들어왔다(`agent-js=1` 이 로그에 찍혔다).
    //
    // 셋을 맡는다:
    // ① 프로필을 고르면 그 프로필의 폴더를 입력칸에 채운다
    // ② 시작을 누르면 spinner 를 덮는다(누른 뒤 화면이 비지 않게)
    // ③ 검색·페이징을 **여기서** 한다 — 서버 왕복은 곧 문서 재적재다
    //
    // JS 가 꺼져도 **폼은 그대로 쓸 수 있다**. 채움·spinner·검색이
    // 안 될 뿐 제출·붙기·삭제는 링크라 그대로 간다 — 스크립트가 없으면
    // 아무것도 안 되는 화면은 만들지 않는다.
    //  **스크립트는 문서 끝에 붙인다**(0.1.33).
    //
    // 실측(WKWebView 프로브): 스크립트가 요소보다 **앞**에 있으면
    // `getElementById` 가 전부 `null` 이라 **직접 바인딩이 아무것도
    // 안 붙는다**(`foundAtRun:false`). 그래서 검색·페이저·일괄 삭제가
    // 조용히 죽어 있었다 — 눌러도 아무 일이 없었다(사용자 보고).
    //
    // 위임(`document.addEventListener`)만 살아남았던 이유가 이것이다.
    // 끝으로 옮기면 네 바인딩이 전부 정상이 된다.
    let mut script = String::with_capacity(4096);
    // `String` 쓰기는 실패하지 않는다(이 파일의 다른 `write!` 와 같은 축).
    script.push_str(&format!(
        r##"<script>
(function(){{
var $=function(id){{return document.getElementById(id);}};

/* ① 프로필 -> 작업 폴더 */
var sel=$('a'), cwd=$('c');
function fillCwd(){{
  if(!sel||!cwd)return;
  var o=sel.options[sel.selectedIndex];
  if(!o)return;
  var d=o.getAttribute('data-cwd')||'';
  /* 사용자가 직접 고친 값은 덮지 않는다 — 고른 것을 되돌리면 놀란다. */
  if(cwd.dataset.touched==='1')return;
  cwd.value=d;
  cwd.placeholder=d?d:'{ph}';
}}
//  **열자마자 덮지 않는다**(2026-09-30 실사용 결함).
//
// 종전에는 로드 직후 `fillCwd()` 를 불렀다. 그런데 서버가 값을 실어 준
// 경우(폴더 피커로 고른 뒤 다시 그릴 때) 그것을 **프로필 기본값으로
// 덮어써** 고른 폴더가 사라졌다 — 피커는 제대로 돌았는데 화면만 안 바뀌어
// *"선택이 입력 안 된다"* 로 보였다.
//
// 서버가 실어 준 값이 **정본**이다. 비었을 때만 프로필 값으로 채운다.
if(sel){{
  sel.addEventListener('change',fillCwd);
  if(cwd && !cwd.value) fillCwd();
}}
if(cwd)cwd.addEventListener('input',function(){{cwd.dataset.touched='1';}});

/* ①-b 프로필 -> 모델 목록. 표는 서버가 싣고(별칭 또는 데몬이 준 것), 데몬 답이 늦게 오면
   `supSetModels` 가 갈아 끼운다(`models` 모듈). 직접 입력을 고르거나 목록이 비면 입력칸이 보인다. */
var ms=$('ms'), mi=$('m'), mn=$('mnote'), MODELS={models_json};
var CUSTOM='\u0001custom';
function showInput(on){{if(mi)mi.style.display=on?'':'none';}}
function fillModels(){{
  if(!ms)return;
  var o=sel&&sel.options[sel.selectedIndex];
  var e=MODELS[o?o.value:'']||{{l:[],n:''}};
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
  if(sel)sel.addEventListener('change',function(){{if(mi&&ms.value!==CUSTOM)mi.value='';fillModels();}});
  fillModels();
}}
window.supSetModels=function(name,e){{
  MODELS[name]=e;
  var o=sel&&sel.options[sel.selectedIndex];
  if(o&&o.value===name)fillModels();
}};

/* ② 시작 — 제출을 가로채 fragment 로 보낸다(+spinner)
      GET 제출은 `action="#"` 이어도 페이지를 떠나 흰 화면이 된다.
     fragment 는 같은 문서 안이라 안 떠난다(실측 2026-09-30). */
var f=document.querySelector('form'), ov=$('starting'), om=$('starting-msg');
if(f)f.addEventListener('submit',function(e){{
  e.preventDefault();
  if(om)om.textContent='{starting}';
  if(ov)ov.classList.add('on');
  var a=sel?sel.value:(document.getElementById('a')||{{}}).value||'';
  var c=cwd?cwd.value:'';
  /* 접힌 칸도 함께 싣는다. 종전에는 `a`·`c` 만 보내서 **모델·이름이
     파서에만 있고 전송은 안 됐다**(0.1.51~56 내내 죽어 있었다) —
     시험이 URL 을 손으로 적어 브라우저가 만드는 문자열을 안 봤다. */
  var g=function(id){{var e=$(id);return e&&e.value?e.value.trim():'';}};
  var h='{START}=1&a='+encodeURIComponent(a)+'&c='+encodeURIComponent(c);
  var extra=[['m','m'],['n','n'],['ad','ad'],['pm','pm']];
  for(var i=0;i<extra.length;i++){{
    var v=g(extra[i][1]);
    if(v)h+='&'+extra[i][0]+'='+encodeURIComponent(v);
  }}
  /* 역할 체크 칸은 여럿이라 이름(`r`)으로 모은다. */
  var rs=document.querySelectorAll('input[name=r]:checked');
  for(var j=0;j<rs.length;j++)h+='&r='+encodeURIComponent(rs[j].value);
  location.hash=h;
}});
/* 붙기·삭제 링크도 한참 걸릴 수 있다 — 같은 덮개를 쓴다. */
document.addEventListener('click',function(e){{
  var t=e.target; if(!t||!t.closest)return;
  var a=t.closest('a[href^="#s="]');
  if(a&&ov&&a.className!=='del'){{if(om)om.textContent='{starting}';ov.classList.add('on');}}
}});

/* ③ 검색 + 페이징 */
var q=$('q'), tbl=$('rows');
if(q&&tbl){{
  var PER=10, page=0;
  var all=[].slice.call(tbl.rows);
  function view(){{
    var t=(q.value||'').trim().toLowerCase();
    var hit=all.filter(function(r){{
      return !t||(r.getAttribute('data-k')||'').indexOf(t)>=0;
    }});
    var pages=Math.max(1,Math.ceil(hit.length/PER));
    if(page>=pages)page=pages-1;
    if(page<0)page=0;
    all.forEach(function(r){{r.style.display='none';}});
    hit.slice(page*PER,(page+1)*PER).forEach(function(r){{r.style.display='';}});
    var c=$('count'); if(c)c.textContent='{count}'.replace('{{n}}',hit.length);
    var pg=$('page'); if(pg)pg.textContent='{page_of}'.replace('{{a}}',page+1).replace('{{b}}',pages);
    var pv=$('prev'), nx=$('next');
    if(pv)pv.disabled=(page<=0);
    if(nx)nx.disabled=(page>=pages-1);
    var pr=$('pager'); if(pr)pr.style.display=(pages>1?'flex':'none');
    var nm=$('nomatch'); if(nm)nm.style.display=(hit.length?'none':'');
    /* visible set changed — the header box must follow */
    syncAll();
  }}
  q.addEventListener('input',function(){{page=0;view();}});
  var pv=$('prev'), nx=$('next');
  if(pv)pv.addEventListener('click',function(){{page--;view();}});
  if(nx)nx.addEventListener('click',function(){{page++;view();}});
  view();
}}

/* (4) multi-select */
/* NOT `sel` — that name is taken by the agent <select> above, in the
   same IIFE. `var` is function-scoped, so redeclaring it shadowed the
   element and `sel.value` became undefined at submit time. */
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
/* visible = not hidden by paging/search. Select-all acts on these only:
   picking rows the user cannot see would delete sessions they never saw. */
function visiblePicks(){{
  var out=[], rows=document.querySelectorAll('#rows tr');
  for(var i=0;i<rows.length;i++){{
    if(rows[i].style.display==='none')continue;
    var cb=rows[i].querySelector('.pick');
    if(cb)out.push(cb);
  }}
  return out;
}}
/* keep the header box in sync with individual picks */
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
  if(t.closest('a')||t.closest('button'))return;
  if(t.classList&&t.classList.contains('pick'))return;
  var tr=t.closest('#rows tr'); if(!tr)return;
  var cb=tr.querySelector('.pick'); if(!cb)return;
  cb.checked=!cb.checked;
  picks[cb.value]=cb.checked;
  mark(cb);
  bulkview();
  syncAll();
}});
/* select-all toggles only the rows currently visible */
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

/* two-step delete: ask first, then send with ok=1.
   Delegated from `document`: this script runs before the bar exists in
   the document, so binding to the element directly attaches nothing. */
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
  /* Drop a leftover `?` before sending.
     The host reads the query first and ignores the fragment when a `?`
     is present, so after the start form submitted (`?a=...`) a
     hash-only change is never seen. Rewriting the address without the
     query makes the fragment the only thing to read. */
  history.replaceState(null,'','about:blank');
  location.hash=qs+'&{DEL}=1&ok=1';
}});

/* 삭제는 **한 번 묻는다** — 되돌릴 수 없다. 첫 클릭은 그 행을 확인으로
   바꾸고, 실제 삭제는 `ok=1` 이 붙은 두 번째 링크가 낸다. */
document.addEventListener('click',function(e){{
  var t=e.target; if(!t||!t.closest)return;
  var a=t.closest('a.del'); if(!a)return;
  /* the bulk button shares .del but has its own handler */
  if(a.id==='delsel')return;
  e.preventDefault();
  var td=a.parentNode, href=a.getAttribute('href');
  td.innerHTML='<span class="confirm">{ask}'
    +'<a class="yes" href="'+href+'&amp;ok=1">{yes}</a>'
    +'<a class="no" href="#">{no}</a></span>';
  td.querySelector('.no').addEventListener('click',function(ev){{
    ev.preventDefault(); td.innerHTML=''; td.appendChild(a);
  }});
}});
}})();
</script>
"##,
        START = START_MARK,
        models_json = crate::models::initial_json(profiles, models),
        model_default = escape(&crate::i18n::t("sup.form.model_default")),
        model_custom = escape(&crate::i18n::t("sup.form.model_custom")),
        ph = escape(&crate::i18n::t("sup.form.inherit_cwd")),
        starting = escape(&crate::i18n::t("sup.form.starting")),
        count = escape(&crate::i18n::t("sup.form.count")),
        page_of = escape(&crate::i18n::t("sup.form.page_of")),
        ask = escape(&crate::i18n::t("sup.form.delete_confirm")),
        yes = escape(&crate::i18n::t("sup.form.delete_yes")),
        no = escape(&crate::i18n::t("sup.form.delete_no")),
        DEL = DELETE_MARK,
        picked_n = escape(&crate::i18n::t("sup.form.picked")),
        del_sel = escape(&crate::i18n::t("sup.form.delete_selected")),
        ask_many = escape(&crate::i18n::t("sup.form.delete_ask_many")),
    ));

    // 명부는 이제 위 select 가 보여 준다 — 여기서는 **고치는 법**만 남긴다.
    if !profiles.is_empty() {
        h.push_str(&format!(
            r##"<p class="hint">{}</p>"##,
            crate::i18n::t("sup.form.edit_profiles_hint")
        ));
    } else if !known.is_empty() {
        // `String` 쓰기는 실패하지 않는다(이 파일의 다른 `write!` 와 같은 축).
        h.push_str(&format!(
            r##"<p class="known">{}: "##,
            crate::i18n::t("sup.form.running_now")
        ));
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
    }
    // 기존 세션에 붙는 길 — 새로 띄우는 것과 **나란히** 둔다. 이 목록이
    // 없으면 사용자가 세션 id 를 CLI 로 찾아 손으로 옮겨 적어야 한다.
    h.push_str(&format!(
        r##"<div class="sect"><h2>{}</h2>"##,
        crate::i18n::t("sup.form.attach_title")
    ));
    if attachable.is_empty() {
        // `String` 쓰기는 실패하지 않는다(이 파일의 다른 `write!` 와 같은 축).
        h.push_str(&format!(
            r##"<p class="none">{}</p>"##,
            crate::i18n::t("sup.form.no_attachable")
        ));
    } else {
        // 검색칸 — 목록이 길면 고르는 것이 일이 된다. 필터는 **클라이언트**
        // 가 한다(서버 왕복이 곧 문서 재적재이고, 그것이 깜빡임이다).
        h.push_str(&format!(
            // **스크립트 변수 이름이 겹치면 안 된다.** 전체선택을
            // 넣으며 `var sel={}` 를 더했는데 위쪽 `var sel=$('a')`
            // (agent 선택 요소)와 **같은 IIFE** 라 덮어썼다. `var` 는
            // 함수 스코프라 선언이 끌어올려지고, 제출 시점에
            // `sel.value` 가 `undefined` 가 되어 그대로 전송됐다:
            // `session.spawn failed: undefined (unknown_agent)`
            // (실사용 보고 2026-10-02 · 0.1.38 회귀).
            //
            // ⚠️ **빌드도 테스트도 안 잡는다** — JS 는 컴파일되지 않는다.
            // 가드: `the_script_declares_each_name_once`.
            //
            // 전체 선택은 **보이는 행만** 대상이다(검색·페이징이 숨긴
            // 것은 뺀다) — 사용자가 못 본 세션이 지워지면 안 된다.
            // 일부만 골라진 상태는 `indeterminate` 로 보여 "전부"와
            // 구별한다.
            r##"<div class="tools">
 <label class="all"><input type="checkbox" id="allpick"> <span>{}</span></label>
 <input id="q" autocomplete="off" placeholder="{}">
 <span class="count" id="count"></span>
 <a class="btn refresh" id="refresh" href="#{REFRESH}=1">{refresh}</a>
</div>"##,
            escape(&crate::i18n::t("sup.form.select_all")),
            escape(&crate::i18n::t("sup.form.search_placeholder")),
            REFRESH = REFRESH_MARK,
            refresh = escape(&crate::i18n::t("sup.form.refresh")),
        ));
        h.push_str(r##"<table id="rows">"##);
        for a in attachable {
            // 셋을 가른다 — 도는 중 / 재워짐 / 죽음. `stopped` 하나로 뭉치면
            // *"우리가 재웠다"* 와 *"죽었다"* 가 같아 보인다.
            let (cls, label) = if a.state == "running" {
                ("run", crate::i18n::t("sup.state.running"))
            } else if a.reclaimed {
                ("slept", crate::i18n::t("sup.state.slept"))
            } else {
                ("dead", a.state.clone())
            };
            // `String` 쓰기는 실패하지 않는다(위 루프와 같은 축).
            // 폴더를 함께 보여 준다 — 같은 agent 로 띄운 세션이 여럿이면
            // **이것이 유일하게 가르는 값**이다(id 8자리는 안 외워진다).
            let cwd = match a.cwd.as_deref() {
                Some(c) => escape(c),
                // `None` 은 "agent 설정을 따른다" 다. 빈 칸으로 두면
                // *"폴더가 없다"* 로 읽힌다.
                None => format!(
                    r#"<span class="inherit">{}</span>"#,
                    crate::i18n::t("sup.form.inherit_cwd")
                ),
            };
            // `String` 쓰기는 실패하지 않는다(위와 같은 축).
            // **도는 세션은 삭제 링크를 안 낸다.** 데몬도 거부하지만
            // (`invalid_state`), 누를 수 있게 두면 사용자는 눌러 보고
            // 실패를 본다 — 그 실패가 화면에 안 나타나면 *"안 지워졌다"*
            // 로만 남는다.
            let del = if a.state == "running" {
                format!(
                    r##"<span class="inherit">{}</span>"##,
                    escape(&crate::i18n::t("sup.form.delete_running"))
                )
            } else {
                format!(
                    r##"<a class="btn danger del" href="#s={}&amp;{}=1">{}</a>"##,
                    escape(&a.id),
                    DELETE_MARK,
                    escape(&crate::i18n::t("sup.form.delete"))
                )
            };
            //  **고를 수 있는 것은 `stopped` 뿐이다.** 데몬이 도는
            // 세션의 삭제를 거부하므로(`invalid_state`), 고를 수 있게 두면
            // 사용자가 섞어 고르고 *"왜 일부만 지워졌나"* 를 겪는다. 단건
            // 삭제 링크를 안 내는 것과 **같은 규칙**이다.
            //  **물린 세션은 못 고른다** — surface 는 세션 하나만
            // 들 수 있어(`surface.meta` 1:1) 고르면 앞 탭의 짝이 조용히
            // 끊긴다. 대신 **어느 탭에 있는지** 적는다(목록에서 빼면
            // *"다른 탭에 있다"* 와 *"없다"* 가 같은 화면이 된다).
            let attach = match a.taken_by {
                Some(t) => format!(
                    r##"<span class="inuse">{}</span>"##,
                    escape(&crate::i18n::t1("sup.form.in_use", &t.to_string()))
                ),
                None => format!(
                    r##"<a class="btn" href="#s={}&amp;{}=1">{}</a>"##,
                    escape(&a.id),
                    ATTACH_MARK,
                    escape(&crate::i18n::t("sup.form.attach_here"))
                ),
            };
            let pick = if a.state == "running" {
                String::new()
            } else {
                format!(
                    r##"<input type="checkbox" class="pick" value="{}">"##,
                    escape(&a.id)
                )
            };
            // 에이전트 쪽 세션 id 와 이름 — 이어받은 대화는 supervisor id 와 달라서, 다른 곳에서
            // 쓰던 대화가 어느 행인지는 이 칸으로만 찾는다. 이름은 알 때만 괄호로 붙인다.
            let agent_session = match (
                a.agent_session_id.as_deref(),
                a.agent_session_name.as_deref(),
            ) {
                (Some(id), Some(n)) => format!(
                    r#"{} <span class="aname">({})</span>"#,
                    escape(id),
                    escape(n)
                ),
                (Some(id), None) => escape(id),
                (None, _) => r#"<span class="inherit">-</span>"#.to_string(),
            };
            // 검색 키 — agent·폴더·id·에이전트 세션 id·이름을 한 줄로 모은다. 스크립트가 이것만
            // 보면 되므로 DOM 을 훑지 않는다(행이 많아도 싸다).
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
            // `String` 쓰기는 실패하지 않는다(이 파일의 다른 `write!` 와 같은 축).
            h.push_str(&format!(
                r##"<tr data-k="{}"><td>{}</td><td><span class="dot {cls}"></span>{}</td>
                    <td class="mono">{}</td><td class="path">{}</td>
                    <td class="rem">{}</td>
                    <td class="mono">{}</td>
                    <td class="mono">{}</td>
                    <td class="acts">{} {}</td></tr>"##,
                escape(&key),
                pick,
                escape(&label),
                escape(&a.agent),
                cwd,
                // 남은 일 — 결정 대기 · 미커밋 · 마지막 활동. 모르면 `-`.
                escape(&crate::remaining::label(&a.remaining)),
                // 세션 id 는 **통째로** 싣는다(2026-10-02 · 상태줄과 같은 축).
                // 오류 문면이 전체 id 로 오므로 앞 8자만 보이면 대조하려고
                // CLI 를 따로 띄워야 한다.
                escape(&a.id),
                agent_session,
                attach,
                del,
            ));
        }
        h.push_str("</table>");
        // `String` 쓰기는 실패하지 않는다(이 파일의 다른 `write!` 와 같은 축).
        h.push_str(&format!(
            // ④ 여러 개 고르기 — **고른 것은 페이지를 넘겨도 남는다**.
            // 체크 상태를 DOM 이 아니라 스크립트의 `sel` 집합이 쥔다.
            // 페이징은 행을 `display:none` 으로 숨길 뿐이라, DOM 질의로
            // 고른 것을 뽑으면 숨은 행이 섞이거나 빠져 **"안 보이는 것이
            // 지워지는"** 일이 생긴다(가드:
            // `the_selection_is_held_outside_the_dom`).
            //
            // 삭제는 단건과 **같은 두 단계**다 — 첫 클릭은 묻고, 두 번째가
            // `ok=1` 을 붙여 보낸다. 되돌릴 수 없는 조작이라 갈래를 둘로
            // 두지 않는다.
            r##"<div class="bulk" id="bulk" style="display:none">
 <span id="picked"></span>
 <a class="btn danger del" id="delsel" href="#">{}</a>
</div>
<div class="pager" id="pager">
 <button type="button" id="prev">{}</button>
 <span id="page"></span>
 <button type="button" id="next">{}</button>
</div>
<p class="none" id="nomatch" style="display:none">{}</p>"##,
            escape(&crate::i18n::t("sup.form.delete_selected")),
            escape(&crate::i18n::t("sup.form.prev")),
            escape(&crate::i18n::t("sup.form.next")),
            escape(&crate::i18n::t("sup.form.no_match"))
        ));
    }
    h.push_str("</div>");
    // 스크립트는 **여기서** 붙인다 — 위 마크업이 전부 자리를 잡은 뒤라야
    // `getElementById` 가 요소를 찾는다(위 주석의 실측 참조).
    h.push_str(&script);
    h.push_str("</section>");
    // 에이전트 관리 탭 — 자기 스크립트를 가지므로 시작 폼 스크립트 **뒤**다. 시작 폼의 스크립트가
    // 문서의 첫 스크립트로 남는다(그 스크립트를 재는 시험들이 첫 `<script>` 를 본다).
    h.push_str(&format!(
        r##"<section class="pane{on_manage}" id="tab-manage">"##
    ));
    h.push_str(&crate::manage::render(
        profiles,
        extras.roles,
        extras.manage_note,
    ));
    h.push_str("</section>");
    h.push_str(&tab_script(manage_first));
    h
}

/// 탭 전환 — 문서를 다시 받지 않는다. 주소의 `#` 은 plugin 으로 가는 신호라 탭은 단추로 바꾼다.
///
/// 고른 탭은 `sessionStorage` 에 둔다 — 붙기 · 지우기 같은 조작마다 문서가 다시 그려져도 같은 탭이
/// 남는다. 저장소를 못 쓰면 서버가 정한 탭이다. 관리 결과(`manage_first`)가 있으면 그 탭이 이긴다.
fn tab_script(manage_first: bool) -> String {
    format!(
        r##"<script>(function(){{
var tabs=document.querySelectorAll('.tabs .tab');
function show(name){{
  for(var i=0;i<tabs.length;i++){{
    var t=tabs[i], on=t.getAttribute('data-tab')===name;
    t.classList.toggle('on',on); t.setAttribute('aria-selected',on?'true':'false');
    var p=document.getElementById('tab-'+t.getAttribute('data-tab')); if(p)p.classList.toggle('on',on);
  }}
  try{{sessionStorage.setItem('agent-start-tab',name);}}catch(e){{}}
}}
for(var i=0;i<tabs.length;i++)tabs[i].addEventListener('click',function(){{show(this.getAttribute('data-tab'));}});
var kept=null; try{{kept=sessionStorage.getItem('agent-start-tab');}}catch(e){{}}
if({forced}){{show('manage');}}else if(kept&&document.getElementById('tab-'+kept)){{show(kept);}}
}})();</script>"##,
        forced = manage_first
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
        escape(&crate::i18n::t("sup.form.permission_default"))
    );
    for m in PERMISSION_MODES {
        h.push_str(&format!(r#"<option value="{m}">{m}</option>"#));
    }
    h
}
