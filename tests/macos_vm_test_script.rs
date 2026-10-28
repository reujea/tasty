//! `scripts/macos-vm-test.sh` 의 거절 자리마다 **자기 문구**로 멈추는가.
//!
//! 이 스크립트의 거절은 전부 `die()` 하나로 rc 2 를 낸다. rc 만 보면 어느 자리였는지 못
//! 가른다(`refusals_are_told_apart_by_their_own_words`) — 그래서 각 시험은 그 자리의 문구를
//! 단정한다.
//!
//! 진짜 가상머신은 안 띄운다. `tart` · `sshpass` · `rsync` 를 스텁으로 갈아 끼우고, 스텁의
//! 답은 환경변수로 정한다. 디스크 여유를 묻는 게스트 명령(`tasty-free-kb` 표지)에는 `STUB_FREE_KB`
//! (기본: 넉넉한 값)로 답하고, `rsync` 는 받은 인자를 `STUB_RSYNC_LOG` 에 한 줄씩 적는다. PATH 를 스텁 디렉토리와 시스템 디렉토리로만 좁혀, 이 기계에 깔린
//! 진짜 `tart` 가 끼어들지 않게 한다.

#![cfg(unix)]

use std::fs;
use std::path::Path;
use std::process::Command;

fn script_src() -> String {
    format!("{}/scripts/macos-vm-test.sh", env!("CARGO_MANIFEST_DIR"))
}

fn write_exec(path: &Path, body: &str) {
    fs::write(path, body).expect("스텁 쓰기");
    let mut perm = fs::metadata(path).expect("스텁 권한 읽기").permissions();
    std::os::unix::fs::PermissionsExt::set_mode(&mut perm, 0o755);
    fs::set_permissions(path, perm).expect("스텁 실행권한");
}

/// 스텁 셋을 `dir/bin` 에 깐다. `with_tart=false` 면 `tart` 만 뺀다.
fn install_stubs(dir: &Path, with_tart: bool) -> std::path::PathBuf {
    let bin = dir.join("bin");
    fs::create_dir_all(&bin).expect("스텁 디렉토리");
    if with_tart {
        write_exec(
            &bin.join("tart"),
            "#!/bin/sh\n\
             case \"$1\" in\n\
             list) [ \"$STUB_VM\" = 1 ] || exit 0\n\
                   if [ \"$2\" = --quiet ]; then echo tasty-macos;\n\
                   else echo 'local  tasty-macos  50GB 47GB now running'; fi ;;\n\
             ip) [ \"$STUB_IP\" = 1 ] && echo 10.0.0.9 || exit 1 ;;\n\
             exec) case \"$*\" in\n\
                   *tasty-free-kb*) echo \"${STUB_FREE_KB:-999999999}\" ;;\n\
                   *sqlite3*) sql=$(cat); case \"$sql\" in\n\
                       *'count(*)'*) echo \"${STUB_TCC_COUNT:-}\" ;;\n\
                       *'select client'*) echo \"${STUB_AGENT:-}\" ;;\n\
                   esac ;;\n\
                   *osascript*) echo \"${STUB_OSA:-}\" ;;\n\
                   esac ;;\n\
             *) exit 0 ;;\n\
             esac\n",
        );
    }
    write_exec(
        &bin.join("sshpass"),
        "#!/bin/sh\n\
         [ \"$STUB_SSH\" = 1 ] || exit 255\n\
         case \"$*\" in\n\
         *tasty-free-kb*) echo \"${STUB_FREE_KB:-999999999}\"; exit 0 ;;\n\
         *x86_64-w64-mingw32-gcc*) exit \"${STUB_MINGW_RC:-0}\" ;;\n\
         esac\n\
         printf '%s\\n' \"${STUB_SSH_OUT:-}\"\n",
    );
    write_exec(
        &bin.join("rsync"),
        "#!/bin/sh\n[ -z \"$STUB_RSYNC_LOG\" ] || echo \"$*\" >> \"$STUB_RSYNC_LOG\"\nexit 0\n",
    );
    bin
}

