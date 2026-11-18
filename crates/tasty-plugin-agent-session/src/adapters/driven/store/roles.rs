//! 역할 폴더 명부 — 세션을 띄울 때 여러 개를 골라 얹는 지침 · 하네스 설정 묶음.
//!
//! 역할 폴더는 `CLAUDE.md`(지침) 나 하네스 폴더(`.claude/` · `.pi/`)를 가진 폴더 하나다. 명부는 `$TASTY_PLUGIN_DATA_DIR/roles.json`
//! 한 파일이고 이름 → 경로를 적는다.
//!
//! ```json
//! { "roles": [ { "name": "builder", "path": "/home/me/roles/builder", "agent_type": "claude" } ] }
//! ```
//!
//! `agent_type` 은 고를 수 있는 칸이고(없으면 지정 안 함) **표시만** 한다 — 연결 탭 역할 표의 라벨이다.
//! 다른 종류의 세션에도 그 역할을 고를 수 있다(사용자 결정 2026-11-18).
//!
//! 얹는 법은 agent 종류마다 다르다(`local::build_args`):
//!
//! | 종류 | 역할 폴더 하나당 |
//! |---|---|
//! | claude | `--add-dir <폴더>` + 환경 `CLAUDE_CODE_ADDITIONAL_DIRECTORIES_CLAUDE_MD=1`(추가 폴더의 `CLAUDE.md` 를 읽게 한다) |
//! | pi | `--append-system-prompt <폴더>/CLAUDE.md`(pi 는 추가 폴더가 없다) |
//!
//! 하네스 폴더는 그 종류의 세션에만 얹는다(`harness`):
//!
//! | 자리 | 종류 | 얹는 법 |
//! |---|---|---|
//! | `.claude/skills` · `commands` · `agents` | claude | `--add-dir <폴더>` 로 claude 가 직접 읽는다(스킬 이름에 앞붙이가 없다) |
//! | `.claude/role-settings.json` | claude | hooks · enabledPlugins · env · permissions 등 — 다른 역할 · 프로필 `settings` 와 합쳐 `--settings` 하나로 |
//! | `.pi/skills/<스킬>` | pi | 항목마다 `--skill` |
//! | `.pi/extensions/<항목>` | pi | 항목마다 `-e` |
//! | `.pi/prompts` | pi | `--prompt-template` |
//!
//! `role-settings.json` 은 일부러 `settings.json` 이 아니다 — 역할 폴더를 작업 폴더로 열었을 때 claude 가
//! 프로젝트 설정으로 한 번 더 읽지 않게 한다.
//!
//! 프로필은 세션 하나에 하나만 고르고, 역할은 여럿을 고른다.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::adapters::driven::store::agents;

/// 역할의 지침 파일 이름.
pub const GUIDE: &str = "CLAUDE.md";

/// claude 하네스 폴더.
pub const CLAUDE_DIR: &str = ".claude";

/// pi 하네스 폴더.
pub const PI_DIR: &str = ".pi";

/// claude 역할 설정 파일 — `CLAUDE_DIR` 아래.
pub const ROLE_SETTINGS: &str = "role-settings.json";

/// claude 가 `--add-dir` 폴더의 `CLAUDE.md` 를 읽게 하는 환경.
pub const CLAUDE_ADD_DIR_GUIDE_ENV: &str = "CLAUDE_CODE_ADDITIONAL_DIRECTORIES_CLAUDE_MD";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Role {
    pub name: String,
    pub path: String,
    /// 이 역할을 쓰는 에이전트 종류([`agents::AGENT_TYPES`] 중 하나) — `None` 은 지정 안 함.
    pub agent_type: Option<String>,
}

/// 역할을 더할 때 에이전트 타입을 어떻게 할지 — 같은 이름을 다시 더하면 있는 역할을 바꾼다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TypeEdit<'a> {
    /// 있는 값을 둔다(새 역할이면 지정 안 함) — 가져오기 · 타입을 안 준 CLI.
    Keep,
    /// 이 값으로 정한다 — `None` 은 지운다.
    Set(Option<&'a str>),
}

impl Role {
    pub fn to_json(&self) -> Value {
        json!({
            "name": self.name,
            "path": self.path,
            "agent_type": self.agent_type,
            "guide": self.guide().is_some(),
            "harness": self.harness(),
        })
    }

