use super::*;

#[derive(Serialize, Deserialize)]
struct Journal {
    fingerprint: String,
    cancelled: bool,
    jobs: BTreeMap<String, Record>,
}

impl Plan {
    pub(super) fn validate(&self) -> Result<()> {
        ensure!(
            !self.key.is_empty()
                && !self.key.contains('\0')
                && self.repo.is_absolute()
                && !self.jobs.is_empty(),
            "invalid workflow"
        );
        oid(&self.base)?;
        let mut prior: BTreeMap<String, &Job> = BTreeMap::new();
        for job in &self.jobs {
            ensure!(
                !job.id.is_empty() && !job.id.contains('\0') && !prior.contains_key(&job.id),
                "duplicate or empty job"
            );
            for dep in &job.needs {
                ensure!(
                    prior.contains_key(dep),
                    "unknown or forward dependency {dep}"
                );
            }
            for dep in job.source.iter().chain(&job.session_from) {
                ensure!(job.needs.contains(dep), "undeclared dependency {dep}");
            }
            parse_request(&job.resources).map_err(anyhow::Error::msg)?;
            if let Some(m) = &job.merge {
                ensure!(
                    job.recipe.is_none() && job.publish.is_none() && !m.reviews.is_empty(),
                    "invalid merge"
                );
                for review in &m.reviews {
                    ensure!(job.needs.contains(review), "missing review dependency");
                    let check: &Job = prior[review];
                    let src = check.source.as_ref().context("review has no input")?;
                    ensure!(
                        check.publish.is_none() && prior[src].publish.is_some(),
                        "review must check a published commit"
                    );
                }
            } else {
                ensure!(job.recipe.is_some(), "missing recipe");
            }
            prior.insert(job.id.clone(), job);
        }
        Ok(())
    }
    fn key(&self, job: &Job) -> String {
        digest(format!("{}\0{}", self.key, job.id).as_bytes())
    }
    fn device(&self, node: &str) -> Option<&str> {
        self.nodes
            .get(node)?
            .link
            .as_ref()
            .map(|l| l.device.as_str())
    }
    fn call(&self, node: &str, key: &str, request: Request) -> Result<Reply> {
        send(
            self.nodes.get(node).context("workflow node unavailable")?,
            &Message {
                node: node.into(),
                key: key.into(),
                request,
            },
        )
    }
    fn placement(&self, job: &Job, state: &Journal) -> Result<Request> {
        let sha = job.source.as_ref().map_or(Ok(self.base.clone()), |s| {
            state.jobs[s].sha.clone().context("missing source SHA")
        })?;
        let session = job
            .session_from
            .as_ref()
            .map(|s| state.jobs[s].session.clone().context("session unavailable"))
            .transpose()?;
        Ok(Request::Place {
            feedback: job
                .source
                .as_ref()
                .and_then(|src| state.jobs[src].feedback.clone())
                .map(Box::new),
            queue: state.jobs[&job.id].queue,
            recipe: job.recipe.clone().context("recipe")?,
            resources: job.resources.clone(),
            pack: STANDARD.encode(Repo(&self.repo).export(&self.base, &sha)?),
            base: self.base.clone(),
            sha,
            session: session.map(Box::new),
            publish: job.publish.is_some(),
        })
    }
    fn select(
        &self,
        job: &Job,
        state: &Journal,
    ) -> Result<Result<String, (State, Option<String>)>> {
        let amount = parse_request(&job.resources).map_err(anyhow::Error::msg)?;
        let mut reason = State::NoCandidate;
        let mut last_error = None;
        let mut wait_at = None;
        let mut nodes = self.nodes.keys().collect::<Vec<_>>();
        nodes.sort_by_key(|node| state.jobs[&job.id].declined.as_ref() == Some(*node));
        for node in nodes {
            if let Some(src) = &job.session_from
                && (state.jobs[src].node.as_ref() != Some(node)
                    || state.jobs[src].device.as_deref() != self.device(node))
            {
                continue;
            }
            let probe = self.call(node, "", Request::Probe);
            let Ok(Reply::Capabilities {
                labels,
                recipes,
                budget,
                used,
            }) = probe
            else {
                if !matches!(reason, State::Busy) {
                    reason = State::Unreachable;
                    last_error = probe.err().map(|e| format!("{node}: {e:#}"));
                }
                continue;
            };
            if !job.labels.iter().all(|l| labels.contains(l))
                || !recipes.contains(job.recipe.as_ref().context("recipe")?)
            {
                continue;
            }
            match capacity(budget, used, amount) {
                None => return Ok(Ok(node.clone())),
                Some(Reply::Busy) => {
                    reason = State::Busy;
                    if wait_at.is_none() {
                        wait_at = Some(node.clone());
                    }
                }
                _ => {}
            }
        }
        // A second pass with no free alternative joins one node's existing
        // protection queue. Further polls keep that node and its original age.
        if matches!(state.jobs[&job.id].state, State::Busy)
            && let Some(node) = wait_at
        {
            return Ok(Ok(node));
        }
        Ok(Err((reason, last_error)))
    }
}

