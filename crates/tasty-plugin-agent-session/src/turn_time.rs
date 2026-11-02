//! 대화 턴의 시각 표시 — 날짜가 바뀌는 자리에 `───[YYYY-MM-DD]───` 구분선을 넣고, 그 아래 턴마다 보낸 말 앞에
//! `[HH:MM:ss]` 를 붙인다.
//!
//! # 누가 무엇을 만드나
//!
//! - 서버(이 plugin)는 턴이 열린 시각(`Turn::at`, 유닉스 초)을 `.turn` 의 `data-at` 으로 싣기만 한다.
//! - 날짜·시각 글자는 문서의 스크립트가 **webview 의 지역 시간대**로 만든다 — plugin 은 시간대
//!   데이터를 갖지 않는다(`budget::epoch` 는 UTC 초까지만 푼다).
//! - 스크립트로 붙인 턴(보낸 직후의 낙관적 턴 · 에이전트가 이어 간 턴)은 `data-at` 없이 오므로 붙는
//!   순간의 시각을 쓴다. 다시 실으면 서버가 같은 턴에 자기 시각을 싣는다(같은 기계라 차이는 초 단위).
//! - 처음 실린 문서에서 `data-at` 이 없는 턴(시각을 모르는 옛 스냅샷)은 시각도 날짜 줄도 안 붙는다
//!   — 지금 시각을 붙이면 지난 대화가 오늘 한 말처럼 보인다.
//!
//! # 턴 자리를 밀지 않는다
//!
//! 날짜 줄은 `.turn` 의 형제 `div.day` 다. 턴을 고치는 스크립트는 `:scope > .turn` 으로 n 번째 턴을
//! 찾으므로(`finish_script` · `turn_archive`) class 가 다른 줄은 그 순번에 안 끼어든다. 턴이 지워지면
//! 날짜 줄을 전부 다시 그린다 — 남은 첫 턴 위에 날짜가 없거나, 턴 없는 날짜만 남지 않게.

/// `.turn` 여는 태그에 넣는 `data-at` 속성. class 보다 **앞**에 둔다 — `<div class="turn pending">`
/// 꼴을 보는 자리가 class 값 끝(`">`)까지 그대로 볼 수 있게. 시각을 모르면 빈 문자열.
pub fn attr(at: Option<i64>) -> String {
    at.map_or_else(String::new, |s| format!(r#" data-at="{s}""#))
}

/// 문서 끝(`#log` 뒤)에 싣는 모양과 스크립트.
///
/// 표시 자리: `.sent` 의 표지(`> ` · 이어진 턴의 `↻`)는 `::before` 라 그 앞에 글자를 끼울 수 없다.
/// 시각이 붙은 턴은 `::before` 를 끄고 시각 칸(`.ts`)의 `::after` 가 같은 표지를 그린다.
pub fn script_html() -> &'static str {
    r#"<style>
 .day{display:flex;align-items:center;gap:8px;color:#5a6070;margin:4px 0 10px}
 .day::before,.day::after{content:"";flex:1;border-top:1px solid #3a3f4b}
 .ts{color:#5a6070}
 .sent:has(> .ts)::before{content:none}
 .sent > .ts::after{content:"> ";color:#5ac17d}
 .sent.auto > .ts::after{content:"\21BB  ";color:#5a6070}
</style>
<script>
(function(){
var log=document.getElementById('log');
if(!log||!window.MutationObserver)return;
function p(n){return (n<10?'0':'')+n;}
function each(list,f){Array.prototype.forEach.call(list,f);}
function stampIn(box,sel){
  var last='';
  each(box.querySelectorAll(':scope > '+sel),function(t){
    if(!t.hasAttribute('data-at'))t.setAttribute('data-at',String(Math.floor(Date.now()/1000)));
    var v=t.getAttribute('data-at');
    if(!v)return;
    var d=new Date(v*1000);
    var day=d.getFullYear()+'-'+p(d.getMonth()+1)+'-'+p(d.getDate());
    if(day!==last){var h=document.createElement('div');h.className='day';h.textContent='['+day+']';box.insertBefore(h,t);last=day;}
    var s=t.querySelector(':scope > .sent');
    if(s&&!s.querySelector(':scope > .ts')){
      var x=document.createElement('span');x.className='ts';
      x.textContent='['+p(d.getHours())+':'+p(d.getMinutes())+':'+p(d.getSeconds())+'] ';
      s.insertBefore(x,s.firstChild);
    }
  });
}
function stamp(){
  ob.disconnect();
  each(log.querySelectorAll('.day'),function(e){e.remove();});
  stampIn(log,'.turn');
  var o=log.querySelector(':scope > .older');
  if(o)stampIn(o,'.oturn');
  ob.observe(log,{childList:true,subtree:true});
}
function isTurn(n){return n.classList&&(n.classList.contains('turn')||n.classList.contains('oturn'));}
var ob=new MutationObserver(function(rs){
  for(var i=0;i<rs.length;i++){
    var r=rs[i];
    if(Array.prototype.some.call(r.addedNodes,isTurn)||Array.prototype.some.call(r.removedNodes,isTurn)){stamp();return;}
  }
});
each(log.querySelectorAll('.turn:not([data-at]),.oturn:not([data-at])'),function(t){t.setAttribute('data-at','');});
stamp();
})();
</script>"#
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_known_time_becomes_an_attribute_and_an_unknown_one_leaves_none() {
        assert_eq!(attr(Some(1_730_512_345)), r#" data-at="1730512345""#);
        assert_eq!(attr(None), "");
    }

    #[test]
    fn the_script_draws_day_lines_and_the_time_prefix_from_the_attribute() {
        let s = script_html();
        assert!(s.contains("className='day'"), "날짜 줄을 안 만든다");
        assert!(
            s.contains("getFullYear()+'-'"),
            "날짜가 YYYY-MM-DD 꼴이 아니다"
        );
        assert!(
            s.contains("h.textContent='['+day+']'"),
            "날짜 줄이 [YYYY-MM-DD] 꼴이 아니다"
        );
        assert!(
            s.contains(".day::before,.day::after{content:\"\";flex:1;border-top"),
            "날짜 줄 양쪽에 선이 없다"
        );
        assert!(
            s.contains("'['+p(d.getHours())+':'"),
            "시각 칸이 [HH:MM:ss] 꼴이 아니다"
        );
        assert!(
            s.contains("':scope > '+sel"),
            "턴을 순번 셀렉터와 같은 자리에서 찾지 않는다"
        );
    }

    /// 보낸 턴의 시각이 문서에 실리고, 스냅샷을 거쳐 복원해도 남는다(재기동 뒤에도 같은 시각).
    #[test]
    fn a_sent_turn_keeps_its_time_through_render_snapshot_and_restore() {
        use crate::session_surface::{
            Convo, begin_turn, render, snapshot_with_turns, turns_from_snapshot,
        };
        let mut c = Convo {
            session_id: Some("s".into()),
            ..Default::default()
        };
        let i = begin_turn(&mut c, "안녕");
        let at = c.turns[i].at.expect("보낸 턴에 시각이 없다");
        assert!(
            render(&c, false).contains(&format!(r#"<div data-at="{at}" class="turn pending">"#)),
            "문서에 턴 시각이 안 실렸다"
        );
        let back = turns_from_snapshot(&snapshot_with_turns(Some("s"), &c.turns));
        assert_eq!(back[0].at, Some(at), "복원하면 시각이 사라진다");
    }
}
