use std::io::{Read, Write};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tera::{Context, Tera};

use super::{MAX_OUTPUT_BYTES, MAX_TEMPLATE_BYTES};

pub(super) const MAX_REQUEST_BYTES: u64 = 16 * 1024 * 1024;
pub(super) const MAX_ERROR_BYTES: usize = 2048;

#[derive(Deserialize, Serialize)]
pub(super) struct Request {
    pub template: String,
    pub data: Value,
    pub output_limit: usize,
}

pub(super) fn worker() -> std::io::Result<()> {
    let request = read_request();
    let result = request.and_then(render);
    let mut stdout = std::io::stdout().lock();
    match result {
        Ok(rendered) => {
            stdout.write_all(&[0])?;
            stdout.write_all(rendered.as_bytes())?;
        }
        Err(error) => {
            stdout.write_all(&[1])?;
            let bounded = crate::utils::http::utf8_prefix(&error, MAX_ERROR_BYTES);
            stdout.write_all(bounded.as_bytes())?;
        }
    }
    stdout.flush()
}

fn read_request() -> Result<Request, String> {
    let mut bytes = Vec::new();
    std::io::stdin()
        .lock()
        .take(MAX_REQUEST_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if bytes.len() as u64 > MAX_REQUEST_BYTES {
        return Err("template request exceeds the worker input limit".into());
    }
    let request: Request = serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
    if request.template.len() > MAX_TEMPLATE_BYTES
        || !(1..=MAX_OUTPUT_BYTES).contains(&request.output_limit)
    {
        return Err("template request is outside the worker resource limits".into());
    }
    Ok(request)
}

struct BoundedOutput {
    bytes: Vec<u8>,
    limit: usize,
    overflowed: bool,
}

impl Write for BoundedOutput {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if self.bytes.len().saturating_add(bytes.len()) > self.limit {
            self.overflowed = true;
            return Err(std::io::ErrorKind::FileTooLarge.into());
        }
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn render(request: Request) -> Result<String, String> {
    let mut tera = Tera::default();
    tera.add_raw_template("inline", &request.template)
        .map_err(|error| format!("Template parse error: {error}"))?;
    let context = Context::from_serialize(&request.data)
        .map_err(|error| format!("Template context error: {error}"))?;
    let mut output = BoundedOutput {
        bytes: Vec::with_capacity(4096.min(request.output_limit)),
        limit: request.output_limit,
        overflowed: false,
    };
    let result = tera.render_to("inline", &context, &mut output);
    if output.overflowed {
        return Err(format!("template output exceeds {} bytes", output.limit));
    }
    result.map_err(|error| format!("Template render error: {error}"))?;
    String::from_utf8(output.bytes).map_err(|_| "Template output was not valid UTF-8".into())
}
