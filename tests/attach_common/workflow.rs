use super::*;
use common::TastyInstance;
use std::{fs, path::Path, time::Instant};
use tasty_ipc::connection_record::record_path_for;

fn git(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap().trim().into()
}

fn runner(host: &TastyInstance) -> u64 {
    let ws = host.create_workspace("workflow").id;
    host.call(
        "agent.task_run",
        json!({"workspace_id":ws,"action":"start"}),
    );
    ws
}

fn identity(host: &TastyInstance) -> String {
    open_request_channel(host.port())
        .peer()
        .device_id()
        .to_string()
}

fn register(
    host: &TastyInstance,
    controller: &str,
    central: &Path,
    name: &str,
    script: &str,
) -> Value {
    let repo = host.user_home().join("repo");
    git(
        host.user_home(),
        &["clone", "-q", central.to_str().unwrap(), "repo"],
    );
    let port = host.user_home().join(common::TEST_PORT_FILE);
    let cfg = json!({"node":name,"controller":controller,"workspace":runner(host),
        "enabled":true,"labels":[name],"repo":repo,"port_file":port,
        "root":host.user_home().join("trees"),"recipes":{"job":{"command":{
        "kind":"run","command":["sh","-ec",script,"_",host.user_home().join("starts")]}}}});
    fs::write(
        host.tasty_home().join("workflow-node.json"),
        cfg.to_string(),
    )
    .unwrap();
    json!({"link":{"device":identity(host),"record":record_path_for(&port)}})
}

#[test]
fn one_native_job_moves_a_commit_between_two_workers() {
    let central = TastyInstance::spawn();
    let a = TastyInstance::spawn();
    let b = TastyInstance::spawn();
    let repo = central.user_home().join("repo");
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(
        &repo,
        &[
            "-c",
            "user.name=T",
            "-c",
            "user.email=t@example.invalid",
            "commit",
            "--allow-empty",
            "-qm",
            "base",
        ],
    );
    let base = git(&repo, &["rev-parse", "HEAD"]);
    let owner = identity(&central);
    let issue = register(
        &a,
        &owner,
        &repo,
        "writer",
        r#"echo start >> "$1"; head -c 1200000 /dev/urandom > payload; git add payload; git -c user.name=T -c user.email=t@example.invalid commit -qm change"#,
    );
    let check = register(
        &b,
        &owner,
        &repo,
        "reader",
        r#"test "$(wc -c < payload)" -eq 1200000; git rev-parse HEAD >> "$1""#,
    );
    fs::write(
        central.tasty_home().join("workflow-pool.json"),
        json!({"repo":repo,"nodes":{"writer":issue,"reader":check}}).to_string(),
    )
    .unwrap();
    let ws = runner(&central);
    let submitted=central.call("agent.workflow_submit",json!({"workspace_id":ws,"workflow":{
        "contract_version":2,"jobs":[{"id":"issue","graph":{"tasks":[
        {"id":"write","command":{"kind":"custom","ipc_method":"workflow.place",
        "params":{"recipe":"job","base":base,"labels":["writer"],"publish":"work/test"}}},
        {"id":"check","depends_on":["write"],"command":{"kind":"custom","ipc_method":"workflow.place",
        "params":{"recipe":"job","base":base,"labels":["reader"],"source":"write"}}}
        ]}}]}}));
    let mut result = Value::Null;
    let finished = tasty_utils::test_wait::holds_by_every(
        Instant::now() + Duration::from_secs(60),
        Duration::from_millis(100),
        |_| {
            result = central.call(
                "agent.workflow_get",
                json!({"workspace_id":ws,"id":submitted["id"],"format":"json"}),
            );
            result["run"]["state"] == "finished"
        },
    );
    if !finished || result["run"]["jobs"][0]["state"] != "succeeded" {
        let task = |id: &str| central.call("agent.task_get", json!({"workspace_id":ws,"id":id}));
        panic!(
            "unexpected run {result}, write {}, check {}",
            task("write"),
            task("check")
        )
    }
    let sha = git(&repo, &["rev-parse", "work/test"]);
    assert_ne!(sha, base);
    for row in result["nodes"].as_array().unwrap() {
        let placement = &row["placement"];
        assert_eq!(placement["state"], "succeeded", "{row}");
        assert_eq!(placement["sha"], sha);
        assert_eq!(
            placement["node"],
            if row["id"] == "write" {
                "writer"
            } else {
                "reader"
            }
        );
    }
    assert_eq!(
        fs::read_to_string(a.user_home().join("starts")).unwrap(),
        "start\n"
    );
    assert_eq!(
        fs::read_to_string(b.user_home().join("starts")).unwrap(),
        format!("{sha}\n")
    );
    assert!(!central.user_home().join("starts").exists());
}

