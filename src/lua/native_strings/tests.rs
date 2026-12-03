use std::time::{Duration, Instant};

use super::*;

fn vm() -> [Lua; 3] {
    [
        crate::lua::sandbox::create_crew_lua().unwrap(),
        crate::lua::sandbox::create_tool_lua().unwrap(),
        crate::lua::sandbox::create_eval_lua(crate::lua::limits::LuaLimits {
            max_execution_time: Duration::from_secs(1),
            ..Default::default()
        })
        .unwrap(),
    ]
}

#[test]
fn bounds_pattern_search_and_rejects_oversized_inputs() {
    for lua in vm() {
        let start = Instant::now();
        let _execution = crate::lua::limits::LuaExecutionGuard::begin(&lua).unwrap();
        let matches = lua
            .load("return ('sample'):find(('x?'):rep(24))")
            .eval::<(i64, i64)>()
            .unwrap();
        assert_eq!(matches, (1, 0));
        assert!(start.elapsed() < Duration::from_secs(2));
        for operation in ["find", "match", "gmatch", "gsub"] {
            let replacement = if operation == "gsub" { ", 'y'" } else { "" };
            let code =
                format!("return string.{operation}(('x'):rep(1024 * 1024 + 1), 'x'{replacement})");
            let error = lua.load(&code).eval::<Value>().unwrap_err();
            assert!(error.to_string().contains("at most 1 MiB"));
        }
    }
}

#[test]
fn keeps_native_string_operations_for_bounded_inputs() {
    for lua in vm() {
        lua.load(
            r#"
            assert(("start[sample]end"):match("%b[]") == "[sample]")
            assert((" prefix "):match("^%s*(.-)%s*$") == "prefix")
            assert(("a.b"):find(".", 1, true) == 2)
            assert(("ab"):sub(1,1):rep(3, "-") == "a-a-a")
            assert((""):rep(math.maxinteger, "") == "")
            assert((("%s %05d"):format("label", 42)) == "label 00042")
            local words = {}
            for word in ("each item"):gmatch("%S+") do words[#words + 1] = word end
            assert(table.concat(words, ",") == "each,item")
            assert(("two words"):gsub("(%a+)", "[%1]") == "[two] [words]")
            assert(("oth"):gsub(".", {o = "b"}) == "bth")
            assert(("two"):gsub(".", function(c) return c:upper() end) == "TWO")
            "#,
        )
        .exec()
        .unwrap();
    }
}

#[test]
fn bounds_native_string_output() {
    let lua = crate::lua::sandbox::create_crew_lua().unwrap();
    for code in [
        "return ('ok'):rep(4194305)",
        "return ('x'):rep(3000000):format(('x'):rep(3000000))",
        "return ('simple'):gsub('.', ('x'):rep(2000000))",
        "return ('simple'):gsub('.', function() return ('x'):rep(2000000) end)",
    ] {
        let error = lua.load(code).eval::<Value>().unwrap_err();
        assert!(
            error.to_string().contains("8 MiB") || error.to_string().contains("64 KiB"),
            "{error}"
        );
    }
}

#[test]
fn routine_patterns_handle_representative_tool_and_model_text() {
    for lua in vm() {
        let text_util = lua
            .load(include_str!(
                "../../../examples/shared-modules/_lib/textutil.lua"
            ))
            .eval::<Table>()
            .unwrap();
        lua.globals().set("text_util", text_util).unwrap();
        for size in [256, 4096, 65536] {
            lua.globals().set("fixture_size", size).unwrap();
            let start = Instant::now();
            let _execution = crate::lua::limits::LuaExecutionGuard::begin(&lua).unwrap();
            lua.load(
                r#"
                local text = ("ordinary words\n"):rep(fixture_size):sub(1, fixture_size)
                local trimmed = ("   " .. text .. "  "):match("^%s*(.-)%s*$")
                assert(trimmed == text:sub(1, text:sub(-1) == "\n" and -2 or -1))
                assert(text:gsub("%s+", " "):find("\n", 1, true) == nil)
                local lines = 0
                for line in text:gmatch("[^\n]+") do
                    assert(#line > 0)
                    lines = lines + 1
                end
                local words = 0
                for word in text:gmatch("%S+") do
                    assert(#word > 0)
                    words = words + 1
                end
                assert(lines > 0 and words > lines)
                local key, value = ("color=blue " .. text):match("(%w+)=(%w+)")
                assert(key == "color" and value == "blue")
                local ticks = string.char(96):rep(3)
                local wrapped = ticks .. "json" .. text .. ticks
                assert(wrapped:match(ticks .. "json(.-)" .. ticks) == text)
                local answer = (text .. "Answer: 1,234"):match("Answer:%s*([%d,]+)")
                assert(answer == "1,234")
                local titled = text:gsub("(%a)([%w']*)", function(first, rest)
                    return first:upper() .. rest
                end)
                assert(titled:sub(1, 14) == "Ordinary Words")
                assert(text:find("ordinary", 1, true) == 1)
                local slug = text_util.slug("----- " .. text .. " -----")
                assert(slug:sub(1, 14) == "ordinary-words" and slug:sub(-1) ~= "-")
                assert(text_util.wordcount(text) == words)
                assert(text_util.titlecase(text) == titled)
                "#,
            )
            .exec()
            .unwrap_or_else(|error| panic!("{size}-byte fixture: {error}"));
            assert!(start.elapsed() < Duration::from_secs(2));
        }
    }
}

#[test]
fn bounded_search_preserves_byte_offsets_and_captures() {
    for lua in vm() {
        lua.load(
            r#"
            local text = (" "):rep(5000) .. "color=blue"
            local first, last, key, value = text:find("(%w+)=(%w+)")
            assert(first == 5001 and last == #text and key == "color" and value == "blue")
            local start, finish, color = text:find("^(%w+)$", -4)
            assert(start == #text - 3 and finish == #text and color == "blue")
            assert((" "):rep(5000):match("(%w+):(%w+)") == nil)
            "#,
        )
        .exec()
        .unwrap();
    }
}
