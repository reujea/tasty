//! 유령 세션 정리의 **조회와 실행** — 판정 규칙은 [`crate::domain::orphan`] 이 갖는다.
//!
//! 대화 파일은 claude 가 프로필 설정 폴더에 남긴 `projects/*/<좌표>.jsonl` 이다
//! ([`crate::adapters::driven::store::budget::find_transcript`] 와 같은 자리). 그 함수는 "없다" 와
//! "못 읽었다" 를 둘 다 `None` 으로 내므로 여기서는 쓰지 않는다 — 그 둘을 섞으면 권한 문제 하나로
//! 멀쩡한 세션이 지워진다.

use std::path::Path;

use super::{Registry, Session};
use crate::adapters::driven::store::{agents, budget};
use crate::domain::orphan::{Facts, Lookup, Pruned, Verdict, judge};
use crate::ports::supervisor::{PruneScope, Supervisor};

/// 그 경로에 파일이 있나 — 못 물어봤으면 `None`.
fn probe(p: &Path) -> Option<bool> {
    match std::fs::metadata(p) {
        Ok(m) => Some(m.is_file()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(false),
        Err(_) => None,
    }
}

/// 설정 폴더에서 그 좌표의 대화 파일을 찾는다 — 하나라도 못 들여다본 자리가 있으면 `Unknown`.
pub fn lookup(config_dir: &Path, coord: &str) -> Lookup {
    // 좌표가 경로를 벗어나면 조회하지 않는다 — claude 가 낸 좌표는 UUID 모양이다.
    if coord.is_empty() || coord.contains(['/', '\\']) || coord.starts_with('.') {
        return Lookup::Unknown;
    }
    let root = config_dir.join("projects");
    let name = format!("{coord}.jsonl");
    let Ok(entries) = std::fs::read_dir(&root) else {
        return Lookup::Unknown;
    };
    let mut blind = false;
    match probe(&root.join(&name)) {
        Some(true) => return Lookup::Found,
        Some(false) => {}
        None => blind = true,
    }
    for entry in entries {
        let Ok(entry) = entry else {
            blind = true;
            continue;
        };
        let path = entry.path();
        // 프로젝트 폴더가 링크일 수 있다 — 따라가서 폴더인지 본다.
        let is_dir = match entry.file_type() {
            Ok(t) if t.is_dir() => true,
            Ok(t) if t.is_symlink() => path.is_dir(),
            Ok(_) => false,
            Err(_) => {
                blind = true;
                continue;
            }
        };
        if !is_dir {
            continue;
        }
        match probe(&path.join(&name)) {
            Some(true) => return Lookup::Found,
            Some(false) => {}
            None => blind = true,
        }
    }
    if blind {
        Lookup::Unknown
    } else {
        Lookup::Missing
    }
}

/// 세션 하나의 대화 파일 조회 — 대화 파일 자리를 아는 것은 claude 프로필뿐이다.
fn lookup_for(profiles: &[agents::AgentProfile], agent: &str, kind: &str, coord: &str) -> Lookup {
    if kind != "claude" {
        return Lookup::Unknown;
    }
    let Some(profile) = profiles
        .iter()
        .find(|p| p.name == agent && p.kind == "claude")
    else {
        return Lookup::Unknown;
    };
    match budget::config_dir(&profile.env) {
        Some(dir) => lookup(&dir, coord),
        None => Lookup::Unknown,
    }
}

/// 표 전체를 판정한다 — 만든 순서대로.
fn judge_all(reg: &Registry) -> Vec<(String, Verdict)> {
    let mut sessions: Vec<std::sync::Arc<Session>> = reg.table().values().cloned().collect();
    // 파일을 보는 동안 표와 세션을 잠그지 않는다 — 사실만 떠 온다.
    let facts: Vec<_> = {
        let mut snap: Vec<_> = sessions
            .drain(..)
            .map(|s| {
                let g = s.lock();
                (g.rec.clone(), g.live.is_some())
            })
            .collect();
        snap.sort_by(|a, b| (a.0.created_unix, &a.0.id).cmp(&(b.0.created_unix, &b.0.id)));
        snap
    };
    let profiles = reg.profiles();
    facts
        .into_iter()
        .map(|(rec, running)| {
            let has_coordinate = !rec.coord.is_empty();
            // 판정에 쓰이지 않는 조회는 하지 않는다 — 도는 세션 · 빈 세션은 파일을 안 본다.
            let lookup = if running || !has_coordinate || !rec.has_conversation {
                Lookup::Unknown
            } else {
                lookup_for(&profiles, &rec.agent_name, &rec.kind, &rec.coord)
            };
            let v = judge(Facts {
                has_conversation: rec.has_conversation,
                has_coordinate,
                running,
                lookup,
            });
            (rec.id, v)
        })
        .collect()
}

/// 판정하고 범위 안의 유령을 지운다. 지우기는 `delete` 를 지나므로 그 사이 뜬 세션은 거절된다.
pub(super) fn run(sup: &impl Supervisor, reg: &Registry, scope: &PruneScope<'_>) -> Pruned {
    let verdicts = judge_all(reg);
    let mut out = Pruned {
        applied: scope.apply,
        scanned: verdicts.len(),
        ..Default::default()
    };
    let mut doomed = Vec::new();
    for (id, v) in verdicts {
        match v {
            Verdict::Keep => {}
            Verdict::Undetermined => out.undetermined.push(id),
            Verdict::Orphan => match scope.linked {
                None => out.undetermined.push(id),
                Some(l) if l.contains(&id) => out.linked.push(id),
                Some(_) => doomed.push(id),
            },
        }
    }
    if !scope.apply {
        out.orphans = doomed;
        return out;
    }
    for id in doomed {
        if scope.only.is_some_and(|o| !o.contains(&id)) {
            out.orphans.push(id);
            continue;
        }
        match sup.delete(&id) {
            Ok(()) => {
                tracing::info!("[agent_session] 유령 세션 삭제 {id}");
                out.deleted.push(id);
            }
            Err(e) => {
                tracing::warn!("[agent_session] 유령 세션 {id} 삭제 실패: {e}");
                out.failed.push((id, e.to_string()));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> std::path::PathBuf {
        static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let d = std::env::temp_dir().join(format!("agent-prune-{tag}-{}-{n}", std::process::id()));
        if let Err(e) = std::fs::remove_dir_all(&d)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            panic!("임시 폴더를 못 비웠다: {e}");
        }
        std::fs::create_dir_all(&d).expect("임시 폴더");
        d
    }

    #[test]
    fn the_lookup_tells_found_missing_and_unreadable_apart() {
        let d = tmp("lookup");
        // 설정 폴더는 있는데 `projects` 가 없다 — 어디를 볼지 모르는 것이다.
        assert_eq!(lookup(&d, "c1"), Lookup::Unknown);
        std::fs::create_dir_all(d.join("projects/-w")).expect("mkdir");
        assert_eq!(lookup(&d, "c1"), Lookup::Missing);
        std::fs::write(d.join("projects/-w/c1.jsonl"), b"{}\n").expect("write");
        assert_eq!(lookup(&d, "c1"), Lookup::Found);
        assert_eq!(lookup(&d.join("nope"), "c1"), Lookup::Unknown);
        assert_eq!(
            lookup(&d, "../c1"),
            Lookup::Unknown,
            "좌표가 경로를 벗어난다"
        );
    }

    #[cfg(unix)]
    #[test]
    fn an_unreadable_project_folder_makes_the_lookup_unknown() {
        use std::os::unix::fs::PermissionsExt;
        let d = tmp("perm");
        let locked = d.join("projects/-locked");
        std::fs::create_dir_all(&locked).expect("mkdir");
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).expect("chmod");
        // root 는 권한을 무시한다 — 그때는 이 시험이 아무것도 못 잰다.
        let blind = std::fs::metadata(locked.join("x.jsonl"))
            .is_err_and(|e| e.kind() == std::io::ErrorKind::PermissionDenied);
        let got = lookup(&d, "c1");
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        if blind {
            assert_eq!(
                got,
                Lookup::Unknown,
                "못 들여다본 폴더가 있으면 없다고 하지 않는다"
            );
        }
    }
}
