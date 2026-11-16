//! 표 공용 **쪽 넘김** — 한 쪽 행 수 선택 상자(5 · 10 · 20 · 50)와 이전 · 다음 단추.
//!
//! 세션 · 프로필 · 역할 · 연결 탭의 역할 표가 같은 것을 쓴다. 표마다 따로 켜고, 고른 행 수는
//! 표 id 를 열쇠로 `localStorage` 에 남는다 — 폴더를 고르거나 관리 조작을 하면 문서가 통째로
//! 다시 그려지는데(`session_surface::push`), 그때도 사용자가 고른 값이 남아야 한다.
//!
//! 행을 **지우지 않고 숨긴다**(`display:none`). 역할 표처럼 체크 칸이 제출에 실리는 표는 쪽
//! 밖의 행도 폼 안에 남아야 한다.
//!
//! 검색과 함께 쓰면 검색이 먼저다 — 스크립트는 `data-k` 로 거른 뒤 그 결과를 쪽으로 나눈다.
//! 검색 칸을 가진 표는 `data-pager-q` 에 그 입력칸 id 를 적는다.

use super::escape;

/// 고를 수 있는 한 쪽 행 수 — 사용자 지정(5 · 10 · 20 · 50).
pub const PER_PAGE: [u32; 4] = [5, 10, 20, 50];

/// 이 표의 처음 한 쪽 행 수 — 저장된 값이 없을 때 쓴다.
pub const DEFAULT_PER_PAGE: u32 = 10;

/// 표 하나의 쪽 넘김 줄 — 표 **뒤**에 둔다.
///
/// `table_id` 는 [`super::table::table`] 에 준 id 와 같아야 한다. `rows` 가 `fixed` 면 행 수
/// 선택 상자를 내지 않는다(역할 표처럼 쪽 크기가 고정인 표).
pub fn controls(table_id: &str, fixed: Option<u32>) -> String {
    let t = |k: &'static str| escape(&crate::domain::i18n::t(k));
    let size = match fixed {
        Some(_) => String::new(),
        None => {
            let opts: String = PER_PAGE
                .iter()
                .map(|n| format!(r#"<option value="{n}">{n}</option>"#))
                .collect();
            format!(
                r#"<label class="perpage" for="{table_id}-per">{label}</label><select class="perpage-sel" id="{table_id}-per" data-pager-for="{table_id}">{opts}</select>"#,
                label = t("sup.form.per_page"),
            )
        }
    };
    format!(
        r##"<div class="pager" data-pager-bar="{table_id}">{size}<span class="count" id="{table_id}-page"></span><button type="button" class="btn" id="{table_id}-prev" aria-label="{prev}" title="{prev}">&#8249;</button><button type="button" class="btn" id="{table_id}-next" aria-label="{next}" title="{next}">&#8250;</button></div>"##,
        prev = t("sup.form.roles_prev"),
        next = t("sup.form.roles_next"),
    )
}

/// 쪽 넘김 스크립트 — `data-pager` 가 붙은 표를 모두 맡는다.
///
/// 표 하나당 읽는 속성:
/// - `data-pager` — 한 쪽 행 수. 수면 **고정**(선택 상자 없음), `auto` 면 저장값 · 기본값이다.
/// - `data-pager-q` — 함께 쓰는 검색 칸 id(없어도 된다).
/// - `data-pager-fill` — 있으면 쪽의 모자란 줄을 빈 행(`-`)으로 채워 **행 수를 고정**한다.
/// - `data-pager-empty` — 맞는 행이 없을 때 보일 요소 id.
/// - `data-pager-count` — 맞는 행 수를 적을 요소 id(`data-fmt` 의 `{n}` · `{k}` 를 바꾼다).
///
/// 다른 곳(세션 표의 검색 · 전체 선택)이 행을 다시 거를 수 있어 `window.supPage(id)` 로 다시
/// 그릴 길을 연다.
pub const SCRIPT: &str = r#"<script>(function(){
var KEY='agent-pager:';
function store(id,v){try{localStorage.setItem(KEY+id,String(v));}catch(e){}}
function stored(id){try{return parseInt(localStorage.getItem(KEY+id),10)||0;}catch(e){return 0;}}
var state={};
function setup(tbl){
  var id=tbl.id, raw=tbl.getAttribute('data-pager')||'auto';
  var fixed=raw!=='auto'?parseInt(raw,10):0;
  var per=fixed||stored(id)||PER_DEFAULT;
  var sel=document.getElementById(id+'-per');
  if(sel&&!fixed){
    var ok=false;
    for(var i=0;i<sel.options.length;i++)if(parseInt(sel.options[i].value,10)===per)ok=true;
    if(!ok)per=PER_DEFAULT;
    sel.value=String(per);
    sel.addEventListener('change',function(){
      var v=parseInt(sel.value,10)||PER_DEFAULT;
      state[id].per=v; state[id].page=0; store(id,v); draw(id);
    });
  }
  var q=tbl.getAttribute('data-pager-q');
  q=q?document.getElementById(q):null;
  state[id]={tbl:tbl,per:per,page:0,fixed:fixed,q:q,
    rows:[].slice.call(tbl.tBodies[0].rows).filter(function(r){return !r.classList.contains('filler');}),
    fill:tbl.hasAttribute('data-pager-fill'),
    cells:tbl.tHead?tbl.tHead.rows[0].cells.length:1};
  if(q)q.addEventListener('input',function(){state[id].page=0;draw(id);});
  var p=document.getElementById(id+'-prev'), n=document.getElementById(id+'-next');
  if(p)p.addEventListener('click',function(){if(state[id].page>0){state[id].page--;draw(id);}});
  if(n)n.addEventListener('click',function(){state[id].page++;draw(id);});
  draw(id);
}
function draw(id){
  var s=state[id]; if(!s)return;
  var t=(s.q&&s.q.value||'').trim().toLowerCase();
  var hits=s.rows.filter(function(r){
    if(r.getAttribute('data-hidden')==='1')return false;
    return !t||(r.getAttribute('data-k')||'').indexOf(t)>=0;
  });
  var pages=Math.max(1,Math.ceil(hits.length/s.per));
  if(s.page>=pages)s.page=pages-1;
  if(s.page<0)s.page=0;
  s.rows.forEach(function(r){r.style.display='none';});
  var shown=hits.slice(s.page*s.per,(s.page+1)*s.per);
  shown.forEach(function(r){r.style.display='';});
  fillers(s,shown.length);
  var pg=document.getElementById(id+'-page');
  if(pg)pg.textContent=(s.page+1)+' / '+pages;
  var p=document.getElementById(id+'-prev'), n=document.getElementById(id+'-next');
  if(p)p.classList.toggle('off',s.page===0);
  if(n)n.classList.toggle('off',s.page>=pages-1);
  var em=s.tbl.getAttribute('data-pager-empty');
  em=em?document.getElementById(em):null;
  if(em)em.hidden=hits.length>0;
  var cn=s.tbl.getAttribute('data-pager-count');
  cn=cn?document.getElementById(cn):null;
  if(cn){
    var k=s.tbl.querySelectorAll('tbody input[type=checkbox]:checked').length;
    cn.textContent=(cn.getAttribute('data-fmt')||'').replace('{n}',hits.length).replace('{k}',k);
  }
  if(window.supFit)window.supFit();
}
function fillers(s,n){
  var body=s.tbl.tBodies[0];
  var have=[].slice.call(body.rows).filter(function(r){return r.classList.contains('filler');});
  var want=s.fill?Math.max(0,s.per-n):0;
  for(var i=have.length;i<want;i++){
    var tr=document.createElement('tr');
    tr.className='filler';
    for(var c=0;c<s.cells;c++){
      var td=document.createElement('td');
      td.textContent='-';
      td.className='nil';
      tr.appendChild(td);
    }
    body.appendChild(tr);
    have.push(tr);
  }
  for(var j=0;j<have.length;j++)have[j].style.display=j<want?'':'none';
}
window.supPage=function(id){if(id)draw(id);else for(var k in state)draw(k);};
window.supPageRows=function(id){var s=state[id];return s?s.rows:[];};
var ts=document.querySelectorAll('table[data-pager]');
for(var i=0;i<ts.length;i++)setup(ts[i]);
var ready=window.supPagerReady||[];
for(var j=0;j<ready.length;j++)try{ready[j]();}catch(e){}
window.supPagerReady={push:function(f){try{f();}catch(e){}}};
})();</script>"#;

