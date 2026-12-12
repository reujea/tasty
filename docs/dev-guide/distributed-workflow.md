# 여러 머신에서 실행하는 workflow

## 본체 runner에서 실행

중앙 Tasty의 한 job 안에서 task별로 머신을 고른다. 제출한 CLI가 종료돼도 중앙 runner가 진행한다. 노드에는 일반 Tasty와 Git이 필요하다. 중앙에서 설정을 준비하고 계획을 생성할 때는 `cargo build --locked -p tasty-cli --bin tasty-workflow`로 빌드한 도구를 쓴다.

모든 인스턴스에서 `tasty list workspaces`로 작업할 workspace를 찾고 `tasty agent task-run --workspace 513 --action start`로 runner를 켠다. 513은 예시다. 재시작 뒤에도 해당 runner를 시작하면 저장된 실행을 이어 간다. 중앙과 각 노드에는 같은 기준 커밋에서 시작한 별도 Git 복제본을 둔다. 작업과 검사는 해당 계정 권한으로 실행되므로 신뢰하는 코드와 운영자 전용 설정 파일을 쓴다.

### 기기와 작업 등록

각 인스턴스와 같은 데이터 홈에서 `tasty-workflow device`로 기기 ID를 확인한다. 노드 데이터 홈의 `workflow-node.json`에 중앙 ID와 허용할 작업을 적는다. 작업 정의는 노드에만 둔다. `root`는 작업본과 접수 기록을 보관하는 전용 폴더다. 별도 포트 파일로 실행한 인스턴스는 `port_file`에 그 경로도 지정한다.

```json
{
  "controller":"CENTRAL_DEVICE_ID", "node":"linux", "enabled":true,
  "workspace":513, "labels":["linux","x64"],
  "repo":"/srv/runner/repo", "root":"/srv/runner/work",
  "recipes":{
    "fix":{"command":{"kind":"run","command":["./ci/fix"]}},
    "check":{"command":{"kind":"run","command":["./ci/check"]}}
  }
}
```

중앙 데이터 홈의 `workflow-pool.json`에는 기본 작업본 경로와 노드별 접속 정보, 선택적으로 병합 정책을 적는다. 저장한 Tasty 원격 profile을 쓰거나 ssh 별칭과 원격 연결 레코드 경로를 지정한다. 같은 머신의 다른 인스턴스에는 record만 지정한다. 기기 ID가 바뀌면 실행하지 않는다.

```json
{
  "repo":"/srv/central/repo",
  "nodes":{
    "linux":{"link":{"device":"WORKER_DEVICE_ID","profile":"builder"}}
  },
  "integration":{"target":"integration","check":["./ci/check"]}
}
```

`workflow.node`는 Tasty의 인증된 요청 채널로 능력 조회·배치·상태·결과·입력 응답·취소를 처리한다. 중앙은 배치 전에 요청 ID와 노드, 기기 ID를 저장한다. 배치가 정해지기 전에는 변경된 후보 목록을 반영한다. 배치한 노드가 사라지거나 같은 이름으로 다른 기기가 등록되면 원래 기기가 돌아올 때까지 해당 요청을 보류한다. 노드는 구성된 recipe에 작업본과 task ID를 붙여 로컬 workflow로 제출한다. 같은 키에 다른 본문을 보내면 거절한다. 수락 여부가 불명확하면 원래 노드만 조회한다.

### task 예시

아래 파일을 `tasty agent workflow-submit --workspace 513 --request-key example-1 workflow.json`으로 제출한다. 두 base 자리에는 같은 40자리 기준 SHA를 쓴다. 각 노드에는 지원하는 recipe만 등록한다.

```json
{
  "contract_version":2,
  "jobs":[{"id":"issue","graph":{"tasks":[
    {"id":"write","command":{"kind":"custom","ipc_method":"workflow.place",
      "params":{"base":"BASE_SHA","recipe":"fix","publish":"work/issue"}}},
    {"id":"build","depends_on":["write"],"command":{"kind":"custom","ipc_method":"workflow.place",
      "params":{"base":"BASE_SHA","recipe":"check","labels":["linux"],
        "source":"write","resources":{"cpu":"1","memory":"512Mi"}}}}
  ]}}]
}
```

