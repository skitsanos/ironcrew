use super::*;

fn test_limits() -> LuaLimits {
    LuaLimits {
        max_memory_bytes: 2 * 1024 * 1024,
        max_instructions: 100_000,
        max_execution_time: Duration::from_secs(1),
    }
}

#[test]
fn memory_limit_rejects_oversized_allocation() {
    let lua = Lua::new();
    install_lua_limits(&lua, test_limits()).unwrap();

    let error = lua
        .load("return string.rep('x', 4 * 1024 * 1024)")
        .eval::<mlua::LuaString>()
        .expect_err("allocation must exceed the Lua heap limit");
    assert!(
        matches!(error, mlua::Error::MemoryError(_)),
        "unexpected error: {error}"
    );
}

#[test]
fn instruction_guard_terminates_non_yielding_loop() {
    let lua = Lua::new();
    install_lua_limits(&lua, test_limits()).unwrap();
    let _guard = LuaExecutionGuard::begin(&lua).unwrap();

    let error = lua
        .load("while true do end")
        .exec()
        .expect_err("infinite loop must be interrupted");
    assert!(error.to_string().contains("instruction limit"));
}

#[test]
fn guard_drop_resets_deadline_for_idle_vm() {
    let lua = Lua::new();
    let limits = LuaLimits {
        max_memory_bytes: 2 * 1024 * 1024,
        max_instructions: 1_000_000,
        max_execution_time: Duration::from_millis(10),
    };
    install_lua_limits(&lua, limits).unwrap();

    drop(LuaExecutionGuard::begin(&lua).unwrap());
    std::thread::sleep(Duration::from_millis(20));

    let _guard = LuaExecutionGuard::begin(&lua).unwrap();
    let result: i64 = lua
        .load("local x = 0; for i = 1, 20000 do x = x + i end; return x")
        .eval()
        .expect("idle time before a new guard must not consume its budget");
    assert!(result > 0);
}

#[test]
fn native_work_is_bounded_across_calls_and_resets_with_execution() {
    let lua = Lua::new();
    install_lua_limits(&lua, test_limits()).unwrap();
    {
        let _execution = LuaExecutionGuard::begin(&lua).unwrap();
        charge_native_work(&lua, MAX_NATIVE_WORK_PER_EXECUTION).unwrap();
        let error = charge_native_work(&lua, 1).unwrap_err();
        assert!(error.to_string().contains("native string work limit"));
    }
    let _execution = LuaExecutionGuard::begin(&lua).unwrap();
    charge_native_work(&lua, MAX_NATIVE_WORK_PER_EXECUTION).unwrap();
}
