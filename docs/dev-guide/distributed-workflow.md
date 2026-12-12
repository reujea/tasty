# 여러 머신에서 실행하는 workflow

`tasty-workflow`는 중앙에서 job의 순서를 정하고 각 노드의 `tasty agent workflow-submit`으로 단일 task를 맡긴다. 노드의 기존 runner가 로컬 작업과 같은 CPU·메모리 장부를 사용한다. 중앙 명령을 다시 실행하면 마지막으로 저장한 상태에서 이어진다.

## 준비

- 중앙과 노드에 Git 2.38 이상, 같은 버전의 Tasty와 `cargo build --locked -p tasty-cli --bin tasty-workflow`로 만든 실행 파일을 둔다. 현재 배포판을 설치하는 것만으로 이 도구가 설치되지는 않는다.
- 각 노드에는 기준 커밋까지 복제한 전용 저장소와 실행 중인 Tasty가 필요하다. 해당 인스턴스에서 `tasty list workspaces`로 확인한 번호로 `tasty agent task-run --workspace 513 --action start`를 실행한다. 호스트 재시작 뒤에는 runner를 다시 시작한다.
- 중앙은 기본 작업본을 쓰며 병합 대상 브랜치를 어느 작업본에서도 체크아웃하지 않는다. Git 작성자 정보를 설정한다. 분산 작업에는 전용 복제본과 신뢰하는 코드만 쓴다. 빌드 스크립트와 agent는 해당 계정의 권한으로 실행된다.
- 중앙에서 직접 연결할 수 있는 SSH 별칭을 쓴다. SSH가 호스트와 계정을 인증하며 별도 포트를 열지 않는다. 경로에는 공백을 넣지 않는다. 중앙 머신도 노드로 쓸 때는 host에 `local`을 적는다. 계획과 설정 파일은 신뢰하는 운영자만 쓸 수 있게 보호한다.

## 노드 등록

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

## Conductor 실행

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

## 계획 직접 작성

plan.json의 최상위에는 key, repo, nodes, base(40자리 SHA-1), jobs를 둔다. jobs는 의존하는 순서대로 적는다. 모든 needs가 성공해야 시작한다. 다음 예시에서 수정 작업은 처음에 연 agent의 노드와 provider, 실제 surface ID를 사용한다. 첫 recipe는 `agent` 명령과 `session.kind = new`, 해당 노드의 parent_surface를 지정한다. 후속 recipe는 같은 provider를 쓴다.

```json
[
  {"id":"first","labels":["linux"],"recipe":"implement","publish":"work/first"},
  {"id":"fix","needs":["first"],"source":"first","session_from":"first","recipe":"revise","publish":"work/revised"},
  {"id":"check","needs":["fix"],"source":"fix","recipe":"review"},
  {"id":"merge","needs":["check"],"merge":{"target":"integration","reviews":["check"]}}
]
```

## 복구와 운영

- `no_candidate`는 라벨·recipe·총예산을 만족하는 후보가 없다는 뜻이다. `busy`는 현재 여유량 부족, `unreachable`은 조회 실패다. 노드 예산과 등록 설정을 바꾸면 다음 조회 때 반영한다. 최종 예약은 로컬 runner가 하므로 배치 직후 자원이 줄면 그 노드에서 기다린다.
- `unknown`은 수락 여부가 불분명한 상태다. 중앙이 같은 노드만 조회하며 노드는 고정된 요청 키로 원래 실행을 찾는다. SSH 오류는 stderr에 표시한다. 저장소나 인스턴스가 다른 머신으로 같은 별칭을 돌리지 않는다.
- 중앙의 `.git/tasty-workflows`와 노드 root의 접수·결과 파일은 재시작에 필요하다. 실행 중에는 이 파일이나 Tasty의 실행 기록을 지우지 않는다. 작업본과 결과는 자동 제거하지 않는다. 세션이 더 이상 필요 없고 실행이 끝났을 때 해당 작업본을 Git worktree 절차로 정리한다.
- 현재 전송은 SSH 표준 입출력을 쓰며 pack을 메모리에 올린다. 대규모 변경은 기준 복제본을 먼저 갱신한다. UI의 workflow 목록은 각 노드의 개별 실행을 표시한다. 중앙 상태와 병합 결과는 이 CLI에서 조회한다.
