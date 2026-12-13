use super::*;
use crate::fixture::{git, init};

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
    assert!(
        central
            .import(&base, &tip, &central.export(&base, &base)?)
            .is_err()
    );
    assert!(
        central
            .import(&base, &tip, &pack[..pack.len() / 2])
            .is_err()
    );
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

#[test]
fn lost_ack_recovers_pinned_run_without_another_submission() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let dir = temp.path();
    let base = init(dir);
    let config = dir.join("local node.json");
    save(
        &config,
        &json!({"node":"b","enabled":false,"workspace":7,"labels":[],
        "tasty":"never-called","home":dir,"repo":dir,"root":dir,"recipes":{}}),
    )?;
    let plan: Plan = serde_json::from_value(json!({
        "repo":dir,"key":"replay","base":base,"nodes":{
            "a":{"host":"local","binary":"unused","config":"missing"},
            "b":{"host":"local","binary":"unused","config":config}
        },"jobs":[{"id":"check","recipe":"review"}]}))?;
    let file = dir.join("plan.json");
    save(&file, &plan)?;
    let key = plan.key(&plan.jobs[0]);
    let journal_path = journal(&plan)?;
    let accepted = Record {
        state: State::Succeeded,
        sha: Some(base),
        run: Some("w:1".into()),
        ..Record::default()
    };
    save(
        &dir.join(&key).with_extension("json"),
        &json!({"workspace":7,"input":accepted.sha,
        "publish":false,"spec":{},"run":"w:1","cancelled":false,"origin":key}),
    )?;
    save(&dir.join(&key).with_extension("result"), &accepted)?;
    let unknown = Record {
        state: State::Unknown,
        node: Some("b".into()),
        ..Record::default()
    };
    save(
        &journal_path,
        &Journal {
            fingerprint: digest(&serde_json::to_vec(&plan)?),
            cancelled: false,
            jobs: BTreeMap::from([("check".to_owned(), unknown)]),
        },
    )?;
    run(&file, false, false, std::io::sink())?;
    fs::remove_file(config)?;
    run(&file, false, false, std::io::sink())?;
    let recovered: Journal = load(&journal_path)?;
    assert_eq!(recovered.jobs["check"].run, accepted.run);
    assert_eq!(recovered.jobs["check"].node.as_deref(), Some("b"));
    let mut changed = plan;
    changed.jobs[0].recipe = Some("different".into());
    save(&file, &changed)?;
    assert!(run(&file, false, false, std::io::sink()).is_err());
    Ok(())
}

#[test]
fn cancellation_precedes_late_placement() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let dir = temp.path();
    let cfg = json!({"node":"a","enabled":true,"workspace":7,"labels":[],
        "tasty":"never-called","home":dir,"repo":dir,"root":dir,"recipes":{}});
    for request in [
        Request::Cancel,
        Request::Place {
            feedback: None,
            queue: false,
            recipe: "build".into(),
            resources: empty(),
            base: String::new(),
            sha: String::new(),
            pack: String::new(),
            session: None,
            publish: false,
        },
    ] {
        let reply = worker::handle(
            serde_json::from_value(cfg.clone())?,
            Message {
                node: "a".into(),
                key: digest(b"cancel"),
                request,
            },
        )?;
        assert!(matches!(
            reply,
            Reply::Report {record,..} if matches!(record.state,State::Cancelled)
        ));
    }
    Ok(())
}

#[test]
fn release_only_touches_clean_detached_trees_registered_to_the_owner() -> Result<()> {
    let d = tempfile::tempdir()?;
    let a = d.path().join("a");
    let b = d.path().join("b");
    let scratch = d.path().join("tree");
    fs::create_dir(&a)?;
    fs::create_dir(&b)?;
    let sha = init(&a);
    init(&b);
    Repo(&a).checkout(&scratch, &sha)?;
    assert!(Repo(&b).release(&scratch, &sha).is_err());
    fs::write(scratch.join("local"), "keep")?;
    assert!(Repo(&a).release(&scratch, &sha).is_err());
    assert_eq!(fs::read_to_string(scratch.join("local"))?, "keep");
    fs::remove_file(scratch.join("local"))?;
    Repo(&a).release(&scratch, &sha)?;
    assert!(!scratch.exists());
    assert_eq!(Repo(&a).head()?, sha);
    Ok(())
}

