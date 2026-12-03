use std::path::Path;

use crate::lua::api::{load_agents_from_files, load_tool_defs_from_files};
use crate::lua::sandbox::create_tool_lua;
use crate::utils::error::{IronCrewError, Result};

use super::super::project::load_project;

pub fn cmd_validate(path: &Path) -> Result<()> {
    let loader = load_project(path)?;
    let lua = create_tool_lua().map_err(IronCrewError::Lua)?;

    println!("Validating project: {}", loader.project_dir().display());
    println!();

    // 1. Validate agent files
    let agents = load_agents_from_files(loader.agent_files())?;
    println!("Agents ({}):", agents.len());
    for agent in &agents {
        let mut details = vec![];
        if !agent.capabilities.is_empty() {
            details.push(format!("capabilities: [{}]", agent.capabilities.join(", ")));
        }
        if !agent.tools.is_empty() {
            details.push(format!("tools: [{}]", agent.tools.join(", ")));
        }
        if let Some(ref model) = agent.model {
            details.push(format!("model: {}", model));
        }
        if agent.response_format.is_some() {
            details.push("response_format: set".into());
        }
        let detail_str = if details.is_empty() {
            String::new()
        } else {
            format!(" ({})", details.join(", "))
        };
        println!("  \u{2713} {}{}", agent.name, detail_str);
    }
    if agents.is_empty() {
        println!("  (none -- agents will be defined inline in crew.lua)");
    }
    println!();

    // 2. Validate tool files
    let tool_defs = load_tool_defs_from_files(loader.tool_files())?;
    let known_tools: Vec<String> = vec![
        "file_read",
        "file_read_glob",
        "file_write",
        "web_scrape",
        "shell",
        "http_request",
        "hash",
        "template_render",
        "validate_schema",
        "ask_human",
    ]
    .into_iter()
    .map(String::from)
    .chain(tool_defs.iter().map(|t| t.name.clone()))
    .collect();

    println!("Tools ({} built-in + {} custom):", 10, tool_defs.len());
    println!(
        "  Built-in: file_read, file_read_glob, file_write, web_scrape, shell, http_request, hash, template_render, validate_schema, ask_human"
    );
    for tool in &tool_defs {
        println!(
            "  \u{2713} {} (custom, from {})",
            tool.name,
            tool.source_path.display()
        );
    }
    println!();

    // 3. Validate entrypoint syntax
    if let Some(entrypoint) = loader.entrypoint() {
        let script = crate::lua::source::read_lua_source(entrypoint)?;
        crate::lua::source::load_text(&lua, &script)
            .into_function()
            .map_err(|e| {
                IronCrewError::Validation(format!(
                    "Syntax error in {}: {}",
                    entrypoint.display(),
                    e
                ))
            })?;
        println!(
            "Entrypoint: \u{2713} {} (syntax valid)",
            entrypoint.display()
        );
    }
    println!();

    // 4. Postgres operations: parse sql/*.sql headers when present so a
    // typo'd declaration fails validation, not the first run.
    #[cfg(feature = "postgres")]
    {
        use crate::engine::app_db::{operations, policy::AppDbPolicy};
        let app_policy = AppDbPolicy::capture()?;
        let sources = operations::read_sql_dir(loader.project_dir(), &app_policy)?;
        if !sources.is_empty() {
            let registry = operations::OperationRegistry::from_sources(sources, &app_policy)?;
            println!("\u{2713} {} postgres operation(s) valid", registry.len());
        }
    }

    // 5. Reference integrity: agent tool references
    let mut issues = 0;
    for agent in &agents {
        for tool_name in &agent.tools {
            if !known_tools.contains(tool_name) {
                println!(
                    "  \u{2717} Agent '{}' references unknown tool '{}'",
                    agent.name, tool_name
                );
                issues += 1;
            }
        }
    }

    if issues == 0 {
        println!("Reference integrity: \u{2713} all references valid");
    }
    println!();

    // 6. Summary
    if issues > 0 {
        println!("Validation FAILED with {} issue(s).", issues);
        Err(IronCrewError::Validation(format!(
            "{} validation issue(s) found",
            issues
        )))
    } else {
        println!("Validation PASSED.");
        println!();
        println!("Note: Task dependencies and execution order are validated at runtime");
        println!("      when crew.lua is executed (tasks are defined programmatically).");
        Ok(())
    }
}
