//! A native conductor lane is a normal v2 workflow. Each review round is explicit.
use super::*;

pub const REVIEW: &str = "workflow.review";
pub const MERGE: &str = "workflow.integrate";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Lane {
    name: String,
    base: String,
    target: String,
    issues: Vec<Issue>,
    #[serde(default)]
    publish: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Issue {
    id: String,
    implement: String,
    claude: String,
    codex: String,
    #[serde(default)]
    fixes: Vec<String>,
    #[serde(default)]
    resume: bool,
    #[serde(default = "empty")]
    resources: Value,
}

pub fn compile(value: Value) -> Result<Value> {
    let lane: Lane = serde_json::from_value(value)?;
    oid(&lane.base)?;
    ensure!(!lane.issues.is_empty(), "missing issues");
    let prefix = &digest(lane.name.as_bytes())[..12];
    let mut ids = Vec::new();
    let mut jobs = Vec::new();
    for issue in &lane.issues {
        let id = format!("issue_{}", issue.id);
        ensure!(
            !ids.contains(&id)
                && !issue.id.is_empty()
                && issue
                    .id
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'),
            "invalid issue id"
        );
        jobs.push(issue.job(&id, &lane.base, prefix)?);
        ids.push(id);
    }
    jobs.push(json!({"id":"merge","needs":ids,"start_when":"all_finished","graph":{"tasks":[{
        "id":format!("merge_{prefix}"),"metadata":{"semaphore":{"name":"tasty-develop-merge"}},
        "command":{"kind":"custom","ipc_method":MERGE,"params":{"issues":ids,"base":lane.base,"target":lane.target,"publish":lane.publish}}
    }]}}));
    let spec = json!({"contract_version":2,"name":lane.name,"jobs":jobs});
    tasty_agent::task::workflow::run::WorkflowSpec::from_json(&spec)?;
    Ok(spec)
}

impl Issue {
    fn job(&self, id: &str, base: &str, prefix: &str) -> Result<Value> {
        ensure!(self.fixes.len() <= 2, "at most three review rounds");
        parse_request(&self.resources).map_err(anyhow::Error::msg)?;
        let mut tasks = vec![];
        let mut result = empty();
        let mut previous = None;
        for (n, recipe) in std::iter::once(&self.implement)
            .chain(&self.fixes)
            .enumerate()
        {
            let work = format!("{prefix}_{id}_work_{n}");
            let mut task = json!({"id":work,"command":{"kind":"custom","ipc_method":native::PLACE,
                "params":{"base":base,"recipe":recipe,"publish":format!("work/{id}"),"resources":self.resources}}});
            if let Some(source) = previous {
                let feedback = format!("{prefix}_{id}_review_{}", n - 1);
                task["depends_on"] = json!([source, feedback]);
                task["command"]["params"]["feedback"] = json!(feedback);
                task["command"]["params"]["resume"] = json!(self.resume);
                task["command"]["params"]["source"] = json!(source);
            }
            tasks.push(task);
            let mut deps = vec![work.clone()];
            for (provider, review) in [("claude", &self.claude), ("codex", &self.codex)] {
                let name = format!("{prefix}_{id}_{provider}_{n}");
                tasks.push(json!({"id":name,"depends_on":[work],"command":{"kind":"custom","ipc_method":native::PLACE,
                    "params":{"base":base,"recipe":review,"source":work,"resources":self.resources}}}));
                deps.push(name);
            }
            let decision = format!("{prefix}_{id}_review_{n}");
            let last = n == self.fixes.len();
            let mut gate = json!({"id":decision,"depends_on":deps,"command":{"kind":"custom","ipc_method":REVIEW,"params":{"last":last}},
                "output_schema":{"type":"object","fields":{"verdict":{"type":"enum","values":["pass","revise"]},
                    "reviewed_sha":{"type":"string"},"findings":{"type":"json"}}}});
            if !last {
                gate["transitions"] = json!({"cases":[{"when":{"compare":{"path":"/verdict","op":"eq","value":"revise"}},
                    "to":[format!("{prefix}_{id}_work_{}",n+1)]}],"no_match":"finish"});
            }
            result[format!("round_{n}")] = json!({"from_task":decision});
            tasks.push(gate);
            previous = Some(work);
        }
        Ok(json!({"id":id,"graph":{"tasks":tasks},"result":result}))
    }
}

/// Never infer approval from a command exit status or the SHA of the checkout alone.
pub fn decide(outputs: &[Value], last: bool) -> Result<Value> {
    let [work, claude, codex] = outputs else {
        bail!("expected implementation and two reviews")
    };
    let sha = oid(work["sha"].as_str().context("missing published SHA")?)?;
    let mut verdict = "pass";
    let mut findings = empty();
    for (provider, record) in [("claude", claude), ("codex", codex)] {
        ensure!(
            record["provider"] == provider
                && record["sha"] == sha
                && record["state"] == "succeeded",
            "wrong {provider} review origin"
        );
        let raw = &record["result"]["outputs"]["output"];
        let reply: Value = if let Some(text) = raw.as_str() {
            serde_json::from_str(text)?
        } else {
            raw.clone()
        };
        ensure!(
            reply["reviewed_sha"] == sha && reply["findings"].is_array(),
            "invalid {provider} review or SHA mismatch"
        );
        match reply["verdict"].as_str() {
            Some("pass") => {}
            Some("revise") => verdict = "revise",
            _ => bail!("invalid verdict from {provider}"),
        }
        findings[provider] = reply["findings"].clone();
    }
    ensure!(
        !last || verdict == "pass",
        "review rounds exhausted: {findings}"
    );
    Ok(json!({"verdict":verdict,"reviewed_sha":sha,"findings":findings}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn approval_requires_both_providers_and_the_published_sha() {
        let sha = "1".repeat(40);
        let review = |provider: &str| {
            json!({"provider":provider,"state":"succeeded","sha":sha,
            "result":{"outputs":{"output":{"reviewed_sha":sha,"verdict":"pass","findings":[]}}}})
        };
        let mut values = [json!({"sha":sha}), review("claude"), review("codex")];
        assert_eq!(decide(&values, true).unwrap()["verdict"], "pass");
        values[2]["result"]["outputs"]["output"]["verdict"] = json!("revise");
        assert_eq!(decide(&values, false).unwrap()["verdict"], "revise");
        assert!(decide(&values, true).is_err());
        values[2]["result"]["outputs"]["output"]["reviewed_sha"] = json!("2".repeat(40));
        assert!(decide(&values, false).is_err());
        values[2] = review("claude");
        assert!(decide(&values, false).is_err());
        values[2] = review("codex");
        for bad in [json!(0), Value::Null, json!("not JSON")] {
            values[2]["result"]["outputs"]["output"] = bad;
            assert!(decide(&values, false).is_err());
        }
    }
}
