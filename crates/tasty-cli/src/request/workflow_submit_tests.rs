//! `workflow-submit`·`workflow-delete`·`workflow-list --request-key` 의 요청 변환.

use clap::Parser;

use crate::Cli;
use crate::request::command_to_request;

fn req(args: &[&str]) -> tasty_ipc::protocol::JsonRpcRequest {
    let cli = Cli::try_parse_from(args).unwrap();
    command_to_request(&cli.command.unwrap())
}

#[test]
fn workflow_submit_reads_the_file_fills_job_workspaces_and_sends_a_request_key() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("run.json");
    std::fs::write(
        &path,
        r#"{"contract_version":2,"jobs":[{"id":"a","graph":{"tasks":[
            {"id":"r","command":{"kind":"run","command":["true"]}},
            {"id":"c","command":{"kind":"custom","ipc_method":"system.info"}}]}}]}"#,
    )
    .unwrap();
    let file = path.to_str().unwrap();
    let r = req(&[
        "tasty",
        "agent",
        "workflow-submit",
        "--workspace",
        "3",
        file,
    ]);
    assert_eq!(r.method, "agent.workflow_submit");
    assert_eq!(r.params["workspace_id"], 3);
    let tasks = &r.params["workflow"]["jobs"][0]["graph"]["tasks"];
    assert_eq!(tasks[0]["command"]["workspace_id"], 3);
    assert!(tasks[1]["command"].get("workspace_id").is_none());
    let generated = r.idempotency_key.expect("a key is always sent");
    assert!(!generated.is_empty());

    let r = req(&[
        "tasty",
        "agent",
        "workflow-submit",
        "--workspace",
        "3",
        file,
        "--request-key",
        "batch-1209a",
    ]);
    assert_eq!(r.idempotency_key.as_deref(), Some("batch-1209a"));
}

#[test]
fn workflow_delete_and_list_by_request_key_map_to_ipc() {
    let r = req(&[
        "tasty",
        "agent",
        "workflow-delete",
        "--workspace",
        "2",
        "w-1-000001",
        "--dry-run",
    ]);
    assert_eq!(r.method, "agent.workflow_delete");
    assert_eq!(r.params["run_id"], "w-1-000001");
    assert_eq!(r.params["dry_run"], true);
    assert!(r.idempotency_key.is_none());

    let r = req(&["tasty", "agent", "workflow-list", "--request-key", "k"]);
    assert_eq!(r.method, "agent.workflow_list");
    assert_eq!(r.params["request_key"], "k");
}

#[test]
fn conductor_enters_the_normal_workflow_submission_path() {
    let dir = tempfile::tempdir().unwrap();
    let plan = dir.path().join("lane.json");
    let spec = serde_json::json!({"name":"pair","base":"b".repeat(40),"target":"integration",
        "issues":[{"id":"42","implement":"work","claude":"a","codex":"b","fixes":["again"]}]});
    std::fs::write(&plan, spec.to_string()).unwrap();
    let r = req(&[
        "tasty",
        "agent",
        "workflow-submit",
        "--conductor",
        "--workspace",
        "3",
        "--request-key",
        "batch",
        plan.to_str().unwrap(),
    ]);
    assert_eq!(r.method, "agent.workflow_submit");
    assert_eq!(r.idempotency_key.as_deref(), Some("batch"));
    let jobs = &r.params["workflow"]["jobs"];
    assert_eq!(jobs[0]["graph"]["tasks"].as_array().unwrap().len(), 8);
    assert_eq!(jobs[1]["start_when"], "all_finished");
}
