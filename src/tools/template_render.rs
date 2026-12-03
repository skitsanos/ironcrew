use async_trait::async_trait;
use serde_json::json;
use std::path::PathBuf;
use std::sync::OnceLock;

use tokio::sync::Semaphore;

use super::{Tool, ToolCallContext};
use crate::llm::provider::ToolSchema;
use crate::utils::error::{IronCrewError, Result};

mod admission;
mod memory;
mod protocol;
mod supervisor;
#[allow(unused_imports)] // The binary installs the worker-specific allocator.
pub(crate) use memory::{ALLOCATION_LIMIT, BUDGET_BYTES};
use protocol::Request;

const MAX_TEMPLATE_BYTES: usize = 1024 * 1024;
const MAX_DATA_BYTES: usize = 8 * 1024 * 1024;
const MAX_OUTPUT_BYTES: usize = 16 * 1024 * 1024;
static RENDERS: Semaphore = Semaphore::const_new(4);
static EXECUTABLE: OnceLock<PathBuf> = OnceLock::new();
pub(crate) const WORKER_FLAG: &str = "--internal-template-worker";

/// Configure the absolute path to the IronCrew executable for Rust embedding.
/// IronCrew CLI and server processes configure their own executable at startup.
pub fn configure_worker_executable(path: PathBuf) -> Result<()> {
    if !path.is_absolute() {
        return Err(render_error(
            "template worker executable must be an absolute path",
        ));
    }
    let configured = EXECUTABLE.get_or_init(|| path.clone());
    if configured != &path {
        return Err(render_error(
            "template worker executable is already configured",
        ));
    }
    Ok(())
}

/// Internal entry point for the IronCrew executable.
#[doc(hidden)]
pub fn configure_cli_worker(enable_worker_allocations: fn()) {
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == WORKER_FLAG)
    {
        if memory::configure().is_err() {
            std::process::exit(memory::LIMIT_SETUP_FAILED);
        }
        enable_worker_allocations();
        std::process::exit(if protocol::worker().is_ok() { 0 } else { 1 });
    }
    let worker = std::env::current_exe()
        .map_err(IronCrewError::Io)
        .and_then(configure_worker_executable);
    if let Err(error) = worker {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

fn render_error(message: impl Into<String>) -> IronCrewError {
    IronCrewError::ToolExecution {
        tool: "template_render".into(),
        message: message.into(),
    }
}

fn render(request: Request) -> Result<String> {
    let executable = EXECUTABLE
        .get()
        .ok_or_else(|| render_error("configure the IronCrew executable for template rendering"))?;
    crate::utils::http::to_json_pretty_limited(&request.data, MAX_DATA_BYTES)
        .map_err(|_| render_error(format!("Template data exceeds {MAX_DATA_BYTES} bytes")))?;
    supervisor::invoke(executable, request)
}

pub(crate) fn render_for_lua(
    template: String,
    data: serde_json::Value,
    output_limit: usize,
) -> Result<String> {
    let request = Request {
        template,
        data,
        output_limit,
    };
    match tokio::runtime::Handle::try_current().map(|runtime| runtime.runtime_flavor()) {
        Ok(tokio::runtime::RuntimeFlavor::MultiThread) => tokio::task::block_in_place(|| {
            let _permit = admission::acquire_sync(&RENDERS)?;
            render(request)
        }),
        Ok(_) => {
            // A synchronous embedded call cannot yield a single-thread
            // Tokio scheduler. Async Lua calls use the FIFO path below.
            let _permit = RENDERS.try_acquire().map_err(|_| {
                render_error(
                    "template worker admission requires an asynchronous Lua call on this runtime",
                )
            })?;
            render(request)
        }
        Err(_) => {
            let _permit = admission::acquire_sync(&RENDERS)?;
            render(request)
        }
    }
}

pub(crate) async fn render_for_lua_async(
    template: String,
    data: serde_json::Value,
    output_limit: usize,
) -> Result<String> {
    let permit = admission::acquire(&RENDERS).await?;
    render_with_permit(
        permit,
        Request {
            template,
            data,
            output_limit,
        },
    )
    .await
}

async fn render_with_permit(
    permit: tokio::sync::SemaphorePermit<'static>,
    request: Request,
) -> Result<String> {
    // Cancellation leaves the supervisor in charge of the occupied slot.
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        render(request)
    })
    .await
    .map_err(|_| render_error("template worker supervisor failed"))?
}

#[derive(Default)]
pub struct TemplateRenderTool;

impl TemplateRenderTool {
    pub fn new() -> Self {
        Self
    }
}

#[async_trait]
impl Tool for TemplateRenderTool {
    fn name(&self) -> &str {
        "template_render"
    }
    fn description(&self) -> &str {
        "Render a Tera template with JSON data"
    }
    fn schema(&self) -> ToolSchema {
        ToolSchema {
            name: "template_render".into(),
            description: self.description().into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "template": { "type": "string", "description": "Tera template string (e.g., 'Hello {{ name }}!')" },
                    "data": { "type": "object", "description": "JSON data to pass to the template as variables" }
                },
                "required": ["template", "data"]
            }),
        }
    }

    async fn execute(&self, args: serde_json::Value, _ctx: &ToolCallContext) -> Result<String> {
        let template = args["template"]
            .as_str()
            .ok_or_else(|| render_error("Missing 'template' argument"))?;
        if template.len() > MAX_TEMPLATE_BYTES {
            return Err(render_error(format!(
                "Template exceeds {MAX_TEMPLATE_BYTES} bytes"
            )));
        }
        let permit = admission::acquire(&RENDERS).await?;
        let request = Request {
            template: template.to_owned(),
            data: args.get("data").cloned().unwrap_or_else(|| json!({})),
            output_limit: MAX_OUTPUT_BYTES,
        };
        render_with_permit(permit, request).await
    }
}
