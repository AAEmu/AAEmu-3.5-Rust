//! `RequestController`: request ids for login -> game server round-trips (`LGRequestInfo`),
//! each with a completion signal and a timeout.

use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use dashmap::DashMap;
use tokio::sync::oneshot;

use crate::id_manager::{IdError, IdManager};

const FIRST_ID: u32 = 0x0000_0001;
const LAST_ID: u32 = 0x00FF_FFFF;

struct PendingRequest {
    sender: oneshot::Sender<()>,
    generation: Arc<()>,
}

pub struct RequestController {
    ids: Mutex<IdManager>,
    requests: Arc<DashMap<u32, PendingRequest>>,
}

impl Default for RequestController {
    fn default() -> Self {
        Self::new()
    }
}

impl RequestController {
    pub fn new() -> Self {
        Self {
            ids: Mutex::new(IdManager::new(
                "RequestController",
                FIRST_ID,
                LAST_ID,
                Vec::new(),
            )),
            requests: Arc::new(DashMap::new()),
        }
    }

    /// No id tables to scan for this manager.
    pub fn initialize(&self) -> bool {
        self.ids
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .initialize(std::iter::empty());
        true
    }

    pub fn get_next_id(&self) -> Result<u32, IdError> {
        self.ids
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_next_id()
    }

    pub fn get_next_ids(&self, count: usize) -> Result<Vec<u32>, IdError> {
        self.ids
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_next_ids(count)
    }

    /// Allocates `count` request ids. The returned future completes once every request has been
    /// released or has individually timed out after `timeout`.
    ///
    /// Note (as in C#): ids of requests that time out are never released.
    pub fn create(
        &self,
        count: usize,
        timeout: Duration,
    ) -> Result<(Vec<u32>, impl Future<Output = ()> + Send + 'static), IdError> {
        let ids = self.get_next_ids(count)?;
        let mut waits = Vec::with_capacity(count);
        for &id in &ids {
            let (tx, mut rx) = oneshot::channel();
            let generation = Arc::new(());
            self.requests.insert(
                id,
                PendingRequest {
                    sender: tx,
                    generation: generation.clone(),
                },
            );
            let requests = self.requests.clone();
            waits.push(async move {
                if tokio::time::timeout(timeout, &mut rx).await.is_err() {
                    // Do not recycle timed-out ids: a late reply can still refer to this id.
                    requests.remove_if(&id, |_, request| {
                        Arc::ptr_eq(&request.generation, &generation)
                    });
                }
            });
        }
        Ok((ids, async move {
            futures::future::join_all(waits).await;
        }))
    }

    /// Drops a request whose client disconnected. A game reply may still arrive.
    pub(super) fn abandon_id(&self, id: u32) {
        self.requests.remove(&id);
    }

    /// Completes the pending request (if any) and frees the id.
    pub fn release_id(&self, id: u32) {
        if let Some((_, request)) = self.requests.remove(&id) {
            let _ = request.sender.send(());
        }
        self.ids
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .release_id(id);
    }

    pub fn release_ids(&self, ids: impl IntoIterator<Item = u32>) {
        for id in ids {
            self.release_id(id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn completes_on_release_or_timeout() {
        let rc = RequestController::new();
        rc.initialize();
        let (ids, wait) = rc.create(2, Duration::from_secs(30)).unwrap();
        assert_eq!(ids, vec![1, 2]);
        rc.release_ids(ids.clone());
        tokio::time::timeout(Duration::from_secs(1), wait)
            .await
            .expect("released requests complete");

        let (ids, wait) = rc.create(1, Duration::from_millis(20)).unwrap();
        assert_eq!(ids, vec![1]); // lowest free id is reused
        tokio::time::timeout(Duration::from_secs(1), wait)
            .await
            .expect("timeout completes the wait");
        assert!(rc.requests.is_empty());
        assert_ne!(rc.get_next_id().unwrap(), ids[0]);
    }
}