#[test]
fn native_lane_submits_two_issues_and_an_all_finished_merge() {
    let server = TastyInstance::spawn();
    let ws = server.create_workspace("conductor").id;
    let issue = |id: &str| json!({"id":id,"implement":"write","claude":"claude","codex":"codex","fixes":["fix","fix"]});
    let spec=tasty_workflow::lane::compile(json!({"base":"1".repeat(40),"target":"integration","name":"lane","issues":[issue("a"),issue("b")]})).unwrap();
    let submitted = server.call(
        "agent.workflow_submit",
        json!({"workspace_id":ws,"workflow":spec}),
    );
    let jobs = submitted["jobs"].as_array().unwrap();
    assert_eq!(jobs.len(), 3);
    assert_eq!(jobs[2]["start_when"], "all_finished");
    assert_eq!(jobs[2]["needs"], json!(["issue_a", "issue_b"]));
}

#[test]
fn competing_placements_cannot_both_take_the_last_cpu() {
    let server = TastyInstance::spawn();
    let ws = runner(&server);
    server.call("agent.budget_set", json!({"cpu":"1"}));
    let submit = |id: &str, mode: &str| {
        server.call(
            "agent.workflow_submit",
            json!({"workspace_id":ws,"workflow":{
            "contract_version":2,"jobs":[{"id":"execute","graph":{"tasks":[
              {"id":id,"metadata":{"workflow_admission":mode,"resources":{"cpu":"1"}},
              "command":{"workspace_id":ws,"kind":"run","command":["sleep","10"]}}
            ]}}]}}),
        )
    };
    let first = submit("first", "try");
    assert!(first["id"].is_string(), "{first}");
    let second = submit("second", "try");
    assert_eq!(second, json!({"admission":"busy"}));
    let list = server.call("agent.workflow_list", json!({"workspace_id":ws}));
    assert_eq!(list["total"], 1, "{list}");
    let budget = server.call("agent.budget_list", json!({}));
    assert_eq!(budget["used"]["cpu_millis"], 1000, "{budget}");
    assert!(submit("queued", "queue")["id"].is_string());
    let queued = server.call("agent.budget_list", json!({}));
    assert!(
        queued["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["task_id"] == "queued" && row["state"] == "waiting"),
        "{queued}"
    );
    server.call(
        "agent.task_cancel",
        json!({"workspace_id":ws,"id":"queued"}),
    );
    server.call("agent.task_cancel", json!({"workspace_id":ws,"id":"first"}));
    assert!(tasty_utils::test_wait::holds_by_every(
        Instant::now() + Duration::from_secs(15),
        Duration::from_millis(100),
        |_| { server.call("agent.budget_list", json!({}))["used"]["cpu_millis"] == 0 }
    ));
    assert!(submit("second", "try")["id"].is_string());
    server.call(
        "agent.task_cancel",
        json!({"workspace_id":ws,"id":"second"}),
    );
}

#[test]
fn remote_input_wait_accepts_one_answer_on_the_original_receipt() {
    use base64::Engine;
    let host = TastyInstance::spawn();
    let ws = runner(&host);
    let repo = host.user_home().join("input");
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    git(
        &repo,
        &[
            "-c",
            "user.name=T",
            "-c",
            "user.email=t@example.invalid",
            "commit",
            "--allow-empty",
            "-qm",
            "base",
        ],
    );
    let base = git(&repo, &["rev-parse", "HEAD"]);
    let pack = base64::engine::general_purpose::STANDARD.encode(
        tasty_git_core::workflow::Repo(&repo)
            .export(&base, &base)
            .unwrap(),
    );
    let port = host.user_home().join(common::TEST_PORT_FILE);
    let cfg = json!({"node":"input","controller":attach_common::client_key().id().to_string(),
        "workspace":ws,"enabled":true,"labels":[],"repo":repo,"port_file":port,
        "root":host.user_home().join("input-trees"),"recipes":{"ask":{"command":{"kind":"human_input","prompt":"Proceed?"}}}});
    fs::write(
        host.tasty_home().join("workflow-node.json"),
        cfg.to_string(),
    )
    .unwrap();
    let client = open_request_channel(host.port());
    let key = "d".repeat(64);
    let request = |body: Value| {
        client.call(
            "workflow.node",
            json!({"key":key,"node":"input","request":body}),
            CALL_WAIT,
        )
    };
    let placement = json!({"op":"place","recipe":"ask","resources":{},"base":base,"sha":base,"pack":pack,"publish":false});
    let other = open_request_channel(host.port());
    let (first, again) = std::thread::scope(|scope| {
        let retry = scope.spawn(|| {
            other
                .call(
                    "workflow.node",
                    json!({"key":key,"node":"input","request":placement}),
                    CALL_WAIT,
                )
                .unwrap()
        });
        (request(placement.clone()).unwrap(), retry.join().unwrap())
    });
    assert!(first["record"]["run"].is_string(), "{first}");
    assert_eq!(first["record"]["run"], again["record"]["run"]);
    let mut changed = placement.clone();
    changed["publish"] = json!(true);
    assert_eq!(request(changed).unwrap()["status"], "rejected");
    let mut report = Value::Null;
    let poll = || request(json!({"op":"poll"})).unwrap();
    assert!(
        tasty_utils::test_wait::holds_by_every(
            Instant::now() + Duration::from_secs(12),
            Duration::from_millis(200),
            |_| {
                report = poll();
                report["record"]["awaiting_input"]["wait_id"].is_string()
            }
        ),
        "{report}"
    );
    let wait = &report["record"]["awaiting_input"];
    assert_eq!(wait["request"], key);
    let answer = json!({"op":"answer","wait_id":wait["wait_id"],"answer":"approved"});
    assert_eq!(request(answer.clone()).unwrap()["status"], "answered");
    assert!(request(answer).is_err());
    assert!(
        tasty_utils::test_wait::holds_by_every(
            Instant::now() + Duration::from_secs(12),
            Duration::from_millis(200),
            |_| {
                report = poll();
                report["record"]["state"] == "succeeded"
            }
        ),
        "{report}"
    );
    assert_eq!(report["record"]["result"]["outputs"]["output"], "approved");
    let reconnect = open_request_channel(host.port());
    for body in [placement, json!({"op":"cancel"}), json!({"op":"poll"})] {
        let replay = reconnect
            .call(
                "workflow.node",
                json!({"key":key,"node":"input","request":body}),
                CALL_WAIT,
            )
            .unwrap();
        assert_eq!(replay["record"], report["record"]);
    }
}

#[test]
fn zero_exit_without_reviews_does_not_merge_and_failed_issues_reach_the_merge_job() {
    let central = TastyInstance::spawn();
    let node = TastyInstance::spawn();
    let repo = central.user_home().join("repo");
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(
        &repo,
        &[
            "-c",
            "user.name=T",
            "-c",
            "user.email=t@example.invalid",
            "commit",
            "--allow-empty",
            "-qm",
            "base",
        ],
    );
    let base = git(&repo, &["rev-parse", "HEAD"]);
    git(&repo, &["branch", "integration"]);
    let link = register(&node, &identity(&central), &repo, "worker", "true");
    let pool = json!({"repo":repo,"nodes":{"worker":link},"integration":{"target":"integration","check":["true"]}});
    fs::write(
        central.tasty_home().join("workflow-pool.json"),
        pool.to_string(),
    )
    .unwrap();
    let ws = runner(&central);
    central.call(
        "agent.semaphore_create",
        json!({"workspace_id":ws,"name":"tasty-develop-merge","permits":1}),
    );
    let issue = |id: &str| json!({"id":id,"implement":"job","claude":"job","codex":"job"});
    let spec=tasty_workflow::lane::compile(json!({"name":"no-approval","base":base,"target":"integration","issues":[issue("a"),issue("b")]})).unwrap();
    let submitted = central.call(
        "agent.workflow_submit",
        json!({"workspace_id":ws,"workflow":spec}),
    );
    let mut result = Value::Null;
    let finish = tasty_utils::test_wait::holds_by_every(
        Instant::now() + Duration::from_secs(60),
        Duration::from_millis(200),
        |_| {
            result = central.call(
                "agent.workflow_get",
                json!({"workspace_id":ws,"id":submitted["id"],"format":"json"}),
            );
            result["run"]["state"] == "finished"
        },
    );
    assert!(finish, "{result}");
    for job in result["run"]["jobs"].as_array().unwrap() {
        assert_eq!(job["state"], "failed", "{result}");
        assert!(job["opened_at"].as_u64().is_some(), "{job}");
    }
    assert_eq!(git(&repo, &["rev-parse", "integration"]), base);
    for id in ["a", "b"] {
        assert_eq!(
            git(&repo, &["rev-parse", &format!("work/issue_{id}")]),
            base
        );
    }
}

#[test]
fn remote_failure_and_cancellation_survive_terminal_projection() {
    let central = TastyInstance::spawn();
    let node = TastyInstance::spawn();
    let repo = central.user_home().join("repo");
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(
        &repo,
        &[
            "-c",
            "user.name=T",
            "-c",
            "user.email=t@example.invalid",
            "commit",
            "--allow-empty",
            "-qm",
            "base",
        ],
    );
    let base = git(&repo, &["rev-parse", "HEAD"]);
    let link = register(
        &node,
        &identity(&central),
        &repo,
        "worker",
        r#"if test -e "$1"; then sleep 45; else touch "$1"; exit 37; fi"#,
    );
    fs::write(
        central.tasty_home().join("workflow-pool.json"),
        json!({"repo":repo,"nodes":{"worker":link}}).to_string(),
    )
    .unwrap();
    let ws = runner(&central);
    for expected in ["failed", "cancelled"] {
        let submitted = central.call("agent.workflow_submit",json!({"workspace_id":ws,"workflow":{
            "contract_version":2,"jobs":[{"id":"issue","graph":{"tasks":[
                {"id":expected,"command":{"kind":"custom","ipc_method":"workflow.place","params":{"recipe":"job","base":base,"labels":["worker"]}}}
            ]}}]}}));
        let mut cancelled = false;
        let mut row = Value::Null;
        assert!(
            tasty_utils::test_wait::holds_by_every(
                Instant::now() + Duration::from_secs(35),
                Duration::from_millis(150),
                |_| {
                    let result = central.call(
                        "agent.workflow_get",
                        json!({"workspace_id":ws,"id":submitted["id"],"format":"json"}),
                    );
                    row = result["nodes"][0].clone();
                    if expected == "cancelled"
                        && !cancelled
                        && row["placement"]["state"] == "running"
                        && row["placement"]["run"].is_string()
                    {
                        central.call(
                            "agent.task_cancel",
                            json!({"workspace_id":ws,"id":expected}),
                        );
                        cancelled = true;
                    }
                    result["run"]["state"] == "finished"
                }
            ),
            "{row}"
        );
        let task = central.call("agent.task_get", json!({"workspace_id":ws,"id":expected}));
        assert_eq!(row["state"], expected, "{row}");
        assert_eq!(row["placement"]["state"], expected, "{row}");
        assert_eq!(row["placement"]["node"], "worker");
        assert_eq!(row["placement"], task["placement"]);
        assert!(row["placement"]["awaiting_input"].is_null());
        if expected == "failed" {
            assert!(
                row["placement"]["error"].as_str().unwrap().contains("37"),
                "{row}"
            );
            assert!(task["state"]["error"].as_str().unwrap().contains("37"));
        }
    }
}