- `publish`가 있는 작업은 변경을 커밋한다. 중앙이 pack을 검사하고 로컬 브랜치를 반영하면 후속 task가 열린다. 이후 생산 노드를 끊어도 소비 노드는 중앙에서 그 커밋을 받는다. 검증 작업은 HEAD와 작업본을 바꾸지 않는다. Git pack은 연결별로 분할하고 Base64 인코딩 후 128 MiB까지만 전송한다.
- `params.resources`는 실행 노드의 요구량이다. 기본 단일 task는 노드의 장부와 실행 기록을 함께 쓴다. 가용 후보가 계속 없지만 총량을 감당할 수 있는 노드가 있으면 그 노드의 대기열에 들어간다. 별도 lease나 semaphore가 있는 recipe는 해당 게이트를 거친 뒤 기존 runner가 예산을 판정한다.
- 같은 job의 직접 선행 task를 `source`로 지정한다. agent 세션을 이어 쓸 때는 `resume`을 true로 설정한다. 노드, provider, 원래 실행, surface와 세대가 일치해야 한다. 새 세션 recipe에는 해당 노드의 실제 부모 surface가 필요하다.
- `tasty agent workflow-get --workspace 513 --id RUN_ID --format json`의 nodes에서 placement를 읽는다. `task-get`에서도 노드와 요청 상태를 볼 수 있다. 종결 후에도 배치 노드, 실행 ID와 결과 SHA가 남는다. 실패하면 오류 사유를 표시하고 취소하면 중앙의 취소 상태를 표시한다. 중앙의 취소 표시는 원격 프로세스 종료 확인과 시점이 다를 수 있다. 입력 대기는 `tasty-workflow answer --node linux --request REQUEST --wait-id WAIT_ID --answer 'true'`로 답한다. 선택지가 있으면 `--choice`를 쓴다. provider 자체 입력은 해당 세션에서 처리한다.

### Conductor용 v2 workflow

중앙 workspace에 `tasty agent semaphore-create --workspace 513 --name tasty-develop-merge --permits 1`로 병합 세마포어를 한 번 만든다. 아래 정의의 claude·codex 값은 각 provider의 agent recipe 이름이다. 리뷰어는 최종 답변에 verdict(pass 또는 revise), reviewed_sha, findings 배열을 JSON으로 반환해야 한다. fixes는 순서대로 호출할 수정 recipe 이름이며 최대 둘이다. 수정 agent에게는 해당 SHA의 리뷰 지적을 전달한다. 이슈에 `"resume":true`를 지정하면 수정 턴은 구현 세션을 이어 쓴다.

```json
{"name":"batch","base":"BASE_SHA","target":"integration","issues":[
  {"id":"42","implement":"fix","claude":"review_a","codex":"review_b","fixes":["revise"]}
]}
```

```sh
tasty agent workflow-submit --conductor --workspace 513 --request-key batch-42 lane.json
```

제출 전 정의만 보려면 `tasty-workflow native lane.json`을 쓴다. workspace 안에서 실행마다 다른 name을 사용한다. 병합 job은 모든 이슈가 끝난 뒤 열린다. 한 이슈라도 실패했거나 최종 승인이 없으면 중지한다. 중앙이 승인된 이슈 브랜치로 후보를 만들고 운영자가 지정한 check를 별도 작업본에서 실행한다. 이 명령은 출력물을 작업본 밖에 남겨야 한다. 검사 뒤에도 모든 이슈 SHA와 대상 SHA가 일치할 때만 로컬 브랜치를 갱신한다.

