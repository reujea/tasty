//! 시험이 함께 쓰는 plugin 도구 — 가짜 호스트를 든 plugin 과, 배선 시험이 읽는 제품 소스.

use crate::plugin::SupervisorPlugin;

/// 시험이 쓰는 plugin — 워커로 옮길 수 있는 가짜 호스트와, 표를 처음 쓸 때 여는 실물 데몬 핸들.
pub(crate) type TestPlugin =
    SupervisorPlugin<crate::surface_link::tests_support::SharedHost, crate::local::LocalSupervisor>;

impl Default for TestPlugin {
    fn default() -> Self {
        Self::new(crate::local::LocalSupervisor::new())
    }
}

/// 파일에서 시험 모듈(`#[cfg(test)]` 바로 뒤의 `mod 이름 {`)이 처음 시작하는 자리 — 없으면 끝.
///
/// 선언만 하는 `#[cfg(test)] mod 이름;` 이나 시험 전용 `use` 에서 자르면 그 뒤의 제품 코드가 빠진다.
fn test_modules_start(s: &str) -> usize {
    let mut from = 0;
    while let Some(at) = s[from..].find("#[cfg(test)]\nmod ") {
        let at = from + at;
        let line_end = s[at + 13..].find('\n').map_or(s.len(), |e| at + 13 + e);
        if s[at..line_end].trim_end().ends_with('{') {
            return at;
        }
        from = line_end;
    }
    s.len()
}

/// 탭 · IPC · 워커 결과를 잇는 제품 소스 — 배선 시험이 부르는 자리를 찾는다. 파일마다 시험 모듈 앞까지만 잇는다.
pub(crate) fn wiring_source() -> &'static str {
    static SRC: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    SRC.get_or_init(|| {
        [
            include_str!("main.rs"),
            include_str!("plugin.rs"),
            include_str!("navigation.rs"),
            include_str!("turn_done.rs"),
            include_str!("ipc.rs"),
        ]
        .iter()
        // 남은 표지(시험 전용 선언 · `use`)는 지운다 — 배선 시험이 표지에서 자르면 그 뒤가 빠진다.
        .map(|s| s[..test_modules_start(s)].replace("#[cfg(test)]", ""))
        .collect::<Vec<_>>()
        .join("\n")
    })
}
