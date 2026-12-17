//! 실행한 서버에 loopback attach를 연결해 markdown 역할·파일 경로와 원문 조회 응답을 확인한다.
//! 서버의 실제 파일을 사용하지만 클라이언트 GUI의 문서 렌더링은 검사하지 않는다(docs/features/remote-attach/index.md).

// 이유: 시험의 정리용 결과 무시는 제품 코드의 오류 처리 목록과 구분한다.
#![allow(clippy::let_underscore_must_use)]

mod attach_common;
mod common;

use attach_common::{open_stream_without_attach, wait_for_control_event, write_control_frame};
use serde_json::json;

/// 점유 없는 클라이언트의 원문 조회가 거절되는지 확인한다(docs/features/remote-attach/index.md).
#[test]
fn markdown_content_request_rejected_without_workspace_occupancy() {
    let server = common::shared();
    let mut stream = open_stream_without_attach(server.port());

    write_control_frame(
        &mut stream,
        &json!({
            "event": "markdown_content_request",
            "request_id": 3,
            "surface_id": 1,
        }),
    );
    let result = wait_for_control_event(&mut stream, "markdown_content_result");

    assert_eq!(result["request_id"], 3);
    assert_eq!(
        result["ok"], false,
        "unattached client must be rejected: {result:?}"
    );
    assert!(result["source"].is_null(), "no source on rejection");
}
