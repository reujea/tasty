use super::*;

#[test]
fn only_the_returned_surface_on_the_original_node_can_resume() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let origin = digest(b"open");
    let path = root.join(&origin);
    fs::create_dir(&path)?;
    for args in [
        &["init", "-q"][..],
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "commit",
            "--allow-empty",
            "-qm",
            "start",
        ],
    ] {
        ensure!(
            Command::new("git")
                .current_dir(&path)
                .args(args)
                .status()?
                .success(),
            "git setup"
        );
    }
    let sha = Repo(&path).head()?;
    let cfg: Config = serde_json::from_value(json!({"node":"host","enabled":true,"workspace":7,
        "labels":[],"tasty":"unused","home":root,"repo":root,"root":root,
        "recipes":{"fix":{"command":{"kind":"agent","provider":"codex","instruction":"review"}}}}))?;
    let session = Session {
        node: "host".into(),
        provider: "codex".into(),
        surface_id: 42,
        origin: origin.clone(),
    };
    let outcome = Record {
        state: State::Succeeded,
        run: Some("w:example".into()),
        session: Some(session.clone()),
        ..Record::default()
    };
    save(&path.with_extension("result"), &outcome)?;
    save(
        &path.with_extension("json"),
        &Receipt {
            workspace: 7,
            input: sha.clone(),
            publish: false,
            spec: Value::Null,
            run: outcome.run,
            cancelled: false,
            session: None,
            origin,
        },
    )?;
    let place = |s| {
        cfg.prepare(
            &digest(b"fix"),
            Request::Place {
                recipe: "fix".into(),
                resources: empty(),
                base: sha.clone(),
                sha: sha.clone(),
                pack: String::new(),
                session: Some(Box::new(s)),
                publish: false,
            },
        )
    };
    let receipt = place(session.clone())?;
    assert_eq!(
        receipt.spec["jobs"][0]["graph"]["tasks"][0]["command"]["session"],
        json!({"kind":"existing","surface_id":42})
    );
    assert!(
        place(Session {
            surface_id: 43,
            ..session.clone()
        })
        .is_err()
    );
    assert!(
        place(Session {
            node: "foreign".into(),
            ..session
        })
        .is_err()
    );
    Ok(())
}
