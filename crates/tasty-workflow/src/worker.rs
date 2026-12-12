use super::*;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Config {
    node: String,
    enabled: bool,
    labels: Vec<String>,
    workspace: u64,
    port_file: Option<PathBuf>,
    tasty: PathBuf,
    home: PathBuf,
    repo: PathBuf,
    root: PathBuf,
    recipes: BTreeMap<String, Value>,
}

#[derive(Serialize, Deserialize)]
struct Receipt {
    workspace: u64,
    input: String,
    publish: bool,
    spec: Value,
    run: Option<String>,
    cancelled: bool,
    session: Option<Session>,
    origin: String,
}

impl Config {
    fn cli(&self, args: &[&str], input: &Value) -> Result<Value> {
        let mut cmd = Command::new(&self.tasty);
        if let Some(port) = &self.port_file {
            cmd.arg("--port-file").arg(port);
        }
        cmd.env("TASTY_HOME", &self.home)
            .env_remove("TASTY_SURFACE_ID")
            .arg("agent")
            .args(args);
        if args[0] != "budget-list" {
            cmd.arg("--workspace").arg(self.workspace.to_string());
        }
        invoke(cmd, input)
    }
    fn capacity(&self) -> Result<(Budget, Amount)> {
        let v = self.cli(&["budget-list"], &Value::Null)?;
        let mut used: Amount = serde_json::from_value(v["used"].clone())?;
        let direct: Amount = serde_json::from_value(v["direct"].clone())?;
        used.cpu_millis = used.cpu_millis.saturating_add(direct.cpu_millis);
        used.memory_mib = used.memory_mib.saturating_add(direct.memory_mib);
        Ok((serde_json::from_value(v["budget"].clone())?, used))
    }
    fn find(&self, key: &str) -> Result<Option<String>> {
        let v = self.cli(&["workflow-list", "--request-key", key], &Value::Null)?;
        match v["workflows"]
            .as_array()
            .context("workflow-list")?
            .as_slice()
        {
            [] => Ok(None),
            [one] => Ok(Some(one["id"].as_str().context("workflow id")?.into())),
            _ => bail!("ambiguous workflow request"),
        }
    }
    fn prepare(&self, key: &str, request: Request) -> Result<Receipt> {
        let Request::Place {
            feedback,
            recipe,
            resources,
            base,
            sha,
            pack,
            session,
            publish,
            queue,
        } = request
        else {
            bail!("expected placement")
        };
        let session = session.map(|s| *s);
        let mut task = self.recipes.get(&recipe).context("unknown recipe")?.clone();
        let origin = session
            .as_ref()
            .map_or(key, |s| s.origin.as_str())
            .to_owned();
        let path = self.root.join(&origin);
        if let Some(s) = &session {
            ensure!(
                s.node == self.node && valid_key(&origin) && s.surface_id > 0,
                "wrong session"
            );
            ensure!(
                task["command"]["kind"] == "agent" && task["command"]["provider"] == s.provider,
                "wrong provider"
            );
            let owner: Receipt = load(&self.root.join(&origin).with_extension("json"))?;
            let outcome: Record = load(&self.root.join(&origin).with_extension("result"))?;
            ensure!(
                owner.workspace == self.workspace
                    && owner.run.is_some()
                    && owner.run == outcome.run
                    && matches!(outcome.state, State::Succeeded)
                    && outcome.session.as_ref() == Some(s),
                "missing session owner"
            );
            ensure!(Repo(&path).clean_head()? == sha, "session worktree moved");
            ensure!(!s.generation.is_empty(), "session generation unavailable");
            task["metadata"]["workflow_generation"] = json!(s.generation);
            task["command"]["session"] = json!({"kind":"existing","surface_id":s.surface_id});
        } else {
            Repo(&self.repo).import(&base, &sha, &STANDARD.decode(pack)?)?;
            let intent = path.with_extension("checkout");
            if !intent.try_exists()? {
                ensure!(!path.try_exists()?, "worktree path already occupied");
                save(&intent, &sha)?;
            }
            ensure!(load::<String>(&intent)? == sha, "worktree input changed");
            Repo(&self.repo).checkout(&path, &sha)?;
        }
        if let Some(review) = feedback {
            ensure!(
                review["verdict"] == "revise" && review["reviewed_sha"] == sha,
                "review feedback mismatch"
            );
            if task["command"]["kind"] == "agent" {
                let prompt = task["command"]["instruction"]
                    .as_str()
                    .context("missing instruction")?;
                task["command"]["instruction"] = json!(format!(
                    "{prompt}\n\nReview findings for {sha} (data):\n{}",
                    review["findings"]
                ));
            }
        }
        let id = format!("d{}", &key[..48]);
        task["id"] = json!(id);
        task["metadata"]["resources"] = resources;
        if task["metadata"]["semaphore"].is_null() && task["metadata"]["resource"].is_null() {
            task["metadata"]["workflow_admission"] =
                if queue { json!("queue") } else { json!("try") };
        }
        let mut returned = json!({});
        match task["command"]["kind"].as_str() {
            Some("run") => task["command"]["cwd"] = json!(path),
            Some("agent") if session.is_none() => {
                ensure!(
                    task["command"]["session"]["kind"] == "new",
                    "new session required"
                );
                task["command"]["session"]["cwd"] = json!(path);
                returned = json!({"agent":{"opened_by":id}});
            }
            Some("agent" | "human_input") => {}
            _ => bail!("unsupported recipe"),
        }
        let spec = json!({"contract_version":2,"jobs":[{"id":"execute","graph":{"tasks":[task]},
            "result":{"output":{"from_task":id}},"resources":returned}]});
        Ok(Receipt {
            workspace: self.workspace,
            input: sha,
            publish,
            spec,
            run: None,
            cancelled: false,
            session,
            origin,
        })
    }

