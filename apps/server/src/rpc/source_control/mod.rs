//! Source control RPCs: repositories, sign-in and project clones
//! (`repositories`), pull requests (`pull_requests`, answered from GitHub by
//! `github` and from GitLab by `gitlab` with the records of
//! `pull_request_records` and the failures of `pull_request_failure`; review
//! guides in `review_guides`) and the pull request side of git (`git_workflow`).

pub(crate) mod git_workflow;
pub(crate) mod pull_requests;
mod repositories;
pub(crate) use repositories::forget_clone;
pub(crate) mod review_guides;
mod reviews;

use crate::state::ConnCtx;
pub(crate) use domovoi_forge::{github, gitlab, pull_request_failure, pull_request_records};
use domovoi_rpc::Router;

pub fn register(r: Router<ConnCtx>) -> Router<ConnCtx> {
    let r = repositories::register(r);
    let r = pull_requests::register(r);
    let r = reviews::register(r);
    git_workflow::register(r)
}
