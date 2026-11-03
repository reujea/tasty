//! 다시 읽은 문서를 페이지에 반영할 때, 가능하면 문서를 다시 싣지 않고 본문만 바꿔 넣는다
//! (docs/surfaces/markdown/index.md 의 "본문만 바꿔 넣기").

use serde_json::json;

use crate::{MarkdownPlugin, render};

/// 통째로 실은 문서의 파일 · 실은 기능 스크립트 · 목차 유무.
pub(crate) struct Loaded {
    pub(crate) file_path: String,
    pub(crate) features: render::Features,
    pub(crate) has_toc: bool,
}

impl MarkdownPlugin {
    /// 같은 파일의 바뀐 내용이면 본문만 바꿔 넣고(`md.body`), 아니면 문서를 통째로 다시 싣는다.
    ///
    /// 통째로 다시 실으면 화면이 깜빡이고 문서에 든 스크립트(mermaid 등)를 다시 읽는다. 바꿔 넣을 수 있는 것은
    /// 처음 실은 문서가 새 본문이 쓰는 기능 스크립트를 다 갖고, 목차가 있고 없음이 같을 때다.
    pub(crate) fn patch_or_reload(&self, surface_id: u32) {
        if !self.try_patch(surface_id) {
            self.reload_webview(surface_id);
        }
    }

    fn try_patch(&self, surface_id: u32) -> bool {
        let (Some(host), Some(doc)) = (&self.host, self.docs.get(&surface_id)) else {
            return false;
        };
        if doc.remote.is_some() || doc.load_error.is_some() || doc.shows_large_deferred() {
            return false;
        }
        let file_path = doc.file_path.as_deref().unwrap_or_default();
        let loaded = self.loaded.borrow();
        let Some(before) = loaded.get(&surface_id).filter(|l| l.file_path == file_path) else {
            return false;
        };
        let parts = render::body_parts(
            &self.tr,
            &doc.content,
            None,
            doc.base_dir.as_deref(),
            None,
            false,
        );
        if !before.features.covers(&parts.features) || before.has_toc != parts.toc_items.is_some() {
            return false;
        }
        let msg = json!({ "type": "md.body", "body": parts.body, "toc": parts.toc_items });
        match host.call(
            "webview.post_message",
            json!({ "surface_id": surface_id, "data": msg }),
        ) {
            Ok(_) => true,
            Err(e) => {
                tracing::debug!(
                    "markdown surface {surface_id}: body patch refused, reloading: {e}"
                );
                false
            }
        }
    }
}
