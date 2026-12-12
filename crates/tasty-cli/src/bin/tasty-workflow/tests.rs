use super::*;

fn git(path: &Path, args: &[&str]) {
    let result = Command::new("git")
        .current_dir(path)
        .args(args)
        .output()
        .unwrap();
    assert!(result.status.success(), "{:?}", result);
}

fn init(path: &Path) -> String {
    git(path, &["init", "-q", "-b", "main"]);
    git(path, &["config", "user.name", "Workflow"]);
    git(path, &["config", "user.email", "workflow@example.invalid"]);
    git(path, &["commit", "--allow-empty", "-qm", "base"]);
    Repo(path).head().unwrap()
}

#[test]
fn budget_distinguishes_waiting_from_impossible() {
    let budget = Budget {
        cpu_millis: Some(1000),
        memory_mib: Some(1024),
    };
    let used = Amount {
        cpu_millis: 500,
        memory_mib: 512,
    };
    assert!(capacity(budget, used, used).is_none());
    assert!(matches!(
        capacity(
            budget,
            used,
            Amount {
                memory_mib: 513,
                ..used
            }
        ),
        Some(Reply::Busy)
    ));
    assert!(matches!(
        capacity(
            budget,
            used,
            Amount {
                cpu_millis: 1001,
                ..used
            }
        ),
        Some(Reply::NoCandidate)
    ));
}

#[test]
fn handoff_survives_producer_loss_and_rejects_wrong_sha() -> Result<()> {
    let d = tempfile::tempdir()?;
    let central = Repo(d.path());
    let base = init(d.path());
    let a = tempfile::tempdir()?;
    let b = tempfile::tempdir()?;
    for clone in [&a, &b] {
        git(
            d.path(),
            &["clone", "-q", ".", clone.path().to_str().unwrap()],
        );
    }
    git(
        a.path(),
        &[
            "-c",
            "user.name=A",
            "-c",
            "user.email=a@example.invalid",
            "commit",
            "--allow-empty",
            "-qm",
            "issue",
        ],
    );
    let tip = Repo(a.path()).head()?;
    let pack = Repo(a.path()).export(&base, &tip)?;
    drop(a);
    assert!(central.import(&base, &"1".repeat(40), &pack).is_err());
    central.import(&base, &tip, &pack)?;
    assert!(central.accept("main", Some(&base), &tip, &[]).is_err());
    central.accept("issue", None, &tip, &[])?;
    let consumer = Repo(b.path());
    consumer.import(&base, &tip, &central.export(&base, &tip)?)?;
    let tree = b.path().join("tree");
    consumer.checkout(&tree, &tip)?;
    assert_eq!(Repo(&tree).head()?, tip);
    Ok(())
}

#[test]
fn conductor_checks_review_and_target_in_one_transaction() -> Result<()> {
    let d = tempfile::tempdir()?;
    let repo = Repo(d.path());
    let base = init(d.path());
    git(d.path(), &["branch", "integration"]);
    git(d.path(), &["commit", "--allow-empty", "-qm", "issue"]);
    let reviewed = repo.head()?;
    git(d.path(), &["branch", "issue"]);
    git(
        d.path(),
        &["commit", "--allow-empty", "-qm", "after-review"],
    );
    let changed = repo.head()?;
    let plan: Plan = serde_json::from_value(
        json!({"key":"lane","base":base,"repo":d.path(),"nodes":{},"jobs":[
            {"id":"issue","recipe":"fix","publish":"issue"},
            {"id":"review","recipe":"check","needs":["issue"],"source":"issue"},
            {"id":"merge","needs":["review"],"merge":{"target":"integration","reviews":["review"]}}
        ]}),
    )?;
    plan.validate()?;
    let mut state = Journal {
        fingerprint: String::new(),
        cancelled: false,
        jobs: BTreeMap::new(),
    };
    for id in ["issue", "review"] {
        state.jobs.insert(
            id.into(),
            Record {
                state: State::Succeeded,
                sha: Some(reviewed.clone()),
                ..Record::default()
            },
        );
    }
    state.jobs.insert("merge".into(), Record::default());
    let path = journal(&plan)?;
    let j = &plan.jobs[2];
    let m = j.merge.as_ref().unwrap();
    repo.accept("issue", Some(&reviewed), &changed, &[])?;
    assert!(merge(&plan, j, m, &mut state, &path).is_err());
    assert_eq!(repo.read("integration")?, Some(base));
    git(d.path(), &["branch", "-f", "issue", &reviewed]);
    merge(&plan, j, m, &mut state, &path)?;
    let merged = repo.read("integration")?;
    assert_eq!(merged, state.jobs["merge"].sha);
    merge(&plan, j, m, &mut state, &path)?;
    assert_eq!(merged, repo.read("integration")?);
    Ok(())
}
