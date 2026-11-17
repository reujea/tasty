//! **유령 세션 정리** — 탭에 물린 세션을 범위에서 빼고 supervisor 에 판정 · 삭제를 맡긴다.
//!
//! 탭에 물린 세션은 유령이어도 지우지 않는다. surface 는 세션 하나를 `surface.meta` 로 들고 있어
//! 기록을 지우면 그 탭이 없는 세션을 가리키게 된다 — 탭을 닫거나 다른 세션을 고르는 것은 사람의
//! 몫이다. 어느 탭이 무엇을 드는지 못 읽었으면 유령을 모두 판정 불가로 돌린다.

use crate::application::surface_link;
use crate::domain::orphan::Pruned;
use crate::ports::host::HostCall;
use crate::ports::supervisor::{ClientError, PruneScope, Supervisor};

/// 탭에 물린 세션 id — 하나라도 못 읽었으면 `None`.
fn linked_sessions<H: HostCall>(host: &H) -> Option<Vec<String>> {
    match surface_link::surfaces_by_session(host) {
        Ok((pairs, 0)) => Some(pairs.into_iter().map(|(_, s)| s).collect()),
        Ok((_, unreadable)) => {
            tracing::warn!(
                "[agent_session] 정리: 탭 {unreadable}개를 못 읽어 유령을 지우지 않는다"
            );
            None
        }
        Err(e) => {
            tracing::warn!("[agent_session] 정리: 탭 연결을 못 읽어 유령을 지우지 않는다: {e}");
            None
        }
    }
}

/// 미리보기(`apply == false`) 또는 적용. `only` 는 미리보기에서 확인한 id 다.
pub fn run<H: HostCall, S: Supervisor>(
    host: &H,
    sup: &S,
    apply: bool,
    only: Option<&[String]>,
) -> Result<Pruned, ClientError> {
    let linked = linked_sessions(host);
    sup.prune(&PruneScope {
        apply,
        only,
        linked: linked.as_deref(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::application::surface_link::tests_support::FakeHost;
    use crate::ports::supervisor::fake::FakeSupervisor;

    #[test]
    fn linked_tabs_are_passed_and_an_unreadable_host_passes_none() {
        let sup = FakeSupervisor::new();
        let host = FakeHost::linked(7, "s-tab");
        let only = vec!["a".to_string()];
        run(&host, &sup, true, Some(&only)).unwrap();
        assert_eq!(
            sup.calls.borrow().last().unwrap(),
            r#"prune:apply=true only=Some(["a"]) linked=Some(["s-tab"])"#
        );
        run(&FakeHost::failing("down"), &sup, false, None).unwrap();
        assert_eq!(
            sup.calls.borrow().last().unwrap(),
            "prune:apply=false only=None linked=None"
        );
        // 목록의 한 칸이라도 못 읽으면 연결을 모르는 것이다.
        let odd = FakeHost::new().with_surfaces(vec![serde_json::json!({ "x": 1 })]);
        run(&odd, &sup, false, None).unwrap();
        assert!(sup.calls.borrow().last().unwrap().ends_with("linked=None"));
    }
}