/// [`SCRIPT`] 에 기본 쪽 크기를 박아 낸다 — 스크립트 상수는 Rust 상수 하나에서 온다.
pub fn script() -> String {
    SCRIPT.replace(
        "var KEY='agent-pager:';",
        &format!("var KEY='agent-pager:', PER_DEFAULT={DEFAULT_PER_PAGE};"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 쪽 넘김 줄은 행 수 선택 상자 · 쪽 표시 · 이전 · 다음을 그 표 id 로 묶어 낸다.
    #[test]
    fn the_bar_carries_a_size_picker_and_both_arrows() {
        let h = controls("rows", None);
        assert!(h.contains(r#"data-pager-bar="rows""#), "{h}");
        assert!(
            h.contains(r#"id="rows-per""#),
            "행 수 선택 상자가 없다: {h}"
        );
        for n in PER_PAGE {
            assert!(
                h.contains(&format!(r#"<option value="{n}">{n}</option>"#)),
                "{h}"
            );
        }
        for id in ["rows-page", "rows-prev", "rows-next"] {
            assert!(h.contains(&format!(r#"id="{id}""#)), "{id} 가 없다: {h}");
        }
    }

    /// 쪽 크기가 고정인 표는 선택 상자를 안 낸다 — 고를 수 없는 것을 보이면 안 된다.
    #[test]
    fn a_fixed_page_size_has_no_picker() {
        let h = controls("rpick", Some(8));
        assert!(!h.contains("perpage-sel"), "{h}");
        assert!(h.contains(r#"id="rpick-prev""#), "{h}");
    }

    /// 스크립트는 기본 쪽 크기를 Rust 상수에서 받는다 — 두 곳에 적으면 갈린다.
    #[test]
    fn the_script_takes_its_default_from_the_rust_constant() {
        let s = script();
        assert!(
            s.contains(&format!("PER_DEFAULT={DEFAULT_PER_PAGE}")),
            "기본 쪽 크기가 스크립트에 안 실렸다"
        );
        assert!(!SCRIPT.contains("PER_DEFAULT="), "원본에 값이 박혀 있다");
        // 고른 값이 문서를 다시 그려도 남으려면 **문서별** 저장소여서는 안 된다.
        assert!(
            s.contains("localStorage") && !s.contains("sessionStorage"),
            "행 수를 문서와 함께 사라지는 곳에 둔다"
        );
        // 쪽 밖의 행은 숨길 뿐이다 — 지우면 체크 칸이 제출에서 빠진다.
        assert!(!s.contains("removeChild"), "{s}");
    }
}
