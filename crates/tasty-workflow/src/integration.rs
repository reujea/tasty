//! Only an operator-configured check may validate a merge candidate.
use super::*;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Policy {
    target: String,
    check: Vec<String>,
    remote: Option<String>,
}

fn approved(results: &Value) -> Result<Vec<(String, String)>> {
    let jobs = results.as_object().context("missing issue results")?;
    ensure!(!jobs.is_empty(), "empty integration");
    jobs.iter()
        .map(|(id, result)| {
            ensure!(result["state"] == "succeeded", "{id} did not succeed");
            let outputs = result["outputs"]
                .as_object()
                .context("missing review outputs")?;
            let latest = outputs
                .iter()
                .rfind(|(_, v)| !v.is_null())
                .context("no completed review")?
                .1;
            ensure!(latest["verdict"] == "pass", "{id} not approved");
            let sha = oid(latest["reviewed_sha"]
                .as_str()
                .context("missing reviewed SHA")?)?;
            Ok((format!("work/{id}"), sha.to_owned()))
        })
        .collect()
}

pub(super) fn merge(
    root: &Path,
    policy: &Policy,
    params: &Value,
    results: &Value,
    key: &str,
) -> Result<Value> {
    ensure!(
        params["target"] == policy.target,
        "unexpected integration branch"
    );
    let base = oid(params["base"].as_str().context("base")?)?;
    let remote = if params["publish"] == true {
        Some(
            policy
                .remote
                .as_deref()
                .context("publication is disabled")?,
        )
    } else {
        None
    };
    let pins = approved(results)?;
    let checks: Vec<_> = pins
        .iter()
        .map(|(branch, sha)| (branch.as_str(), sha.as_str()))
        .collect();
    let repo = Repo(root);
    let dir = root.join(".git/tasty-workflows");
    ensure!(root.join(".git").is_dir(), "missing central checkout");
    fs::create_dir_all(&dir)?;
    let _guard = lock(&dir.join("integration"))?;
    let receipt = dir.join(format!("integration-{key}.json"));
    let digest = digest(&serde_json::to_vec(&(params, results, remote))?);
    let candidate = if receipt.try_exists()? {
        let (old, tip): (String, String) = load(&receipt)?;
        ensure!(old == digest, "integration inputs changed");
        tip
    } else {
        ensure!(
            repo.read(&policy.target)?.as_deref() == Some(base),
            "target changed"
        );
        let mut tip = base.to_owned();
        for &(name, sha) in &checks {
            ensure!(
                repo.read(name)?.as_deref() == Some(sha),
                "reviewed branch changed"
            );
            tip = repo.merge(&tip, sha)?;
        }
        save(&receipt, &(&digest, &tip))?;
        tip
    };
    if repo.read(&policy.target)?.as_ref() != Some(&candidate) {
        let tree = dir.join(format!("check-{key}"));
        repo.checkout(&tree, &candidate)?;
        let (program, args) = policy
            .check
            .split_first()
            .context("missing integration test")?;
        let mut cmd = Command::new(program);
        cmd.args(args)
            .current_dir(&tree)
            .stdin(std::process::Stdio::null());
        tasty_utils::process::hide_console(&mut cmd);
        ensure!(cmd.status()?.success(), "integration check failed");
        ensure!(
            Repo(&tree).clean_head()? == candidate,
            "candidate changed during validation"
        );
        repo.accept(&policy.target, Some(base), &candidate, &checks)?;
    }
    if let Some(remote) = remote {
        repo.publish(remote, &policy.target, base, &candidate)?;
    }
    let result = json!({"state":"succeeded","sha":candidate,"target":policy.target,"published":remote.is_some()});
    let event = dir.join(format!("merged-{key}.json"));
    if !event.try_exists()? {
        save(&event, &result)?;
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn failed_or_unapproved_issues_block_integration() {
        let review = json!({"verdict":"pass","reviewed_sha":"a".repeat(40)});
        let ok = json!({"state":"succeeded","outputs":{"round_0":review,"round_1":null}});
        let mut batch = json!({"issue_a":ok,"issue_b":ok});
        assert_eq!(approved(&batch).unwrap().len(), 2);
        batch["issue_b"]["outputs"]["round_1"] = json!({"verdict":"revise"});
        assert!(approved(&batch).is_err());
        for state in ["failed", "cancelled", "not_started"] {
            batch["issue_b"] = ok.clone();
            batch["issue_b"]["state"] = json!(state);
            assert!(approved(&batch).is_err());
        }
    }
}

#[cfg(all(test, unix))]
#[test]
fn only_the_checked_candidate_advances_the_target() {
    use crate::fixture::{git, init};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let base = init(root);
    git(root, &["branch", "integration"]);
    git(root, &["commit", "--allow-empty", "-qm", "work"]);
    git(root, &["branch", "work/issue_a"]);
    let sha = Repo(root).head().unwrap();
    let results = json!({"issue_a":{"state":"succeeded","outputs":{"round_0":{"verdict":"pass","reviewed_sha":sha}}}});
    let params = json!({"base":base,"target":"integration"});
    let mut policy = Policy {
        target: "integration".into(),
        check: vec!["false".into()],
        remote: None,
    };
    assert!(merge(root, &policy, &params, &results, "run").is_err());
    assert_eq!(Repo(root).read("integration").unwrap(), Some(base));
    policy.check = vec!["true".into()];
    let done = merge(root, &policy, &params, &results, "run").unwrap();
    assert_eq!(
        done,
        merge(root, &policy, &params, &results, "run").unwrap()
    );
    assert_eq!(
        done["sha"],
        Repo(root).read("integration").unwrap().unwrap()
    );
}

#[cfg(all(test, unix))]
#[test]
fn publication_is_opt_in_and_remote_confirmation_precedes_the_event() {
    use crate::fixture::{git, init};
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    let base = init(root);
    git(root, &["branch", "integration"]);
    let remote = tempfile::tempdir().unwrap();
    git(
        root,
        &[
            "clone",
            "-q",
            "--bare",
            ".",
            remote.path().to_str().unwrap(),
        ],
    );
    git(
        root,
        &["remote", "add", "fixture", remote.path().to_str().unwrap()],
    );
    git(root, &["commit", "--allow-empty", "-qm", "work"]);
    git(root, &["branch", "work/issue_a"]);
    let sha = Repo(root).head().unwrap();
    let results = json!({"issue_a":{"state":"succeeded","outputs":{"round_0":{"verdict":"pass","reviewed_sha":sha}}}});
    let params = json!({"base":base,"target":"integration","publish":true});
    let mut policy = Policy {
        target: "integration".into(),
        check: vec!["true".into()],
        remote: None,
    };
    let run = |p: &Policy| merge(root, p, &params, &results, "publish");
    assert!(run(&policy).is_err());
    let event = root.join(".git/tasty-workflows/merged-publish.json");
    assert!(!event.exists());
    policy.remote = Some("fixture".into());
    git(
        remote.path(),
        &["config", "receive.denyCurrentBranch", "refuse"],
    );
    git(
        remote.path(),
        &["config", "receive.hideRefs", "refs/heads/integration"],
    );
    assert!(run(&policy).is_err());
    assert!(!event.exists());
    git(remote.path(), &["config", "--unset", "receive.hideRefs"]);
    let answer = run(&policy).unwrap();
    assert_eq!(
        Repo(remote.path()).read("integration").unwrap().unwrap(),
        answer["sha"]
    );
    assert_eq!(load::<Value>(&event).unwrap(), answer);
    assert_eq!(run(&policy).unwrap(), answer);
}

#[cfg(all(test, unix))]
#[test]
fn late_changes_to_either_ref_block_completion() -> Result<()> {
    use crate::fixture::{git, init};
    for branch in ["work/issue_a", "integration"] {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let base = init(root);
        git(root, &["branch", "integration"]);
        git(root, &["commit", "--allow-empty", "-qm", "reviewed"]);
        git(root, &["branch", "work/issue_a"]);
        let reviewed = Repo(root).head()?;
        git(root, &["commit", "--allow-empty", "-qm", "concurrent"]);
        let concurrent = Repo(root).head()?;
        let policy = Policy {
            target: "integration".into(),
            remote: None,
            check: vec![
                "git".into(),
                "update-ref".into(),
                format!("refs/heads/{branch}"),
                concurrent.clone(),
            ],
        };
        let params = json!({"target":"integration","base":base});
        let results = json!({"issue_a":{"state":"succeeded","outputs":{"round_0":{"verdict":"pass","reviewed_sha":reviewed}}}});
        assert!(merge(root, &policy, &params, &results, "late").is_err());
        assert_eq!(Repo(root).read(branch)?, Some(concurrent.clone()));
        assert_eq!(
            Repo(root).read("integration")?,
            Some(if branch == "integration" {
                concurrent
            } else {
                base
            })
        );
        assert!(!root.join(".git/tasty-workflows/merged-late.json").exists());
    }
    Ok(())
}

#[cfg(all(test, unix))]
#[test]
fn competing_integrations_only_accept_one_checked_candidate() -> Result<()> {
    use crate::fixture::{git, init};
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let base = init(root);
    git(root, &["branch", "integration"]);
    git(root, &["commit", "--allow-empty", "-qm", "reviewed"]);
    git(root, &["branch", "work/issue_a"]);
    let sha = Repo(root).head()?;
    let policy = Policy {
        target: "integration".into(),
        remote: None,
        check: vec!["true".into()],
    };
    let params = json!({"target":"integration","base":base});
    let results = json!({"issue_a":{"state":"succeeded","outputs":{"round_0":{"verdict":"pass","reviewed_sha":sha}}}});
    let gate = std::sync::Barrier::new(2);
    let run = |id| {
        gate.wait();
        merge(root, &policy, &params, &results, id)
    };
    let pair = std::thread::scope(|s| {
        let a = s.spawn(|| run("first"));
        [run("second"), a.join().unwrap()]
    });
    let winners: Vec<_> = pair.into_iter().flatten().collect();
    assert_eq!(winners.len(), 1);
    assert_eq!(Repo(root).read("integration")?.unwrap(), winners[0]["sha"]);
    Ok(())
}
