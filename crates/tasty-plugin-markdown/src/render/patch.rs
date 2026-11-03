//! 다시 읽은 문서의 본문만 바꿔 넣기 위한 조각 — 쓰인 기능 판정 · 기능 스크립트 다시 돌리기 · 페이지 처리기.
//! markdown 과 mdedit 이 렌더러(`render.rs`)와 함께 컴파일한다.

/// 문서 본문에서 쓰인 기능 — 그 기능의 스크립트를 실은 문서만 본문을 바꿔 넣을 수 있다.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Features {
    pub mermaid: bool,
    pub highlight: bool,
    pub copy: bool,
    pub images: bool,
    pub math: bool,
}

impl Features {
    pub(crate) fn of(body: &str) -> Self {
        Features {
            mermaid: body.contains("language-mermaid"),
            highlight: body.contains("class=\"language-"),
            copy: body.contains("<pre><code"),
            images: body.contains("<img"),
            math: body.contains("class=\"math math-"),
        }
    }

    /// `other` 가 쓰는 기능을 이 문서가 다 실었나.
    pub(crate) fn covers(&self, other: &Features) -> bool {
        (self.mermaid || !other.mermaid)
            && (self.highlight || !other.highlight)
            && (self.copy || !other.copy)
            && (self.images || !other.images)
            && (self.math || !other.math)
    }
}

/// 본문 · 목차 항목 · 기능. 상태(원격 · 오류 · 대용량 · 빈 문서)면 그 안내가 본문이다.
pub(crate) struct BodyParts {
    pub body: String,
    pub toc_items: Option<String>,
    pub features: Features,
}

/// 문서 처음 실을 때 한 번 돌고, 본문을 바꿔 넣은 뒤(`tasty:md-body`)에도 다시 돈다 — 기능 스크립트는
/// 처리한 요소에 표시를 남기므로 다시 돌아도 새 요소만 손댄다.
pub(super) fn rerunnable(script: String) -> String {
    const HEAD: &str = "<script>(function(){";
    const TAIL: &str = "})();</script>";
    let (Some(h), Some(t)) = (script.rfind(HEAD), script.rfind(TAIL)) else {
        return script;
    };
    if t < h {
        return script;
    }
    format!(
        "{}<script>(function(){{var run=function(){{{}}};run();window.addEventListener('tasty:md-body',run);}})();</script>{}",
        &script[..h],
        &script[h + HEAD.len()..t],
        &script[t + TAIL.len()..]
    )
}

/// 본문을 바꿔 넣는 메시지(`md.body`) 처리기 — 목차는 항목만 바꿔 접힘 상태를 남긴다.
pub(super) const MD_BODY_SCRIPT: &str = "window.addEventListener('tasty:message',function(e){var m=e.detail;if(!m||m.type!=='md.body')return;var b=document.getElementById('tasty-md-body');if(!b)return;b.innerHTML=m.body;var l=document.getElementById('tasty-toc-list');if(l&&m.toc!=null)l.innerHTML=m.toc;window.dispatchEvent(new Event('tasty:md-body'));});";
