//! Jobs of a CI system that may plan, without a key that somebody keeps there.
use serde::{Deserialize, Serialize};

/// Who runs the jobs, and so what its tokens say about them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Forge {
    GitHub,
    GitLab,
}
/// Where GitHub's tokens come from, for all of github.com.
pub const GITHUB: &str = "https://token.actions.githubusercontent.com";

/// Every condition has to be met.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    pub name: String,
    pub forge: Forge,
    /// Who signs the tokens: `https://gitlab.example.com`, or `GITHUB`.
    pub issuer: String,
    /// `acme/shop`, for people. What counts is the number, because a name can be given up and taken by others.
    pub project: String,
    pub number: u64,
    /// `pull_request`, or `merge_request_event` at GitLab.
    pub event: Option<String>,
    /// The branch that the job runs for. For a pull request: the one that it wants to go into.
    pub branch: Option<String>,
    pub environment: Option<String>,
    /// Only for branches that the forge protects.
    pub protected: bool,
    /// Files may be planned for targets in these, and below them.
    pub namespaces: Vec<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleView {
    pub rule: Rule,
    pub by: String,
    pub since: u64,
    /// When a job came last, and which one. Zero: never.
    pub last: u64,
    pub last_job: String,
}
/// For whom a token is made. GitHub makes one for each job that asks, so the key of the job is in it, and nobody else
/// can use the token. GitLab wants to know it when the pipeline is written.
pub fn audience(forge: Forge, installation: &str, fingerprint: &str) -> String {
    match forge {
        Forge::GitHub => format!("kermanich:{installation}:{fingerprint}"),
        Forge::GitLab => format!("kermanich:{installation}"),
    }
}
