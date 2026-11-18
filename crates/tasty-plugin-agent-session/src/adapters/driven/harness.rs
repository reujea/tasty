//! 하네스 꾸밈 — 인증 전용(`no_op`) 프로필이 끄는 것과 역할이 얹는 하네스 자산.
//!
//! | 종류 | 인증 전용 프로필 | 역할의 하네스 자산 |
//! |---|---|---|
//! | claude | [`CLAUDE_NO_OP_ARGS`] + 설정 폴더 `settings.json` 의 인증 env 를 자식 환경으로([`auth_env`]) | claude 하네스 폴더의 `role-settings.json` 을 프로필 `settings` 와 합쳐 `--settings` 하나로([`claude_settings`]). 스킬 · 명령은 `--add-dir` 로 claude 가 읽는다 |
//! | pi | [`PI_NO_OP_ARGS`] | `.pi/skills` · `extensions` · `prompts` 를 인자로([`pi_role_args`]) |
//!
//! claude 의 `--bare` 는 쓰지 않는다 — OAuth · 키체인을 읽지 않아 구독 로그인 프로필이 뜨지 못한다.
//! `--setting-sources project,local` 은 user 설정 · user 스킬 · user 플러그인 · user `CLAUDE.md` 를 끄고
//! 키체인 로그인은 남긴다(실측 2026-11-16, claude 2.1.311). 다만 인증을 user `settings.json` 의 `env` 에 둔
//! 프로필(게이트웨이 토큰)은 그 env 가 같이 꺼지므로 [`auth_env`] 가 인증 칸만 골라 옮긴다 — 값을 다른
//! 파일에 베끼지 않고 띄울 때마다 원본에서 읽는다. managed 설정(조직 정책)은 이 방법으로 꺼지지 않는다.
//! 자동 메모리(`<설정 폴더>/projects/<폴더>/memory/`)는 설정 출처가 아니라 그대로 읽힌다(실측 2026-11-18) —
//! 끄지 않고 둔다(사용자 결정 2026-11-18).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::adapters::driven::store::agents::AgentProfile;
use crate::adapters::driven::store::roles::Role;

/// claude 인증 전용 — user 설정 출처를 뺀다(프로젝트 · 로컬 설정은 그 작업 폴더의 것이라 둔다).
pub const CLAUDE_NO_OP_ARGS: &[&str] = &["--setting-sources", "project,local"];

/// pi 인증 전용 — 확장 · 스킬 · 프롬프트 찾기를 끈다. 역할이 주는 `-e` · `--skill` 은 그대로 읽힌다.
pub const PI_NO_OP_ARGS: &[&str] = &["--no-extensions", "--no-skills", "--no-prompt-templates"];

/// 인증으로 옮길 env 이름 — 이 앞붙이로 시작하거나 아래 목록에 있는 것.
const AUTH_ENV_PREFIXES: &[&str] = &["ANTHROPIC_", "CLAUDE_CODE_USE_"];

/// 앞붙이 밖의 인증 · 연결 env. `CLAUDE_CODE_DISABLE_EXPERIMENTAL_BETAS` 는 게이트웨이가 베타 헤더를
/// 거절할 때 쓰는 연결 설정이라 같이 옮긴다.
const AUTH_ENV_NAMES: &[&str] = &[
    "CLAUDE_CODE_OAUTH_TOKEN",
    "CLAUDE_CODE_DISABLE_EXPERIMENTAL_BETAS",
];

/// 인증으로 옮길 설정 칸 — env 가 아닌 인증.
const AUTH_SETTING_KEYS: &[&str] = &["apiKeyHelper"];

fn is_auth_env(key: &str) -> bool {
    AUTH_ENV_PREFIXES.iter().any(|p| key.starts_with(p)) || AUTH_ENV_NAMES.contains(&key)
}

/// claude 설정 폴더의 user `settings.json` — 없거나 못 읽으면 `None`.
fn user_settings(profile: &AgentProfile) -> Option<Value> {
    let dir: PathBuf = crate::adapters::driven::store::budget::config_dir(&profile.env)?;
    let text = std::fs::read_to_string(dir.join("settings.json")).ok()?;
    serde_json::from_str(&text).ok()
}

