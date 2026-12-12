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
    let submit = |id: &str| {
        server.call(
            "agent.workflow_submit",
            json!({"workspace_id":ws,"workflow":{
            "contract_version":2,"jobs":[{"id":"execute","graph":{"tasks":[
              {"id":id,"metadata":{"workflow_admission":"try","resources":{"cpu":"1"}},
              "command":{"workspace_id":ws,"kind":"run","command":["sleep","10"]}}
            ]}}]}}),
        )
    };
    let first = submit("first");
    assert!(first["id"].is_string(), "{first}");
    let second = submit("second");
    assert_eq!(second, json!({"admission":"busy"}));
    let list = server.call("agent.workflow_list", json!({"workspace_id":ws}));
    assert_eq!(list["total"], 1, "{list}");
    let budget = server.call("agent.budget_list", json!({}));
    assert_eq!(budget["used"]["cpu_millis"], 1000, "{budget}");
    server.call("agent.task_cancel", json!({"workspace_id":ws,"id":"first"}));
    assert!(tasty_utils::test_wait::holds_by_every(
        Instant::now() + Duration::from_secs(15),
        Duration::from_millis(100),
        |_| { server.call("agent.budget_list", json!({}))["used"]["cpu_millis"] == 0 }
    ));
    assert!(submit("second")["id"].is_string());
    server.call(
        "agent.task_cancel",
        json!({"workspace_id":ws,"id":"second"}),
    );
}
