//! 페이지 우클릭 → 호스트 네이티브 메뉴(`webview.context_menu`) — "터미널 ID 복사".
//!
//! 고른 글이 없는 자리의 우클릭은 WebKit 기본 메뉴(다시 싣기 등) 대신 호스트 메뉴를 연다. 고른 글이
//! 있거나 입력칸 안이면 복사 · 붙여넣기가 필요해 기본 메뉴를 둔다. 페이지는 plugin 에 직접 말할 수
//! 없어 다른 조작처럼 fragment 이동으로 우클릭 위치를 넘긴다.

use crate::session_surface::{has_mark, query_of};

const MARK: &str = "agent-ctx";

/// 모든 문서 끝에 붙는 우클릭 처리기. 같은 hash 는 통지가 오지 않아 시각을 함께 싣는다.
pub fn script() -> String {
    format!(
        r#"<script>(function(){{
document.addEventListener('contextmenu',function(e){{
  var t=e.target;
  if(t&&t.closest&&t.closest('textarea,input,[contenteditable="true"]'))return;
  if(window.getSelection&&String(window.getSelection()))return;
  e.preventDefault();
  location.hash='{MARK}='+Date.now()+'&x='+Math.round(e.clientX)+'&y='+Math.round(e.clientY);
}});
}})();</script>"#
    )
}

/// 우클릭 위치(webview 안 논리 픽셀).
#[derive(Debug, PartialEq)]
pub struct Request {
    pub x: f64,
    pub y: f64,
}

/// 우리 표식이면 요청을 돌려준다. 좌표가 없으면 표식이어도 원점으로 본다 —
/// 메뉴가 엉뚱한 자리에 뜨더라도 우클릭이 조용히 사라지는 것보다 낫다.
pub fn parse(url: &str) -> Option<Request> {
    let q = query_of(url)?;
    let fields: Vec<&str> = q.split('&').collect();
    if !has_mark(&fields, MARK) {
        return None;
    }
    let coord = |key: &str| {
        fields
            .iter()
            .find_map(|kv| kv.strip_prefix(key)?.strip_prefix('='))
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|v| v.is_finite())
            .unwrap_or(0.0)
    };
    Some(Request {
        x: coord("x"),
        y: coord("y"),
    })
}

/// 호스트에 그 surface 의 메뉴를 연다.
pub fn open<H: crate::surface_link::HostCall>(host: &H, sid: u32, req: Request) {
    let params = serde_json::json!({ "surface_id": sid, "x": req.x, "y": req.y });
    if let Err(e) = host.call("webview.context_menu", params) {
        tracing::warn!("[agent_session] surface={sid} 우클릭 메뉴를 못 열었다: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_right_click_carries_the_point() {
        let url = "about:blank#agent-ctx=1730000000000&x=12&y=340";
        assert_eq!(parse(url), Some(Request { x: 12.0, y: 340.0 }));
        // WebKit 이 `#` 를 인코딩해 넘기는 모양도 같다.
        assert_eq!(
            parse("about:blank%23agent-ctx=1&x=1&y=2"),
            Some(Request { x: 1.0, y: 2.0 })
        );
    }

    #[test]
    fn other_marks_are_not_ours() {
        assert_eq!(parse("about:blank#agent-cwd=1"), None);
        assert_eq!(parse("about:blank#agent-ctxx=1&x=1&y=1"), None);
        assert_eq!(parse("about:blank"), None);
    }

    #[test]
    fn the_script_leaves_fields_and_selections_to_the_native_menu() {
        let s = script();
        assert!(s.contains("'contextmenu'"));
        assert!(s.contains("textarea,input"));
        assert!(s.contains("getSelection()))return"));
        assert!(s.contains(&format!("'{MARK}='+Date.now()")));
        assert!(parse(&format!("about:blank#{MARK}=1&x=3&y=4")).is_some());
    }

    #[test]
    fn the_host_call_names_the_surface_and_the_point() {
        struct Rec(std::cell::RefCell<Vec<(String, serde_json::Value)>>);
        impl crate::surface_link::HostCall for Rec {
            fn call(
                &self,
                method: &str,
                params: serde_json::Value,
            ) -> Result<serde_json::Value, String> {
                self.0.borrow_mut().push((method.into(), params));
                Ok(serde_json::Value::Null)
            }
        }
        let rec = Rec(Default::default());
        open(&rec, 9, Request { x: 1.0, y: 2.0 });
        let calls = rec.0.borrow();
        assert_eq!(calls[0].0, "webview.context_menu");
        assert_eq!(
            calls[0].1,
            serde_json::json!({ "surface_id": 9, "x": 1.0, "y": 2.0 })
        );
    }
}