/// 인증 전용 claude 프로필의 자식 환경에 더할 인증 env — 아니면 빈 표. 프로필 `env` 가 뒤에 얹혀 이긴다.
pub fn auth_env(profile: &AgentProfile) -> BTreeMap<String, String> {
    if !profile.no_op || profile.kind != "claude" {
        return BTreeMap::new();
    }
    let Some(settings) = user_settings(profile) else {
        return BTreeMap::new();
    };
    settings
        .get("env")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter(|(k, _)| is_auth_env(k))
        .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
        .collect()
}

/// `add` 를 `base` 에 합친다 — 객체는 칸마다 깊게, 배열은 없는 항목만 뒤에 붙이고, 나머지는 `add` 가 이긴다.
/// hooks 의 사건별 배열 · `permissions.deny` 가 역할마다 쌓인다.
pub fn merge(base: &mut Value, add: &Value) {
    match (base, add) {
        (Value::Object(b), Value::Object(a)) => {
            for (k, v) in a {
                match b.get_mut(k) {
                    Some(slot) => merge(slot, v),
                    None => {
                        b.insert(k.clone(), v.clone());
                    }
                }
            }
        }
        (Value::Array(b), Value::Array(a)) => {
            for v in a {
                if !b.contains(v) {
                    b.push(v.clone());
                }
            }
        }
        (slot, v) => *slot = v.clone(),
    }
}

/// claude 의 `--settings` 하나 — 인증 전용이면 user 설정의 인증 칸, 프로필 `settings`, 고른 역할의
/// `role-settings.json` 을 이 차례로 합친다. 합칠 것이 없으면 `None`.
pub fn claude_settings(profile: &AgentProfile, roles: &[Role]) -> Option<Value> {
    let mut out: Option<Value> = None;
    let mut add = |v: &Value| match out.as_mut() {
        Some(o) => merge(o, v),
        None => out = Some(v.clone()),
    };
    if profile.no_op
        && let Some(user) = user_settings(profile)
    {
        let auth: serde_json::Map<String, Value> = AUTH_SETTING_KEYS
            .iter()
            .filter_map(|k| user.get(*k).map(|v| ((*k).to_string(), v.clone())))
            .collect();
        if !auth.is_empty() {
            add(&Value::Object(auth));
        }
    }
    if let Some(s) = &profile.settings {
        add(s);
    }
    for r in roles {
        if let Some(s) = r.claude_settings() {
            add(&s);
        }
    }
    out
}

/// 고른 역할의 pi 하네스 인자 — 역할 차례로 스킬 · 확장 · 프롬프트.
pub fn pi_role_args(roles: &[Role]) -> Vec<String> {
    let mut args = Vec::new();
    let path = |p: &Path| p.display().to_string();
    for r in roles {
        for s in r.pi_entries("skills") {
            args.extend(["--skill".to_string(), path(&s)]);
        }
        for e in r.pi_entries("extensions") {
            args.extend(["-e".to_string(), path(&e)]);
        }
        if let Some(p) = r.pi_prompts() {
            args.extend(["--prompt-template".to_string(), path(&p)]);
        }
    }
    args
}