fn handoff(
    plan: &Plan,
    job: &Job,
    state: &Journal,
    r: &Record,
    pack: Option<String>,
) -> Result<()> {
    let repo = Repo(&plan.repo);
    let input = job.source.as_ref().map_or(Ok(plan.base.as_str()), |s| {
        state.jobs[s].sha.as_deref().context("source SHA")
    })?;
    let tip = r.sha.as_deref().context("missing SHA")?;
    if let Some(branch) = &job.publish {
        repo.import(input, tip, &STANDARD.decode(pack.context("missing pack")?)?)?;
        let old = repo.read(branch)?;
        ensure!(
            old.is_none() || old.as_deref() == Some(input) || old.as_deref() == Some(tip),
            "destination changed"
        );
        repo.accept(branch, old.as_deref(), tip, &[])?;
    } else {
        ensure!(tip == input, "wrong SHA")
    }
    Ok(())
}

fn merge(plan: &Plan, job: &Job, m: &Merge, state: &mut Journal, path: &Path) -> Result<()> {
    let repo = Repo(&plan.repo);
    let mut pins = vec![];
    for review in &m.reviews {
        let check = plan
            .jobs
            .iter()
            .find(|j| &j.id == review)
            .context("review")?;
        let source = check.source.as_ref().context("review source")?;
        let branch = plan
            .jobs
            .iter()
            .find(|j| &j.id == source)
            .and_then(|j| j.publish.as_deref())
            .context("source branch")?;
        let sha = state.jobs[review].sha.clone().context("review SHA")?;
        ensure!(
            state.jobs[source].sha.as_ref() == Some(&sha),
            "review mismatch"
        );
        pins.push((branch, sha));
    }
    let pins: Vec<_> = pins
        .iter()
        .map(|(name, sha)| (*name, sha.as_str()))
        .collect();
    let tip = if let Some(sha) = &state.jobs[&job.id].sha {
        sha.clone()
    } else {
        let mut tip = plan.base.clone();
        for (_, sha) in &pins {
            tip = repo.merge(&tip, sha)?;
        }
        state.jobs.get_mut(&job.id).context("merge job")?.sha = Some(tip.clone());
        save(path, state)?;
        tip
    };
    if repo.read(&m.target)?.as_ref() != Some(&tip) {
        repo.accept(&m.target, Some(&plan.base), &tip, &pins)?;
    }
    state.jobs.get_mut(&job.id).context("merge job")?.state = State::Succeeded;
    Ok(())
}

fn reconcile(plan: &Plan, job: &Job, state: &mut Journal, path: &Path) -> Result<()> {
    let mut r = state.jobs[&job.id].clone();
    let mut key = plan.key(job);
    if r.proposal != 0 {
        key = digest(format!("{key}:{}", r.proposal).as_bytes());
    }
    let node = if let Some(node) = &r.node {
        ensure!(
            r.device.as_deref() == plan.device(node),
            "pinned workflow device unavailable"
        );
        node.clone()
    } else {
        match plan.select(job, state)? {
            Ok(node) => {
                r.queue = matches!(r.state, State::Busy)
                    && r.declined.as_ref().is_none_or(|d| d == &node);
                r.device = plan.device(&node).map(str::to_owned);
                r.node = Some(node.clone());
                r.state = State::Unknown;
                state.jobs.insert(job.id.clone(), r.clone());
                save(path, state)?;
                node
            }
            Err((reason, error)) => {
                r.error = error;
                r.declined = None;
                r.state = reason;
                state.jobs.insert(job.id.clone(), r);
                return Ok(());
            }
        }
    };
    let mut reply = plan.call(
        &node,
        &key,
        if state.cancelled {
            Request::Cancel
        } else {
            Request::Poll
        },
    )?;
    if matches!(reply, Reply::Missing) {
        ensure!(r.run.is_none() && !state.cancelled, "lost receipt");
        reply = match plan.placement(job, state) {
            Ok(req) => plan.call(&node, &key, req)?,
            Err(e) => Reply::Rejected {
                reason: e.to_string(),
            },
        };
    }
    match reply {
        Reply::Report { mut record, pack } => {
            ensure!(r.run.is_none() || r.run == record.run, "run changed");
            record.proposal = r.proposal;
            record.device = r.device;
            record.node = Some(node);
            if state.cancelled && matches!(record.state, State::Succeeded) {
                record.state = State::Cancelled;
            }
            if matches!(record.state, State::Succeeded)
                && let Err(e) = handoff(plan, job, state, &record, pack)
            {
                record.state = State::Failed;
                record.error = Some(e.to_string());
            }
            r = *record;
        }
        Reply::Busy | Reply::NoCandidate => {
            ensure!(r.run.is_none(), "lost acceptance");
            r = Record {
                proposal: r
                    .proposal
                    .checked_add(1)
                    .context("too many placement refusals")?,
                declined: Some(node),
                state: if matches!(reply, Reply::Busy) {
                    State::Busy
                } else {
                    State::NoCandidate
                },
                ..Record::default()
            };
        }
        Reply::Rejected { reason } => {
            r.state = State::Failed;
            r.error = Some(reason);
        }
        _ => bail!("invalid worker reply"),
    }
    state.jobs.insert(job.id.clone(), r);
    Ok(())
}