#[test]
fn reject_divergent_history_non_commit_and_changed_worktrees() -> Result<()> {
    let d = tempfile::tempdir()?;
    let root = d.path();
    let repo = Repo(root);
    let base = init(root);
    git(root, &["commit", "--allow-empty", "-qm", "first"]);
    let first = repo.head()?;
    repo.accept("topic", None, &base, &[])?;
    repo.accept("topic", Some(&base), &first, &[])?;
    git(root, &["switch", "-q", "-c", "other", &base]);
    git(root, &["commit", "--allow-empty", "-qm", "other"]);
    let other = repo.head()?;
    let pack = repo.export(&base, &other)?;
    assert!(repo.import(&first, &other, &pack).is_err());
    assert!(repo.import(&base, &first, &pack).is_err());
    let tree = String::from_utf8(
        Command::new("git")
            .current_dir(root)
            .args(["rev-parse", "HEAD^{tree}"])
            .output()?
            .stdout,
    )?;
    assert!(
        repo.import(tree.trim(), tree.trim(), &repo.export(&base, &base)?)
            .is_err()
    );
    assert!(repo.accept("topic", Some(&first), &other, &[]).is_err());
    assert!(repo.accept("topic", Some(&base), &other, &[]).is_err());
    assert_eq!(repo.read("topic")?, Some(first.clone()));
    let trees = tempfile::tempdir()?;
    let a = trees.path().join("a");
    let b = trees.path().join("b");
    std::thread::scope(|s| -> Result<()> {
        let x = s.spawn(|| repo.checkout(&a, &first));
        repo.checkout(&b, &first)?;
        x.join().unwrap()
    })?;
    assert!(repo.checkout(&a, &other).is_err());
    fs::write(a.join("local"), "kept")?;
    assert!(repo.checkout(&a, &first).is_err());
    repo.release(&b, &first)?;
    assert_eq!(fs::read_to_string(a.join("local"))?, "kept");
    Ok(())
}

#[test]
fn pool_updates_refresh_unassigned_attempts_but_never_replace_an_uncertain_device() -> Result<()> {
    let d = tempfile::tempdir()?;
    let root = d.path();
    let base = init(root);
    let mut plan: Plan = serde_json::from_value(json!({"key":"refresh","repo":root,
        "base":base,"nodes":{},"jobs":[{"id":"execute","recipe":"build"}]}))?;
    assert!(matches!(
        advance(&plan, None, false)?.state,
        State::NoCandidate
    ));
    let endpoint = |device: &str| {
        serde_json::from_value(
            json!({"link":{"device":device,"record":root.join("not-connected")}}),
        )
        .unwrap()
    };
    plan.nodes.insert("a".into(), endpoint("original"));
    assert!(matches!(
        advance(&plan, None, false)?.state,
        State::Unreachable
    ));
    let path = journal(&plan)?;
    let mut j: Journal = load(&path)?;
    let pinned = j.jobs.get_mut("execute").unwrap();
    pinned.node = Some("a".into());
    pinned.device = Some("original".into());
    pinned.state = State::Unknown;
    save(&path, &j)?;
    plan.nodes.insert("a".into(), endpoint("replacement"));
    plan.nodes.insert("b".into(), endpoint("spare"));
    for _ in 0..2 {
        let r = advance(&plan, None, false)?;
        assert!(matches!(r.state, State::Unknown));
        assert_eq!(
            r.error.as_deref(),
            Some("pinned workflow device unavailable")
        );
        assert_eq!(r.device.as_deref(), Some("original"));
        assert_eq!(r.node.as_deref(), Some("a"));
        plan.nodes.remove("a");
    }
    plan.jobs[0].recipe = Some("different".into());
    assert!(advance(&plan, None, false).is_err());
    Ok(())
}