    /// 하네스 폴더를 가진 종류 — `claude` · `pi` 순.
    pub fn harness(&self) -> Vec<&'static str> {
        let root = Path::new(&self.path);
        [("claude", CLAUDE_DIR), ("pi", PI_DIR)]
            .into_iter()
            .filter(|(_, d)| root.join(d).is_dir())
            .map(|(k, _)| k)
            .collect()
    }

    /// claude 역할 설정 — 파일이 없으면 `None`, 못 읽으면 로그를 남기고 `None`(세션은 뜬다).
    pub fn claude_settings(&self) -> Option<Value> {
        let file = Path::new(&self.path).join(CLAUDE_DIR).join(ROLE_SETTINGS);
        let text = std::fs::read_to_string(&file).ok()?;
        match serde_json::from_str::<Value>(&text) {
            Ok(v) if v.is_object() => Some(v),
            Ok(_) => {
                tracing::warn!("역할 설정이 객체가 아니다({})", file.display());
                None
            }
            Err(e) => {
                tracing::warn!("역할 설정을 못 읽었다({}): {e}", file.display());
                None
            }
        }
    }

    /// pi 하네스 항목 — `.pi/<sub>` 아래 항목을 이름 순으로. 숨김 항목은 뺀다.
    pub fn pi_entries(&self, sub: &str) -> Vec<PathBuf> {
        let Ok(entries) = std::fs::read_dir(Path::new(&self.path).join(PI_DIR).join(sub)) else {
            return Vec::new();
        };
        let mut out: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| !n.starts_with('.'))
            })
            .collect();
        out.sort();
        out
    }

    /// pi 프롬프트 폴더 — 없으면 `None`.
    pub fn pi_prompts(&self) -> Option<PathBuf> {
        let d = Path::new(&self.path).join(PI_DIR).join("prompts");
        d.is_dir().then_some(d)
    }

    /// 지침 파일 — 없으면 `None`.
    pub fn guide(&self) -> Option<PathBuf> {
        let p = Path::new(&self.path).join(GUIDE);
        p.is_file().then_some(p)
    }

    /// 화면에 보일 **설명** — 지침 파일의 첫 뜻 있는 줄이다. 명부에는 이름과 경로만 적으므로
    /// 설명을 따로 들고 있지 않다. 지침이 없거나 읽히는 줄이 없으면 `None`.
    ///
    /// 머리글 표시(`#`)와 인용 표시(`>`)는 떼고, 길면 줄인다 — 표 한 줄에 들어가야 한다.
    pub fn summary(&self) -> Option<String> {
        use std::io::BufRead;
        // 앞 몇 줄만 읽는다 — 지침 파일은 수백 KB 일 수 있고 우리가 쓰는 것은 첫 줄 하나다.
        let f = std::fs::File::open(self.guide()?).ok()?;
        let lines: Vec<String> = std::io::BufReader::new(f)
            .lines()
            .take(SUMMARY_SCAN_LINES)
            .map_while(Result::ok)
            .collect();
        let line = lines
            .iter()
            .map(|l| l.trim().trim_start_matches(['#', '>']).trim())
            .find(|l| !l.is_empty())?;
        let short: String = line.chars().take(SUMMARY_MAX).collect();
        let out = if short.chars().count() < line.chars().count() {
            format!("{short}…")
        } else {
            short
        };
        (!out.is_empty()).then_some(out)
    }
}

/// 설명을 찾을 때 읽는 줄 수 — 앞부분만 본다(큰 지침 파일을 다 훑지 않는다).
const SUMMARY_SCAN_LINES: usize = 40;

/// 표 한 칸에 보일 설명의 글자 수 상한.
const SUMMARY_MAX: usize = 120;

/// 명부 파일 — `$TASTY_PLUGIN_DATA_DIR/roles.json`.
pub fn default_file() -> Option<PathBuf> {
    std::env::var_os("TASTY_PLUGIN_DATA_DIR").map(|d| PathBuf::from(d).join("roles.json"))
}

