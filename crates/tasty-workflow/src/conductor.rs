//! Compile an issue lane into an inspectable, replayable placement plan.
use super::*;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Lane {
    key: String,
    repo: PathBuf,
    nodes: BTreeMap<String, Endpoint>,
    target: String,
    issues: Vec<Issue>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Issue {
    id: String,
    implement: String,
    review: String,
    #[serde(default = "empty")]
    resources: Value,
}

pub(super) fn compile(lane: Lane) -> Result<Plan> {
    let repo = Repo(&lane.repo);
    let base = repo
        .read(&lane.target)?
        .context("missing integration branch")?;
    let mut jobs = vec![];
    let mut reviews = vec![];
    for issue in lane.issues {
        ensure!(
            !issue.id.is_empty()
                && issue
                    .id
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c)),
            "invalid issue id"
        );
        let id = format!("issue-{}", issue.id);
        let review = format!("review-{}", issue.id);
        jobs.push(serde_json::from_value(
            json!({"id":id,"recipe":issue.implement,
            "resources":issue.resources,"publish":format!("work/{id}")}),
        )?);
        jobs.push(serde_json::from_value(
            json!({"id":review,"recipe":issue.review,
            "source":id,"needs":[id],"resources":issue.resources}),
        )?);
        reviews.push(review);
    }
    jobs.push(serde_json::from_value(
        json!({"id":"merge","needs":reviews,
        "merge":{"target":lane.target,"reviews":reviews}}),
    )?);
    let plan = Plan {
        key: lane.key,
        repo: lane.repo,
        nodes: lane.nodes,
        base,
        jobs,
    };
    plan.validate()?;
    Ok(plan)
}
