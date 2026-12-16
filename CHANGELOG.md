# Changelog

이 문서는 CLI 명령, IPC 메서드, 매니페스트 스키마, 플러그인 인터페이스와 사용자가 직접 체감하는 동작의 변경을 기록한다. 단축키, 입력·창 처리, OS 권한 요청, 디스크에 저장하는 파일도 포함한다. 내부 리팩터링, 성능 개선, 테스트와 문서 변경은 `git log`에서 확인할 수 있다.

형식: [Keep a Changelog 1.1](https://keepachangelog.com/en/1.1.0/). 버전: [SemVer](https://semver.org/lang/ko/).

각 변경은 다음 카테고리 중 하나에 속한다:

- `Added` — 새 기능, 새 메서드/명령
- `Changed` — 동작 변경 (BREAK는 머리에 `(BREAK)` 표기)
- `Deprecated` — 폐기 예정, 아직 동작은 함
- `Removed` — 제거된 기능
- `Fixed` — 버그 수정
- `Security` — 보안 결함 수정

안정성 정책, 호환성을 깨는 변경의 분류와 폐기 절차는 [API 규칙](docs/dev-guide/api-conventions.md)의 ‘안정성 정책’ 절을 따른다.

새 항목에는 사용자가 체감할 변화를 한두 줄로 적고 자세한 동작은 문서나 커밋에 연결한다. 호환성이 깨지거나 기능을 폐기할 때는 영향받는 사용자와 필요한 조치, 대체 방법을 함께 적는다.

## [Unreleased]

### Added

- **에이전트 세션 역할에 에이전트 타입을 더했다.** 역할 관리 탭의 새 역할 폼에 에이전트 종류(지정 안 함 · claude · pi)를 고르고, 역할 표에 종류 칸과 편집 단추(폼을 그 행 값으로 채운다)를 두었다. 연결 탭 역할 표는 타입을 정한 역할 이름 뒤에 라벨을 붙이고, 폴더에서 찾은 회색 하네스 꼬리표는 싣지 않는다. 표시만 하며 다른 종류의 프로필로도 고를 수 있다. 명부 `roles.json` 의 `agent_type` · CLI `role-add --agent-type claude|pi|none`(빼면 그대로) · IPC `agent_session.role_add` 의 `agent_type` · `role-list` 답의 `agent_type`. 다시 가져오기(`role-scan`)는 정한 타입을 두고 바꾸지 않는다.
- **에이전트 세션에 유령 세션 정리를 더했다.** 기록은 재개할 대화가 있다고 하는데 그 대화 파일이 프로필 폴더에 없는 세션을 찾는다. CLI `tasty agent-session prune` · IPC `agent_session.prune` 은 기본이 미리보기(`orphans` · `undetermined` · `linked`)이고, `--yes`(`apply: true`)면 지운다. 실행 중 · 판정 못 한 세션과 탭에 열린 세션은 지우지 않는다. 시작 화면 세션 목록의 **유령 정리** 단추는 미리보기를 보인 뒤 확인을 받아 지운다. — [에이전트 세션](https://github.com/reujea/tasty-plugin)
- **에이전트 세션에 인증 전용 프로필과 하네스별 역할 설정을 더했다.** 프로필 칸 `no_op: true` 는 설정 폴더의 로그인만 쓰고 hook · 스킬 · 플러그인 · `CLAUDE.md` 를 끈다(claude: `--setting-sources project,local`, 설정 폴더 `settings.json` 의 인증 env 는 띄울 때 옮긴다 · pi: `--no-extensions --no-skills --no-prompt-templates`). 시작 화면은 `[no-op] <이름>` 으로 보인다. 역할 폴더는 `CLAUDE.md` 없이 claude · pi 하네스 폴더만 가져도 되고, claude 하네스 폴더의 `role-settings.json`(hooks · `enabledPlugins` · `env` · `permissions`)은 프로필 `settings` 와 합쳐 `--settings` 로, pi 하네스 폴더의 `skills` · `extensions` · `prompts` 는 `--skill` · `-e` · `--prompt-template` 로 넘긴다. 역할 표는 하네스 종류 꼬리표를 보이고, `/` 목록의 스킬은 고른 역할 폴더도 훑는다. — [에이전트 세션](https://github.com/reujea/tasty-plugin)
- **플러그인 설정 페이지의 스위치 · 묶음 머리 아래에 설명을 두고, 글 칸을 고칠 수 있게 했다.** 매니페스트 `toggle` · `group` 의 `caption_key` 가 행 아래 설명을 그리고, `text` 의 `editable = true` 는 여러 줄 입력으로 그려 고친 글을 `storage_key` 에 저장한다(비우면 기본 글). — [플러그인 개발](docs/dev-guide/plugin-development.md#설정-페이지)
- **에이전트 세션 답 글의 URL · 경로를 눌러 연다.** 답 · 실패 글의 `https://` · `file://` 같은 URL 과 `/a/b` · `~/a` · `./a` · `src/main.rs` 같은 경로(뒤의 줄 · 칸 번호 포함)에 밑줄을 긋고, 누르면 URL 은 기본 브라우저로, 있는 경로는 호스트 파일 열기(폴더는 탐색기)로 연다 — 터미널 링크와 같은 대상이다. — [agent-session](https://github.com/reujea/tasty-plugin)
- **에이전트 세션 입력칸에서 ⌘↑ · ⌘↓ 로 글 전체의 처음 · 끝, ⌘← · ⌘→ 로 커서가 있는 줄의 처음 · 끝으로 간다.** Shift 를 함께 누르면 선택을 늘린다. 줄은 `\n` 으로 나뉜 논리 줄이고, ⌥ · Ctrl 을 함께 누른 화살표와 조합 중인 글자(IME)는 그대로 둔다. — [agent-session](https://github.com/reujea/tasty-plugin)
- **에이전트 세션의 사용 한도 현행화를 설정에서 켜고 끄고 문턱을 정한다.** 설정 agent_session 페이지의 **5시간·7일 사용 한도 현행화** 묶음(`limit_sync_on`, 기본 켬)과 문턱 `limit_sync_percent`(기본 90%, 1–100)다. 5시간 · 7일 한도 중 큰 쪽의 사용률이 문턱에 닿으면 한도 창마다 한 번 현행화 → compact 를 연다. 사용률은 claude.ai 로그인 프로필만 받는다.
- **에이전트 세션의 "하위 에이전트" 패널을 "에이전트 내역" 으로 넓혔다.** 마지막 `/clear` · `/compact` 이후 메인 에이전트의 도구 호출 단계(시각 · 성패 · 입력 요약) · 하위 에이전트(지시 · 답 · 단계) · 백그라운드 작업(종류 · 설명 · 상태)을 카드로 보인다. 카드마다 단계는 200개까지 두고 넘치면 "N개 생략" 으로 줄인다. 같은 값을 돌려주는 읽기 전용 IPC `agent_session.agent_log {surface_id}` 를 더했다. — [에이전트 세션](https://github.com/reujea/tasty-plugin)
- **에이전트 세션에서 도는 하위 에이전트 · 백그라운드 작업만 멈춘다.** 에이전트 내역 패널의 도는 카드에 ■ 단추가 생기고, CLI `tasty agent-session stop-task --surface <id> [--task <id>]`(IPC `agent_session.stop_task`, `--task` 가 없으면 도는 것 전부)로도 멈춘다. 턴과 세션은 끝내지 않고, 멈춘 작업은 "멈춤" 으로 끝난다. pi 세션은 거절한다. — [에이전트 세션](https://github.com/reujea/tasty-plugin)
- **에이전트 세션의 `/` 목록에 스킬을 더했다.** 고정 커맨드 여덟 개 뒤에 그 세션의 사용자 · 켜진 플러그인 · 프로젝트(작업 폴더와 상위 · 추가 폴더) 스킬이 설명과 "스킬" 꼬리표로 붙는다. 연결할 때 파일로 찾아 첫 말 전에도 보이고, `/reload-skills` · `/reload-plugins` · `/add-dir` 뒤에는 입력 중인 글을 지우지 않고 다시 찾는다. 내장 커맨드와 내장 스킬, pi 세션은 그대로다. — [에이전트 세션](https://github.com/reujea/tasty-plugin)
- **plugin 설정 페이지에 읽기 전용 글 항목을 둘 수 있다.** 매니페스트 `[[contributes.settings_pages.items]]` 에 `kind = "text"`(`id` · `label_key` · 선택 `storage_key` · `default` · 선택 `default_key` · 선택 `group`)가 생겼다. 설정 창은 고칠 수 없는 글(선택 · 복사는 된다)로 그리며, 저장된 문자열(앞뒤 공백 제외)이 있으면 그것을, 없으면 `default_key` 번역을, 그것도 없으면 `default` 를 보인다. 호스트는 이 칸에 쓰지 않는다. `default` · `default_key` 가 모두 없으면 매니페스트 검증에서 거절한다.
- **agent 대화 탭 상태줄이 캐시 시계와 휴식 시계를 센다.** 셋째 줄 끝의 `cache:` 는 마지막 API 턴 끝에서 프롬프트 캐시가 만료될 때까지, `rest:` 는 마지막으로 손댄 때에서 유휴 회수까지 남은 시간이다(회수가 켜졌을 때만). 페이지가 1초마다 다시 세고, 기한이 지나면 "만료" · "회수 대기" 로 바뀐다.
- **agent 대화 탭에 메모리 절약 설정이 생겼다.** 설정 agent_session 의 대화 기록 보관 묶음에서 **메모리 절약**(`release_hidden_webview`, 기본 끔)을 켜면 가려진 대화 탭의 WebView(렌더링 프로세스)가 내려가고 다시 보일 때 새로 만들어진다. 입력칸에 쓰던 글은 디스크에 두었다가 되돌린다. 끄면 종전처럼 한 번 만든 WebView 를 유지한다. 호스트는 lazy webview kind 의 소유 plugin 이 이 키를 켜면 가려진 WebView 를 없앤다.
- **agent 대화 탭 상태줄이 캐시 만료와 유휴 회수 예정 시각을 보인다.** 편 줄의 셋째 줄 끝과 접은 줄 끝에 `cache:HH:MM:ss`(마지막 API 턴 끝에서 프롬프트 캐시가 만료될 시각) · `rest:HH:MM:ss`(마지막으로 손댄 때에서 유휴 회수에 이를 시각, 회수가 켜졌을 때만)가 붙는다. 60초 전부터 노란색, 지나면 `(만료)` · `(회수 대기)` 가 붙는다.
- **agent 대화 탭의 대기열이 파일에 남는다.** 턴이 도는 동안 쌓인 말은 plugin 데이터 폴더의 `send-queue/<세션 id>.json` 에 바로 쓰이고 보내면 지워진다. 레이아웃이 저장되기 전에 앱이나 plugin 이 죽어도 탭을 되살리면 쌓인 말이 돌아온다.
- **agent 세션의 API 트래픽을 단말기 전체 한도 아래로 조절한다.** 설정 agent_session 페이지의 **API 트래픽 조절** 묶음(`traffic_on`, 기본 끔)과 올림 · 내림 한도 `traffic_up_kbps` · `traffic_down_kbps`(KB/s, 0 = 그 방향 무제한)를 켜면 claude 프로필 세션이 plugin 의 loopback CONNECT 프록시를 거친다. 한도는 모든 세션이 나눠 쓰고 열린 연결에도 바로 걸리며, 켜는 것은 새로 뜨거나 재개되는 세션부터다. 기존 `HTTPS_PROXY`(`http://`)가 있으면 그 뒤로 이어 보낸다. 상태는 CLI `tasty agent-session traffic`(IPC `agent_session.traffic`)으로 본다. 번들 plugin agent-session 이 권한 `network` 를 선언한다.
- **webview surface kind 가 처음 보일 때 WebView 를 만들도록 고를 수 있다.** 매니페스트 `[[surface_kinds]]` 의 `lazy_webview = true`(`rendering = "webview"` 에서만)이면 호스트는 그 탭이 화면에 나오기 전까지 WebView(macOS 렌더링 프로세스)를 만들지 않고, 그동안의 `webview.post_message` 는 버린다. 만든 직후 kind 소유 plugin 에 이벤트 `surface.webview_created {surface_id}` 를 보내므로 plugin 은 문서 전체를 다시 싣는다. agent-session 대화 탭이 이를 켜서, 복원된 탭이 열려 있어도 본 탭 수만큼만 렌더링 프로세스가 뜬다.
- **plugin 설정 페이지를 기능별 묶음으로 나눈다.** 매니페스트 `[[contributes.settings_pages.items]]` 에 `kind = "group"`(`id` · `label_key` · 선택 `storage_key` · `default`, 기본 켬)이 생겼고, `toggle`·`select`·`number` 항목은 `group = "<묶음 id>"` 로 그 묶음에 든다. 설정 창은 묶음 머리(위 구분선 · 진한 라벨)를 그리고 항목을 그 아래에 모은다. `storage_key` 가 있으면 머리에 스위치를 두어 `plugin_settings.<plugin_id>.<storage_key>` 에 bool 로 저장하고, 끄면 묶음 항목을 숨긴다. 없는 묶음을 가리키는 항목 · 항목 없는 스위치 없는 묶음 · 다른 항목과 겹치는 스위치 저장 키는 매니페스트 검증에서 거절한다. 묶음이 없는 페이지는 전과 같다.
- **에이전트 세션 상태줄의 대화 id 를 누르면 전체 id 를 복사한다.** 펼친 줄의 `sess:` 값과 접은 줄의 `종류(id)` 의 id 가 작업 폴더 · surface id 처럼 복사 링크다. claude 의 대화 id 가 없으면 그 탭의 supervisor id 를 복사하고, 누른 칸 옆에 잠깐 "복사함" 이 보인다.
- **탭이 실행 중임을 알리는 입구 하나로 plugin surface 와 터미널을 함께 받는다.** IPC `surface.set_busy {surface_id, busy}`(plugin 권한 `surface.write`)·CLI `tasty surface set-busy [--surface <id>] --busy true|false`(생략하면 그 터미널의 `TASTY_SURFACE_ID`)로 busy 를 켜고 끄면 탭 점·사이드바 워크스페이스 점과 개수·`surface.list` 의 `busy` 가 그 값을 쓴다. plugin surface 는 소유 plugin 만 바꾸고, 터미널은 셸·plugin 누구나 알리며 전경 프로세스 판정과 합친다. 터미널에 알린 값은 그때 앞에 있던 프로그램이 전경에서 빠지면 지워지므로, 알린 프로그램이 끄지 못하고 끝나도 점이 남지 않는다. 번들 Claude·Codex plugin 훅이 이 입구로 턴 동안 터미널을 busy 로 둬, API 응답을 기다리며 출력이 없는 동안에도 점이 꺼지지 않는다. 값은 1초 폴링이 지우지 않고, surface 가 닫히면 지워진다.
- **떠 있는 plugin 을 내리기 전에 바쁜지 묻는다.** `plugin.disable`·`plugin.remove`·`plugin.upgrade_builtins`(`restart_running`)는 대상 plugin 의 관례 메서드 `<prefix>.lifecycle_busy` 에 먼저 묻고, `{"busy": true}` 답이면 `-32023`(`data.busy`)으로 거절하고 아무것도 바꾸지 않는다. 모르는 메서드·오류·1.5초 안에 답 없음은 바쁘지 않음이다. `ignore_busy: true`(CLI `--ignore-busy`)면 묻지 않는다.
- **마크다운 공동 편집기 plugin `com.tasty.mdedit`(surface kind `mdedit`)을 넣었다.** 사용자와 에이전트가 같은 로컬 `.md` 를 함께 고친다 — 기준점 + 3-way 병합 + 스냅샷, 사이드카 섹션 가드·비밀값 검사, 미리보기에서 블록 단위로 고치기. 에이전트는 CLI `tasty mdedit read|section|task|agent-note|snapshot|status`(IPC `mdedit.*`)로 파일 경로를 대상으로 쓴다. `bundle = false` 라 dev 번들 sync 로만 붙는다. — [mdedit](https://github.com/reujea/tasty-plugin)

### Changed

- **agent-session · mdedit 플러그인을 별도 레포로 옮겼다.** 두 플러그인은 이제 이 레포에 없고 [reujea/tasty-plugin](https://github.com/reujea/tasty-plugin)에서 `dev.reujea.agent-session` · `dev.reujea.mdedit` id 로 따로 설치한다. 번들 목록(`BUILTINS`)과 공식 id 목록에서 `com.tasty.agent-session` · `com.tasty.mdedit` 을 뺐다. host 의 `agent_session` surface kind 처리(새 에이전트 세션 메뉴 등)는 그대로이며 외부 플러그인이 그 kind 를 등록한다.
- **에이전트 세션 시작 화면을 다시 짰다.** 연결 탭은 작업 폴더가 프로필 위로 올라가고, 프로필 선택이 표(고르기 · 프로필 · 에이전트 타입 · 모델, 한 쪽 5행 · 검색 · 쪽 넘김)가 됐다. 에이전트 옵션은 **모델/권한 모드** 한 줄(`모델 | 권한 모드`)과 이어받을 세션 ID 둘이고, 세션 이름 칸은 뺐다(CLI · 프리셋의 이름은 그대로 받는다). 세션 목록 머리글은 상태 · 에이전트 · 세션 ID · 세션명 · 폴더 · 탭이다 — 에이전트는 `프로필(에이전트 타입/모델)`, 세션 ID 는 에이전트 쪽 세션 id 이고, 변경 칸은 상태 툴팁으로 옮겼다. 상태는 진행 · 종료 · 오류 셋으로 보인다. 프로필 관리 탭 폼에 **Exclude default settings** 체크 칸(프로필 `no_op`)을 더했고, 그 프로필은 `[no-op] 이름` 대신 이름 뒤 `Exclude` 라벨로 보인다. — [agent-session](https://github.com/reujea/tasty-plugin)
- **에이전트 세션이 처음 받는 맥락 안내가 surface id 를 쓰기 전에 `tasty agent-session link-list` 에서 세션 id 로 다시 확인하라고 한다.** 안내는 새로 띄울 때만 가는데, tasty 를 다시 띄우거나 세션을 다른 탭에서 열면 surface id 가 바뀌어 안내의 값이 다른 탭을 가리킬 수 있다.
- **에이전트 세션 연결 탭 프로필 항목에서 모델을 안 정한 프로필은 모델 자리에 "기본 모델" 을 보인다**(전에는 "기본").
- **에이전트 세션 시작 화면의 표를 쪽으로 나누고 연결 탭을 다시 적었다.** 세션 · 프로필 · 역할 표마다 한 쪽 행 수(5부터 50까지 네 단계, 기본 10)와 쪽 넘김이 생겼고, 고른 행 수는 표마다 남아 화면을 다시 그려도 유지된다. **에이전트 관리** 탭은 **프로필 관리** 로 이름이 바뀌고 표 머리가 이름 · 에이전트 종류 · 실행 명령 · 기본 작업 폴더 · 기본 모델 · 환경변수 여섯으로 갈라졌다. 역할 관리 표의 지침 칸은 **설명**(그 역할 `CLAUDE.md` 의 첫 줄)이 됐다. 연결 탭에서는 에이전트 칸이 **프로필** 이 되고 항목 글이 `이름(종류/기본 모델)`(모델을 안 정했으면 "기본") 로, 작업 폴더 · 모델 칸에 기본값 설명이 붙었으며, 역할 표는 한 쪽 8행으로 고정돼 모자란 줄을 빈 행으로 채운다. 작업 폴더에 값을 넣으면 아래 세션 목록이 그 폴더로 걸러진다. — [agent-session](https://github.com/reujea/tasty-plugin)
- **에이전트 세션 설정 페이지를 다시 짜고 사용 한도 현행화 · API 트래픽 조절을 없앴다.** 묶음은 대화 기록 보관 → 컨텍스트 비용 자동 관리 → 메모리 절약 → 기타 순서다. 컨텍스트 묶음의 두 현행화는 이름을 **작업 중 현행화 (권장: 켬)** · **세션 캐시 현행화 (권장: 켬)**(예전 유휴 현행화)로, 기준 칸은 **유효 임계값** 으로 바꿨고 저장 키 · 토큰 단위는 그대로다. 유휴 세션 프로세스 회수와 메모리 절약(가려진 탭의 화면 내리기)은 메모리 절약 묶음의 **세션 최적화 (권장: 켬)** 스위치 하나로 합쳤다 — 저장 키는 `release_hidden_webview`, 기본 켬이고 예전 `idle_reclaim` 값은 읽지 않는다. 그래서 예전에 메모리 절약을 켰다 끈(`release_hidden_webview = false`) 설정은 유휴 회수도 꺼지고, 유휴 회수만 끈 설정은 회수와 화면 내리기가 다시 켜진다. 프롬프트 캐시 재작성 알림은 기타 묶음으로 옮겼다. 설명은 장전 → 실행 순서 · 1회 수행 · 권장 설정을 한 줄에 한 문장으로 적고, 설정 창은 플러그인 설명의 `- ` 줄을 목록(•)으로, `  - ` 줄을 하위 목록(–)으로 내어쓰기해 그린다(목록 줄이 없는 설명은 그대로). 사용 한도 현행화(`limit_sync_on` · `limit_sync_percent`)와 API 트래픽 조절(`traffic_on` · `traffic_up_kbps` · `traffic_down_kbps` · CLI `tasty agent-session traffic` · IPC `agent_session.traffic` · 권한 `network`)은 없앴다. — [에이전트 세션](https://github.com/reujea/tasty-plugin)
- **에이전트 세션 설정의 설명을 스위치 아래로 옮기고, 컨텍스트 비용 자동 관리에 전체 스위치를 두었다.** 기능마다 따로 있던 "언제 · 왜" 글 칸을 그 스위치 아래 설명으로 바꿨다. 컨텍스트 비용 자동 관리 머리 스위치(`context_on`, 기본 켬)는 세 현행화를 한꺼번에 끈다. 묶음 설명을 줄을 나눠 다시 썼고, 현행화 지시문 · compact 초점 지시문을 설정 창에서 고칠 수 있다. — [agent-session](https://github.com/reujea/tasty-plugin)
- **에이전트 세션 시작 화면에서 역할을 표로 고른다.** 연결 탭의 시작 폼 옆에 역할 표(고르기 · 이름 · 경로)를 두고, 이름 · 경로 검색과 쪽 넘김(한 쪽 8행)을 더했다. 폼 안의 역할 체크 칸 줄은 없앴다. — [agent-session](https://github.com/reujea/tasty-plugin)
- **에이전트 세션 설정 페이지를 네 묶음으로 다시 짰다.** 대화 기록 보관 → 컨텍스트 비용 자동 관리(작업 중 · 유휴 · 5시간·7일 사용 한도 현행화와 현행화 문구) → 세션 관리(유휴 세션 프로세스 회수 · 프롬프트 캐시 재작성 알림 · 메모리 절약) → API 트래픽 조절 순서다. 현행화 · 회수 · 캐시 알림 스위치는 묶음 머리가 아니라 묶음 안의 스위치가 되어, 꺼도 그 기준 칸이 보인다. 저장 키는 그대로라 저장한 값이 이어진다. 기능마다 언제 · 왜 도는지 적은 권장안 글이 붙었다.
- **agent 세션의 유휴 회수가 사람의 조작으로 다시 잰다.** 유휴 현행화는 API 를 부른 턴의 끝에서 재는 캐시 시계로 열고, 회수는 사람이 연 턴 · 탭 조작 · 세션을 겨눈 CLI·IPC 명령(`tell` · `clear` · `sync-compact` · `gate` · `add-dir` · `remove-dir` · `abort`)에서 다시 재는 휴식 시계로 정한다. agent 프로필에 `cache_ttl`(`5m` · `1h`) 칸이 생겨, 탭이 캐시 종류를 아직 모를 때(비우기 직후 · plugin 재기동 직후) 유휴 기한을 그 값으로 잡는다. 탭이 관측한 캐시 종류가 먼저다.
- **에이전트 세션 설정 페이지에 모델에게 보내는 문구를 보인다.** 체크리스트 게이트 묶음에 점검 지시문과 완료 표지를, 새 "현행화 문구" 묶음에 현행화 지시문과 compact 초점 지시문을 읽기 전용 글로 보인다. 설정 창에서는 고칠 수 없고, 값을 따로 넣지 않았으면 지금 쓰는 기본 문구(활성 언어)가 보인다. 현행화 문구는 작업 중 · 유휴 현행화가 함께 쓰므로 어느 스위치에도 묶이지 않는다.
- **에이전트 세션 설정 페이지의 묶음을 기능 흐름 순서로 다시 짰다.** 대화 기록 보관 → 체크리스트 게이트 → 작업 중 현행화 → 유휴 현행화 → 유휴 세션 프로세스 회수 → 프롬프트 캐시 재작성 알림 순서다. "일반" 묶음을 없애고, 유휴 회수와 캐시 재작성 알림은 각자의 스위치 머리가 됐다 — 유휴 회수는 유휴 현행화를 꺼도 숨지 않는다. 저장 키는 그대로라 이미 바꾼 값은 유지된다.
- **에이전트 세션 설정 페이지를 기능별 묶음으로 나눴다.** 대화 기록 보관 · 프롬프트 캐시 재작성 알림 · 체크리스트 게이트 · 작업 중 현행화 · 유휴 현행화 · 유휴 세션 프로세스 회수 순서다. 작업 중 · 유휴 현행화 머리에 새 스위치 `sync_threshold_on` · `idle_sync_on`(기본 켬)이 생겨, 끄면 기준 칸이 숨고 그 현행화가 꺼진다. 기준 토큰 칸의 라벨에서 "0 = 끔" 을 뺐다 — 0 도 계속 끔으로 읽어 전에 0 으로 꺼 둔 설정은 그대로 꺼져 있다. 캐시 알림 · 유휴 회수는 같은 저장 키(`cache_watch` · `idle_reclaim`)를 머리 스위치로 쓴다.
- **에이전트 세션 시작 화면을 연결 · 에이전트 관리 · 역할 관리 세 탭으로 나눴다.** 세션 · 에이전트 · 역할 목록이 머리글 있는 같은 표를 쓰며, 칸은 한 줄이고 경로는 `~` 로 줄여 가운데를 말줄임한다(전체 값은 툴팁). 쪽 나눔 대신 표 안에서 스크롤하고, 조작 단추는 행에 마우스를 올리거나 키보드 포커스가 있을 때 보인다. 세션 상태는 데몬 값을 번역해 색 점과 함께 보인다(`stopped` → 중지됨). 에이전트 폼은 새로 만들기와 편집이 나뉘어, 있는 이름으로 만들기를 누르면 덮어쓰지 않고 거절한다. 편집은 표의 편집 단추로 들어가 이름을 잠그고 Esc 로 취소한다. 작업 폴더 · 역할 폴더 옆의 선택… 단추가 폴더 피커를 연다. 연결 탭은 역할이 없어도 역할 칸을 보이고 역할 관리 탭으로 가는 단추를 둔다. 라벨은 시스템 글꼴, id · 경로 · 명령만 고정폭이며, 한국어 · 일본어 문구는 존댓말이다. — [에이전트 세션](https://github.com/reujea/tasty-plugin)

### Removed

- (BREAK) **에이전트 대화 탭의 체크리스트 게이트를 제거했다.** 입력칸의 Loop(Alt+Enter) 보내기, `tasty agent-session gate`(IPC `agent_session.gate`), 설정 agent_session 페이지의 체크리스트 게이트 묶음(`gate_max_rounds` · `gate_prompt` · `gate_sentinel`)이 없어졌다. 대화 탭 복제와 탭 스냅샷은 게이트 상태를 옮기지 않는다. 터미널 claude 의 Stop 게이트(`continue-checklist`)는 그대로다.

### Fixed

- **webview 위에서 ⌘↑ 를 호스트가 먹지 않는다.** 탐색기 「위로 가기」 기본값 `alt+up`(macOS 에서 ⌘↑)이 형제 액션들과 달리 webview 예외 목록에 빠져 있어, 호스트가 모든 페이지에서 이 키를 가져간 뒤 탐색기가 아니면 그냥 버렸다. 그래서 에이전트 세션 입력칸의 ⌘↑(글 전체의 처음)가 먹지 않았다. 이제 페이지로 간다. 탐색기 안에서의 ⌘↑ 는 그대로다. — [agent-session](https://github.com/reujea/tasty-plugin)
- **에이전트 세션 시작 화면에서 폴더를 고르면 보던 탭이 연결 탭으로 튀던 것을 고쳤다.** 프로필 관리 · 역할 관리 탭의 **선택…** 으로 폴더를 고르면 화면이 다시 그려지면서 첫 탭이 열렸다 — 다시 그린 문서의 `sessionStorage` 가 비어 있어서다. 이제 고른 칸이 있던 탭이 그대로 열린다. — [agent-session](https://github.com/reujea/tasty-plugin)
- **에이전트 세션이 띄운 claude 가 사용자의 `CLAUDE_CODE_*` 설정을 그대로 받는다.** 바깥 Claude Code 세션에서 물려받은 값을 지울 때 `CLAUDE_CODE_` 로 시작하는 이름을 모두 지워, `CLAUDE_CODE_OAUTH_TOKEN` 같은 사용자 설정까지 빠졌다. 이제 claude plugin 의 `contributes.strip_inherited_env` 선언과 같은 목록만 지운다 — 세션 표지·비밀(`CLAUDECODE` · `CLAUDE_CODE_SESSION_ID` 등)과 `CLAUDE_PLUGIN_OPTION_*`, Claude Code 가 넣은 `AI_AGENT` 값. 전에는 빠졌던 `CLAUDE_EFFORT` · `CLAUDE_PLUGIN_ROOT` · `CLAUDE_PROJECT_DIR` 등도 이제 지운다. — [에이전트 세션](https://github.com/reujea/tasty-plugin)
- **에이전트 세션 대화 탭에 글을 칠 때 대화 로그가 조금씩 위로 밀리던 문제를 고쳤다.** 입력칸 높이를 맞추는 동안 로그의 스크롤이 깎이던 것을, 높이를 바꾼 뒤 바닥까지의 거리를 되돌려 막는다.
- **에이전트 세션 탭이 대화 id 가 기록 id 와 다른 세션(이어받기 · `/clear` 뒤)에서도 이어진 채로 남는다.** 대화 id 표지와 탭 잇기가 같은 surface meta 키(`agent-session-id`)를 써서, claude 가 init 을 내면 잇기가 대화 id 로 덮였다. 그 뒤 `tasty agent-session status` · `tell` · `output` 의 `--surface` 와 복원이 "그런 세션이 없다" 로 끝났다. 이제 대화 id 표지는 `agent-session-conversation-id` 에 남고, 이미 덮인 탭은 활동 폴링의 첫 목록에서 그 대화를 가진 기록 id 로 되돌린다(그런 기록이 없거나 둘 이상이면 그대로 두고 경고를 남긴다). — [에이전트 세션](https://github.com/reujea/tasty-plugin)
- **에이전트 세션의 현행화 실패 표시가 통신이 돌아오면 사라진다.** 현행화가 실패해 compact 를 보내지 않았다는 안내 줄과 상태줄의 "현행화 멈춤" 이 다음 현행화까지 남아 있었다. 이제 오류 없이 끝난 턴이 오면 둘 다 거둔다. — [에이전트 세션](https://github.com/reujea/tasty-plugin)
- **에이전트 세션 시작 화면의 폴더 선택 단추가 폴더를 고르는 피커를 바로 연다.** 연결 · 에이전트 관리 · 역할 관리 탭의 **선택…** 이 파일 피커를 포커스 없이 열어, 피커가 페이지에 가려 바로 보이지 않고 폴더 대신 파일을 골라야 했다. 이제 피커가 포커스를 받아 앞에 뜨고, 고른 하위 폴더나(없으면) 지금 보고 있는 폴더를 확정하며 파일은 고를 수 없다. 플러그인용 `file_picker.trigger` 에 `mode: "folder"` 가 생겼다(결과 `paths[0]` 이 그 폴더).
- **plugin 이 호스트 클립보드에 글을 쓴다.** `clipboard.write` 권한을 가진 plugin 의 `clipboard.set_text` 호출이 GUI · 헤드리스 모두 "no dispatch arm" 오류(-32017)로 실패했다 — 외부 IPC 의 같은 메서드는 App 층에서 답하는데 plugin 호출은 그 층을 거치지 않았다. 이제 GUI · 헤드리스가 함께 쓰는 IPC 라우터도 같은 처리로 답해 plugin 호출이 클립보드에 쓰고 `{"ok": true}` 를 받는다. 에이전트 세션 상태줄의 작업 폴더 · surface id 누르기 복사가 이 호출을 쓴다.

## [0.16.2] - 2026-12-16

### Added

- `tasty plugin list`와 `plugin.list`에 확인이 필요한 플러그인의 ID·버전·거절 사유를 담은 `needs_attention` 배열을 추가했다.

- 플러그인의 확인 필요 탭에서 승인 기록이 없는 폴더, 승인 뒤 바뀐 파일, 손상된 기록을 구분해 표시한다. 현재 파일을 승인하거나 원본에서 다시 설치할 수 있다.

- 설정 파일이 없는 GUI 첫 실행에 일곱 단계의 설정 마법사를 표시한다. 도구 메뉴와 설정의 일반 탭에서도 열 수 있다. 셸 경로 확인, 명령줄 등록, 동봉 플러그인 선택 설치를 지원한다.

### Changed

- 종료 확인창에서 30초 동안 선택하지 않으면 정상 종료한다. Esc로 취소하면 제한 시간도 취소된다.
- HTML 안내는 페이지 위에 한 장씩 뜬다. 크기, 원격 콘텐츠, 스크립트 안내가 함께 생기면 이 순서로 표시하고 페이지 위치를 유지한다.
- 프리셋에서 플러그인 종류는 같은 중립색으로 표시한다. 등록이 사라진 종류에는 저장된 이름과 등록 상태를 표시한다.
- 알림 목록에 발신 위치와 플러그인 이름을 표시한다. 이동할 수 없는 호스트와 플러그인 자체 알림에서는 이동 버튼을 숨기고, 긴 플러그인 ID는 펼쳐서 전체를 볼 수 있다.
- 배포용 헤드리스 CLI가 플러그인 설치·묶음 업데이트·제거를 직접 승인받고 파일을 저장한다. 로컬 IPC `plugin.rescan`으로 서버의 설치 목록을 갱신한다.

- (BREAK) 배포 빌드에서 플러그인 설치·업데이트·제거에 OS 승인을 요청한다. 부팅할 때 번들을 자동 복사하지 않는다. 기존 설치 폴더는 그대로 두며, 승인 기록이 없으면 실행 전에 **확인 필요**에서 현재 폴더를 승인해야 한다.

- 서명이나 배포 파일 증명이 맞지 않는 플러그인은 추가하거나 다시 등록할 수 없다. 이전에 미인증 설치를 선택했거나 `--allow-unverified`를 지정해도 거절한다. 서명과 증명이 없는 플러그인은 경고를 확인한 뒤 설치할 수 있다.

- (BREAK) `image.open`·`image.list`를 `surface.file.open`·`surface.file.list`로 변경했다. CLI는 `tasty surface open-file --kind image --surface <id> <path>`와 `tasty surface list-files --kind image`를 사용한다.

- (BREAK) 원격 Git 조회와 문서 원문 요청을 `mirror.git.query`와 `mirror.content.request`로 변경했다. 회신은 `mirror.git.query_result`와 `mirror.content.result`, 원문 변경 알림은 `mirror.content.changed`로 전달한다. 플러그인의 IPC 접두어로 `mirror`를 사용할 수 없다.

- (BREAK) 스크립트 상태 조회와 허용 명령을 `tasty surface script-gate`와 `tasty surface script-gate-allow`로 변경했다. IPC는 `surface.script_gate`, `surface.script_gate_allow`를 쓴다. 기존 인자와 응답 형식은 유지한다.

- 프리셋 편집기는 등록된 플러그인의 필드만 표시한다. 플러그인이 꺼져도 저장한 화면 종류와 매개변수는 유지한다.

- 디버그 배너 목록에서 호스트와 플러그인 배너가 모두 인스턴스 ID를 표시한다. `tasty debug banner close-instance`로 대기 중인 항목도 개별적으로 닫을 수 있다.

- Windows GUI 실행 파일 옆에 설치 형식을 나타내는 파일을 동봉한다. ZIP은 `tasty-zip.layout`, MSI는 `tasty-msi.layout`이다.

- 원격에서 문서를 열 때 대상 파일이 없으면 기존 화면을 유지한다. 원문을 제공하거나 `file`을 필수 파일 경로로 선언한 플러그인에 적용한다.

- (BREAK) 사용자 입력이나 명령에 응답하는 플러그인만 배너를 열 수 있다. SDK는 해당 콜백에서 `origin_request_id`를 자동으로 보낸다. IPC로 연 셸과 자동으로 복원한 원격 연결에는 안내 배너가 뜨지 않는다.

- (BREAK) 플러그인 배너를 프로세스 시작 시 `banner.declare`로 등록한다. 기존 매니페스트 선언은 무시한다. 열 때 [대상 종류와 ID](docs/dev-guide/egui-mesh-channel.md#개방-정책--scope-소유권-d1)를 보낸다. 디버그 명령은 `debug banner open`과 `debug banner close-instance`로 옮겼다. 작업 공간과 탭 범위에는 순번 대신 ID를 쓴다.

### Removed

- (BREAK) 호스트의 `open_markdown`과 `convert_to_markdown` 단축키를 제거했다. 기존 사용자 지정 키는 자동으로 옮기지 않는다. 화면 전환 메뉴에서 Markdown을 선택하거나 플러그인이 제공하는 명령에 [단축키](docs/features/keybindings/index.md)를 지정한다.

### Fixed

- 명령 팔레트에서 실행할 수 없는 항목을 흐리게 표시하고 방향키로 건너뛴다. 도구 메뉴에서도 Tab과 방향키로 이동할 수 있다.
- 터미널에서 폭 때문에 두 줄로 접힌 파일 경로를 Ctrl+클릭으로 열 수 있다.
- 원격 연결이 끊긴 뒤 이전 연결이 같은 항목을 잠시 점유하고 있으면 재시도한다. 다른 사용자가 점유한 연결은 그대로 둔다.
- macOS 터미널에서 Command를 누른 채 입력한 글자가 셸에 섞이지 않는다. WebView에서 Tasty 편집 단축키를 비워도 표준 편집 키를 쓸 수 있다.
- 터미널에서 Shift·Alt·Ctrl과 함께 누른 F1~F12를 수식키까지 구분해 보낸다. 앱 단축키가 먼저 처리한 키는 터미널에 보내지 않는다.
- 첫 터미널의 행 수에 제목 표시줄과 상태 표시줄 높이를 반영해 시작 직후 화면이 줄어드는 현상을 고쳤다.
- 숨은 웹뷰의 배율과 색 구성은 탭을 다시 열 때 마지막 값만 반영한다.
- 원격 프로필 양식의 입력칸과 종류 선택 버튼이 오른쪽에서 잘리던 문제를 고쳤다. 원격 파일 선택기에서 세션이 끊기면 재시도 버튼을 비활성화한다.
- 원격으로 연결한 작업 그래프에서 지정한 작업 공간의 그래프를 표시한다.
- 선택 목록의 표시 이름이나 순서가 바뀌어도 같은 항목을 유지한다. 메뉴에서 키를 누른 채 이동할 때 가려진 항목이 바로 실행되지 않는다.
- 플러그인 화면에 키 뗌을 전달하고, 열린 팝업에 바뀐 테마를 바로 표시한다. 테마 파일에서 일부만 지정한 화면 색은 나머지 색을 플러그인 기본값으로 채운다.
- 플러그인의 `clipboard.set_text` 요청이 지원하지 않는 메서드로 거절되던 문제를 고쳤다.

- 검색 막대 양 끝에서 Tab과 Shift+Tab으로 이동해도 포커스가 막대 안에 남는다. 세로 사이드바 버튼과 알림 요약은 Tab 순서에서 빠진다.
- 창 팝업을 위로 끌면 제목 표시줄 아래에서 멈춘다. 창 배너는 상단바 아래 작업 영역에 나타나고 수식키 도움말은 기본으로 왼쪽 아래 모서리에 붙는다.
- 마우스 캡처 배너의 더보기 버튼이 닫기 버튼이 숨을 때도 제자리에 남고, 누를 때마다 메뉴를 열거나 닫는다. 사이드바 연결 거절 표지 위에 포인터를 두면 사유가 뜬다.
- 입력칸의 마우스 오버 테두리, 튜토리얼 말풍선, 단축키 가져오기 변경값 색, 검색 구분선과 탭 줄 오른쪽 여백을 테마에 맞췄다.

- 작업 공간이 없는 창에서도 복원·시스템 알림과 사용량 경고가 알림 목록에 남는다.

- 키 입력을 받는 웹페이지 위에 뜨는 알림을 모서리까지 불투명하게 그린다. [토스트](docs/design/systems/toast.md)

- 로컬 플러그인을 설치할 때 복사 전후에 모든 파일의 경로·크기·내용을 대조한다. [설치 복사 확인](docs/concepts/plugins.md#로컬-설치-복사-확인)

- 플러그인이 여러 화면에 같은 배너를 열 때 각 화면의 배너를 독립적으로 갱신하고 닫는다. [배너](docs/design/systems/banner.md)

- 설정의 숫자 칸을 편집하다가 다른 창으로 전환해도 확정 전 입력이 사라지지 않는다. [설정 창 입력](docs/dev-guide/debug-ipc.md)

- 알림 목록에 플러그인과 호스트 출처를 구분하고 이동할 대상이 없으면 Jump를 숨긴다. `notification.list`는 출처가 없는 ID를 null로 반환한다. [알림](docs/features/notifications/index.md)

- 터미널을 좁혔다가 높이를 줄여도 긴 줄의 뒷부분이 기록에 남는다. 지운 줄은 다시 넓혀도 되살아나지 않는다. [터미널](docs/surfaces/terminal/index.md)

- 화면 배율이 바뀔 때 이전 글꼴 크기로 터미널을 한 번 더 조정하던 문제를 고쳤다. [프레임 흐름](docs/dev-guide/gpu-rendering.md#프레임-흐름)

- 플러그인 입력칸에서 잘라내기 성공 시 복사 대신 잘라내기 알림이 뜬다. [클립보드](docs/features/clipboard/index.md)

- **Linux X11에서 원격 입력칸을 떠나도 입력기 후보창이 남던 문제를 고쳤다.** 조합 중 다른 탭으로 이동하면 이전 입력의 후보창이 닫힌다. [원격 플러그인 편집](docs/features/remote-attach/index.md#원격-플러그인-편집)

- **원격 플러그인 입력칸에 긴 글을 붙여넣을 때 연결이 끊기는 문제를 고쳤다.** 양쪽이 지원하면 큰 입력을 나눠 보내고 한 번에 적용한다. [원격 플러그인 편집](docs/features/remote-attach/index.md#원격-플러그인-편집)

- **macOS와 Windows의 웹페이지에서 실행할 수 없는 편집 키를 돌려준다.** 선택이 없는 복사와 읽기 전용 입력란의 붙여넣기 등이 해당한다. [편집 액션](docs/design/systems/webview.md#편집-액션)

- **웹페이지의 복사 버튼도 공통 알림을 표시한다.** 페이지가 직접 쓴 형식은 그대로 유지한다. [클립보드](docs/features/clipboard/index.md)

- **포트 파일 경로를 서버와 CLI에서 같은 규칙으로 해석한다.** Windows의 `/c/` 형식도 숫자 파일과 연결 레코드가 같은 위치를 가리킨다. [경로 해석](docs/concepts/path-resolution.md)

- **Windows 탐색기에서 드라이브 상대 주소를 현재 폴더 기준으로 연다.** 다른 드라이브는 시작할 때 기록한 폴더를 쓴다. [주소 입력](docs/surfaces/explorer/index.md)

## [0.16.1] - 2026-12-15

### Fixed

- **Codex 새 대화가 "다른 Codex 세션에서 실행 중"이라며 거절되던 문제를 고쳤다.** 예전 버전이 남긴 세션 기록이 있으면 모든 새 대화가 막혔다. 번들하는 공식 플러그인을 v0.1.8로 올렸다.

## [0.16.0] - 2026-12-14

### Added

- 원격 mesh 플러그인이 편집 결과를 지원하면 복사·잘라내기와 텍스트 붙여넣기에 접속한 창의 클립보드를 사용한다.

- 원격 플러그인 화면에서 한글을 입력할 때 IME 후보창 위치가 원격 편집기의 커서를 따라간다. 양쪽 Tasty가 이 기능을 지원해야 한다.

- Linux에서 네이티브 메뉴를 열 수 없을 때도 창 안에서 우클릭 메뉴를 쓸 수 있다.
- Windows에서 스크린샷을 저장하기 전에 영역을 선택할 수 있다. 캡처를 취소하면 클립보드를 그대로 두고 취소 알림을 표시한다.
- 플러그인이 화면을 만들거나 복원할 때 키 포커스 상태를 받을 수 있다.
- 터미널이 프로그램에서 지정한 다섯 가지 밑줄과 밑줄 색, 취소선, 윗줄을 표시한다.
- **agent task 도 등록된 머신에 맡긴다.** `"placement": "network"` 를 agent task 에도 적을 수 있다. 부모 surface 를 적지 않은 새 세션(`"session": {"kind": "new"}`)만 맡길 수 있고, 맡은 머신은 task 가 끝나면 그 세션을 닫는다. 세션은 머신을 넘어 이어 쓸 수 없으므로 필요한 글은 입력 값으로 넘긴다.

- **agent task 가 끝나면 자기가 연 세션을 닫는다.** 새 세션에 `"close_when_done": true` 를 적으면(`"session": {"kind": "new", "close_when_done": true}`) task 가 성공·실패·취소로 끝날 때 그 세션의 터미널을 닫는다. 닫히는 세션을 다른 task 가 이어 쓰거나(`from_task`) 값으로 읽으면(`read: session`) 제출 때 거절한다.

- **agent task 의 새 세션을 부모 터미널 없이 연다.** `"session": {"kind": "new"}` 에서 `parent_surface` 를 생략하면 새 세션의 부모가 surface 가 아니라 그 task 의 실행이 된다(`<provider>.spawn` 에 `parent_external: "run:<실행 id>"`, 실행 밖의 task 는 `task:<task id>`). provider 플러그인의 spawn 이 `parent_external` 을 받는 버전이어야 한다.

- **task 의 본 작업 앞에 스크립트를 실행한다.** run·agent task 에 `"preprocess": {"command": [...], "cwd"?: "...", "timeout_ms": N}` 을 적으면 본 작업을 시작하기 전에 그 명령을 실행한다. 명령은 이 회차의 입력을 표준 입력의 JSON 으로 받는다. 0 이 아닌 코드로 끝나거나 시간을 넘기면 본 작업은 시작하지 않고 task 가 `preprocess: …` 사유로 실패한다. 배치를 맡긴 task 의 전처리는 맡은 머신에서 돈다.

- **파일의 글을 workflow 입력으로 준다.** `tasty agent workflow-submit`·`workflow-run` 의 `--input-file NAME=PATH` 가 명령을 실행하는 순간 그 파일을 읽어 글 전체를 문자열 입력으로 보낸다. 실행은 경로가 아니라 글을 갖기 때문에, 그 입력을 읽는 task 가 다른 머신에서 돌아도 같은 글을 받는다. 파일은 UTF-8 이어야 한다.

- **이 머신 자신을 머신 목록에 올릴 수 있다.** `tasty tool machine add <이름> --this [--label <라벨>]...` 로 올려 두면 `"placement": "network"` task 의 후보에 이 머신도 들어간다. 올려 두지 않으면 지금처럼 다른 머신만 후보다. ([머신 목록](docs/features/machines/index.md))

- **task 의 실행을 등록된 머신에 맡긴다.** workflow 의 task 에 `"placement": "network"` 를 적으면 [머신 목록](docs/features/machines/index.md)에 등록된 머신 가운데 라벨(`labels`)이 맞고 `metadata.resources` 의 요청을 더 받고도 예산 한도 안인 머신을 골라, 남는 비율이 가장 큰 머신에 그 task 를 맡기고 출력만 돌려받는다. 받을 머신이 없으면 기다린다. 적지 않거나 `"local"` 이면 지금처럼 이 머신에서 실행한다. 맡길 수 있는 것은 `run` task 다. ([agent-runner](docs/dev-guide/agent-runner.md))

- **요청을 보낼 수 있는 머신을 이름으로 등록한다.** `tasty tool machine add <이름> --profile <tasty-attach 프로필> [--label <라벨>]...` 이 머신을 Tasty 데이터 폴더의 `machines.json` 에 등록하고, `list` 가 목록을, `remove` 가 삭제를, `status [<이름>]` 이 각 머신에 접속해 예산 한도와 지금 쓰는 양을 JSON 으로 출력한다. 접속은 프로필이 정한 길을 그대로 쓰며 받는 머신에 따로 켤 설정은 없다. ([머신 목록](docs/features/machines/index.md))

- **workflow 에 입력을 선언하고 실행할 때 값을 준다.** workflow 정의의 `inputs` 에 이름과 타입(기본값 포함)을 적고, task 는 binding `{"from_input": "<이름>"}` 으로 읽는다. 값은 `agent.workflow_submit` 의 `inputs` 로 주며 CLI 는 `tasty agent workflow-submit --input NAME=VALUE`(문자열)와 `--input-json NAME=JSON` 을 받는다. 값은 제출 때 타입으로 검증하고 실행 기록과 `workflow_get` 의 `run.inputs` 에 남는다.

- **workflow 정의를 이름과 버전으로 저장해 두고 실행한다.** `tasty agent workflow-def-save <파일>` 이 정의를 Tasty 데이터 폴더의 `workflows/<이름>/<버전>.json` 에 저장하고, `workflow-def-list` 가 목록을, `workflow-def-delete` 가 삭제를 맡는다. `tasty agent workflow-run <이름[@버전]> --workspace W --input …` 은 저장한 정의를 실행하며 버전을 생략하면 가장 최근에 저장한 것을 쓴다. 정의의 `version` 필드를 받는다.

- **workflow 정의에 task 를 이름으로 선언하고 job 에서 참조한다.** 최상위 `tasks` 에 task 의 입력 형식과 명령을 적고, job 그래프의 task 가 `"use": "<이름>"` 으로 참조하면서 `bindings`·`depends_on` 같은 연결만 적는다. 같은 선언을 다른 값에 이어 여러 번 쓸 수 있다. `tasty agent workflow-submit <파일> --task <이름> --input …`(`agent.workflow_submit` 의 `task`)은 선언한 task 하나만 골라 입력을 직접 채워 실행한다.

- **agent task 가 쓴 세션을 값으로 넘긴다.** binding 과 job `result` 의 원본에 `"read": "session"` 을 주면 그 agent task 가 쓴 세션이 `{provider, surface_id}` 값으로 온다. agent task 의 `session` 에 `{"kind": "from_input", "pointer": "<입력 안의 위치>"}` 를 쓰면 입력으로 받은 세션에 지시를 보낸다. 다른 job 의 세션은 결과 문서를 거쳐 `from_job` 으로 받는다. 값은 Tasty 가 그 task 에 연결한 세션 하나다.

### Changed

- CLI로 Explorer나 HTML을 열 때 상대 `--path`와 파일 경로 `--url`을 명령을 실행한 폴더에서 찾는다.

- **(BREAK)** 단축키의 `option` 수식키를 `extra`로 변경했다. 기존 `option+k` 같은 조합은 `extra+k`로 다시 지정한다. macOS에서는 단축키 설정에서 Alt를 Cmd와 Option 중 어느 키로 쓸지 선택할 수 있다. 링크 클릭은 별도로 Cmd를 선택할 수 있다.

- (BREAK) **원격 연결·조회·생성은 저장한 tasty-attach 프로필을 사용한다.** CLI는 `--profile`, IPC는 `profile`로 대상을 지정한다. 직접 포트로 연결하는 `attach.into_gui`는 debug 빌드에서만 사용할 수 있다. 프로필을 추가할 때 기존 이름을 덮어쓰지 않는다.

- **상대 경로의 기준을 실행 폴더로 통일했다.** 새 탐색기와 로컬 파일, 작업 실행과 후처리, 글꼴·스크립트·전송 폴더, macOS·Linux의 대체 셸, 플러그인 설치 폴더와 SDK가 같은 기준을 쓴다. CLI에서 전달한 로컬 파일은 명령을 실행한 폴더를 우선한다.

- **사용자 입력이 확인된 경우에만 파일 선택창을 연다.** 입력 출처가 확인되지 않은 플러그인 요청은 에이전트 요청으로 처리한다. 원격 연결에서 출처 없이 닫은 항목은 사용자 복원 기록에 남지 않는다.

- Windows 첫 실행 셸 설정에서 기본 위치에 설치된 Git Bash의 경로를 보여 준다. 입력란에는 저장한 경로가 그대로 남는다.
- HTML과 Markdown 페이지의 로딩·빈 화면·오류 안내에서 아이콘과 제목 위치를 맞추고 페이지 안쪽의 중복 테두리를 없앴다.
- `tasty surface html-script-allow`와 `html-remote-allow` 도움말에서 HTTP(S) 페이지에 `--url`만 쓰는 방법을 안내한다.
- **(BREAK) workflow 실행의 task id 앞에 실행 id 가 붙는다.** `agent.workflow_submit` 으로 접수한 실행의 task 는 정의가 적은 id 대신 `<실행 id>.<id>`(예: `w-1797230996847-000000.check`)로 저장된다. 정의 안에서는 지금처럼 짧은 id 로 서로 참조한다. 같은 정의를 다시 실행해도 `task id … already exists in this workspace` 로 거절되지 않는다. 제출 응답의 `task_ids`, `workflow_get`, `task_get`·`task_cancel` 등은 저장 id 를 쓴다. `task_graph_submit` 과 `task_create` 의 id 는 그대로다.

- 중국어 간체 탭 메뉴에서 오른쪽 이동을 다른 방향과 같은 형식인 “右移”로 표시한다.

- **(BREAK) 플러그인 설정 선언 검사**: 한 플러그인에서 여러 항목이 같은 `storage_key`를 사용하거나 숫자 항목의 기본값·최솟값·최댓값이 유한하지 않으면 매니페스트를 거절한다.

### Removed

- **(BREAK) workflow job 의 `resources` 제거**: 0.15.2에서 들어온 job 정의의 `resources`(`opened_by`·`closed_by`), 제출 응답과 `workflow_get` 의 job `resources`(예상 `expected`·`paths`), 결과 문서의 `resources` 가 없어졌다. job 종결 전에 세션 상태를 재던 동작도 없어져 job 은 task 가 모두 끝나면 바로 종결한다. 세션은 위 `read: session` 으로 받는다.

- **(BREAK) 여러 머신 workflow 배치 제거**: 0.15.2에서 들어온 원격 배치를 모두 없앴다. runner task `workflow.place`·`workflow.review`·`workflow.integrate`, `tasty agent workflow-submit --conductor`, 별도 도구 `tasty-workflow`(모든 하위 명령과 계획 파일 형식), 요청 채널 메서드 `workflow.node`, 노드 설정 `workflow-node.json`과 중앙 설정 `workflow-pool.json`, `task-get` 응답의 `placement`가 없어졌다. 이 기능은 git 커밋을 받아 작업본을 만들고 결과 커밋을 돌려주는 한 가지 쓰임새에 묶여 있었다. 머신 배치는 기술 스택과 무관한 방식으로 다시 설계한다.

### Fixed

- **Linux 웹 화면에서 붙여넣을 곳이 없으면 페이지가 원래 키를 받는다.** 잘라내기도 선택과 편집 가능한 대상이 모두 있어야 실행한다. 복사·잘라내기 이벤트와 클립보드 변경이 함께 확인되면 해당 화면에 알림을 표시한다.

- **macOS에서 원격 콘텐츠를 차단할 때도 허용된 최상위 웹 문서로 이동할 수 있다.** 새 문서의 이미지와 iframe에는 탐색 허용이 이어지지 않는다.

- **원격 경로 링크의 툴팁에 재연결 상태를 표시한다.** 툴팁을 터미널 안에 배치하고 파일 핸들러를 고르는 동안 숨긴다. 경로 앞부분을 줄일 때 마지막 파일명을 우선 보존한다.

- **이동할 대상이 없는 전환 단축키를 다음 입력 처리자에게 넘긴다.** 없는 탭 번호를 누르거나 탭 하나에서 다음 탭 키를 누르면 터미널이나 웹 화면에서 키를 받을 수 있다. 이름을 바꾸거나 닫을 대상이 없을 때와 변환 창을 열 수 없을 때도 키를 넘긴다.

- Linux에서 HTML 페이지가 로딩 중일 때 원격 콘텐츠나 스크립트를 허용해도 재로딩 안내가 일찍 사라지지 않는다.

- X11에서 IBus의 XIM 서버가 응답하지 않아도 HTML과 Markdown을 열 수 있도록 GTK 입력 모듈을 선택한다.

- X11에서 파일을 끌어오는 동안 포인터를 따라 대상 폴더를 표시한다.
- macOS에서 로컬 HTML로 돌아갈 때 차단된 원격 스타일이 이전 화면에 남는 문제를 고쳤다.
- X11에서 큰 스크린샷과 파일 목록도 클립보드로 전달한다.
- Windows에서 PowerShell 없이도 원격 프로필의 비밀 파일을 현재 사용자만 읽을 수 있게 저장한다.
- Windows 탐색기에서 파일이나 폴더 추가가 거부된 위치는 만들기 명령을 비활성화한다.
- macOS에서 한글 조합 중 Command 단축키가 누락되거나, 앱이 처리한 조합이 다음 입력에 이어지는 문제를 고쳤다.
- Windows와 Linux에서 창 가장자리의 사이드바 버튼이나 상하 바 조작부 위에 크기 조절 커서가 뜨던 문제를 고쳤다.
- 명령 팔레트와 단축키 설정에서 명령 이름 끝에 중국어 전각 콜론이 남던 문제를 고쳤다.

- 단일 터미널을 원격으로 보고 있을 때 서버가 터미널을 다시 시작해도 출력과 붙여넣기가 새 터미널로 이어진다.
- X11·XWayland에서 클립보드 응답을 기다리는 동안 다른 작업을 할 수 있다. 응답 시 포커스가 다른 터미널에 있으면 붙여넣지 않는다.
- 드래그를 끝내거나 더 스크롤할 수 없는 곳에서 휠을 굴릴 때 입력 에코만으로 터미널이 실행 중으로 표시되던 문제를 고쳤다.
- 설정 경고처럼 별도로 표시한 알림의 제목과 본문을 뒤따르는 일반 알림이 덮어쓰지 않는다.
- `--port-file`이 Tasty의 기기 키 파일을 가리키면 게시를 거절해 기존 파일을 보존한다.

## 과거 버전

- [0.15](docs/changelog/0.15.md)
- [0.14](docs/changelog/0.14.md)
- [0.13](docs/changelog/0.13.md)
- [0.12](docs/changelog/0.12.md)
- [0.11](docs/changelog/0.11.md)
- [0.10](docs/changelog/0.10.md)
- [0.9](docs/changelog/0.9.md)
