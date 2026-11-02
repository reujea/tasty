//! 시작 폼의 **프로필 · 역할 관리** 절과 역할 고르기 칸.
//!
//! 프로필은 세션 하나에 하나만 고르고(시작 폼의 select), 역할 폴더는 여럿을 고른다(체크 칸 `r`).
//! 관리는 같은 화면에서 한다 — 고친 뒤 폼을 다시 그리면 select 와 체크 칸에 바로 나온다.
//!
//! | 표식 | 하는 일 | 칸 |
//! |---|---|---|
//! | [`PROFILE_SAVE`] | 프로필을 더하거나 고친다 | `pn` 이름 · `pt` 종류 · `pc` 명령 · `pw` 폴더 · `pmo` 모델 · `pe` 환경 |
//! | [`PROFILE_DELETE`] | 프로필을 지운다 | `pn` |
//! | [`ROLE_ADD`] | 역할 폴더를 더한다 | `rn` 이름 · `rp` 경로 |
//! | [`ROLE_SCAN`] | 폴더 아래 `CLAUDE.md` 를 가진 폴더를 모두 더한다 | `rs` 경로 |
//! | [`ROLE_DELETE`] | 역할을 지운다 | `rd` |
//!
//! 있는 프로필을 고치면 **적은 칸만** 바꾼다 — `settings` · `add_dirs` · `args` 처럼 폼에 없는 칸은
//! 그대로 둔다(CLI `profile-set` 으로 고친다). 환경 칸은 적었으면 통째로 바꾼다.
//!
//! 폼 제출은 스크립트가 가로채 fragment 로 보낸다 — GET 제출은 문서를 떠나 흰 화면이 된다
//! (`start_form` 의 제출 주석과 같은 이유).

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::Value;

use crate::agents::{self, AgentProfile};
use crate::i18n::{t, t1};
use crate::roles::{self, Role};
use crate::session_surface::{escape, has_mark, percent_decode, query_of};
use crate::{SdkHost, SupervisorPlugin, session_surface};

pub const PROFILE_SAVE: &str = "agent-prof-save";
pub const PROFILE_DELETE: &str = "agent-prof-del";
pub const ROLE_ADD: &str = "agent-role-add";
pub const ROLE_SCAN: &str = "agent-role-scan";
pub const ROLE_DELETE: &str = "agent-role-del";

/// 관리 절이 보낸 요청.
#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    SaveProfile {
        name: String,
        agent_type: String,
        command: Option<String>,
        cwd: Option<String>,
        model: Option<String>,
        /// `None` = 환경 칸을 비웠다(있는 값을 둔다).
        env: Option<BTreeMap<String, String>>,
    },
    DeleteProfile(String),
    AddRole {
        name: String,
        path: String,
    },
    ScanRoles(String),
    DeleteRole(String),
}

/// 줄마다 `KEY=VALUE` — `=` 가 없거나 키가 빈 줄은 뺀다.
fn env_of(text: &str) -> BTreeMap<String, String> {
    text.lines()
        .filter_map(|l| {
            let (k, v) = l.split_once('=')?;
            let k = k.trim();
            (!k.is_empty()).then(|| (k.to_string(), v.trim().to_string()))
        })
        .collect()
}

pub fn parse(url: &str) -> Option<Action> {
    let q = query_of(url)?;
    let fields: Vec<&str> = q.split('&').collect();
    let get = |k: &str| -> Option<String> {
        let key = format!("{k}=");
        fields
            .iter()
            .find_map(|kv| kv.strip_prefix(key.as_str()))
            .map(percent_decode)
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    };
    if has_mark(&fields, PROFILE_SAVE) {
        return Some(Action::SaveProfile {
            name: get("pn")?,
            agent_type: get("pt").unwrap_or_else(|| "claude".into()),
            command: get("pc"),
            cwd: get("pw"),
            model: get("pmo"),
            env: get("pe").map(|e| env_of(&e)),
        });
    }
    if has_mark(&fields, PROFILE_DELETE) {
        return get("pn").map(Action::DeleteProfile);
    }
    if has_mark(&fields, ROLE_ADD) {
        return Some(Action::AddRole {
            name: get("rn")?,
            path: get("rp")?,
        });
    }
    if has_mark(&fields, ROLE_SCAN) {
        return get("rs").map(Action::ScanRoles);
    }
    if has_mark(&fields, ROLE_DELETE) {
        return get("rd").map(Action::DeleteRole);
    }
    None
}