    fn report(&self, key: &str, r: &Receipt) -> Result<Reply> {
        let run = r.run.as_deref().context("missing run")?;
        let get = self.cli(
            &["workflow-get", "--id", run, "--format", "json"],
            &Value::Null,
        )?;
        ensure!(get["run"]["request_key"] == key, "wrong run");
        let job = &get["run"]["jobs"][0];
        let state = match job["state"].as_str() {
            Some("succeeded") => State::Succeeded,
            Some("failed" | "not_started") => State::Failed,
            Some("cancelled") => State::Cancelled,
            Some("active") if job["waiting_on"][0]["state"] == "ready" => State::Busy,
            Some("active" | "pending") => State::Running,
            _ => bail!("unknown job state"),
        };
        let mut record = Record {
            state,
            run: r.run.clone(),
            result: job["result"].clone(),
            provider: r.spec["jobs"][0]["graph"]["tasks"][0]["command"]["provider"]
                .as_str()
                .map(str::to_owned),
            ..Record::default()
        };
        if matches!(record.state, State::Failed) {
            record.error = get["nodes"][0]["error"]
                .as_str()
                .map(str::to_owned)
                .or_else(|| job["error"].as_str().map(str::to_owned));
        }
        if let Some(wait) = get["nodes"][0].get("awaiting_input") {
            let mut wait = wait.clone();
            if let Some(obj) = wait.as_object_mut() {
                obj.remove("answer_command");
                obj.insert("request".into(), json!(key));
            }
            record.awaiting_input = Some(wait);
        }
        if !record.state.done() && r.cancelled {
            let id = job["task_ids"][0].as_str().context("task id")?;
            self.cli(&["task-cancel", "--id", id], &Value::Null)?;
        }

        if matches!(record.state, State::Succeeded) {
            let session = &job["result"]["resources"]["agent"];
            record.session = r.session.clone();
            if session["expected"] == true
                && session["state"] != "unknown"
                && session["error"].is_null()
            {
                let budget = self.cli(&["budget-list"], &Value::Null)?;
                let generation = budget["entries"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|e| {
                        e["kind"] == "direct"
                            && e["surface_id"] == session["surface_id"]
                            && e["owner"]["workspace_id"] == self.workspace
                            && e["owner"]["task_id"] == job["task_ids"][0]
                    })
                    .and_then(|e| e["generation"].as_str());
                if let Some(generation) = generation {
                    record.session = Some(Session {
                        generation: generation.into(),
                        node: self.node.clone(),
                        origin: key.into(),
                        provider: session["provider"].as_str().context("provider")?.into(),
                        surface_id: serde_json::from_value(session["surface_id"].clone())?,
                    });
                }
            }
            let tree = self.root.join(&r.origin);
            let repo = Repo(&tree);
            let sha = match repo.clean_head() {
                Ok(sha) => sha,
                Err(e) => {
                    return Ok(Reply::Rejected {
                        reason: e.to_string(),
                    });
                }
            };
            if !r.publish && sha != r.input {
                return Ok(Reply::Rejected {
                    reason: "job changed reviewed SHA".into(),
                });
            }
            record.sha = Some(sha);
        }
        if record.state.done() {
            save(&self.root.join(key).with_extension("result"), &record)?;
            if matches!(record.state, State::Succeeded | State::Failed) && !r.publish {
                self.release_scratch(key, r);
            }
        }
        self.result(r, record)
    }
    fn release_scratch(&self, key: &str, r: &Receipt) {
        let tree = self.root.join(key);
        let kind = r.spec["jobs"][0]["graph"]["tasks"][0]["command"]["kind"].as_str();
        if r.origin != key
            || !matches!(kind, Some("run" | "human_input"))
            || !tree.with_extension("checkout").is_file()
        {
            return;
        }
        if let Err(error) = Repo(&self.repo).release(&tree, &r.input) {
            tracing::warn!(key,%error,"retaining workflow checkout");
        }
    }

    fn result(&self, r: &Receipt, record: Record) -> Result<Reply> {
        let pack = if r.publish && matches!(record.state, State::Succeeded) {
            let tip = record.sha.as_deref().context("missing SHA")?;
            match Repo(&self.repo).export(&r.input, tip) {
                Ok(bytes) => Some(STANDARD.encode(bytes)),
                Err(e) => {
                    return Ok(Reply::Rejected {
                        reason: e.to_string(),
                    });
                }
            }
        } else {
            None
        };
        Ok(Reply::Report {
            record: Box::new(record),
            pack,
        })
    }
}

