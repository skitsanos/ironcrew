use super::*;

fn task(name: &str) -> Task {
    Task {
        name: name.to_string(),
        description: "test".to_string(),
        ..Task::default()
    }
}

#[test]
fn rejects_non_finite_retry_backoff() {
    let mut candidate = task("unsafe-backoff");
    candidate.retry_backoff_secs = Some(f64::NAN);
    assert!(validate_dependency_graph(&[candidate]).is_err());
}

#[test]
fn rejects_zero_timeout() {
    let mut zero_timeout = task("zero-timeout");
    zero_timeout.timeout_secs = Some(0);
    assert!(validate_dependency_graph(&[zero_timeout]).is_err());
}