/// 명부를 읽는다 — 파일이 없으면 빈 명부, 못 읽으면 로그를 남기고 빈 명부다.
pub fn load(file: Option<&Path>) -> Vec<Role> {
    let Some(file) = file else {
        return Vec::new();
    };
    let Ok(text) = std::fs::read_to_string(file) else {
        return Vec::new();
    };
    let v: Value = match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(e) => {
            tracing::warn!("역할 명부를 못 읽었다({}): {e}", file.display());
            return Vec::new();
        }
    };
    let mut out: Vec<Role> = v
        .get("roles")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|r| {
            let s = |k: &str| r.get(k).and_then(Value::as_str).map(str::to_string);
            Some(Role {
                name: s("name")?,
                path: s("path")?,
                // 모르는 종류는 지정 안 함으로 읽는다 — 손으로 고친 명부 하나로 역할을 잃지 않는다.
                agent_type: s("agent_type").filter(|k| agents::supported(k)),
            })
        })
        .filter(|r| agents::valid_name(&r.name))
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

fn store(file: &Path, roles: &[Role]) -> Result<(), String> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let row = |r: &Role| {
        let mut v = json!({"name": r.name, "path": r.path});
        if let Some(k) = &r.agent_type {
            v["agent_type"] = json!(k);
        }
        v
    };
    let body = json!({ "roles": roles.iter().map(row).collect::<Vec<_>>() });
    let tmp = file.with_extension("json.tmp");
    std::fs::write(&tmp, body.to_string())
        .and_then(|_| std::fs::rename(&tmp, file))
        .map_err(|e| e.to_string())
}

/// 역할을 더하거나 바꾼다 — 폴더가 실제로 있어야 하고 경로는 절대 경로로 적는다.
pub fn add(file: &Path, name: &str, path: &str, agent_type: TypeEdit<'_>) -> Result<Role, String> {
    if !agents::valid_name(name) {
        return Err(crate::domain::i18n::t1("sup.profile.bad_name", name));
    }
    let abs = std::fs::canonicalize(path).map_err(|e| format!("{path}: {e}"))?;
    if !abs.is_dir() {
        return Err(crate::domain::i18n::t1("sup.role.not_dir", path));
    }
    let mut roles = load(Some(file));
    let agent_type = match agent_type {
        TypeEdit::Keep => roles
            .iter()
            .find(|r| r.name == name)
            .and_then(|r| r.agent_type.clone()),
        TypeEdit::Set(None) => None,
        TypeEdit::Set(Some(k)) if agents::supported(k) => Some(k.to_string()),
        TypeEdit::Set(Some(k)) => {
            return Err(crate::domain::i18n::t1("sup.err.kind_unsupported", k));
        }
    };
    let role = Role {
        name: name.to_string(),
        path: abs.display().to_string(),
        agent_type,
    };
    roles.retain(|r| r.name != name);
    roles.push(role.clone());
    roles.sort_by(|a, b| a.name.cmp(&b.name));
    store(file, &roles)?;
    Ok(role)
}

/// 역할 폴더인가 — 지침 파일이나 하네스 폴더가 있다.
fn is_role_dir(p: &Path) -> bool {
    p.join(GUIDE).is_file() || p.join(CLAUDE_DIR).is_dir() || p.join(PI_DIR).is_dir()
}

/// 폴더 아래에서 역할 폴더([`is_role_dir`])를 모두 역할로 더한다(이름 = 폴더 이름).
/// 이름 규칙에 안 맞는 폴더는 건너뛴다. 더한 역할을 돌려준다.
pub fn scan(file: &Path, parent: &str) -> Result<Vec<Role>, String> {
    let entries = std::fs::read_dir(parent).map_err(|e| format!("{parent}: {e}"))?;
    let mut found: Vec<(String, PathBuf)> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| is_role_dir(p))
        .filter_map(|p| {
            let name = p.file_name()?.to_str()?.to_string();
            agents::valid_name(&name).then_some((name, p))
        })
        .collect();
    found.sort();
    let mut added = Vec::new();
    for (name, p) in found {
        // 다시 가져와도 정해 둔 타입은 남는다.
        added.push(add(file, &name, &p.display().to_string(), TypeEdit::Keep)?);
    }
    Ok(added)
}

/// 역할을 지운다 — 없으면 오류다.
pub fn remove(file: &Path, name: &str) -> Result<(), String> {
    let mut roles = load(Some(file));
    let before = roles.len();
    roles.retain(|r| r.name != name);
    if roles.len() == before {
        return Err(crate::domain::i18n::t1("sup.role.unknown", name));
    }
    store(file, &roles)
}

