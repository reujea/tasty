//! WebView2 엔진 편집 명령 실행.

use webview2_com::CallDevToolsProtocolMethodCompletedHandler;
use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2;
use windows::core::{HSTRING, w};

/// WebView2에는 편집 명령 API가 없어 DevTools `Input.dispatchKeyEvent`의 `commands`로 엔진 편집
/// 명령을 실행한다. 페이지 스크립트 허용과 무관하게 포커스 frame에서 실행되며, 선택 없는 복사나
/// 읽기 전용 대상의 잘라내기·붙여넣기는 아무것도 바꾸지 않는다.
pub(super) fn run_editing_command(
    webview: &ICoreWebView2,
    action: super::super::WebViewEditAction,
    surface_id: u32,
) -> bool {
    use super::super::WebViewEditAction as A;
    let command = match action {
        A::Copy => "copy",
        A::Cut => "cut",
        A::Paste => "paste",
        A::SelectAll => "selectAll",
        A::Undo => "undo",
        A::Redo => "redo",
    };
    let params = HSTRING::from(format!(
        r#"{{"type":"rawKeyDown","commands":["{command}"]}}"#
    ));
    let done =
        CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |result, _json| {
            if let Err(e) = result {
                tracing::warn!("WebView surface {surface_id}: edit command {command} failed: {e}");
            }
            Ok(())
        }));
    // SAFETY: GUI 스레드에서 살아 있는 WebView에 호출하며 HSTRING은 호출 동안 유지된다.
    let sent =
        unsafe { webview.CallDevToolsProtocolMethod(w!("Input.dispatchKeyEvent"), &params, &done) };
    if let Err(e) = sent {
        tracing::warn!("WebView surface {surface_id}: edit command {command} failed: {e}");
        return false;
    }
    true
}

impl super::PlatformWebView {
    pub(crate) fn probe_edit(&self, probe: super::super::edit_probe::Probe) {
        let reply = probe.clone();
        let done =
            webview2_com::ExecuteScriptCompletedHandler::create(Box::new(move |result, json| {
                let status = if result.is_ok() {
                    serde_json::from_str::<String>(&json).ok()
                } else {
                    None
                };
                reply.reply(status.as_deref().unwrap_or("unknown"));
                Ok(())
            }));
        let source = HSTRING::from(probe.source());
        // SAFETY: this query runs on the owner thread after the accelerator callback returned.
        if unsafe { self.webview.ExecuteScript(&source, &done) }.is_err() {
            probe.reply("unknown");
        }
    }
}

impl super::PlatformWebView {
    /// 팔레트·host 키 경로의 편집 명령. 엔진이 포커스 frame과 편집 가능 여부를 판단한다.
    pub fn execute_edit(&self, action: super::super::WebViewEditAction) -> bool {
        run_editing_command(&self.webview, action, self.surface_id)
    }
}
