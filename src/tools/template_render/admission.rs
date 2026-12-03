use std::future::Future;
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};
use std::thread;
use std::time::{Duration, Instant};

use tokio::sync::{Semaphore, SemaphorePermit};

use super::render_error;
use crate::utils::error::Result;

const WAIT: Duration = Duration::from_millis(2500);
const TIMEOUT: &str = "template worker admission timed out";

pub(super) async fn acquire(pool: &Semaphore) -> Result<SemaphorePermit<'_>> {
    tokio::time::timeout(WAIT, pool.acquire())
        .await
        .map_err(|_| render_error(TIMEOUT))?
        .map_err(|_| render_error("template worker admission is closed"))
}

struct ThreadWake(thread::Thread);

impl Wake for ThreadWake {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

/// Standalone synchronous Lua hosts join the same FIFO queue as async calls.
pub(super) fn acquire_sync(pool: &Semaphore) -> Result<SemaphorePermit<'_>> {
    let waker = Waker::from(Arc::new(ThreadWake(thread::current())));
    let mut context = Context::from_waker(&waker);
    let mut acquire = std::pin::pin!(pool.acquire());
    let deadline = Instant::now() + WAIT;
    loop {
        if let Poll::Ready(permit) = acquire.as_mut().poll(&mut context) {
            return permit.map_err(|_| render_error("template worker admission is closed"));
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(render_error(TIMEOUT));
        }
        thread::park_timeout(remaining);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn admission_wait_is_bounded_and_cancelled_waiters_release_their_place() {
        let pool = Semaphore::new(1);
        let occupied = pool.acquire().await.unwrap();
        let mut cancelled = Box::pin(acquire(&pool));
        assert!(futures::poll!(&mut cancelled).is_pending());
        drop(cancelled);
        assert!(
            acquire(&pool)
                .await
                .unwrap_err()
                .to_string()
                .contains(TIMEOUT)
        );
        drop(occupied);
        assert!(acquire(&pool).await.is_ok());
    }
}