/// 요청 칸의 역할 이름 — 배열이거나 쉼표로 나눈 글(CLI `--roles a,b`)이다. 폼 값처럼 `params.params`
/// 아래에 와도 본다. 빈 이름은 뺀다.
pub fn names_of(params: &Value) -> Vec<String> {
    let v = params
        .pointer("/params/roles")
        .or_else(|| params.get("roles"));
    let names: Vec<String> = match v {
        Some(Value::Array(a)) => a
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect(),
        Some(Value::String(s)) => s.split(',').map(str::to_string).collect(),
        _ => Vec::new(),
    };
    names
        .into_iter()
        .map(|n| n.trim().to_string())
        .filter(|n| !n.is_empty())
        .collect()
}

/// 고른 이름을 명부에서 찾는다 — 모르는 이름은 `Err` 로 모아 낸다.
pub fn resolve<'a>(all: &'a [Role], names: &[String]) -> Result<Vec<&'a Role>, Vec<String>> {
    let mut found = Vec::new();
    let mut missing = Vec::new();
    for n in names {
        match all.iter().find(|r| &r.name == n) {
            Some(r) => found.push(r),
            None => missing.push(n.clone()),
        }
    }
    if missing.is_empty() {
        Ok(found)
    } else {
        Err(missing)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let d = std::env::temp_dir().join(format!(
            "agent-session-roles-{tag}-{}-{n}",
            std::process::id()
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn role_dir(parent: &Path, name: &str, guide: bool) -> PathBuf {
        let d = parent.join(name);
        std::fs::create_dir_all(&d).unwrap();
        if guide {
            std::fs::write(d.join(GUIDE), "# role").unwrap();
        }
        d
    }

    #[test]
    fn roles_are_added_listed_resolved_and_removed() {
        let d = tmp("cycle");
        let file = d.join("roles.json");
        let b = role_dir(&d, "builder", true);
        let t = role_dir(&d, "tester", false);
        add(&file, "builder", b.to_str().unwrap(), TypeEdit::Keep).unwrap();
        add(&file, "tester", t.to_str().unwrap(), TypeEdit::Keep).unwrap();
        let all = load(Some(&file));
        assert_eq!(
            all.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(),
            vec!["builder", "tester"]
        );
        assert!(all[0].guide().is_some() && all[1].guide().is_none());
        let picked = resolve(&all, &["tester".into(), "builder".into()]).unwrap();
        assert_eq!(picked[0].name, "tester", "고른 순서를 지킨다");
        assert_eq!(
            resolve(&all, &["nope".into(), "builder".into()]).unwrap_err(),
            vec!["nope".to_string()]
        );
        remove(&file, "tester").unwrap();
        assert_eq!(load(Some(&file)).len(), 1);
        assert!(remove(&file, "tester").is_err(), "없는 역할은 오류다");
    }

    #[test]
    fn a_missing_folder_or_a_bad_name_is_refused() {
        let d = tmp("refuse");
        let file = d.join("roles.json");
        assert!(
            add(
                &file,
                "x",
                d.join("absent").to_str().unwrap(),
                TypeEdit::Keep
            )
            .is_err()
        );
        assert!(add(&file, "../x", d.to_str().unwrap(), TypeEdit::Keep).is_err());
        assert!(load(Some(&file)).is_empty());
    }

    #[test]
    fn names_come_from_an_array_or_a_comma_list() {
        assert_eq!(
            names_of(&json!({"params":{"roles":["a","b"]}})),
            vec!["a".to_string(), "b".to_string()]
        );
        assert_eq!(
            names_of(&json!({"roles":" a, ,b "})),
            vec!["a".to_string(), "b".to_string()]
        );
        assert!(names_of(&json!({})).is_empty());
    }

    /// 타입은 정하고 · 두고 · 지운다. 모르는 종류는 거절하고, 다시 가져와도 정한 타입이 남는다.
    #[test]
    fn the_agent_type_is_set_kept_cleared_and_survives_a_rescan() {
        let d = tmp("type");
        let file = d.join("roles.json");
        let parent = d.join("tpl");
        let b = role_dir(&parent, "builder", true);
        let b = b.to_str().unwrap();
        let typed = |f: &Path| load(Some(f))[0].agent_type.clone();
        assert_eq!(
            add(&file, "builder", b, TypeEdit::Set(Some("pi")))
                .unwrap()
                .agent_type
                .as_deref(),
            Some("pi")
        );
        assert_eq!(typed(&file).as_deref(), Some("pi"), "명부에 적혀야 한다");
        add(&file, "builder", b, TypeEdit::Keep).unwrap();
        assert_eq!(
            typed(&file).as_deref(),
            Some("pi"),
            "Keep 은 있는 값을 둔다"
        );
        scan(&file, parent.to_str().unwrap()).unwrap();
        assert_eq!(
            typed(&file).as_deref(),
            Some("pi"),
            "가져오기가 타입을 지웠다"
        );
        assert!(add(&file, "builder", b, TypeEdit::Set(Some("codex"))).is_err());
        assert_eq!(
            typed(&file).as_deref(),
            Some("pi"),
            "거절한 요청이 명부를 바꿨다"
        );
        add(&file, "builder", b, TypeEdit::Set(None)).unwrap();
        assert_eq!(typed(&file), None);
        assert!(
            !std::fs::read_to_string(&file)
                .unwrap()
                .contains("agent_type"),
            "지정 안 함은 칸을 적지 않는다"
        );
        // 손으로 적은 모르는 종류는 지정 안 함으로 읽고 역할은 남긴다.
        std::fs::write(
            &file,
            format!(r#"{{"roles":[{{"name":"builder","path":"{b}","agent_type":"codex"}}]}}"#),
        )
        .unwrap();
        assert_eq!(load(Some(&file)).len(), 1);
        assert_eq!(typed(&file), None);
    }

    /// 템플릿 폴더 하나로 역할을 한꺼번에 더한다 — 지침도 하네스 폴더도 없는 폴더는 역할이 아니다.
    #[test]
    fn scanning_a_parent_adds_every_folder_with_a_guide_or_a_harness() {
        let d = tmp("scan");
        let parent = d.join("_role_template");
        role_dir(&parent, "builder", true);
        role_dir(&parent, "legal", true);
        role_dir(&parent, "notes", false);
        std::fs::create_dir_all(role_dir(&parent, "plugs", false).join(CLAUDE_DIR)).unwrap();
        std::fs::create_dir_all(role_dir(&parent, "pi-only", false).join(PI_DIR)).unwrap();
        let file = d.join("roles.json");
        let added = scan(&file, parent.to_str().unwrap()).unwrap();
        assert_eq!(
            added.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(),
            vec!["builder", "legal", "pi-only", "plugs"]
        );
    }

    /// 하네스 폴더는 종류별로 읽는다 — claude 설정은 객체만, pi 항목은 숨김을 빼고 이름 순.
    #[test]
    fn harness_assets_are_read_per_agent_type() {
        let d = tmp("harness");
        let root = role_dir(&d, "mix", false);
        let role = Role {
            name: "mix".into(),
            path: root.display().to_string(),
            agent_type: None,
        };
        assert!(role.harness().is_empty() && role.claude_settings().is_none());
        std::fs::create_dir_all(root.join(CLAUDE_DIR)).unwrap();
        std::fs::write(
            root.join(CLAUDE_DIR).join(ROLE_SETTINGS),
            r#"{"enabledPlugins":{"p@m":true}}"#,
        )
        .unwrap();
        for sub in [
            "skills/b",
            "skills/a",
            "skills/.hidden",
            "extensions/e.ts",
            "prompts",
        ] {
            std::fs::create_dir_all(root.join(PI_DIR).join(sub)).unwrap();
        }
        assert_eq!(role.harness(), vec!["claude", "pi"]);
        assert_eq!(
            role.claude_settings().unwrap()["enabledPlugins"]["p@m"],
            true
        );
        let skills: Vec<String> = role
            .pi_entries("skills")
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(skills, vec!["a", "b"]);
        assert_eq!(role.pi_entries("extensions").len(), 1);
        assert!(role.pi_prompts().is_some());
        assert_eq!(role.to_json()["harness"], json!(["claude", "pi"]));
        std::fs::write(root.join(CLAUDE_DIR).join(ROLE_SETTINGS), "[1]").unwrap();
        assert!(role.claude_settings().is_none(), "객체가 아니면 버린다");
    }
}
