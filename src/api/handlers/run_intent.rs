use std::path::Path;

use tokio::sync::watch;

use super::{RunIdempotencyAttempt, validate_run_tags};
use crate::engine::idempotency::{IdempotencyLookup, RunIntentSignal};
use crate::engine::run_events::EventJournalScope;
use crate::engine::run_history::RunIntent;
use crate::engine::store::StateStore;
use crate::lua::crew_userdata::UnkeyedProvisionalIntent;
use crate::utils::error::{IronCrewError, Result};

pub(super) enum RunIntentPublication {
    Keyed(RunIntentSignal),
    Unkeyed(watch::Sender<bool>),
}

impl RunIntentPublication {
    pub(super) fn channel(
        attempt: Option<&RunIdempotencyAttempt>,
        scope: EventJournalScope,
    ) -> (Option<Self>, Option<watch::Receiver<bool>>) {
        if let Some(attempt) = attempt {
            let (signal, ready) = RunIntentSignal::channel(
                attempt.key_hash.clone(),
                attempt.principal_id.clone(),
                attempt.request_fingerprint.clone(),
                attempt.attempt_id.clone(),
            );
            (Some(Self::Keyed(signal)), Some(ready))
        } else if scope == EventJournalScope::SharedStore {
            let (signal, ready) = watch::channel(false);
            (Some(Self::Unkeyed(signal)), Some(ready))
        } else {
            (None, None)
        }
    }

    pub(super) async fn publish(
        self,
        store: Option<&dyn StateStore>,
        flow_path: &Path,
        run_id: &str,
        input: Option<&serde_json::Value>,
    ) -> Result<Option<UnkeyedProvisionalIntent>> {
        let store = store.ok_or_else(|| {
            IronCrewError::Validation("Durable HTTP acceptance requires a run store".into())
        })?;
        let flow = flow_path
            .file_name()
            .and_then(|segment| segment.to_str())
            .unwrap_or("")
            .to_owned();
        let started_at = crate::utils::timestamp::now_rfc3339();
        // Lua setup can emit events or suspend before crew:run(). Publish the
        // owning row before any of those events can reach the durable writer.
        store
            .save_run_intent(RunIntent {
                suggested_id: Some(run_id.to_owned()),
                flow_name: flow.clone(),
                flow,
                started_at: started_at.clone(),
                agent_count: 0,
                task_count: 0,
                tags: validate_run_tags(input)?,
            })
            .await?;

        let signal = match self {
            Self::Keyed(signal) => signal,
            Self::Unkeyed(signal) => {
                let _ = signal.send(true);
                return Ok(Some(UnkeyedProvisionalIntent));
            }
        };
        let (principal, key_hash, fingerprint) = signal.lookup_identity();
        let lookup = store
            .lookup_idempotency_for_principal(principal, key_hash, fingerprint, &started_at)
            .await
            .inspect_err(|error| {
                crate::metrics::record_store_error(
                    crate::metrics::StoreOperation::Idempotency,
                    error,
                );
            })?;
        match lookup {
            IdempotencyLookup::Replay(record) if signal.matches_running(&record, run_id) => {
                signal.notify();
                Ok(None)
            }
            _ => Err(IronCrewError::Conflict(
                "Run idempotency claim was not linked to its durable run intent".into(),
            )),
        }
    }
}