기본은 로컬 반영까지다. lane에 `"publish":true`를 선언하고 중앙 integration 설정에 `remote` 이름을 지정한 경우에만 기존 원격 대상 브랜치에 게시한다. 게시 실패 시 로컬 반영은 유지된다. 원격 확인 전에는 완료 파일을 남기지 않는다. 완료 기록은 중앙의 `.git/tasty-workflows/merged-<key>.json`이다.

## 별도 CLI로 실행하는 기존 방식

아래 방식은 별도 프로세스가 실행을 관리한다. 본체 runner의 기기 등록 설정과 파일 형식이 다르다.

`tasty-workflow`는 중앙에서 job의 순서를 정하고 각 노드의 `tasty agent workflow-submit`으로 단일 task를 맡긴다. 노드의 기존 runner가 로컬 작업과 같은 CPU·메모리 장부를 사용한다. 중앙 명령을 다시 실행하면 마지막으로 저장한 상태에서 이어진다.

### 준비

- 중앙과 노드에 Git 2.38 이상, 같은 버전의 Tasty와 `cargo build --locked -p tasty-cli --bin tasty-workflow`로 만든 실행 파일을 둔다. 현재 배포판을 설치하는 것만으로 이 도구가 설치되지는 않는다.
- 각 노드에는 기준 커밋까지 복제한 전용 저장소와 실행 중인 Tasty가 필요하다. 해당 인스턴스에서 `tasty list workspaces`로 확인한 번호로 `tasty agent task-run --workspace 513 --action start`를 실행한다. 호스트 재시작 뒤에는 runner를 다시 시작한다.
- 중앙은 기본 작업본을 쓰며 병합 대상 브랜치를 어느 작업본에서도 체크아웃하지 않는다. Git 작성자 정보를 설정한다. 분산 작업에는 전용 복제본과 신뢰하는 코드만 쓴다. 빌드 스크립트와 agent는 해당 계정의 권한으로 실행된다.
- 중앙에서 직접 연결할 수 있는 SSH 별칭을 쓴다. SSH가 호스트와 계정을 인증하며 별도 포트를 열지 않는다. 경로에는 공백을 넣지 않는다. 중앙 머신도 노드로 쓸 때는 host에 `local`을 적는다. 계획과 설정 파일은 신뢰하는 운영자만 쓸 수 있게 보호한다.

### 노드 등록

아래 예시의 `home`은 해당 Tasty의 데이터 폴더(`TASTY_HOME`)다. `root`에는 노드별로 고유한 절대 경로를 쓴다. `enabled`를 끄면 새로운 배치를 받지 않고 수락한 실행은 계속 조회할 수 있다. 각 노드는 자신이 지원하는 recipe만 등록한다. 예시는 이슈 구현을 맡는 노드와 검증 노드의 설정을 한 파일에 모았다.

```json
{
  "node":"linux", "enabled":true, "workspace":513,
  "labels":["linux","x64"],
  "tasty":"/opt/bin/tasty", "home":"/srv/runner/.tasty",
  "repo":"/srv/runner/repo", "root":"/srv/runner/work",
  "recipes":{
    "fix-42":{"command":{"kind":"run","command":["./ci/implement-42"]}},
    "review":{"command":{"kind":"run","command":["./ci/check"]}}
  }
}
```

recipe는 v2 task 정의다. 노드가 id, 작업 폴더, metadata.resources를 채운다. 구현 스크립트는 변경을 커밋해야 한다. 검증 스크립트는 성공할 때 0을 반환하고 입력 SHA와 작업본을 그대로 유지한다. 추적되지 않는 빌드 출력은 작업본 밖에 두거나 Git 무시 규칙에 포함한다.

### Conductor 실행

`lane.json` 예시에서 target은 중앙의 로컬 브랜치다. issues에 여러 항목을 넣으면 각각 구현과 검증을 거친 뒤 한 병합 job에서 합친다. 같은 노드 풀에서는 실행마다 고유한 key를 쓴다.

```json
{
  "key":"project-lane-42-1", "repo":"/srv/central/repo", "target":"integration",
  "nodes":{"linux":{"host":"builder","binary":"/opt/bin/tasty-workflow","config":"/srv/runner/node.json"}},
  "issues":[{"id":"42","implement":"fix-42","review":"review","resources":{"cpu":"1","memory":"512Mi"}}]
}
```