/// 요청을 반영한다 — 성공하면 화면에 남길 한 줄.
pub fn apply(action: &Action, profiles_dir: &Path, roles_file: &Path) -> Result<String, String> {
    match action {
        Action::SaveProfile {
            name,
            agent_type,
            command,
            cwd,
            model,
            env,
        } => {
            if !agents::supported(agent_type) {
                return Err(t1("sup.err.kind_unsupported", agent_type));
            }
            let mut p = agents::load(Some(profiles_dir))
                .into_iter()
                .find(|p| &p.name == name && profiles_dir.join(format!("{name}.json")).is_file())
                .unwrap_or_else(|| AgentProfile {
                    name: name.clone(),
                    ..AgentProfile::default()
                });
            // 종류가 바뀌면 이전 종류의 명령을 들고 가지 않는다.
            if p.kind != *agent_type && command.is_none() {
                p.command = agent_type.clone();
            }
            p.kind = agent_type.clone();
            if let Some(c) = command {
                p.command = c.clone();
            }
            if p.command.trim().is_empty() {
                p.command = agent_type.clone();
            }
            if cwd.is_some() {
                p.cwd = cwd.clone();
            }
            if model.is_some() {
                p.model = model.clone();
            }
            if let Some(e) = env {
                p.env = e.clone();
            }
            agents::save(profiles_dir, &p)?;
            Ok(t1("sup.manage.saved", name))
        }
        Action::DeleteProfile(name) => {
            agents::remove(profiles_dir, name)?;
            Ok(t1("sup.manage.removed", name))
        }
        Action::AddRole { name, path } => {
            roles::add(roles_file, name, path)?;
            Ok(t1("sup.manage.role_added", name))
        }
        Action::ScanRoles(path) => {
            let added = roles::scan(roles_file, path)?;
            Ok(t1("sup.manage.roles_scanned", &added.len().to_string()))
        }
        Action::DeleteRole(name) => {
            roles::remove(roles_file, name)?;
            Ok(t1("sup.manage.role_removed", name))
        }
    }
}

impl SupervisorPlugin {
    /// 관리 요청을 반영하고 시작 폼을 다시 그린다 — 결과 한 줄을 폼 위에 남긴다.
    pub(crate) fn apply_manage(
        &mut self,
        host: &tasty_plugin_sdk::HostHandle,
        sid: u32,
        action: &Action,
    ) {
        let (Some(dir), Some(file)) = (agents::default_dir(), roles::default_file()) else {
            tracing::warn!(
                "[agent_session] surface={sid}: plugin 데이터 폴더가 없어 관리 요청을 버린다"
            );
            return;
        };
        let note = match apply(action, &dir, &file) {
            Ok(n) => n,
            Err(why) => t1("sup.manage.failed", &why),
        };
        tracing::info!("[agent_session] surface={sid}: 관리 — {note}");
        let Some(c) = self.convos.get_mut(&sid) else {
            return;
        };
        c.profiles = agents::load(Some(&dir));
        c.roles = roles::load(Some(&file));
        c.manage_note = Some(note);
        session_surface::push(&SdkHost(host), sid, c, false);
    }
}