fn step(plan: &Plan, state: &mut Journal, path: &Path) -> Result<()> {
    for job in &plan.jobs {
        let mut r = state.jobs[&job.id].clone();
        if r.state.done() {
            continue;
        }
        if state.cancelled && r.node.is_none() {
            r.state = State::Cancelled;
        } else if job.needs.iter().any(|id| !state.jobs[id].state.done()) {
            continue;
        } else if job
            .needs
            .iter()
            .any(|id| !matches!(state.jobs[id].state, State::Succeeded))
        {
            r.state = State::Skipped;
        } else {
            let result = match &job.merge {
                Some(m) => merge(plan, job, m, state, path),
                None => reconcile(plan, job, state, path),
            };
            if let Err(e) = result {
                r = state.jobs[&job.id].clone();
                r.state = if job.merge.is_some() {
                    State::Failed
                } else {
                    State::Unknown
                };
                r.error = Some(e.to_string());
            } else {
                r = state.jobs[&job.id].clone();
            }
        }
        state.jobs.insert(job.id.clone(), r);
        save(path, state)?;
    }
    Ok(())
}
fn journal(plan: &Plan) -> Result<PathBuf> {
    let dir = plan.repo.join(".git").join("tasty-workflows");
    ensure!(
        plan.repo.join(".git").is_dir(),
        "central repo must be a primary checkout"
    );
    fs::create_dir_all(&dir)?;
    Ok(dir.join(digest(plan.key.as_bytes())).with_extension("json"))
}
pub fn run(file: &Path, wait: bool, cancel: bool, mut output: impl std::io::Write) -> Result<()> {
    let plan: Plan = load(file)?;
    plan.validate()?;
    let path = journal(&plan)?;
    let fingerprint = digest(&serde_json::to_vec(&plan)?);
    loop {
        let guard = lock(&path)?;
        let mut state: Journal = if path.try_exists()? {
            load(&path)?
        } else {
            ensure!(!cancel, "unknown workflow");
            Journal {
                fingerprint: fingerprint.clone(),
                cancelled: false,
                jobs: plan
                    .jobs
                    .iter()
                    .map(|j| (j.id.clone(), Record::default()))
                    .collect(),
            }
        };
        ensure!(
            state.fingerprint == fingerprint,
            "plan changed under the same key"
        );
        state.cancelled |= cancel;
        save(&path, &state)?;
        step(&plan, &mut state, &path)?;
        drop(guard);
        writeln!(output, "{}", serde_json::to_string(&state)?)?;
        if state.jobs.values().all(|r| r.state.done()) {
            ensure!(
                cancel
                    || state
                        .jobs
                        .values()
                        .all(|r| matches!(r.state, State::Succeeded)),
                "workflow did not succeed"
            );
            return Ok(());
        }
        if !wait {
            return Ok(());
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}
pub fn status(file: &Path, mut output: impl std::io::Write) -> Result<()> {
    let plan = load(file)?;
    writeln!(output, "{}", fs::read_to_string(journal(&plan)?)?)?;
    Ok(())
}
pub(super) fn nodes(plan: Plan, mut output: impl std::io::Write) -> Result<()> {
    for node in plan.nodes.keys() {
        let response = match plan.call(node, "", Request::Probe) {
            Ok(reply) => serde_json::to_value(reply)?,
            Err(e) => json!({"error":e.to_string()}),
        };
        writeln!(output, "{}", json!({"node":node,"response":response}))?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;

/// One runner poll. The parent task already owns dependencies and retries.
pub(super) fn advance(plan: &Plan, input: Option<Record>, cancel: bool) -> Result<Record> {
    let path = journal(plan)?;
    let _guard = lock(&path)?;
    // The pool can change while this attempt waits. Once a request may have
    // reached a worker, the journal pins its device until an explicit refusal.
    let fingerprint = digest(&serde_json::to_vec(&(
        &plan.key, &plan.repo, &plan.base, &plan.jobs, &input,
    ))?);
    let mut state: Journal = if path.try_exists()? {
        load(&path)?
    } else {
        let mut jobs = BTreeMap::from([("execute".into(), Record::default())]);
        if let Some(record) = input {
            jobs.insert("input".into(), record);
        }
        Journal {
            fingerprint: fingerprint.clone(),
            cancelled: false,
            jobs,
        }
    };
    ensure!(
        state.fingerprint == fingerprint,
        "different placement for this attempt"
    );
    state.cancelled |= cancel;
    save(&path, &state)?;
    step(plan, &mut state, &path)?;
    state.jobs.remove("execute").context("missing task record")
}
