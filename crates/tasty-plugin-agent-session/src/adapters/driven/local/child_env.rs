//! 자식 프로세스의 환경 — 물려받은 것 중 뺄 것, 역할 지침, 프로필 `env`, API 트래픽 프록시.

use std::process::Command;

use crate::adapters::driven::store::agents::AgentProfile;

/// 자식에 넘기지 않는 환경 — 넘기면 자식의 hook 이 tasty 를 부모로 안다.
pub(super) fn stripped_env(key: &str) -> bool {
    key.starts_with("TASTY_")
        || key.starts_with("CLAUDE_CODE_")
        || key == "CLAUDE_PID"
        || key == "CLAUDECODE"
}

/// 자식 환경을 채운다 — 뺄 것을 빼고, 프로필 `env` 를 얹고, 트래픽 조절이 켜졌으면 프록시를 건다.
pub(super) fn apply(cmd: &mut Command, profile: &AgentProfile, has_roles: bool) {
    for (k, _) in std::env::vars_os() {
        if k.to_str().is_some_and(stripped_env) {
            cmd.env_remove(&k);
        }
    }
    if profile.kind == "claude" && has_roles {
        cmd.env(
            crate::adapters::driven::store::roles::CLAUDE_ADD_DIR_GUIDE_ENV,
            "1",
        );
    }
    cmd.envs(&profile.env);
    // API 트래픽 조절 — 켜져 있으면 이 프로세스의 loopback 프록시를 거치게 한다. 원래 받을 프록시는 그 뒤로
    // 잇는다. pi 는 `HTTPS_PROXY` 를 따르는지 확인되지 않아 claude 만 건다.
    if profile.kind == "claude"
        && let Some(url) = crate::adapters::driven::traffic::global()
            .proxy_url(crate::adapters::driven::traffic::inherited_proxy(&profile.env).as_deref())
    {
        cmd.env("HTTPS_PROXY", &url);
        cmd.env("https_proxy", &url);
    }
}