/// 시작 폼의 역할 칸 — 명부가 비면 아무것도 안 그린다.
pub fn role_picker(roles: &[Role]) -> String {
    if roles.is_empty() {
        return String::new();
    }
    let mut h = format!(
        r##"
 <style>.roles{{display:flex;flex-wrap:wrap;gap:4px 14px;margin:2px 0 4px}}
 .roles label.role{{display:inline-flex;align-items:center;gap:4px;margin:0;color:#c8ccd4}}
 .roles input{{width:auto;margin:0}} .roles .noguide{{color:#7d8694}}</style>
 <label>{label}</label>
 <div class="roles">"##,
        label = escape(&t("sup.form.roles_label")),
    );
    for r in roles {
        let missing = if r.guide().is_none() {
            format!(
                r##" <span class="noguide">({})</span>"##,
                escape(&t("sup.manage.no_guide"))
            )
        } else {
            String::new()
        };
        h.push_str(&format!(
            r##"<label class="role" title="{path}"><input type="checkbox" name="r" value="{name}">{name}{missing}</label>"##,
            path = escape(&r.path),
            name = escape(&r.name),
        ));
    }
    h.push_str(&format!(
        r##"</div>
 <div class="note">{}</div>"##,
        escape(&t("sup.form.roles_note"))
    ));
    h
}

/// 프로필 고르기 칸의 선택지 — 이름만.
fn options(names: impl Iterator<Item = String>) -> String {
    names
        .map(|n| {
            let n = escape(&n);
            format!(r##"<option value="{n}">{n}</option>"##)
        })
        .collect()
}

/// 고칠 때 칸을 채우는 데이터 — 이름 → 칸 값. `</` 를 끊어 `<script>` 안에서 안전하게 둔다.
fn fill_data(profiles: &[AgentProfile]) -> String {
    let map: serde_json::Map<String, Value> = profiles
        .iter()
        .map(|p| {
            let env: Vec<String> = p.env.iter().map(|(k, v)| format!("{k}={v}")).collect();
            (
                p.name.clone(),
                serde_json::json!({
                    "pt": p.kind, "pc": p.command, "pw": p.cwd.clone().unwrap_or_default(),
                    "pmo": p.model.clone().unwrap_or_default(), "pe": env.join("\n"),
                }),
            )
        })
        .collect();
    Value::Object(map).to_string().replace("</", r"<\/")
}

/// 에이전트 목록 — 프로필마다 카드 한 장. 고치기는 생성 폼을 채우고, 지우기는 두 번 눌러야 간다.
fn profile_cards(profiles: &[AgentProfile]) -> String {
    if profiles.is_empty() {
        return format!(
            r##"<p class="none">{}</p>"##,
            escape(&t("sup.manage.no_profiles"))
        );
    }
    profiles
        .iter()
        .map(|p| {
            let name = escape(&p.name);
            let command = if p.command.is_empty() {
                escape(&p.kind)
            } else {
                escape(&p.command)
            };
            let cwd = p
                .cwd
                .as_deref()
                .map(|c| format!(r##"<div class="env">{}</div>"##, escape(c)))
                .unwrap_or_default();
            let env: String = p
                .env
                .iter()
                .map(|(k, v)| format!("<code>{}={}</code> ", escape(k), escape(v)))
                .collect();
            let env = if env.is_empty() {
                String::new()
            } else {
                format!(r##"<div class="env">{env}</div>"##)
            };
            format!(
                r##"<div class="prof"><div class="mg-head"><b>{name}</b> <span class="mono">{kind} · {command}</span>
 <span class="mg-acts"><button type="button" class="btn mg-edit" data-name="{name}">{edit}</button>
 <a class="btn danger mg-del" href="#pn={name}&amp;{PROFILE_DELETE}=1" data-ask="{ask}">{delete}</a></span></div>{cwd}{env}</div>"##,
                kind = escape(&p.kind),
                edit = escape(&t("sup.manage.edit")),
                ask = escape(&t("sup.manage.delete_ask")),
                delete = escape(&t("sup.manage.delete")),
            )
        })
        .collect()
}

/// 에이전트 관리 탭 — 에이전트 생성 · 에이전트 목록 · 역할 폴더와 그 제출 스크립트.
pub fn render(profiles: &[AgentProfile], roles: &[Role], note: Option<&str>) -> String {
    let types: String = agents::AGENT_TYPES
        .iter()
        .map(|k| format!(r##"<option value="{k}">{k}</option>"##))
        .collect();
    let profile_names = options(profiles.iter().map(|p| p.name.clone()));
    let role_names = options(roles.iter().map(|r| r.name.clone()));
    let role_rows: String = if roles.is_empty() {
        format!(
            r##"<p class="note">{}</p>"##,
            escape(&t("sup.manage.no_roles"))
        )
    } else {
        let rows: String = roles
            .iter()
            .map(|r| {
                format!(
                    r##"<li><b>{}</b> {}</li>"##,
                    escape(&r.name),
                    escape(&r.path)
                )
            })
            .collect();
        format!(r##"<ul class="mg-list">{rows}</ul>"##)
    };
    let note = note
        .map(|n| format!(r##"<p class="mg-note">{}</p>"##, escape(n)))
        .unwrap_or_default();
    format!(
        r##"<div id="manage">{note}
<style>.mg{{margin:6px 0 12px}} .mg-head{{display:flex;flex-wrap:wrap;gap:6px 10px;align-items:center}}
 .mg-acts{{margin-left:auto;display:inline-flex;gap:6px}} .prof .env{{overflow-wrap:anywhere}} .mg textarea{{width:100%;box-sizing:border-box;min-height:4.5em;background:#0f1114;
 border:1px solid #2a2e37;color:#c8ccd4;font:inherit}} .mg-note{{color:#5ac17d}} .mg-list{{margin:4px 0 8px;padding-left:18px;color:#8b93a1}}
 .mg-list b{{color:#c8ccd4;font-weight:600}}</style>
<h2>{create_title}</h2>
<form class="mg" id="pform" method="get" action="#">
 <label for="pn">{name}</label><input id="pn" name="pn" list="pnl" autocomplete="off">
 <datalist id="pnl">{profile_names}</datalist>
 <label for="pt">{kind}</label><select id="pt" name="pt">{types}</select>
 <label for="pc">{command}</label><input id="pc" name="pc" autocomplete="off" placeholder="{command_hint}">
 <label for="pw">{cwd}</label><input id="pw" name="pw" autocomplete="off">
 <label for="pmo">{model}</label><input id="pmo" name="pmo" autocomplete="off">
 <label for="pe">{env}</label><textarea id="pe" name="pe" placeholder="{env_hint}"></textarea>
 <input type="hidden" name="{PROFILE_SAVE}" value="1">
 <div class="row"><button type="submit">{save}</button></div>
</form>
<div class="note">{create_note}</div>
<h2>{list_title}</h2>
{cards}
<details class="more"><summary>{roles_sum}</summary>
{role_rows}
<form class="mg" method="get" action="#">
 <label>{role_name}</label><input name="rn" autocomplete="off">
 <label>{role_path}</label><input name="rp" autocomplete="off">
 <input type="hidden" name="{ROLE_ADD}" value="1">
 <div class="row"><button type="submit">{add}</button></div>
</form>
<form class="mg" method="get" action="#">
 <label>{scan_label}</label><input name="rs" autocomplete="off">
 <input type="hidden" name="{ROLE_SCAN}" value="1">
 <div class="row"><button type="submit">{scan}</button></div>
</form>
<form class="mg" method="get" action="#">
 <label>{role_delete}</label><select name="rd">{role_names}</select>
 <input type="hidden" name="{ROLE_DELETE}" value="1">
 <div class="row"><button type="submit">{delete}</button></div>
</form>
</details></div>
<script>(function(){{
var P={data};
var n=document.getElementById('pn');
if(n)n.addEventListener('change',function(){{
  var p=P[n.value]; if(!p)return;
  for(var k in p){{var e=document.getElementById(k); if(e)e.value=p[k];}}
}});
var eds=document.querySelectorAll('.mg-edit');
for(var j=0;j<eds.length;j++)eds[j].addEventListener('click',function(){{
  var nm=this.getAttribute('data-name'), p=P[nm]; if(!n||!p)return;
  n.value=nm; for(var k in p){{var e=document.getElementById(k); if(e)e.value=p[k];}}
  var f=document.getElementById('pform'); if(f)f.scrollIntoView();
  n.focus();
}});
var dels=document.querySelectorAll('.mg-del');
for(var d=0;d<dels.length;d++)dels[d].addEventListener('click',function(e){{
  if(this.getAttribute('data-armed'))return;
  e.preventDefault(); this.setAttribute('data-armed','1'); this.textContent=this.getAttribute('data-ask');
}});
var fs=document.querySelectorAll('form.mg');
for(var i=0;i<fs.length;i++)fs[i].addEventListener('submit',function(e){{
  e.preventDefault();
  location.hash=new URLSearchParams(new FormData(e.target)).toString();
}});
}})();</script>"##,
        create_title = escape(&t("sup.manage.create")),
        create_note = escape(&t("sup.manage.create_note")),
        list_title = escape(&t("sup.manage.list")),
        cards = profile_cards(profiles),
        name = escape(&t("sup.manage.name")),
        kind = escape(&t("sup.manage.agent_type")),
        command = escape(&t("sup.manage.command")),
        command_hint = escape(&t("sup.manage.command_hint")),
        cwd = escape(&t("sup.manage.cwd")),
        model = escape(&t("sup.manage.model")),
        env = escape(&t("sup.manage.env")),
        env_hint = escape(&t("sup.manage.env_hint")),
        save = escape(&t("sup.manage.save")),
        delete = escape(&t("sup.manage.delete")),
        roles_sum = escape(&t("sup.manage.roles")),
        role_name = escape(&t("sup.manage.role_name")),
        role_path = escape(&t("sup.manage.role_path")),
        add = escape(&t("sup.manage.add")),
        scan_label = escape(&t("sup.manage.scan_label")),
        scan = escape(&t("sup.manage.scan")),
        role_delete = escape(&t("sup.manage.role_delete")),
        data = fill_data(profiles),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> std::path::PathBuf {
        static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let d = std::env::temp_dir().join(format!(
            "agent-session-manage-{tag}-{}-{n}",
            std::process::id()
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// 제출 스크립트가 만드는 모양(`URLSearchParams`: 공백은 `+`, 줄바꿈은 `%0A`) 그대로 읽는다.
    #[test]
    fn a_profile_form_is_read_back() {
        let url = "about:blank#pn=pi-dev&pt=pi&pc=&pw=%2Fwork&pmo=&pe=PI_CODING_AGENT_DIR%3D%2Fp%2F.pi%2Fagent%0AX%3Da+b&agent-prof-save=1";
        let Some(Action::SaveProfile {
            name,
            agent_type,
            command,
            cwd,
            model,
            env,
        }) = parse(url)
        else {
            panic!("프로필 저장으로 안 읽혔다");
        };
        assert_eq!((name.as_str(), agent_type.as_str()), ("pi-dev", "pi"));
        assert_eq!((command, model), (None, None), "빈 칸은 값이 아니다");
        assert_eq!(cwd.as_deref(), Some("/work"));
        let env = env.unwrap();
        assert_eq!(env["PI_CODING_AGENT_DIR"], "/p/.pi/agent");
        assert_eq!(env["X"], "a b");
        assert_eq!(
            parse("about:blank#rn=b&rp=%2Fr%2Fb&agent-role-add=1"),
            Some(Action::AddRole {
                name: "b".into(),
                path: "/r/b".into()
            })
        );
        assert_eq!(
            parse("about:blank#rd=b&agent-role-del=1"),
            Some(Action::DeleteRole("b".into()))
        );
        assert_eq!(
            parse("about:blank#a=cc&agent-start=1"),
            None,
            "시작은 관리가 아니다"
        );
    }

    /// 있는 프로필을 고치면 적은 칸만 바뀐다 — 폼에 없는 `settings` · `args` 는 남는다.
    #[test]
    fn saving_over_a_profile_keeps_the_fields_the_form_does_not_show() {
        let d = tmp("save");
        let dir = d.join("profiles");
        let file = d.join("roles.json");
        let old = AgentProfile::from_json(
            "cc",
            &serde_json::json!({"agent_type":"claude","model":"opus","settings":{"a":1},"args":["--x"]}),
        )
        .unwrap();
        agents::save(&dir, &old).unwrap();
        let note = apply(
            &Action::SaveProfile {
                name: "cc".into(),
                agent_type: "claude".into(),
                command: None,
                cwd: Some("/w".into()),
                model: None,
                env: None,
            },
            &dir,
            &file,
        )
        .unwrap();
        assert!(note.contains("cc"));
        let got = agents::load(Some(&dir));
        assert_eq!(got[0].cwd.as_deref(), Some("/w"));
        assert_eq!(got[0].model.as_deref(), Some("opus"));
        assert_eq!(got[0].settings, Some(serde_json::json!({"a":1})));
        assert_eq!(got[0].args, vec!["--x".to_string()]);
        // 종류를 바꾸면 명령이 그 종류로 간다.
        apply(
            &Action::SaveProfile {
                name: "cc".into(),
                agent_type: "pi".into(),
                command: None,
                cwd: None,
                model: None,
                env: None,
            },
            &dir,
            &file,
        )
        .unwrap();
        let got = agents::load(Some(&dir));
        assert_eq!(
            (got[0].kind.as_str(), got[0].command.as_str()),
            ("pi", "pi")
        );
        let bad = apply(
            &Action::SaveProfile {
                name: "x".into(),
                agent_type: "codex".into(),
                command: None,
                cwd: None,
                model: None,
                env: None,
            },
            &dir,
            &file,
        );
        assert!(bad.is_err(), "모르는 종류는 거절한다");
    }

    /// 목록 카드의 지우기 링크(브라우저가 `&amp;` 를 푼 모양)가 지우기로 읽힌다.
    #[test]
    fn a_card_delete_link_is_read_back() {
        let h = render(&[AgentProfile::default_claude()], &[], None);
        let href = h
            .split(r#"class="btn danger mg-del" href=""#)
            .nth(1)
            .and_then(|r| r.split('"').next())
            .expect("지우기 링크가 없다")
            .replace("&amp;", "&");
        assert_eq!(
            parse(&format!("about:blank{href}")),
            Some(Action::DeleteProfile("claude".into()))
        );
    }

    /// 화면에 다섯 표식이 모두 있고, 역할 칸은 명부의 이름을 체크 칸 `r` 로 싣는다.
    #[test]
    fn the_section_carries_every_mark_and_the_picker_every_role() {
        let roles = vec![Role {
            name: "builder".into(),
            path: "/r/builder".into(),
        }];
        let h = render(&[AgentProfile::default_claude()], &roles, Some("ok"));
        // 지우기는 폼이 아니라 목록 카드의 링크다.
        assert!(
            h.contains(&format!("#pn=claude&amp;{PROFILE_DELETE}=1")),
            "카드에 지우기 표식이 없다"
        );
        for m in [PROFILE_SAVE, ROLE_ADD, ROLE_SCAN, ROLE_DELETE] {
            assert!(h.contains(&format!(r#"name="{m}""#)), "{m} 표식이 없다");
        }
        assert!(
            h.contains("form.mg"),
            "관리 폼 제출을 가로채는 스크립트가 없다"
        );
        assert!(h.contains(r#"<option value="pi">pi</option>"#));
        let p = role_picker(&roles);
        assert!(p.contains(r#"name="r" value="builder""#), "{p}");
        assert!(role_picker(&[]).is_empty());
    }
}