/// 스크립트를 `root/scripts/` 에 두고 돌린다. `repo=true` 면 root 를 tasty 레포처럼 꾸민다.
fn run(
    dir: &Path,
    repo: bool,
    with_tart: bool,
    args: &[&str],
    env: &[(&str, &str)],
) -> (i32, String) {
    let root = dir.join("root");
    fs::create_dir_all(root.join("scripts")).expect("scripts");
    fs::copy(script_src(), root.join("scripts/macos-vm-test.sh")).expect("스크립트 복사");
    if repo {
        fs::write(root.join("Cargo.toml"), "[workspace]\n").expect("Cargo.toml");
        let ok = Command::new("git")
            .args(["init", "-q"])
            .current_dir(&root)
            .status()
            .expect("git init")
            .success();
        assert!(ok, "git init 실패");
    }
    let bin = install_stubs(dir, with_tart);
    let out = Command::new("bash")
        .arg(root.join("scripts/macos-vm-test.sh"))
        .args(args)
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
        .env("TASTY_VM_SSH_TRIES", "1")
        .envs(env.iter().copied())
        .output()
        .expect("스크립트 실행");
    (
        out.status.code().unwrap_or(-1),
        format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ),
    )
}

#[test]
fn without_tart_it_says_tart_is_missing() {
    let d = tempfile::tempdir().expect("임시 디렉토리");
    let (rc, text) = run(d.path(), true, false, &["test", "gates"], &[]);
    assert_eq!(rc, 2, "{text}");
    assert!(text.contains(" 이 없다 — 받는 법: "), "{text}");
    assert!(text.contains("tart 이 없다"), "풀린 값이 없다:\n{text}");
}

#[test]
fn an_unknown_scope_is_named_back() {
    let d = tempfile::tempdir().expect("임시 디렉토리");
    let (rc, text) = run(d.path(), true, true, &["test", "bogus"], &[]);
    assert_eq!(rc, 2, "{text}");
    assert!(
        text.contains("범위는 all·unit·gates·gui·windows·pkg 중 하나다: "),
        "{text}"
    );
    assert!(text.contains("하나다: bogus"), "풀린 값이 없다:\n{text}");
}

#[test]
fn a_missing_vm_points_at_prepare() {
    let d = tempfile::tempdir().expect("임시 디렉토리");
    let (rc, text) = run(
        d.path(),
        true,
        true,
        &["test", "gates"],
        &[("STUB_VM", "0")],
    );
    assert_eq!(rc, 2, "{text}");
    assert!(text.contains(" 가 없다 — 먼저 prepare"), "{text}");
    assert!(
        text.contains("tasty-macos 가 없다"),
        "풀린 값이 없다:\n{text}"
    );
}

#[test]
fn a_vm_without_an_address_says_so() {
    let d = tempfile::tempdir().expect("임시 디렉토리");
    let env = [("STUB_VM", "1"), ("STUB_IP", "0")];
    let (rc, text) = run(d.path(), true, true, &["test", "gates"], &env);
    assert_eq!(rc, 2, "{text}");
    assert!(text.contains(" 의 IP 를 120 초 안에 못 받았다"), "{text}");
}

#[test]
fn a_vm_that_never_opens_ssh_says_how_long_it_waited() {
    let d = tempfile::tempdir().expect("임시 디렉토리");
    let env = [("STUB_VM", "1"), ("STUB_IP", "1"), ("STUB_SSH", "0")];
    let (rc, text) = run(d.path(), true, true, &["test", "gates"], &env);
    assert_eq!(rc, 2, "{text}");
    assert!(text.contains(" 초 안에 안 열렸다"), "{text}");
    assert!(
        text.contains("(10.0.0.9) 에 ssh 가 2 초"),
        "풀린 값이 없다:\n{text}"
    );
}

/// 옮기기는 `--delete` 로 민다 — 원본이 레포가 아니면 옮기기 **전에** 멈춰야 한다.
#[test]
fn a_source_that_is_not_the_repo_is_refused_before_syncing() {
    let d = tempfile::tempdir().expect("임시 디렉토리");
    let env = [("STUB_VM", "1"), ("STUB_IP", "1"), ("STUB_SSH", "1")];
    let (rc, text) = run(d.path(), false, true, &["test", "gates"], &env);
    assert_eq!(rc, 2, "{text}");
    assert!(text.contains("옮길 원본이 tasty 레포가 아니다"), "{text}");
    assert!(
        !text.contains("작업 트리를 옮긴다"),
        "옮기기를 시작했다:\n{text}"
    );
}

