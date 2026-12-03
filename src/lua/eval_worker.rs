use tokio::sync::Semaphore;

use crate::utils::error::{IronCrewError, Result};

const EVALUATION_SLOTS: usize = 4;
static EVALUATIONS: Semaphore = Semaphore::const_new(EVALUATION_SLOTS);

/// Run synchronous Lua evaluation away from the Tokio workers. A cancelled
/// waiter cannot release the permit while its blocking work is still running.
pub(crate) async fn run<T: Send + 'static>(
    evaluate: impl FnOnce() -> T + Send + 'static,
) -> Result<T> {
    let permit = EVALUATIONS.acquire().await.map_err(|error| {
        IronCrewError::Validation(format!("Lua evaluation unavailable: {error}"))
    })?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        evaluate()
    })
    .await
    .map_err(|error| IronCrewError::Validation(format!("Lua evaluation worker failed: {error}")))
}
