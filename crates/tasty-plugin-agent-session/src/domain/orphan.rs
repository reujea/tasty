//! **유령 세션** — 기록은 대화가 있다고 하는데(재개할 수 있다) 그 대화 파일이 없는 세션.
//!
//! 기록의 `has_conversation` 은 좌표에 대화가 **생긴 적이 있는지**만 적는다. 그 파일이 지금도
//! 있는지는 아무도 안 본다 — 프로필 폴더를 정리하거나 밖에서 지우면 기록만 남고, 그 세션에
//! 말을 걸 때마다 `No conversation found with session ID` 로 실패한다. 다시 시도해도 같다.
//!
//! 판정 규칙은 agent-supervisor 의 `session.prune` 과 같다(그쪽 `domain/session/orphan.rs`).
//!
//! # 이 모듈이 파일을 안 보는 이유
//!
//! 판정은 규칙이고 조회는 어댑터다. 섞으면 *"파일이 없다"* 와 *"확인을 못 했다"* 를 가르는
//! 시험을 쓸 수 없고, 그 둘을 같게 다루면 **멀쩡한 세션이 지워진다**.

use serde_json::{Value, json};

/// 대화 파일을 찾아본 **결과**. `bool` 이 아니다 — "없다" 와 "못 봤다" 는 다르다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lookup {
    /// 대화 파일을 찾았다.
    Found,
    /// 찾는 곳은 읽혔는데 그 id 가 없다.
    Missing,
    /// **판정 불가** — 찾을 곳을 모르거나 못 읽었다(프로필 없음 · 폴더 없음 · 권한 · pi).
    Unknown,
}

/// 한 세션에 대한 판정.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// 지울 수 있다.
    Orphan,
    /// 멀쩡하다(또는 애초에 대화를 가진 적 없다).
    Keep,
    /// **판정하지 않는다** — 확인 못 한 것은 지우지 않는다.
    Undetermined,
}

/// 판정에 필요한 사실만 추린 입력 — 좁게 받아야 시험이 모든 조합을 돈다.
#[derive(Debug, Clone, Copy)]
pub struct Facts {
    /// 기록이 *"대화가 있다"* 고 말하는가.
    pub has_conversation: bool,
    /// 좌표가 있는가.
    pub has_coordinate: bool,
    /// 자식이 떠 있는가 — 도는 세션은 건드리지 않는다.
    pub running: bool,
    pub lookup: Lookup,
}

/// **유령인가.** 넷을 모두 만족해야 지운다 — 되돌릴 수 없는 조작이라 기본이 보수적이다.
pub fn judge(f: Facts) -> Verdict {
    // 도는 세션은 `delete` 도 거절한다 — 먼저 가른다.
    if f.running || !f.has_coordinate || !f.has_conversation {
        return Verdict::Keep;
    }
    match f.lookup {
        Lookup::Found => Verdict::Keep,
        Lookup::Missing => Verdict::Orphan,
        Lookup::Unknown => Verdict::Undetermined,
    }
}

/// 정리 한 번의 결과 — 미리보기와 적용이 같은 모양을 쓴다.
///
/// `undetermined` · `linked` 를 숨기지 않는다. 판정 못 한 것을 빼고 보고하면 *"유령 0건"* 과
/// *"아무것도 못 봤다"* 가 같아진다. 분모(`scanned`)도 함께 낸다.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Pruned {
    /// 지웠나 — `false` 면 미리보기다.
    pub applied: bool,
    /// 훑은 세션 수.
    pub scanned: usize,
    /// 유령 — 미리보기에서는 지울 대상, 적용 뒤에는 확인 목록 밖이라 남긴 것.
    pub orphans: Vec<String>,
    /// 판정 못 한 세션.
    pub undetermined: Vec<String>,
    /// 유령이지만 탭에 물려 있어 남긴 세션.
    pub linked: Vec<String>,
    /// 지운 세션.
    pub deleted: Vec<String>,
    /// 지우려다 실패한 세션과 사유.
    pub failed: Vec<(String, String)>,
}

impl Pruned {
    /// IPC 답 — 미리보기 `{orphans, undetermined, linked}` · 적용 `{deleted, failed, undetermined, linked}`.
    pub fn to_json(&self) -> Value {
        let mut v = json!({
            "applied": self.applied,
            "scanned": self.scanned,
            "orphans": self.orphans,
            "undetermined": self.undetermined,
            "linked": self.linked,
        });
        if self.applied {
            let o = v.as_object_mut().expect("json! 객체");
            o.insert("deleted".into(), json!(self.deleted));
            o.insert(
                "failed".into(),
                Value::Array(
                    self.failed
                        .iter()
                        .map(|(id, why)| json!({ "session_id": id, "reason": why }))
                        .collect(),
                ),
            );
        }
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(lookup: Lookup) -> Facts {
        Facts {
            has_conversation: true,
            has_coordinate: true,
            running: false,
            lookup,
        }
    }

    #[test]
    fn a_missing_file_under_a_claim_of_conversation_is_an_orphan() {
        assert_eq!(judge(facts(Lookup::Missing)), Verdict::Orphan);
    }

    /// 확인 못 한 것은 지우지 않는다 — 이 줄이 멀쩡한 세션을 지킨다.
    #[test]
    fn a_lookup_we_could_not_perform_is_never_an_orphan() {
        assert_eq!(judge(facts(Lookup::Unknown)), Verdict::Undetermined);
    }

    #[test]
    fn a_session_whose_file_exists_is_kept() {
        assert_eq!(judge(facts(Lookup::Found)), Verdict::Keep);
    }

    #[test]
    fn a_running_session_is_never_touched() {
        let f = Facts {
            running: true,
            ..facts(Lookup::Missing)
        };
        assert_eq!(judge(f), Verdict::Keep);
    }

    /// 대화가 생긴 적 없는 세션은 유령이 아니라 빈 세션이다 — 다음 말이 같은 id 로 새로 연다.
    #[test]
    fn no_claim_of_conversation_or_coordinate_means_no_mismatch() {
        for f in [
            Facts {
                has_conversation: false,
                ..facts(Lookup::Missing)
            },
            Facts {
                has_coordinate: false,
                ..facts(Lookup::Missing)
            },
        ] {
            assert_eq!(judge(f), Verdict::Keep, "{f:?}");
        }
    }

    #[test]
    fn the_preview_and_the_apply_answer_carry_their_own_fields() {
        let mut p = Pruned {
            scanned: 3,
            orphans: vec!["a".into()],
            undetermined: vec!["b".into()],
            ..Default::default()
        };
        let v = p.to_json();
        assert_eq!(v["orphans"], json!(["a"]));
        assert_eq!(v["undetermined"], json!(["b"]));
        assert!(v.get("deleted").is_none(), "미리보기는 지운 것이 없다");
        p.applied = true;
        p.deleted = vec!["a".into()];
        p.orphans.clear();
        p.failed = vec![("c".into(), "why".into())];
        let v = p.to_json();
        assert_eq!(v["deleted"], json!(["a"]));
        assert_eq!(v["failed"][0]["session_id"], "c");
        assert_eq!(v["undetermined"], json!(["b"]));
    }
}
