use super::{ABSOLUTE_BODY_LIMIT, BoundedBodyError};

const MAX_SSE_LINE_BYTES: usize = 4 * 1024 * 1024;

/// Decode SSE lines without rescanning bytes retained from previous chunks.
/// Buffering bytes until a newline preserves split UTF-8 code points.
pub struct BoundedLineBuffer {
    partial: Vec<u8>,
    total: usize,
    stream_limit: usize,
    context: &'static str,
    #[cfg(test)]
    scanned_bytes: usize,
}

impl BoundedLineBuffer {
    pub fn new(limit: usize, context: &'static str) -> Self {
        Self {
            partial: Vec::new(),
            total: 0,
            stream_limit: limit.min(ABSOLUTE_BODY_LIMIT),
            context,
            #[cfg(test)]
            scanned_bytes: 0,
        }
    }

    pub fn push(&mut self, chunk: &[u8]) -> Result<Vec<String>, BoundedBodyError> {
        let next = self.total.saturating_add(chunk.len());
        if next > self.stream_limit {
            return Err(BoundedBodyError::LimitExceeded {
                context: self.context,
                limit: self.stream_limit,
            });
        }
        self.total = next;

        let mut lines = Vec::new();
        let mut start = 0;
        for (index, &byte) in chunk.iter().enumerate() {
            #[cfg(test)]
            {
                self.scanned_bytes += 1;
            }
            if byte == b'\n' {
                self.extend_line(&chunk[start..index])?;
                let bytes = self.partial.strip_suffix(b"\r").unwrap_or(&self.partial);
                let line =
                    std::str::from_utf8(bytes).map_err(|_| BoundedBodyError::InvalidUtf8 {
                        context: self.context,
                    })?;
                lines.push(line.to_owned());
                self.partial.clear();
                start = index + 1;
            }
        }
        self.extend_line(&chunk[start..])?;
        Ok(lines)
    }

    fn extend_line(&mut self, bytes: &[u8]) -> Result<(), BoundedBodyError> {
        if self.partial.len() + bytes.len() > MAX_SSE_LINE_BYTES {
            return Err(BoundedBodyError::LineLimitExceeded {
                context: self.context,
                limit: MAX_SSE_LINE_BYTES,
            });
        }
        self.partial.extend_from_slice(bytes);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_buffer_scans_each_byte_once_and_caps_unterminated_lines() {
        let mut buffer = BoundedLineBuffer::new(32 * 1024 * 1024, "test stream");
        let chunk = [b'x'; 1024];
        for _ in 0..MAX_SSE_LINE_BYTES / chunk.len() {
            assert!(buffer.push(&chunk).unwrap().is_empty());
        }
        assert_eq!(buffer.scanned_bytes, MAX_SSE_LINE_BYTES);
        let error = buffer.push(b"x").unwrap_err();
        assert!(matches!(
            error,
            BoundedBodyError::LineLimitExceeded {
                limit: MAX_SSE_LINE_BYTES,
                ..
            }
        ));
        assert_eq!(buffer.scanned_bytes, MAX_SSE_LINE_BYTES + 1);
    }

    #[test]
    fn line_buffer_preserves_split_utf8_and_crlf_and_resets_each_line() {
        let mut buffer = BoundedLineBuffer::new(32, "test stream");
        assert!(buffer.push(&[b'd', 0xe2]).unwrap().is_empty());
        assert!(buffer.push(&[0x82, 0xac, b'\r']).unwrap().is_empty());
        let lines = buffer.push(b"\n\r\nnext\npar").unwrap();
        assert_eq!(lines, vec!["d€", "", "next"]);
        assert_eq!(buffer.push(b"tial\n").unwrap(), vec!["partial"]);
    }

    #[test]
    fn line_buffer_enforces_stream_and_line_caps_separately() {
        let mut buffer = BoundedLineBuffer::new(5, "test stream");
        assert_eq!(buffer.push(b"ok\nok").unwrap(), vec!["ok"]);
        assert!(matches!(
            buffer.push(b"\n"),
            Err(BoundedBodyError::LimitExceeded { limit: 5, .. })
        ));

        let mut buffer = BoundedLineBuffer::new(32 * 1024 * 1024, "test stream");
        let boundary = vec![b'x'; MAX_SSE_LINE_BYTES];
        assert!(buffer.push(&boundary).unwrap().is_empty());
        let lines = buffer.push(b"\nok\n").unwrap();
        assert_eq!(lines[0].len(), MAX_SSE_LINE_BYTES);
        assert_eq!(lines[1], "ok");
    }
}
