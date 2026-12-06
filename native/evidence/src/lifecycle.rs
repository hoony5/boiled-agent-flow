//! Pure task lifecycle rules. All authorization, readiness and evidence are host inputs.
use crate::common::*;
use serde::{Deserialize, Serialize};
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Sleeping,
    Ready,
    Running,
    Paused,
    Blocked,
    Submitted,
    Verified,
}
#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Enable,
    Disable,
    Start,
    Pause,
    Resume,
    Block,
    Retry,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub action: Action,
    pub status: Status,
    pub enabled: bool,
    pub attempts: u64,
    pub max_attempts: u64,
    pub ready: bool,
    pub blocked: Vec<String>,
    pub managed_active_relay: bool,
}
#[derive(Serialize)]
pub struct Output {
    status: Status,
    enabled: bool,
    attempts: u64,
}
impl Input {
    fn ready(&self, reason: &str) -> Result<()> {
        require(self.ready, &format!("{reason}:{}", self.blocked.join(",")))
    }
    fn budget(&self) -> Result<()> {
        require(
            self.attempts < self.max_attempts,
            "attempt_budget_exhausted",
        )
    }
}
pub fn transition(i: Input) -> Result<Output> {
    use Status::*;
    let mut out = Output {
        status: i.status,
        enabled: i.enabled,
        attempts: i.attempts,
    };
    match i.action {
        Action::Enable => {
            require(
                !matches!(i.status, Verified | Submitted | Running),
                "cannot_enable_final_or_running_task",
            )?;
            out.enabled = true;
            if matches!(i.status, Sleeping | Ready) {
                out.status = if i.ready { Ready } else { Sleeping };
            }
        }
        Action::Disable => {
            require(
                !matches!(i.status, Verified | Submitted),
                "cannot_disable_submitted_or_verified_task",
            )?;
            require(
                !i.managed_active_relay,
                "managed_active_relay_requires_verified_stop",
            )?;
            out.enabled = false;
            out.status = if matches!(i.status, Running | Paused) {
                Paused
            } else {
                Sleeping
            };
        }
        Action::Start => {
            require(
                matches!(i.status, Ready | Sleeping),
                "start_requires_ready_task",
            )?;
            i.ready("task_not_ready")?;
            i.budget()?;
            out.attempts = i
                .attempts
                .checked_add(1)
                .ok_or("attempt_budget_exhausted")?;
            out.status = Running;
        }
        Action::Pause => {
            require(i.status == Running, "pause_requires_running_task")?;
            out.status = Paused;
        }
        Action::Resume => {
            require(
                i.status == Paused && i.enabled,
                "resume_requires_enabled_paused_task",
            )?;
            i.ready("resume_dependency_blocked")?;
            out.status = Running;
        }
        Action::Block => {
            require(
                matches!(i.status, Running | Paused | Ready),
                "block_requires_active_or_ready_task",
            )?;
            out.status = Blocked;
        }
        Action::Retry => {
            require(
                i.status == Blocked && i.enabled,
                "retry_requires_enabled_blocked_task",
            )?;
            i.budget()?;
            i.ready("retry_dependency_blocked")?;
            out.status = Ready;
        }
    }
    Ok(out)
}