/// 인증 전용 프로필의 끄는 인자 — 종류에 맞춰. 아니면 빈 목록.
pub fn no_op_args(profile: &AgentProfile) -> &'static [&'static str] {
    match (profile.no_op, profile.kind.as_str()) {
        (true, "claude") => CLAUDE_NO_OP_ARGS,
        (true, "pi") => PI_NO_OP_ARGS,
        _ => &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tmp(tag: &str) -> PathBuf {
        static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let d = std::env::temp_dir().join(format!(
            "agent-session-harness-{tag}-{}-{n}",
            std::process::id()
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn profile(config: &Path, no_op: bool) -> AgentProfile {
        let mut p = AgentProfile::default_claude();
        p.no_op = no_op;
        p.env
            .insert("CLAUDE_CONFIG_DIR".into(), config.display().to_string());
        p
    }

    fn role(dir: &Path, name: &str, settings: Option<&str>) -> Role {
        let root = dir.join(name);
        let claude = root.join(crate::adapters::driven::store::roles::CLAUDE_DIR);
        std::fs::create_dir_all(&claude).unwrap();
        if let Some(s) = settings {
            std::fs::write(
                claude.join(crate::adapters::driven::store::roles::ROLE_SETTINGS),
                s,
            )
            .unwrap();
        }
        Role {
            name: name.into(),
            path: root.display().to_string(),
            agent_type: None,
        }
    }

    /// 인증 env 만 옮긴다 — 다른 env 와 인증 전용이 아닌 프로필은 건드리지 않는다.
    #[test]
    fn only_auth_env_is_carried_and_only_for_no_op_claude() {
        let d = tmp("auth");
        std::fs::write(
            d.join("settings.json"),
            r#"{"env":{"ANTHROPIC_AUTH_TOKEN":"t","ANTHROPIC_BASE_URL":"u",
                "CLAUDE_CODE_DISABLE_EXPERIMENTAL_BETAS":"1","PYTHONUTF8":"1","STATUSLINE":"/s"},
               "apiKeyHelper":"/k","enabledPlugins":{"x@m":true}}"#,
        )
        .unwrap();
        let env = auth_env(&profile(&d, true));
        assert_eq!(
            env.keys().map(String::as_str).collect::<Vec<_>>(),
            vec![
                "ANTHROPIC_AUTH_TOKEN",
                "ANTHROPIC_BASE_URL",
                "CLAUDE_CODE_DISABLE_EXPERIMENTAL_BETAS"
            ]
        );
        assert!(auth_env(&profile(&d, false)).is_empty());
        let mut pi = profile(&d, true);
        pi.kind = "pi".into();
        assert!(auth_env(&pi).is_empty());
        // 설정 칸 쪽 인증(apiKeyHelper)은 --settings 로 간다. 플러그인은 옮기지 않는다.
        let s = claude_settings(&profile(&d, true), &[]).unwrap();
        assert_eq!(s, json!({"apiKeyHelper":"/k"}));
        assert_eq!(claude_settings(&profile(&d, false), &[]), None);
    }

    /// 프로필 settings 와 역할 설정은 하나로 합친다 — hooks 는 쌓이고 스칼라는 뒤가 이긴다.
    #[test]
    fn settings_from_the_profile_and_roles_merge_into_one() {
        let d = tmp("merge");
        let a = role(
            &d,
            "a",
            Some(
                r#"{"hooks":{"Stop":[{"hooks":[{"type":"command","command":"a"}]}]},"model":"x"}"#,
            ),
        );
        let b = role(
            &d,
            "b",
            Some(
                r#"{"hooks":{"Stop":[{"hooks":[{"type":"command","command":"b"}]}]},"model":"y",
                    "enabledPlugins":{"p@m":true}}"#,
            ),
        );
        let none = role(&d, "none", None);
        let mut p = profile(&d, false);
        p.settings = Some(json!({"permissions":{"deny":["Read(x)"]}}));
        let s = claude_settings(&p, &[a, b, none]).unwrap();
        assert_eq!(s["hooks"]["Stop"].as_array().unwrap().len(), 2);
        assert_eq!(s["model"], "y");
        assert_eq!(s["enabledPlugins"]["p@m"], true);
        assert_eq!(s["permissions"]["deny"], json!(["Read(x)"]));
        let mut same = json!({"deny":["a"]});
        merge(&mut same, &json!({"deny":["a","b"]}));
        assert_eq!(same, json!({"deny":["a","b"]}), "같은 항목은 한 번만");
    }

    #[test]
    fn pi_roles_become_skill_extension_and_prompt_args() {
        let d = tmp("pi");
        let root = d.join("r");
        for sub in ["skills/s1", "extensions/e.ts", "prompts"] {
            std::fs::create_dir_all(root.join(".pi").join(sub)).unwrap();
        }
        let r = Role {
            name: "r".into(),
            path: root.display().to_string(),
            agent_type: None,
        };
        let args = pi_role_args(&[r]).join(" ");
        let base = root.join(".pi").display().to_string();
        assert_eq!(
            args,
            format!(
                "--skill {base}/skills/s1 -e {base}/extensions/e.ts --prompt-template {base}/prompts"
            )
        );
        let mut p = AgentProfile::default_claude();
        assert!(no_op_args(&p).is_empty());
        p.no_op = true;
        assert_eq!(no_op_args(&p), CLAUDE_NO_OP_ARGS);
        p.kind = "pi".into();
        assert_eq!(no_op_args(&p), PI_NO_OP_ARGS);
    }
}
