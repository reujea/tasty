//! 연결별 surface의 편집 회신 하나. attach 화면을 지울 때 함께 버린다.
use crate::adapters::ui::input::edit_key::EditKey;
use crate::plugin::{
    PluginManager,
    manager::{PluginEditOutcome, PluginEditRequest, PluginEditResult},
};
use std::sync::{Arc, Mutex};
#[derive(Debug, Default)]
pub(crate) struct ClientEdits {
    binding: Arc<()>,
    pending: Mutex<Option<Pending>>,
}
#[derive(Debug)]
struct Pending {
    request: PluginEditRequest,
    accepts_copy: bool,
    next: u32,
    done: bool,
    result: Option<bool>,
    text: Option<String>,
    start: std::time::Instant,
}
// 같은 번호의 surface를 재연결해도 이전 구독에 보낸 요청은 새 구독 소유가 아니다.
impl PartialEq for ClientEdits {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.binding, &other.binding)
    }
}
impl Eq for ClientEdits {}
impl ClientEdits {
    pub(crate) fn begin(
        &self,
        mgr: &mut PluginManager,
        sid: u32,
        edit: EditKey,
    ) -> PluginEditRequest {
        let request = mgr.begin_mirror_edit(sid, Arc::downgrade(&self.binding));
        *self.pending.lock().unwrap() = Some(Pending {
            request: request.clone(),
            accepts_copy: matches!(edit, EditKey::Copy | EditKey::Cut),
            next: 0,
            done: false,
            result: None,
            text: None,
            start: std::time::Instant::now(),
        });
        request
    }

    pub(crate) fn receive(
        &self,
        id: u64,
        acted: Option<bool>,
        index: u32,
        last: bool,
        copied: Option<String>,
    ) {
        let mut guard = self.pending.lock().unwrap();
        let Some(p) = guard
            .as_mut()
            .filter(|p| p.request.edit_id == id && !p.done)
        else {
            return;
        };
        if index != p.next
            || index >= 128
            || (index > 0 && p.result != acted)
            || copied.is_some() && (!p.accepts_copy || acted != Some(true))
            || (index > 0 || !last) && copied.is_none()
            || p.text.as_ref().map_or(0, String::len) + copied.as_ref().map_or(0, String::len)
                > 8 * 1024 * 1024
        {
            *guard = None;
            return;
        }
        if let Some(text) = copied {
            p.text.get_or_insert_with(String::new).push_str(&text);
        }
        p.next += 1;
        p.result = acted;
        p.done = last;
    }
    pub(crate) fn take(&self) -> Option<PluginEditOutcome> {
        let mut guard = self.pending.lock().unwrap();
        let p = guard.as_ref()?;
        if p.start.elapsed() > std::time::Duration::from_secs(1) {
            *guard = None;
            return None;
        }
        if !p.done {
            return None;
        }
        let p = guard.take()?;
        Some(PluginEditOutcome {
            request: p.request,
            result: match p.result {
                Some(true) => PluginEditResult::Acted,
                Some(false) => PluginEditResult::NotActed,
                None => PluginEditResult::Unknown,
            },
            copied: p.text,
        })
    }
}
