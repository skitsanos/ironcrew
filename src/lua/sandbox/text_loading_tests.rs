use super::*;
use crate::lua::limits::LuaLimits;

fn assert_text_only(lua: Lua) {
    let compiler = Lua::new();
    let fixture = compiler
        .load("return 'compiler fixture'")
        .into_function()
        .unwrap()
        .dump(true);
    let source = lua.create_string(&fixture).unwrap();
    lua.globals().set("fixture_chunk", source).unwrap();

    let test: bool = lua
        .load(
            r#"
            local function rejects(mode)
                local fn = load(fixture_chunk, "fixture", mode)
                if fn ~= nil then return false end
                local calls = 0
                fn = load(function()
                    calls = calls + 1
                    if calls == 1 then return fixture_chunk:sub(1, 1) end
                    if calls == 2 then return fixture_chunk:sub(2) end
                end, "fixture-reader", mode)
                return fn == nil
            end
            return rejects(nil) and rejects("b") and rejects("bt") and rejects("t")
            "#,
        )
        .eval()
        .unwrap();
    assert!(test, "the VM accepted a binary chunk");
    assert!(
        lua.load("return string.dump == nil")
            .eval::<bool>()
            .unwrap(),
        "the VM exposed string.dump"
    );
    let text: String = lua
        .load(
            r#"
            local f = assert(load("return marker", "text", "bt", {marker="text"}))
            local parts = {"return ", "'reader'"}
            local i = 0
            local g = assert(load(function() i = i + 1; return parts[i] end))
            return f() .. "-" .. g()
            "#,
        )
        .eval()
        .unwrap();
    assert_eq!(text, "text-reader");
}

#[test]
fn crew_lua_accepts_text_and_rejects_binary() {
    assert_text_only(create_crew_lua().unwrap());
}

#[test]
fn tool_lua_accepts_text_and_rejects_binary() {
    assert_text_only(create_tool_lua().unwrap());
}

#[test]
fn evaluation_lua_accepts_text_and_rejects_binary() {
    assert_text_only(create_eval_lua(LuaLimits::default()).unwrap());
}

#[test]
fn host_text_loader_rejects_compiled_chunks() {
    let compiler = Lua::new();
    let fixture = compiler
        .load("return 'compiler fixture'")
        .into_function()
        .unwrap()
        .dump(true);
    let lua = create_tool_lua().unwrap();
    let result = crate::lua::source::load_text(&lua, fixture.as_slice()).into_function();
    assert!(matches!(result, Err(mlua::Error::SyntaxError { .. })));
}
