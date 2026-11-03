// 대화 탭 페이지 앱 — 서버가 실은 상태(window.__AS_STATE)로 대화 로그를 그리고, plugin 이
// webview.post_message 로 보낸 메시지를 store 에 반영해 다시 그린다(Preact + htm).
// 답 글은 textContent 로만 넣고, 표는 그 요소 안에서만 짓는다 — Preact 가 그 요소의 자식은
// 관리하지 않으므로 표 변환이 비교를 깨지 않는다.
(function () {
  'use strict';
  var P = window.preact, Hk = window.preactHooks, htm = window.htm;
  var root = document.getElementById('log');
  if (!P || !Hk || !htm || !root) return;
  var html = htm.bind(P.h);
  var S = window.__AS_STATE || {};
  var L = S.labels || {};
  var log = S.log || { turns: [], older: { archived: 0, items: [] }, sys: [], subs: '' };
  var nextKey = 1;
  function keyed(t) { t.k = nextKey++; return t; }
  log.turns.forEach(keyed);
  log.older.items.forEach(keyed);

  function p2(n) { return (n < 10 ? '0' : '') + n; }
  function day(at) { var d = new Date(at * 1000); return d.getFullYear() + '-' + p2(d.getMonth() + 1) + '-' + p2(d.getDate()); }
  function clock(at) { var d = new Date(at * 1000); return '[' + p2(d.getHours()) + ':' + p2(d.getMinutes()) + ':' + p2(d.getSeconds()) + '] '; }
  function now() { return Math.floor(Date.now() / 1000); }

  // 답 · 실패 글. 글이 바뀔 때만 다시 넣고 표를 짓는다.
  function Answer(props) {
    var ref = Hk.useRef(null);
    Hk.useLayoutEffect(function () {
      var g = ref.current;
      if (!g) return;
      g.textContent = props.text;
      g.removeAttribute('data-tbl');
      if (window.tastyTables) window.tastyTables(g);
    }, [props.text, props.cls]);
    return html`<div class=${props.cls} ref=${ref}></div>`;
  }

  function Sent(props) {
    var t = props.t, auto = t.sent === '';
    return html`<div class=${'sent' + (auto ? ' auto' : '')}>${t.at != null ? html`<span class="ts">${clock(t.at)}</span>` : null}${auto ? L.auto : t.sent}</div>`;
  }

  function Body(props) {
    var t = props.t;
    if (t.error != null) return html`<${Answer} cls="err" text=${t.error} />`;
    if (t.stopped) return html`<div class="got stopped">${L.stopped}</div>`;
    if (t.pending) {
      return html`<div class="got"><span class="spin"></span><span class="think">${t.overdue ? (t.overdueText || L.overdue) : L.thinking}</span></div>`;
    }
    return html`<${Answer} cls="got" text=${t.got} />`;
  }

  function Turn(props) {
    var t = props.t;
    return html`<div class=${'turn' + (t.pending ? ' pending' : '')} data-at=${t.at != null ? String(t.at) : undefined}><${Sent} t=${t} /><${Body} t=${t} /></div>`;
  }

  function OlderTurn(props) {
    var t = props.t;
    return html`<div class="oturn" data-at=${t.at != null ? String(t.at) : undefined}><${Sent} t=${t} /><${Answer} cls=${t.error != null ? 'err' : 'got'} text=${t.error != null ? t.error : t.got} /></div>`;
  }

  function SysLine(props) {
    var n = props.n;
    return html`<div class=${'sys' + n.cls} id=${'sys' + n.id}>${n.text}<span class="st">${n.st}</span></div>`;
  }

  // 시각을 아는 턴 위에 날짜가 바뀔 때마다 날짜 줄을 둔다.
  function withDays(list, Item) {
    var out = [], last = '';
    list.forEach(function (t) {
      if (t.at != null) {
        var d = day(t.at);
        if (d !== last) { out.push(html`<div class="day" key=${'d' + t.k}>[${d}]</div>`); last = d; }
      }
      out.push(html`<${Item} key=${t.k} t=${t} />`);
    });
    return out;
  }

  function Older() {
    var o = log.older, remaining = Math.max(0, o.archived - o.items.length);
    return html`<div id="older" class="older" hidden=${o.archived === 0}><a class="more" href=${'#' + L.olderMark + '=' + (o.items.length + 1)} hidden=${remaining === 0}>${L.older} (<span class="n">${remaining}</span>)</a>${withDays(o.items, OlderTurn)}</div>`;
  }

  function Log() {
    var out = [html`<${Older} key="older" />`, html`<div class="subs-host" key="subs" dangerouslySetInnerHTML=${{ __html: log.subs }}></div>`];
    if (!log.turns.length) out.push(html`<p class="empty" key="empty">${L.empty}</p>`);
    var last = '';
    for (var i = 0; i <= log.turns.length; i++) {
      log.sys.forEach(function (n) { if (n.at === i) out.push(html`<${SysLine} key=${'s' + n.id} n=${n} />`); });
      var t = log.turns[i];
      if (!t) continue;
      if (t.at != null) {
        var d = day(t.at);
        if (d !== last) { out.push(html`<div class="day" key=${'d' + t.k}>[${d}]</div>`); last = d; }
      }
      out.push(html`<${Turn} key=${t.k} t=${t} />`);
    }
    return out;
  }

  function nearEnd() { return root.scrollHeight - root.scrollTop - root.clientHeight < 48; }
  function draw(scroll) {
    P.render(html`<${Log} />`, root);
    if (scroll) root.scrollTop = root.scrollHeight;
  }

  // 메시지를 store 에 반영한다. 다 처리했으면 true — false 면 페이지의 다른 처리기가 이어 받는다.
  function apply(m) {
    var t;
    switch (m.type) {
      case 'turn.settle':
        t = log.turns[m.at];
        if (!t) return true;
        t.pending = false; t.overdue = false;
        if (m.cls === 'err') { t.error = m.text; }
        else if (m.cls.indexOf('stopped') >= 0) { t.stopped = true; }
        else { t.got = m.text; t.error = null; }
        draw(false);
        return true;
      case 'turn.overdue':
        t = log.turns[m.at];
        if (t) { t.overdue = true; t.overdueText = m.text; draw(false); }
        return true;
      case 'turn.auto':
        var near = nearEnd();
        log.turns.push(keyed(m.cls === 'err'
          ? { sent: '', got: '', error: m.text, at: now() }
          : { sent: '', got: m.text, error: null, at: now() }));
        draw(near);
        return true;
      case 'turns.trim':
        log.turns.splice(0, m.cut);
        log.sys = log.sys.filter(function (n) { return n.at >= m.cut; });
        log.sys.forEach(function (n) { n.at -= m.cut; });
        log.older.archived = m.archived;
        draw(false);
        return true;
      case 'sys.line':
        var found = false;
        log.sys.forEach(function (n, i) { if (n.id === m.note.id) { log.sys[i] = m.note; found = true; } });
        if (!found) log.sys.push(m.note);
        draw(!found);
        return true;
      case 'queue.settle':
        if (m.sent != null) {
          log.turns.push(keyed({ sent: m.sent, got: '', error: null, pending: true, at: now() }));
          draw(true);
        }
        return false;
      case 'subs.set':
        log.subs = m.row;
        draw(false);
        return false;
    }
    return false;
  }

  window.__asApp = { apply: apply, state: log };
  draw(true);
})();