/// 입력 권한이 없으면 GUI 시험이 조용히 Timeout 으로만 죽으므로, 돌리기 전에 멈춘다.
#[test]
fn a_session_without_input_access_stops_the_gui_scope() {
    let d = tempfile::tempdir().expect("임시 디렉토리");
    let env = [
        ("STUB_VM", "1"),
        ("STUB_IP", "1"),
        ("STUB_SSH", "1"),
        ("STUB_SSH_OUT", "false"),
    ];
    let (rc, text) = run(d.path(), true, true, &["test", "gui"], &env);
    assert_eq!(rc, 2, "{text}");
    assert!(
        text.contains("로 띄운 프로세스에 손쉬운 사용·이벤트 보내기 권한이 없다(got: "),
        "{text}"
    );
    assert!(text.contains("ssh 로 띄운"), "길 이름이 안 풀렸다:\n{text}");
    assert!(text.contains("(got: false)"), "풀린 값이 없다:\n{text}");
    assert!(
        text.contains("작업 트리를 옮긴다"),
        "레포 원본인데 옮기지 않았다:\n{text}"
    );
    assert!(
        !text.contains("▶ gui"),
        "권한 없이 시험을 시작했다:\n{text}"
    );
}

/// exec 길(bridged)은 게스트 에이전트가 시험을 띄운다 — 그 에이전트에 화면 기록 권한이 없으면
/// 권한 요청 창이 시험 창을 가리므로 GUI 단계를 시작하기 전에 멈춘다.
#[test]
fn a_guest_agent_without_screen_capture_stops_the_gui_scope() {
    let d = tempfile::tempdir().expect("임시 디렉토리");
    let env = [
        ("STUB_VM", "1"),
        ("STUB_IP", "1"),
        ("STUB_SSH", "1"),
        ("TASTY_VM_NET", "bridged:en5"),
    ];
    let (rc, text) = run(d.path(), true, true, &["test", "gui"], &env);
    assert_eq!(rc, 2, "{text}");
    assert!(
        text.contains("게스트 에이전트에 화면 기록 권한이 없다"),
        "{text}"
    );
    assert!(
        !text.contains("▶ gui"),
        "권한 없이 시험을 시작했다:\n{text}"
    );
}

/// 권한이 있으면 GUI 단계가 실제로 시작한다 — 위 두 시험의 부정 단언("옮기기를 시작했다" ·
/// "시험을 시작했다")이 그 문구가 바뀌어도 초록으로 남지 않게 하는 짝이다.
#[test]
fn a_session_with_input_access_runs_the_gui_scope() {
    let d = tempfile::tempdir().expect("임시 디렉토리");
    let env = [
        ("STUB_VM", "1"),
        ("STUB_IP", "1"),
        ("STUB_SSH", "1"),
        ("STUB_SSH_OUT", "true"),
    ];
    let (rc, text) = run(d.path(), true, true, &["test", "gui"], &env);
    assert_eq!(rc, 0, "{text}");
    assert!(text.contains("작업 트리를 옮긴다"), "{text}");
    assert!(text.contains("▶ gui"), "{text}");
}

/// pkg 범위는 잴 패키지를 TASTY_VM_PKG 로 받는다 — 없으면 단계를 시작하지 않고 무엇이 빠졌는지 말한다.
#[test]
fn the_pkg_scope_stops_without_a_package_list() {
    let d = tempfile::tempdir().expect("임시 디렉토리");
    let env = [
        ("STUB_VM", "1"),
        ("STUB_IP", "1"),
        ("STUB_SSH", "1"),
        ("STUB_SSH_OUT", "true"),
    ];
    let (rc, text) = run(d.path(), true, true, &["test", "pkg"], &env);
    assert_eq!(rc, 2, "{text}");
    assert!(
        text.contains("pkg 범위는 TASTY_VM_PKG 가 필요하다"),
        "{text}"
    );
    assert!(!text.contains("▶ pkg"), "단계를 시작했다:\n{text}");
}

/// 위 시험의 부정 단언("▶ pkg" 가 없다)의 짝 — 패키지를 주면 그 단계가 실제로 시작한다.
#[test]
fn the_pkg_scope_runs_with_a_package_list() {
    let d = tempfile::tempdir().expect("임시 디렉토리");
    let env = [
        ("STUB_VM", "1"),
        ("STUB_IP", "1"),
        ("STUB_SSH", "1"),
        ("STUB_SSH_OUT", "true"),
        ("TASTY_VM_PKG", "tasty-plugin-sdk tasty-ipc"),
    ];
    let (rc, text) = run(d.path(), true, true, &["test", "pkg"], &env);
    assert_eq!(rc, 0, "{text}");
    assert!(text.contains("▶ pkg"), "{text}");
}

