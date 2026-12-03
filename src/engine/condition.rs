use std::collections::HashMap;

use crate::engine::task::TaskResult;
use crate::lua::json::json_value_to_lua;
use crate::lua::limits::{LuaExecutionGuard, LuaLimits};
use crate::lua::sandbox::{create_eval_lua, fresh_eval_environment};

pub fn evaluate_condition(condition: &str, results: &HashMap<String, TaskResult>) -> bool {
    let lua = match LuaLimits::from_env()
        .map_err(|error| error.to_string())
        .and_then(|limits| create_eval_lua(limits).map_err(|error| error.to_string()))
    {
        Ok(lua) => lua,
        Err(error) => {
            tracing::error!(%error, "Condition Lua VM could not be initialized");
            return false;
        }
    };
    evaluate_condition_inner(&lua, condition, results)
}

/// Move the run's retained results while evaluation is away from the async
/// executor. This avoids cloning or parsing a large result on that executor.
pub(crate) async fn evaluate_condition_off_worker(
    condition: String,
    results: HashMap<String, TaskResult>,
) -> crate::utils::error::Result<(bool, HashMap<String, TaskResult>)> {
    crate::lua::eval_worker::run(move || {
        let decision = evaluate_condition(&condition, &results);
        (decision, results)
    })
    .await
}

fn evaluate_condition_inner(
    lua: &mlua::Lua,
    condition: &str,
    results: &HashMap<String, TaskResult>,
) -> bool {
    let _execution = match LuaExecutionGuard::begin(lua) {
        Ok(guard) => guard,
        Err(error) => {
            tracing::warn!(%error, "Condition Lua execution could not start");
            return false;
        }
    };
    let Ok(ctx) = condition_results(lua, results) else {
        return false;
    };
    // Bind `results` in a per-call environment rather than on the shared
    // globals, so one flow's condition cannot observe another's context.
    let Ok(environment) = fresh_eval_environment(lua) else {
        return false;
    };
    if environment.set("results", ctx).is_err() {
        return false;
    }

    match crate::lua::source::load_text(lua, condition)
        .set_environment(environment)
        .eval::<mlua::Value>()
    {
        Ok(mlua::Value::Boolean(b)) => b,
        Ok(mlua::Value::Nil) => false,
        Ok(_) => true,
        Err(e) => {
            tracing::warn!("Condition evaluation failed for '{}': {}", condition, e);
            false
        }
    }
}

fn condition_results(
    lua: &mlua::Lua,
    results: &HashMap<String, TaskResult>,
) -> mlua::Result<mlua::Table> {
    let context = lua.create_table_with_capacity(0, results.len())?;
    for (name, result) in results {
        let entry = lua.create_table()?;
        entry.set("output", result.output.as_str())?;
        entry.set("success", result.success)?;
        entry.set("agent", result.agent.as_str())?;

        // Convert the full object under one JSON budget. Expose all parsed
        // fields under json and keep non-reserved shortcuts for existing flows.
        if let Ok(object) =
            serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&result.output)
            && let Ok(mlua::Value::Table(json)) =
                json_value_to_lua(lua, &serde_json::Value::Object(object))
        {
            for pair in json.pairs::<mlua::LuaString, mlua::Value>() {
                let (key, value) = pair?;
                if !matches!(
                    key.as_bytes().as_ref(),
                    b"output" | b"success" | b"agent" | b"json"
                ) {
                    entry.raw_set(key, value)?;
                }
            }
            entry.set("json", json)?;
        }
        context.set(name.as_str(), entry)?;
    }
    Ok(context)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn results() -> HashMap<String, TaskResult> {
        HashMap::new()
    }

    #[test]
    fn conditions_cannot_reach_io_os_execute_or_package() {
        for probe in [
            "return io ~= nil",
            "return os.execute ~= nil",
            "return os.getenv ~= nil",
            "return os.exit ~= nil",
            "return os.remove ~= nil",
            "return package ~= nil",
            "return require ~= nil",
            "return loadfile ~= nil",
            "return dofile ~= nil",
        ] {
            assert!(
                !evaluate_condition(probe, &results()),
                "condition reached {probe}"
            );
        }
    }

    #[test]
    fn conditions_keep_permitted_os_helpers() {
        assert!(evaluate_condition(
            "return os.time ~= nil and os.clock ~= nil",
            &results()
        ));
    }

    #[test]
    fn condition_globals_do_not_leak_into_later_conditions() {
        assert!(evaluate_condition(
            "smuggled = true; return true",
            &results()
        ));
        assert!(
            !evaluate_condition("return smuggled == true", &results()),
            "a condition observed a global left by an earlier condition"
        );
    }

    #[test]
    fn condition_shared_global_escape_hatches_do_not_leak() {
        assert!(evaluate_condition(
            "_G.smuggled = true; os.smuggled = true; return true",
            &results()
        ));
        assert!(!evaluate_condition(
            "return _G.smuggled == true or os.smuggled == true",
            &results()
        ));
    }

    #[test]
    fn condition_results_context_is_visible() {
        let mut map = results();
        map.insert(
            "parse".to_string(),
            TaskResult {
                task: "parse".to_string(),
                agent: "analyst".to_string(),
                output: r#"{"hasUnknowns": true}"#.to_string(),
                success: true,
                duration_ms: 0,
                usage: Default::default(),
                reasoning: None,
            },
        );
        assert!(evaluate_condition("return results.parse.success", &map));
        assert!(evaluate_condition("return results.parse.hasUnknowns", &map));
        assert!(evaluate_condition(
            "return results.parse.agent == 'analyst'",
            &map
        ));
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_running_condition_leaves_the_async_executor_available() {
        let work = tokio::spawn(evaluate_condition_off_worker(
            "local until_time = os.clock() + 0.2; while os.clock() < until_time do end; return true".into(),
            results(),
        ));
        let mut work = work;
        tokio::select! {
            biased;
            _ = &mut work => panic!("condition completed before an unrelated timer was serviced"),
            _ = tokio::time::sleep(std::time::Duration::from_millis(5)) => {}
        }
        let (decision, retained) = work.await.unwrap().unwrap();
        assert!(decision);
        assert!(retained.is_empty());
    }
}
