#!/usr/bin/env bash
# 훅이 merge 커밋을 모두 막는지 일회용 저장소의 실제 merge로 확인한다. fast-forward는 막지 않는다.
# 일회용 저장소에는 이 저장소의 pre-commit·pre-merge-commit을 설치한다.
# pre-commit의 다른 검사가 부르는 cargo와 검사 스크립트는 항상 성공하는 대역으로 바꾼다.
# 사용: merge-policy.sh <저장소 루트> <비어 있는 임시 폴더>
set -eu -o pipefail
root="$(cd "$1" && pwd -P)"
fixture="$(cd "$2" && pwd -P)"
local_vars="$(git rev-parse --local-env-vars)"
while IFS= read -r name; do
    [ -z "$name" ] || unset "$name"
done <<< "$local_vars"

failures=0
expect() {
    local want="$1" got="$2" what="$3"
    if [ "$want" = "$got" ]; then
        printf 'ok   %s (rc=%s)\n' "$what" "$got"
    else
        printf 'FAIL %s: rc=%s, 기대 %s\n' "$what" "$got" "$want" >&2
        failures=$((failures + 1))
    fi
}

# 일회용 저장소. 훅을 설치하고, pre-commit 의 다른 검사가 부르는 도구는 대역으로 둔다.
repo="$fixture/repo"
mkdir -p "$repo/.githooks" "$repo/scripts" "$fixture/bin"
git -C "$repo" init -q -b main
cp "$root/.githooks/pre-commit" "$root/.githooks/pre-merge-commit" "$repo/.githooks/"
chmod +x "$repo/.githooks/pre-commit" "$repo/.githooks/pre-merge-commit"
for stub in check-shell-assets.sh check-plugin-version-bump.sh; do
    printf '#!/usr/bin/env bash\nexit 0\n' > "$repo/scripts/$stub"
done
printf '#!/usr/bin/env bash\nexit 0\n' > "$fixture/bin/cargo"
chmod +x "$fixture/bin/cargo"
export PATH="$fixture/bin:$PATH"
git -C "$repo" config core.hooksPath .githooks
git -C "$repo" config user.name fixture
git -C "$repo" config user.email fixture@example.invalid
git -C "$repo" config commit.gpgsign false
git -C "$repo" config merge.ff false
cd "$repo"

commit() {
    printf '%s\n' "$1" > "$1"
    git add "$1"
    git commit -qm "$1" >/dev/null 2>&1
}
merge() {
    local rc=0
    git merge -q --no-edit "$@" >/dev/null 2>&1 || rc=$?
    if [ "$rc" -ne 0 ] && git rev-parse -q --verify MERGE_HEAD >/dev/null; then
        git merge --abort
    fi
    printf '%s' "$rc"
}
# 훅이 막은 merge 는 커밋을 만들지 않는다. merge 전후의 HEAD 가 같은지 본다.
refused() {
    local before="$1" rc
    shift
    rc=$(merge "$@")
    if [ "$rc" -ne 0 ] && [ "$(git rev-parse HEAD)" = "$before" ]; then
        printf 1
    else
        printf 0
    fi
}
merge_count() { git rev-list --merges --count --all; }

git add .githooks scripts
git commit -qm base >/dev/null 2>&1
git branch develop
git branch release

# merge 가 아닌 커밋은 실제 pre-commit 을 통과한다.
git switch -q develop
rc=0; commit d1 || rc=$?
expect 0 "$rc" "pre-commit: merge 가 아닌 커밋"

# 작업 브랜치: merge 커밋은 막고 fast-forward 는 통과한다.
git switch -q -c work/x
commit w1
git switch -q develop
expect 1 "$(refused "$(git rev-parse HEAD)" work/x)" "merge develop ← work/x"
expect 1 "$(refused "$(git rev-parse HEAD)" "$(git rev-parse work/x)")" "merge develop ← work/x 해시"
expect 0 "$(merge --ff-only work/x)" "fast-forward develop ← work/x"

# 장기 브랜치는 develop 의 커밋으로 fast-forward 한다.
git switch -q release
expect 0 "$(merge --ff-only develop~1)" "fast-forward release ← develop 과거 시점"
expect 0 "$(merge --ff-only develop)" "fast-forward release ← develop"
git switch -q main
expect 0 "$(merge --ff-only release)" "fast-forward main ← release"

# 장기 브랜치 사이의 merge 커밋은 방향과 무관하게 모두 막는다.
# 세 브랜치가 서로 갈라지도록 각각 커밋을 하나씩 둔다(실제 규칙에서는 생기지 않는 상태다).
git switch -q develop
commit d2
commit d2b
git switch -q release
commit r1
git switch -q main
commit h1
for pair in develop:main develop:release release:main release:develop main:release main:develop; do
    current="${pair%%:*}"
    source="${pair##*:}"
    git switch -q "$current"
    expect 1 "$(refused "$(git rev-parse HEAD)" "$source")" "merge $current ← $source"
done
git switch -q release
expect 1 "$(refused "$(git rev-parse HEAD)" develop~1)" "merge release ← develop 과거 시점"

# origin 의 원격 추적 브랜치, detached HEAD, 여러 커밋을 한 번에 합치는 merge 도 막는다.
git update-ref refs/remotes/origin/main "$(git rev-parse main)"
git update-ref refs/remotes/origin/develop "$(git rev-parse develop)"
git switch -q develop
expect 1 "$(refused "$(git rev-parse HEAD)" origin/main)" "merge develop ← origin/main"
git switch -q release
expect 1 "$(refused "$(git rev-parse HEAD)" origin/develop)" "merge release ← origin/develop"
git switch -q --detach release
expect 1 "$(refused "$(git rev-parse HEAD)" develop)" "merge detached ← develop"
git switch -q -c work/z develop
commit z1
git switch -q develop
commit d3
expect 1 "$(refused "$(git rev-parse HEAD)" main work/z)" "octopus develop ← main, work/z"

# 충돌한 merge 는 git commit 의 실제 pre-commit(M.1)이 막는다.
conflict_commit() {
    local rc=0
    git merge -q --no-edit "$1" >/dev/null 2>&1 || true
    git rev-parse -q --verify MERGE_HEAD >/dev/null || { printf 'no-conflict'; return 0; }
    printf 'resolved\n' > clash
    git add clash
    git commit -q --no-edit >/dev/null 2>&1 || rc=$?
    if git rev-parse -q --verify MERGE_HEAD >/dev/null; then
        git merge --abort
    fi
    printf '%s' "$rc"
}
git switch -q develop
printf 'develop\n' > clash
git add clash
git commit -qm clash-develop >/dev/null 2>&1
git switch -q main
printf 'main\n' > clash
git add clash
git commit -qm clash-main >/dev/null 2>&1
git switch -q -c work/y develop~1
printf 'work\n' > clash
git add clash
git commit -qm clash-work >/dev/null 2>&1
git switch -q develop
expect 1 "$(conflict_commit work/y)" "pre-commit: 충돌 해결 merge develop ← work/y"
expect 1 "$(conflict_commit main)" "pre-commit: 충돌 해결 merge develop ← main"

# 위 시도 가운데 merge 커밋을 남긴 것이 없다.
expect 0 "$(merge_count)" "저장소의 merge 커밋 수"

if [ "$failures" -ne 0 ]; then
    printf '%s 건 실패\n' "$failures" >&2
    exit 1
fi
echo "merge-policy: 모두 통과"