/// 시험 전에 빌드 캐시를 지운다 — 기본값이고, 지운 뒤 디스크 여유를 잰다.
#[test]
fn a_test_run_clears_the_build_cache_before_syncing() {
    let d = tempfile::tempdir().expect("임시 디렉토리");
    let env = [
        ("STUB_VM", "1"),
        ("STUB_IP", "1"),
        ("STUB_SSH", "1"),
        ("STUB_SSH_OUT", "true"),
    ];
    let (rc, text) = run(d.path(), true, true, &["test", "gates"], &env);
    assert_eq!(rc, 0, "{text}");
    assert!(text.contains("빌드 캐시를 지운다"), "{text}");
    let clean = text.find("빌드 캐시를 지운다").expect(&text);
    let free = text.find("디스크 여유 ").expect(&text);
    let sync = text.find("작업 트리를 옮긴다").expect(&text);
    assert!(clean < free && free < sync, "순서가 다르다:\n{text}");
}

/// `TASTY_VM_CLEAN=0` 이면 캐시를 남기되 디스크 여유는 그대로 잰다.
#[test]
fn clean_zero_keeps_the_cache_but_still_checks_the_disk() {
    let d = tempfile::tempdir().expect("임시 디렉토리");
    let env = [
        ("STUB_VM", "1"),
        ("STUB_IP", "1"),
        ("STUB_SSH", "1"),
        ("STUB_SSH_OUT", "true"),
        ("TASTY_VM_CLEAN", "0"),
    ];
    let (rc, text) = run(d.path(), true, true, &["test", "gates"], &env);
    assert_eq!(rc, 0, "{text}");
    assert!(text.contains("빌드 캐시를 남긴다"), "{text}");
    assert!(!text.contains("빌드 캐시를 지운다"), "{text}");
    assert!(text.contains("디스크 여유 "), "{text}");
}

/// 정리한 뒤에도 여유가 모자라면 옮기기 **전에** 멈춘다 — 빌드 도중 디스크가 차면 시험 실패처럼 보인다.
#[test]
fn a_full_disk_stops_before_syncing() {
    let d = tempfile::tempdir().expect("임시 디렉토리");
    let env = [
        ("STUB_VM", "1"),
        ("STUB_IP", "1"),
        ("STUB_SSH", "1"),
        ("STUB_SSH_OUT", "true"),
        // 2 GB (1 KB 단위) — 기본 문턱 12 GB 아래.
        ("STUB_FREE_KB", "2097152"),
    ];
    let (rc, text) = run(d.path(), true, true, &["test", "gates"], &env);
    assert_eq!(rc, 2, "{text}");
    assert!(
        text.contains("디스크 여유가 2 GB 로 12 GB 보다 적다"),
        "{text}"
    );
    assert!(text.contains("GB 보다 적다 — shell 로 들어가"), "{text}");
    assert!(
        !text.contains("작업 트리를 옮긴다"),
        "옮기기를 시작했다:\n{text}"
    );
}

