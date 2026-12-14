//! Runner errors.

use anomaly_target::TargetError;

/// Why a run refused to start or stopped with an error.
#[derive(Debug, thiserror::Error)]
pub enum RunnerError {
    /// `.env` is tracked by git.
    #[error("refusing to run: .env is tracked by git; remove it with `git rm --cached .env`")]
    EnvTracked,
    /// The target has no sentinel table.
    #[error("refusing to run: sentinel table missing; run `anomaly init` first")]
    NoSentinel,
    /// The period's budget is spent, or a hosted target has no budget.
    #[error("refusing to run: {0}")]
    Budget(String),
    /// The target does not support the requested level or an operation.
    #[error("unsupported by the target: {0}")]
    Unsupported(String),
    /// Adapter error.
    #[error(transparent)]
    Target(#[from] TargetError),
    /// File system error.
    #[error("i/o: {0}")]
    Io(String),
}