```sh
tasty-workflow conductor lane.json > plan.json
tasty-workflow nodes plan.json
tasty-workflow run plan.json --wait
tasty-workflow status plan.json
```

`conductor`는 대상의 현재 SHA를 고정한 계획을 출력한다. 재시작에는 처음 만든 plan.json을 그대로 쓴다. `run`은 기본 한 번만 상태를 갱신한다. `--wait`를 붙이면 끝날 때까지 반복한다. 중앙 명령 중단은 노드 작업을 중단하지 않는다. `cancel plan.json`은 미시작 작업을 막고 실행 중인 task에 취소를 요청한다. 연결이 복구된 뒤 같은 계획으로 다시 실행하면 남은 취소를 전달한다.

중앙은 변경분을 Git pack으로 받아 객체와 조상 관계를 검사하고 `work/issue-42`에 반영한다. 다음 노드에는 중앙에서 같은 SHA를 전달한다. 병합은 Git의 merge-tree와 commit-tree로 병합 커밋을 만든 뒤 검증한 모든 이슈 브랜치와 대상의 기존 SHA를 한 번에 대조해 대상만 갱신한다. 충돌이나 SHA 변경이 있으면 작업이 실패한다. 자동 push는 없다.

### 계획 직접 작성

plan.json의 최상위에는 key, repo, nodes, base(40자리 SHA-1), jobs를 둔다. jobs는 의존하는 순서대로 적는다. 모든 needs가 성공해야 시작한다. 다음 예시에서 수정 작업은 처음에 연 agent의 노드와 provider, 실제 surface ID를 사용한다. 첫 recipe는 `agent` 명령과 `session.kind = new`, 해당 노드의 parent_surface를 지정한다. 후속 recipe는 같은 provider를 쓴다.

```json
[
  {"id":"first","labels":["linux"],"recipe":"implement","publish":"work/first"},
  {"id":"fix","needs":["first"],"source":"first","session_from":"first","recipe":"revise","publish":"work/revised"},
  {"id":"check","needs":["fix"],"source":"fix","recipe":"review"},
  {"id":"merge","needs":["check"],"merge":{"target":"integration","reviews":["check"]}}
]
```

### 복구와 운영

- `no_candidate`는 라벨·recipe·총예산을 만족하는 후보가 없다는 뜻이다. `busy`는 현재 여유량 부족, `unreachable`은 조회 실패다. 노드 예산과 등록 설정을 바꾸면 다음 조회 때 반영한다. 최종 예약은 로컬 runner가 하므로 배치 직후 자원이 줄면 그 노드에서 기다린다.
- `unknown`은 수락 여부가 불분명한 상태다. 중앙이 같은 노드만 조회하며 노드는 고정된 요청 키로 원래 실행을 찾는다. SSH 오류는 stderr에 표시한다. 저장소나 인스턴스가 다른 머신으로 같은 별칭을 돌리지 않는다.
- 중앙의 `.git/tasty-workflows`와 노드 root의 접수·결과 파일은 재시작에 필요하다. 실행 중에는 이 파일이나 Tasty의 실행 기록을 지우지 않는다. 입력 커밋 그대로인 깨끗한 일반 실행·입력 대기 작업본은 성공 또는 실패가 확정되면 정리한다. 커밋 생산자, 세션, 취소된 실행과 로컬 파일이 남은 작업본은 보존한다. 세션이 더 이상 필요 없고 실행이 끝났을 때 해당 작업본을 Git worktree 절차로 정리한다.
- 현재 전송은 SSH 표준 입출력을 쓰며 pack을 메모리에 올린다. 대규모 변경은 기준 복제본을 먼저 갱신한다. UI의 workflow 목록은 각 노드의 개별 실행을 표시한다. 중앙 상태와 병합 결과는 이 CLI에서 조회한다.
