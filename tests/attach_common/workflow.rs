use super::*;
use common::TastyInstance;
use std::time::Instant;

fn runner(host: &TastyInstance) -> u64 {
    let ws = host.create_workspace("workflow").id;
    host.call(
        "agent.task_run",
        json!({"workspace_id":ws,"action":"start"}),
    );
    ws
}

#[test]
fn competing_runs_cannot_both_take_the_last_cpu() {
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
    // 실행의 task 는 `<실행 id>.<정의의 id>` 로 저장된다.
    let stored = |submitted: &Value, id: &str| {
        format!("{}.{id}", submitted["run_id"].as_str().expect("run id"))
    };
    let waiting = submit("queued", "queue");
    assert!(waiting["id"].is_string());
    let waiting = stored(&waiting, "queued");
    let queued = server.call("agent.budget_list", json!({}));
    assert!(
        queued["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["task_id"] == waiting.as_str() && row["state"] == "waiting"),
        "{queued}"
    );
    server.call("agent.task_cancel", json!({"workspace_id":ws,"id":waiting}));
    server.call(
        "agent.task_cancel",
        json!({"workspace_id":ws,"id":stored(&first, "first")}),
    );
    assert!(tasty_utils::test_wait::holds_by_every(
        Instant::now() + Duration::from_secs(15),
        Duration::from_millis(100),
        |_| { server.call("agent.budget_list", json!({}))["used"]["cpu_millis"] == 0 }
    ));
    let second = submit("second", "try");
    assert!(second["id"].is_string());
    server.call(
        "agent.task_cancel",
        json!({"workspace_id":ws,"id":stored(&second, "second")}),
    );
}
