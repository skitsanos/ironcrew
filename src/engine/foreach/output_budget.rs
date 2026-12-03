use crate::utils::error::Result;

fn encoded_json_string_len(value: &str) -> usize {
    struct Counter(usize);
    impl std::io::Write for Counter {
        fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
            self.0 = self.0.saturating_add(buffer.len());
            Ok(buffer.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    let mut counter = Counter(0);
    if serde_json::to_writer(&mut counter, value).is_err() {
        return usize::MAX;
    }
    counter.0
}

pub(super) fn reserve_foreach_output(
    task_name: &str,
    output: &str,
    encoded_bytes: &mut usize,
    max_output_bytes: usize,
) -> Result<()> {
    let separator = usize::from(*encoded_bytes > 2);
    let next = encoded_bytes
        .checked_add(separator)
        .and_then(|value| value.checked_add(encoded_json_string_len(output)))
        .ok_or_else(|| crate::utils::error::IronCrewError::Task {
            task: task_name.to_string(),
            message: "foreach output size overflowed".into(),
        })?;
    if next > max_output_bytes {
        return Err(crate::utils::error::IronCrewError::Task {
            task: task_name.to_string(),
            message: format!(
                "foreach output exceeded IRONCREW_FOREACH_MAX_OUTPUT_BYTES ({max_output_bytes})"
            ),
        });
    }
    *encoded_bytes = next;
    Ok(())
}