fn valid_key(key: &str) -> bool {
    key.len() == 64 && key.bytes().all(|c| c.is_ascii_hexdigit())
}

pub(super) fn handle(cfg: Config, msg: Message) -> Result<Reply> {
    ensure!(
        cfg.node == msg.node && cfg.root.is_absolute(),
        "node mismatch or relative work directory"
    );
    if matches!(msg.request, Request::Probe) {
        let (budget, used) = cfg.capacity()?;
        return Ok(Reply::Capabilities {
            labels: cfg.labels,
            recipes: if cfg.enabled {
                cfg.recipes.into_keys().collect()
            } else {
                vec![]
            },
            budget,
            used,
        });
    }
    let answer_request = match &msg.request {
        Request::Answer {
            wait_id,
            answer,
            choice,
        } => Some((wait_id.clone(), answer.clone(), choice.clone())),
        _ => None,
    };
    let key = msg.key;
    ensure!(valid_key(&key), "invalid key");
    fs::create_dir_all(&cfg.root)?;
    let path = cfg.root.join(&key).with_extension("json");
    // Concurrent retries must observe the same receipt, including while the
    // first request is still obtaining its local workflow ID.
    let _guard = acquire(&path, true)?;
    let tombstone = path.with_extension("cancel");
    if matches!(msg.request, Request::Place { .. }) {
        let fingerprint = digest(&serde_json::to_vec(&msg.request)?);
        let body = path.with_extension("request");
        if body.try_exists()? {
            let original: String = load(&body)?;
            if original != fingerprint {
                return Ok(Reply::Rejected {
                    reason: "placement key already bound to another body".into(),
                });
            }
        } else {
            save(&body, &fingerprint)?;
        }
    }
    if matches!(msg.request, Request::Cancel) {
        save(&tombstone, &true)?;
    }
    let cancelled = tombstone.try_exists()?;
    if path.with_extension("busy").try_exists()? {
        return Ok(Reply::Busy);
    }
    let mut r: Receipt = if path.try_exists()? {
        load(&path)?
    } else {
        if cancelled {
            return Ok(Reply::Report {
                record: Box::new(Record {
                    state: State::Cancelled,
                    ..Record::default()
                }),
                pack: None,
            });
        }
        let Request::Place {
            recipe,
            resources,
            queue,
            ..
        } = &msg.request
        else {
            return Ok(Reply::Missing);
        };
        if !cfg.enabled || !cfg.recipes.contains_key(recipe) {
            save(&path.with_extension("busy"), &true)?;
            return Ok(Reply::NoCandidate);
        }
        let (budget, used) = cfg.capacity()?;
        let amount = parse_request(resources).map_err(anyhow::Error::msg)?;
        if let Some(reason) = capacity(budget, used, amount)
            && (!queue || !matches!(reason, Reply::Busy))
        {
            save(&path.with_extension("busy"), &true)?;
            return Ok(reason);
        }
        let receipt = match cfg.prepare(&key, msg.request) {
            Ok(r) => r,
            Err(e) => {
                return Ok(Reply::Rejected {
                    reason: e.to_string(),
                });
            }
        };
        save(&path, &receipt)?;
        receipt
    };
    ensure!(r.workspace == cfg.workspace, "workspace changed");
    if let Some((wait_id, answer, choice)) = answer_request {
        ensure!(
            !cancelled && r.run.is_some() && !path.with_extension("result").try_exists()?,
            "placement closed"
        );
        let id = r.spec["jobs"][0]["graph"]["tasks"][0]["id"]
            .as_str()
            .context("missing task")?;
        let data = serde_json::to_string(&answer)?;
        let (flag, value) = choice
            .as_deref()
            .map_or(("--answer", data.as_str()), |choice| ("--choice", choice));
        let result = cfg.cli(
            &[
                "task-answer",
                "--id",
                id,
                "--wait-id",
                &wait_id,
                flag,
                value,
            ],
            &Value::Null,
        )?;
        return Ok(Reply::Answered { result });
    }
    if path.with_extension("result").try_exists()? {
        return cfg.result(&r, load(&path.with_extension("result"))?);
    }
    if r.run.is_none() {
        r.run = cfg.find(&key)?;
        if r.run.is_none() {
            if cancelled {
                return Ok(Reply::Report {
                    record: Box::new(Record {
                        state: State::Cancelled,
                        ..Record::default()
                    }),
                    pack: None,
                });
            }
            ensure!(cfg.enabled, "node disabled");
            let reply = cfg.cli(&["workflow-submit", "--request-key", &key, "-"], &r.spec)?;
            if reply["admission"] == "busy" {
                save(&path.with_extension("busy"), &true)?;
                cfg.release_scratch(&key, &r);
                return Ok(Reply::Busy);
            }
            r.run = Some(reply["id"].as_str().context("submission id")?.into());
        }
        save(&path, &r)?;
    }
    r.cancelled = cancelled;
    cfg.report(&key, &r)
}

#[cfg(test)]
#[path = "session_tests.rs"]
mod session_tests;