/// worktree 는 `.git` 이 파일이다 — 원본으로 받고, 공용 저장소와 그 worktree 의 HEAD·index 를 옮긴다.
#[test]
fn a_worktree_is_synced_with_its_common_git_dir() {
    let d = tempfile::tempdir().expect("임시 디렉토리");
    let main = d.path().join("main");
    fs::create_dir_all(main.join("scripts")).expect("scripts");
    fs::write(main.join("Cargo.toml"), "[workspace]\n").expect("Cargo.toml");
    fs::copy(script_src(), main.join("scripts/macos-vm-test.sh")).expect("스크립트 복사");
    let git = |dir: &Path, args: &[&str]| {
        let ok = Command::new("git")
            .args([
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .current_dir(dir)
            .status()
            .expect("git")
            .success();
        assert!(ok, "git {args:?} 실패");
    };
    git(&main, &["init", "-q"]);
    git(&main, &["add", "-A"]);
    git(&main, &["commit", "-q", "--no-verify", "-m", "init"]);
    git(&main, &["worktree", "add", "-q", "../wt", "-b", "lane"]);
    let wt = d.path().join("wt");
    let bin = install_stubs(d.path(), true);
    let log = d.path().join("rsync.log");
    let out = Command::new("bash")
        .arg(wt.join("scripts/macos-vm-test.sh"))
        .args(["test", "gates"])
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
        .env("TASTY_VM_SSH_TRIES", "1")
        .envs([
            ("STUB_VM", "1"),
            ("STUB_IP", "1"),
            ("STUB_SSH", "1"),
            ("STUB_SSH_OUT", "true"),
        ])
        .env("STUB_RSYNC_LOG", &log)
        .output()
        .expect("스크립트 실행");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(out.status.code(), Some(0), "{text}");
    assert!(text.contains("worktree 를 옮긴다 (lane)"), "{text}");
    let calls = fs::read_to_string(&log).expect("rsync 기록");
    let main_git = main.canonicalize().expect("경로").join(".git");
    assert!(
        calls.contains(&format!("{}/ ", main_git.display())),
        "공용 저장소를 안 옮겼다:\n{calls}"
    );
    assert!(
        calls.contains(&format!(
            "{}/HEAD ",
            main_git.join("worktrees/wt").display()
        )),
        "worktree 의 HEAD 를 안 옮겼다:\n{calls}"
    );
    assert!(
        calls.contains("--exclude /.git "),
        "트리 옮기기가 .git 을 안 뺐다:\n{calls}"
    );
}

/// 디스크 여유를 숫자로 못 읽으면 문턱과 비교할 수 없다 — 통과로 넘기지 않고 멈춘다.
#[test]
fn an_unreadable_disk_free_stops_before_syncing() {
    let d = tempfile::tempdir().expect("임시 디렉토리");
    let env = [
        ("STUB_VM", "1"),
        ("STUB_IP", "1"),
        ("STUB_SSH", "1"),
        ("STUB_SSH_OUT", "true"),
        ("STUB_FREE_KB", "df: no such file"),
    ];
    let (rc, text) = run(d.path(), true, true, &["test", "gates"], &env);
    assert_eq!(rc, 2, "{text}");
    assert!(text.contains("디스크 여유를 못 읽었다"), "{text}");
    assert!(!text.contains("작업 트리를 옮긴다"), "{text}");
}

/// exec 길에서 Apple 이벤트 허용을 넣은 뒤에도 osascript 가 숫자를 못 돌려주면 GUI 단계 전에 멈춘다 —
/// 그대로 가면 클릭 시험이 -1743 으로 하나씩 죽는다.
#[test]
fn a_guest_agent_denied_apple_events_stops_the_gui_scope() {
    let d = tempfile::tempdir().expect("임시 디렉토리");
    let env = [
        ("STUB_VM", "1"),
        ("STUB_IP", "1"),
        ("STUB_SSH", "1"),
        ("TASTY_VM_NET", "bridged:en5"),
        ("STUB_TCC_COUNT", "1"),
        ("STUB_AGENT", "/opt/homebrew/bin/tart-guest-agent"),
        ("STUB_OSA", "execution error: Not authorized (-1743)"),
    ];
    let (rc, text) = run(d.path(), true, true, &["test", "gui"], &env);
    assert_eq!(rc, 2, "{text}");
    assert!(
        text.contains("System Events 에 Apple 이벤트를 못 보낸다"),
        "{text}"
    );
    assert!(text.contains("(-1743)"), "받은 값을 안 보여준다:\n{text}");
    assert!(!text.contains("▶ gui"), "{text}");
}

/// windows 범위는 교차 링커가 없으면 빌드를 시작하지 않는다 — 수 분 뒤 링크 단계에서 죽지 않게.
#[test]
fn the_windows_scope_needs_mingw() {
    let d = tempfile::tempdir().expect("임시 디렉토리");
    let env = [
        ("STUB_VM", "1"),
        ("STUB_IP", "1"),
        ("STUB_SSH", "1"),
        ("STUB_SSH_OUT", "true"),
        ("STUB_MINGW_RC", "1"),
    ];
    let (rc, text) = run(d.path(), true, true, &["test", "windows"], &env);
    assert_eq!(rc, 2, "{text}");
    assert!(text.contains("mingw-w64 를 깔지 않았다"), "{text}");
    assert!(!text.contains("▶ windows"), "{text}");
}

/// 교차 링커가 있으면 windows 단계를 시작한다 — 위 시험의 부정 단언이 기대는 짝이다.
#[test]
fn the_windows_scope_runs_with_mingw() {
    let d = tempfile::tempdir().expect("임시 디렉토리");
    let env = [
        ("STUB_VM", "1"),
        ("STUB_IP", "1"),
        ("STUB_SSH", "1"),
        ("STUB_SSH_OUT", "true"),
    ];
    let (rc, text) = run(d.path(), true, true, &["test", "windows"], &env);
    assert_eq!(rc, 0, "{text}");
    assert!(text.contains("▶ windows"), "{text}");
}
