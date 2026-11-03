//! 대화 문서가 받는 메시지 — 문서를 다시 싣지 않는 증분 갱신.
//!
//! plugin 은 `webview.post_message` 로 JSON 값만 보내고, 페이지는 `tasty:message` 이벤트로 받아
//! `type` 에 맞는 처리기를 부른다. 처리기는 이 문서가 실을 때 한 번 들어간다([`script_html`]).
//! 글은 `textContent` 로 넣고, `html` 필드는 plugin 이 이스케이프해 그린 조각만 싣는다.
//!
//! 문서를 새로 실으면 그 시점의 상태가 문서에 다 들어 있다. 처리기가 등록되기 전에 온 메시지는
//! 사라질 수 있으므로 메시지는 그 뒤의 변화만 나른다.

/// 메시지 처리기 — 대화 문서에 한 번 싣는다.
pub fn script_html() -> &'static str {
    SCRIPT
}

const SCRIPT: &str = r#"<script>(function(){
function byId(i){return document.getElementById(i);}
function swap(el,html){if(el)el.outerHTML=html;}
function turnAt(at){var log=byId('log');if(!log)return null;return log.querySelectorAll(':scope > .turn')[at]||null;}
function tables(g){if(window.tastyTables)tastyTables(g);}
var H={
'status.set':function(m){swap(document.querySelector('.status'),m.html);if(window.tastyTimes)tastyTimes();},
'status.copied':function(m){var c=document.querySelector('.status .'+m.cls);if(!c)return;var n=document.createElement('span');n.className='ok';n.textContent=' '+m.text;c.after(n);setTimeout(function(){n.remove();},1500);},
'activity.show':function(m){var a=byId('act');if(a)a.hidden=!m.show;},
'note.set':function(m){var n=byId('clearnote');if(!n)return;n.textContent=m.text==null?'':m.text;n.hidden=m.text==null;},
'ask.set':function(m){swap(byId('ask'),m.html);},
'ask.error':function(m){var a=byId('ask');if(!a)return;var e=a.querySelector('.err')||a.appendChild(document.createElement('div'));e.className='err';e.textContent=m.text;},
'queue.settle':function(m){
var q=byId('queue'),log=byId('log');
if(q){
if(m.staged!=null){var e=q.querySelector('.q.staged[data-n="'+m.staged+'"]');if(e)e.remove();}
Array.prototype.slice.call(q.querySelectorAll('.q:not(.staged)')).forEach(function(e){e.remove();});
var first=q.querySelector('.q.staged');
m.queued.forEach(function(v){var d=document.createElement('div');d.className='q';d.textContent=v;q.insertBefore(d,first);});
q.hidden=!q.querySelector('.q');
}
if(m.sent!=null&&log){
var em=log.querySelector('.empty');if(em)em.remove();
var act=byId('act');if(act)act.hidden=true;
var d=document.createElement('div');d.className='turn pending';
var a=document.createElement('div');a.className='sent';a.textContent=m.sent;
var g=document.createElement('div');g.className='got';
var sp=document.createElement('span');sp.className='spin';
var th=document.createElement('span');th.className='think';th.textContent=m.thinking;
g.appendChild(sp);g.appendChild(th);
d.appendChild(a);d.appendChild(g);log.appendChild(d);
log.scrollTop=log.scrollHeight;
}},
'turn.settle':function(m){var t=turnAt(m.at);if(!t)return;t.className='turn';var g=t.querySelector('.got')||t.querySelector('.err');if(!g)return;g.className=m.cls;g.textContent=m.text;tables(g);},
'turn.overdue':function(m){var t=turnAt(m.at);if(!t)return;var k=t.querySelector('.think');if(k)k.textContent=m.text;},
'turn.auto':function(m){
var log=byId('log');if(!log)return;
var e=log.querySelector('.empty');if(e)e.remove();
var near=log.scrollHeight-log.scrollTop-log.clientHeight<48;
var d=document.createElement('div');d.className='turn';
var s=document.createElement('div');s.className='sent auto';s.textContent=m.label;
var g=document.createElement('div');g.className=m.cls;g.textContent=m.text;
tables(g);
d.appendChild(s);d.appendChild(g);log.appendChild(d);
if(near)log.scrollTop=log.scrollHeight;},
'turns.trim':function(m){
var log=byId('log');
if(log){var ts=log.querySelectorAll(':scope > .turn');for(var i=0;i<m.cut&&i<ts.length;i++)ts[i].remove();}
var o=byId('older');
if(o){o.hidden=m.archived===0;var a=o.querySelector('.more');if(a)a.hidden=m.remaining===0;var c=o.querySelector('.n');if(c)c.textContent=String(m.remaining);}},
'subs.set':function(m){
swap(byId('subs'),m.row);
var p=byId('subpanel');if(!p)return;
var o={};p.querySelectorAll('details.sa').forEach(function(d){o[d.dataset.i]=d.open;});
var l=p.querySelector('.spl'),y=l?l.scrollTop:0;p.outerHTML=m.panel;
p=byId('subpanel');if(!p)return;
p.querySelectorAll('details.sa').forEach(function(d){if(d.dataset.i in o)d.open=o[d.dataset.i];});
l=p.querySelector('.spl');if(l)l.scrollTop=y;},
'sys.line':function(m){
var l=byId('log');if(!l)return;
var t=document.createElement('div');t.innerHTML=m.html;var e=t.firstChild;
var o=byId('sys'+m.i);if(o){o.replaceWith(e);}else{l.appendChild(e);l.scrollTop=l.scrollHeight;}}
};
window.addEventListener('tasty:message',function(e){var m=e.detail;var h=m&&H[m.type];if(h)h(m);});
})();</script>"#;

/// 처리기가 아는 메시지 종류 — 보내는 쪽이 이 밖의 이름을 쓰면 시험이 잡는다.
#[cfg(test)]
pub const TYPES: &[&str] = &[
    "status.set",
    "status.copied",
    "activity.show",
    "note.set",
    "ask.set",
    "ask.error",
    "queue.settle",
    "turn.settle",
    "turn.overdue",
    "turn.auto",
    "turns.trim",
    "subs.set",
    "sys.line",
];

#[cfg(test)]
mod tests {
    use super::*;

    /// 처리기 표와 [`TYPES`] 가 같은 이름을 같은 수만큼 갖는다.
    #[test]
    fn every_known_type_has_one_handler() {
        for t in TYPES {
            assert_eq!(
                SCRIPT.matches(&format!("'{t}':function")).count(),
                1,
                "{t} 처리기가 하나가 아니다"
            );
        }
        assert_eq!(SCRIPT.matches("':function(m)").count(), TYPES.len());
    }

    /// 처리기는 받은 글을 HTML 로 해석하지 않는다 — `html` 필드만 조각으로 넣는다.
    #[test]
    fn text_fields_are_set_as_text() {
        assert!(!SCRIPT.contains("innerHTML=m.text"));
        assert!(!SCRIPT.contains("innerHTML=m.sent"));
        assert!(SCRIPT.contains("innerHTML=m.html"));
    }
}
