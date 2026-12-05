// ==============================================================
// Name:    poll
// Goal:    Poll an asynchronous task until it ends. The overall
//          deadline is enforced by the caller (server::handle).
// Exports: PollState, poll_until, ERROR_GRACE
// ==============================================================

use std::future::Future;
use std::time::{Duration, Instant};

use crate::error::AppError;

/// State of a provider task after one check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PollState {
    Pending,
    /// Finished; holds the result image URL.
    Done(String),
    /// Finished with an error; holds the provider's message.
    Failed(String),
}

/// How long failed checks are tolerated since the last good one: a
/// short outage or rate limit must not lose a job already paid for.
pub const ERROR_GRACE: Duration = Duration::from_secs(30);

/// Calls `check` every `interval` until it returns Done or Failed.
///
/// Fails on Failed, or when every check failed for `error_grace`.
pub async fn poll_until<F, Fut>(
    interval: Duration,
    error_grace: Duration,
    mut check: F,
) -> Result<String, AppError>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<PollState, AppError>>,
{
    let mut last_good = Instant::now();
    let mut errors = 0u32;
    loop {
        tokio::time::sleep(interval).await;
        match check().await {
            Ok(PollState::Done(url)) => return Ok(url),
            Ok(PollState::Failed(msg)) => {
                return Err(AppError::Upstream(format!(
                    "the provider failed the job: {msg}"
                )));
            }
            Ok(PollState::Pending) => {
                last_good = Instant::now();
                errors = 0;
            }
            Err(err) => {
                errors += 1;
                tracing::warn!(attempt = errors, "status check failed: {err}");
                if last_good.elapsed() >= error_grace {
                    return Err(err);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    const TICK: Duration = Duration::from_millis(1);

    #[tokio::test]
    async fn returns_the_url_once_done() {
        let calls = AtomicU32::new(0);
        let url = poll_until(TICK, ERROR_GRACE, || async {
            if calls.fetch_add(1, Ordering::SeqCst) < 2 {
                Ok(PollState::Pending)
            } else {
                Ok(PollState::Done("u".into()))
            }
        })
        .await
        .unwrap();
        assert_eq!(url, "u");
        assert_eq!(calls.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn tolerates_errors_within_the_grace_period() {
        let calls = AtomicU32::new(0);
        let ok = poll_until(TICK, ERROR_GRACE, || async {
            match calls.fetch_add(1, Ordering::SeqCst) {
                0 | 1 => Err(AppError::Upstream("blip".into())),
                _ => Ok(PollState::Done("u".into())),
            }
        })
        .await;
        assert!(ok.is_ok());
        let failing = poll_until(TICK, Duration::from_millis(20), || async {
            Err::<PollState, _>(AppError::Upstream("down".into()))
        })
        .await;
        assert!(matches!(failing, Err(AppError::Upstream(_))));
    }
}
