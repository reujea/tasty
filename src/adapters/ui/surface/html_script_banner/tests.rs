use super::*;
#[test]
fn only_live_notices_can_offer_actions() {
    for (phase, state) in [
        (BannerPhase::Blocked, HtmlScriptBannerState::Blocked),
        (BannerPhase::Loading, HtmlScriptBannerState::Loading),
        (BannerPhase::Reloading, HtmlScriptBannerState::Reloading),
    ] {
        assert_eq!(visible_phase(phase, false), Some(state));
        assert_eq!(visible_phase(phase, true), None);
    }
    assert_eq!(visible_phase(BannerPhase::Hidden, false), None);
}
#[test]
fn a_web_page_reads_the_page_copy_and_never_the_remote_body() {
    assert_eq!(
        script_copy(true, true),
        (
            "banner.html_script.title_web",
            "banner.html_script.body_web",
            "banner.html_script.action_web",
        )
    );
    assert_eq!(script_copy(false, true).1, "banner.html_script.body_remote");
    assert_eq!(
        script_copy(false, false),
        (
            "banner.html_script.title",
            "banner.html_script.body",
            "banner.html_script.action",
        )
    );
    assert_eq!(
        remote_copy(true, true),
        (
            "banner.html_remote.title_web",
            "banner.html_remote.body_web"
        )
    );
    assert_eq!(
        remote_copy(true, false),
        (
            "banner.html_remote.title_web",
            "banner.html_remote.body_web_sandbox_off"
        ),
        "without the sandbox there is no script notice to promise"
    );
    for sandbox in [true, false] {
        assert_eq!(
            remote_copy(false, sandbox),
            ("banner.html_remote.title", "banner.html_remote.body")
        );
    }
}
