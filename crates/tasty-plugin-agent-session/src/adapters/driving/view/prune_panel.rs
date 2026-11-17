//! 세션 목록 위의 **유령 정리 칸** — 미리보기 · 적용 결과 · 실패를 그린다.
//!
//! 지우기 단추는 행 삭제와 같은 `a.del` 이라 첫 클릭은 그 자리에서 다시 묻고, 확인해야 `ok=1` 을 실어
//! 보낸다. 단추에는 미리보기에서 보인 id 만 싣는다 — 그 사이 새로 생긴 유령은 지우지 않는다.

use crate::adapters::driving::html::escape;
use crate::adapters::driving::url::PRUNE_MARK;
use crate::domain::i18n::{t, tn};
use crate::domain::orphan::Pruned;

/// URL 칸에 싣는 id — 영숫자 · `-` · `_` 밖은 퍼센트로 싼다.
fn enc(id: &str) -> String {
    id.bytes()
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// 제목 한 줄과 그 아래 id 목록 — 비면 아무것도 안 그린다.
fn group(head: String, ids: &[String], cls: &str) -> String {
    if ids.is_empty() {
        return String::new();
    }
    let items: String = ids
        .iter()
        .map(|i| format!("<li><code>{}</code></li>", escape(i)))
        .collect();
    format!(
        r#"<p class="{cls}">{}</p><ul class="ids">{items}</ul>"#,
        escape(&head)
    )
}

fn close() -> String {
    format!(
        r##"<a class="btn" href="#{PRUNE_MARK}=1&amp;no=1">{}</a>"##,
        escape(&t("sup.form.prune_close"))
    )
}

/// 판정 못 한 것 · 탭에 물린 것 — 미리보기와 적용이 같게 보인다.
fn kept(p: &Pruned) -> String {
    let n = |v: &[String]| v.len().to_string();
    group(
        tn("sup.form.prune_undetermined", &[&n(&p.undetermined)]),
        &p.undetermined,
        "note",
    ) + &group(
        tn("sup.form.prune_linked", &[&n(&p.linked)]),
        &p.linked,
        "note",
    )
}

pub(super) fn render(note: &Result<Pruned, String>) -> String {
    let p = match note {
        Ok(p) => p,
        Err(e) => {
            return format!(
                r#"<div class="prune-note err" id="prune-note"><p>{}: {}</p><div class="acts">{}</div></div>"#,
                escape(&t("sup.form.prune_failed")),
                escape(e),
                close()
            );
        }
    };
    let scanned = p.scanned.to_string();
    let mut h = String::from(r#"<div class="prune-note" id="prune-note">"#);
    let mut acts = String::new();
    if p.applied {
        h.push_str(&format!(
            "<p>{}</p>",
            escape(&tn(
                "sup.form.prune_done",
                &[&p.deleted.len().to_string(), &scanned]
            ))
        ));
        let failed: Vec<String> = p
            .failed
            .iter()
            .map(|(id, why)| format!("{id} — {why}"))
            .collect();
        if !failed.is_empty() {
            let items: String = failed
                .iter()
                .map(|f| format!("<li>{}</li>", escape(f)))
                .collect();
            h.push_str(&format!(
                r#"<p class="warn">{}</p><ul class="ids">{items}</ul>"#,
                escape(&tn(
                    "sup.form.prune_delete_failed",
                    &[&failed.len().to_string()]
                ))
            ));
        }
        h.push_str(&group(
            tn("sup.form.prune_left", &[&p.orphans.len().to_string()]),
            &p.orphans,
            "note",
        ));
    } else if p.orphans.is_empty() {
        h.push_str(&format!(
            "<p>{}</p>",
            escape(&tn("sup.form.prune_none", &[&scanned]))
        ));
    } else {
        let n = p.orphans.len().to_string();
        h.push_str(&group(
            tn("sup.form.prune_found", &[&n, &scanned]),
            &p.orphans,
            "",
        ));
        let qs: String = p
            .orphans
            .iter()
            .map(|i| format!("s={}&amp;", enc(i)))
            .collect();
        acts.push_str(&format!(
            r##"<a class="btn danger del" id="prune-apply" href="#{qs}{PRUNE_MARK}=1">{}</a>"##,
            escape(&tn("sup.form.prune_apply", &[&n]))
        ));
    }
    h.push_str(&kept(p));
    acts.push_str(&close());
    h.push_str(&format!(r#"<div class="acts">{acts}</div></div>"#));
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preview() -> Pruned {
        Pruned {
            scanned: 5,
            orphans: vec!["g-1".into(), "g 2".into()],
            undetermined: vec!["u-1".into()],
            linked: vec!["l-1".into()],
            ..Default::default()
        }
    }

    #[test]
    fn a_preview_lists_every_group_and_asks_before_deleting_only_what_it_showed() {
        let h = render(&Ok(preview()));
        for id in ["g-1", "u-1", "l-1"] {
            assert!(h.contains(id), "{id} 가 보여야 한다: {h}");
        }
        // 지우기 단추는 행 삭제와 같은 확인(`a.del`)을 지나고, 아직 `ok=1` 이 없다.
        let apply = h.split("id=\"prune-apply\"").nth(1).expect("지우기 단추");
        let href = apply.split('"').nth(1).expect("href");
        assert_eq!(href, "#s=g-1&amp;s=g%202&amp;agent-prune=1");
        assert!(h.contains(r#"class="btn danger del" id="prune-apply""#));
        let decoded = href.replace("&amp;", "&") + "&ok=1";
        assert_eq!(
            crate::adapters::driving::url::parse_prune(&format!("about:blank{decoded}")),
            Some(crate::adapters::driving::url::PruneNav::Apply(vec![
                "g-1".into(),
                "g 2".into()
            ])),
            "확인한 링크가 보인 id 그대로 돌아온다"
        );
    }

    #[test]
    fn nothing_to_delete_has_no_delete_button_but_still_shows_what_was_kept() {
        let p = Pruned {
            orphans: vec![],
            ..preview()
        };
        let h = render(&Ok(p));
        assert!(!h.contains("prune-apply"), "{h}");
        assert!(h.contains("u-1") && h.contains("l-1"));
    }

    #[test]
    fn an_applied_result_reports_deleted_failed_and_left_without_a_delete_button() {
        let p = Pruned {
            applied: true,
            scanned: 5,
            orphans: vec!["late".into()],
            deleted: vec!["g-1".into()],
            failed: vec![("g-2".into(), "busy".into())],
            undetermined: vec!["u-1".into()],
            ..Default::default()
        };
        let h = render(&Ok(p));
        assert!(!h.contains("prune-apply"));
        for s in ["g-2", "busy", "late", "u-1"] {
            assert!(h.contains(s), "{s}: {h}");
        }
        assert!(render(&Err("boom".into())).contains("boom"));
    }
}
