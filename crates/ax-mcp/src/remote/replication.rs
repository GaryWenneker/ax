//! `ax_replication` on the remote server: the tool itself lives in
//! `ax-replication-setup`, shared with the Command Center.
pub use ax_replication_setup::tool::{definition, tool, Audit, Caller, Host};

/// Runs `work` to its end even when the caller stops waiting for it.
/// `None` only when the work itself panicked.
pub async fn detached<T: Send + 'static>(
    work: impl std::future::Future<Output = T> + Send + 'static,
) -> Option<T> {
    tokio::spawn(work).await.ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    };

    /// SPEC-C rule 5: a change finishes although its request was cancelled.
    #[tokio::test]
    async fn work_finishes_after_the_request_that_started_it_is_gone() {
        let finished = Arc::new(AtomicBool::new(false));
        let flag = finished.clone();
        let (started, wait) = tokio::sync::oneshot::channel();
        let request = tokio::spawn(detached(async move {
            let _ = started.send(());
            tokio::time::sleep(std::time::Duration::from_millis(150)).await;
            flag.store(true, Ordering::SeqCst);
        }));
        wait.await.unwrap();
        // The request is cancelled while the change is under way.
        request.abort();
        assert!(request.await.unwrap_err().is_cancelled());
        assert!(!finished.load(Ordering::SeqCst));
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        assert!(finished.load(Ordering::SeqCst), "the change ran to its end");
    }

    #[tokio::test]
    async fn the_answer_of_the_work_is_passed_on() {
        assert_eq!(detached(async { 7 }).await, Some(7));
        assert_eq!(detached(async { panic!("boom") as i32 }).await, None);
    }
}
