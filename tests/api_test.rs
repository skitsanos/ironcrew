use ironcrew::lua::api::*;
use ironcrew::lua::sandbox::{create_crew_lua, create_tool_lua};
use mlua::Table;

#[test]
fn test_agent_from_lua_table() {
    let lua = create_crew_lua().unwrap();
    let table: Table = lua
        .load(
            r#"
        return {
            name = "researcher",
            goal = "Research topics",
            capabilities = {"research", "analysis"},
            tools = {"web_scrape"},
            temperature = 0.3,
        }
        "#,
        )
        .eval()
        .unwrap();

    let agent = agent_from_lua_table(&table).unwrap();
    assert_eq!(agent.name, "researcher");
    assert_eq!(agent.goal, "Research topics");
    assert_eq!(agent.capabilities, vec!["research", "analysis"]);
    assert_eq!(agent.tools, vec!["web_scrape"]);
    assert_eq!(agent.temperature, Some(0.3));
    assert!(agent.max_tokens.is_none());
}

#[test]
fn test_task_from_lua_table() {
    let lua = create_crew_lua().unwrap();
    let table: Table = lua
        .load(
            r#"
        return {
            name = "research",
            description = "Research AI trends",
            depends_on = {"setup"},
            expected_output = "A summary",
        }
        "#,
        )
        .eval()
        .unwrap();

    let task = task_from_lua_table(&table).unwrap();
    assert_eq!(task.name, "research");
    assert_eq!(task.description, "Research AI trends");
    assert_eq!(task.depends_on, vec!["setup"]);
    assert_eq!(task.expected_output, Some("A summary".into()));
}

#[test]
fn test_response_format_json_schema() {
    let lua = create_crew_lua().unwrap();
    let table: Table = lua
        .load(
            r#"
        return {
            name = "extractor",
            goal = "Extract data",
            response_format = {
                type = "json_schema",
                name = "result",
                schema = {
                    type = "object",
                    properties = {
                        items = { type = "array" },
                    },
                    required = {"items"},
                },
            },
        }
        "#,
        )
        .eval()
        .unwrap();

    let agent = agent_from_lua_table(&table).unwrap();
    assert!(agent.response_format.is_some());
}

#[test]
fn test_env_function_allowlist() {
    // env() is fail-closed: only names in IRONCREW_ENV_ALLOWLIST are readable.
    let lua = create_crew_lua().unwrap();

    unsafe {
        std::env::set_var("TEST_IRONCREW_ALLOWED", "hello");
        std::env::set_var("TEST_IRONCREW_SECRET", "s3cr3t");
        std::env::set_var("IRONCREW_ENV_ALLOWLIST", "TEST_IRONCREW_ALLOWED");
    }

    // Allowlisted name is returned.
    let allowed: Option<String> = lua
        .load(r#"return env("TEST_IRONCREW_ALLOWED")"#)
        .eval()
        .unwrap();
    assert_eq!(allowed, Some("hello".into()));

    // A set-but-not-allowlisted var is blocked (fail-closed), even though it
    // exists in the process environment.
    let blocked: Option<String> = lua
        .load(r#"return env("TEST_IRONCREW_SECRET")"#)
        .eval()
        .unwrap();
    assert_eq!(blocked, None);

    // Unset + not allowlisted is also nil.
    let missing: Option<String> = lua
        .load(r#"return env("NONEXISTENT_VAR_XYZ")"#)
        .eval()
        .unwrap();
    assert_eq!(missing, None);

    unsafe {
        std::env::remove_var("TEST_IRONCREW_ALLOWED");
        std::env::remove_var("TEST_IRONCREW_SECRET");
        std::env::remove_var("IRONCREW_ENV_ALLOWLIST");
    }
}

#[test]
fn test_lua_table_to_json() {
    let lua = create_crew_lua().unwrap();
    let table: Table = lua
        .load(
            r#"
        return {
            type = "object",
            properties = {
                name = { type = "string" },
                count = { type = "number" },
            },
            required = {"name"},
        }
        "#,
        )
        .eval()
        .unwrap();

    let json = lua_table_to_json(&table).unwrap();
    assert_eq!(json["type"], "object");
    assert!(json["properties"]["name"]["type"] == "string");
}

// ---------------------------------------------------------------------------
// Lua global utility function tests
// ---------------------------------------------------------------------------

#[test]
fn test_uuid4_returns_valid_uuid() {
    let lua = create_crew_lua().unwrap();
    let result: String = lua.load(r#"return uuid4()"#).eval().unwrap();
    assert_eq!(result.len(), 36);
    assert_eq!(result.chars().filter(|c| *c == '-').count(), 4);
}

#[test]
fn test_now_rfc3339_returns_timestamp() {
    let lua = create_crew_lua().unwrap();
    let result: String = lua.load(r#"return now_rfc3339()"#).eval().unwrap();
    assert!(result.contains('T'));
    assert!(result.len() > 20);
}

#[test]
fn test_now_unix_ms_returns_positive_number() {
    let lua = create_crew_lua().unwrap();
    let result: i64 = lua.load(r#"return now_unix_ms()"#).eval().unwrap();
    assert!(result > 0);
}

#[test]
fn test_json_parse_stringify_roundtrip() {
    let lua = create_crew_lua().unwrap();
    let result: String = lua
        .load(
            r#"
        local obj = json_parse('{"name":"alice","age":30,"active":true}')
        return json_stringify(obj)
        "#,
        )
        .eval()
        .unwrap();
    let parsed: serde_json::Value = serde_json::from_str(&result).unwrap();
    assert_eq!(parsed["name"], "alice");
    assert_eq!(parsed["age"], 30);
    assert_eq!(parsed["active"], true);
}

#[test]
fn test_json_parse_array() {
    let lua = create_crew_lua().unwrap();
    let result: String = lua
        .load(
            r#"
        local arr = json_parse('[1,2,3]')
        return json_stringify(arr)
        "#,
        )
        .eval()
        .unwrap();
    let parsed: serde_json::Value = serde_json::from_str(&result).unwrap();
    assert_eq!(parsed, serde_json::json!([1, 2, 3]));
}

#[test]
fn test_base64_encode_decode_roundtrip() {
    let lua = create_crew_lua().unwrap();
    let result: String = lua
        .load(
            r#"
        local encoded = base64_encode("hello world")
        return base64_decode(encoded)
        "#,
        )
        .eval()
        .unwrap();
    assert_eq!(result, "hello world");
}

#[test]
fn test_base64_encode_known_value() {
    let lua = create_crew_lua().unwrap();
    let result: String = lua.load(r#"return base64_encode("hello")"#).eval().unwrap();
    assert_eq!(result, "aGVsbG8=");
}

#[test]
fn test_aes_gcm_decrypt_pbkdf2_web_crypto_vector() {
    // Known vector generated by the Web Crypto API (Node 22 `node:crypto`
    // webcrypto): AES-256-GCM + PBKDF2-HMAC-SHA256, 600000 iters, 16-byte
    // salt, 12-byte IV, 16-byte tag appended; blob = base64(salt||iv||ct||tag).
    // Passphrase contains non-ASCII UTF-8 to exercise byte handling.
    let lua = create_crew_lua().unwrap();
    let plaintext: String = lua
        .load(
            r#"
        local blob = "/TKIe6XBbd408bUNO2RnxCubeVX8ZBagXKVDVt4vcVku8bRchnPwqmcnoabo3Nl+2uY88x7/GSeKj8HJuha/WSepxNiovt4OfIO1H8uAGw=="
        local passphrase = "s3cr3t-passphrase-éà"
        -- iterations omitted -> defaults to 600000
        return aes_gcm_decrypt_pbkdf2(blob, passphrase)
        "#,
        )
        .eval()
        .unwrap();
    assert_eq!(plaintext, "sk-live-ABCDEFGHIJKLMNOP-1234567890");
}

#[test]
fn test_aes_gcm_decrypt_pbkdf2_wrong_passphrase_errors() {
    let lua = create_crew_lua().unwrap();
    let result: mlua::Result<String> = lua
        .load(
            r#"
        local blob = "/TKIe6XBbd408bUNO2RnxCubeVX8ZBagXKVDVt4vcVku8bRchnPwqmcnoabo3Nl+2uY88x7/GSeKj8HJuha/WSepxNiovt4OfIO1H8uAGw=="
        return aes_gcm_decrypt_pbkdf2(blob, "wrong-passphrase")
        "#,
        )
        .eval();
    assert!(result.is_err(), "wrong passphrase must raise a Lua error");
}

#[test]
fn test_crypto_low_level_primitives_compose() {
    // pbkdf2_sha256 + aes_256_gcm_decrypt should reproduce the same plaintext
    // as the convenience helper, parsing the salt/iv/ct layout in Lua.
    let lua = create_crew_lua().unwrap();
    let plaintext: String = lua
        .load(
            r#"
        local blob_b64 = "/TKIe6XBbd408bUNO2RnxCubeVX8ZBagXKVDVt4vcVku8bRchnPwqmcnoabo3Nl+2uY88x7/GSeKj8HJuha/WSepxNiovt4OfIO1H8uAGw=="
        local raw = base64_decode_bytes(blob_b64)
        local salt = raw:sub(1, 16)
        local iv   = raw:sub(17, 28)
        local ct   = raw:sub(29)
        local key  = pbkdf2_sha256("s3cr3t-passphrase-éà", salt, 600000, 32)
        return aes_256_gcm_decrypt(key, iv, ct)
        "#,
        )
        .eval()
        .unwrap();
    assert_eq!(plaintext, "sk-live-ABCDEFGHIJKLMNOP-1234567890");
}

#[test]
fn test_crypto_available_in_tool_sandbox() {
    // Crypto globals must also be present in the restricted tool sandbox.
    let lua = create_tool_lua().unwrap();
    let plaintext: String = lua
        .load(
            r#"
        local blob = "/TKIe6XBbd408bUNO2RnxCubeVX8ZBagXKVDVt4vcVku8bRchnPwqmcnoabo3Nl+2uY88x7/GSeKj8HJuha/WSepxNiovt4OfIO1H8uAGw=="
        return aes_gcm_decrypt_pbkdf2(blob, "s3cr3t-passphrase-éà")
        "#,
        )
        .eval()
        .unwrap();
    assert_eq!(plaintext, "sk-live-ABCDEFGHIJKLMNOP-1234567890");
}

#[test]
fn test_log_does_not_crash() {
    let lua = create_crew_lua().unwrap();
    lua.load(r#"log("info", "test message from lua")"#)
        .exec()
        .unwrap();
    lua.load(r#"log("just a message")"#).exec().unwrap();
    lua.load(r#"log("debug", "multi", "part", "message")"#)
        .exec()
        .unwrap();
}

#[test]
fn test_globals_available_in_tool_lua() {
    let lua = create_tool_lua().unwrap();
    // Verify all globals are available in tool context too
    let uuid: String = lua.load(r#"return uuid4()"#).eval().unwrap();
    assert_eq!(uuid.len(), 36);

    let ts: i64 = lua.load(r#"return now_unix_ms()"#).eval().unwrap();
    assert!(ts > 0);

    let encoded: String = lua.load(r#"return base64_encode("test")"#).eval().unwrap();
    let decoded: String = lua
        .load(format!(r#"return base64_decode("{}")"#, encoded))
        .eval()
        .unwrap();
    assert_eq!(decoded, "test");
}

#[test]
fn test_regex_match() {
    let lua = create_crew_lua().unwrap();
    let result: bool = lua
        .load(r#"return regex.match("\\d+", "hello 42 world")"#)
        .eval()
        .unwrap();
    assert!(result);

    let result: bool = lua
        .load(r#"return regex.match("\\d+", "no numbers here")"#)
        .eval()
        .unwrap();
    assert!(!result);
}

#[test]
fn test_regex_find() {
    let lua = create_crew_lua().unwrap();
    let result: String = lua
        .load(r#"return regex.find("\\d+", "hello 42 world")"#)
        .eval()
        .unwrap();
    assert_eq!(result, "42");
}

#[test]
fn test_regex_find_all() {
    let lua = create_crew_lua().unwrap();
    let result: Vec<String> = lua
        .load(
            r#"
        local matches = regex.find_all("\\d+", "a1 b22 c333")
        local out = {}
        for i = 1, #matches do out[i] = matches[i] end
        return out
        "#,
        )
        .eval()
        .unwrap();
    assert_eq!(result, vec!["1", "22", "333"]);
}

#[test]
fn test_regex_captures() {
    let lua = create_crew_lua().unwrap();
    let (full, year, month): (String, String, String) = lua
        .load(
            r#"
        local caps = regex.captures("(\\d{4})-(\\d{2})", "date: 2026-03-18")
        return caps[0], caps[1], caps[2]
        "#,
        )
        .eval()
        .unwrap();
    assert_eq!(full, "2026-03");
    assert_eq!(year, "2026");
    assert_eq!(month, "03");
}

#[test]
fn test_regex_replace() {
    let lua = create_crew_lua().unwrap();
    let result: String = lua
        .load(r#"return regex.replace("\\d+", "a1 b2 c3", "X")"#)
        .eval()
        .unwrap();
    assert_eq!(result, "aX b2 c3");
}

#[test]
fn test_regex_replace_all() {
    let lua = create_crew_lua().unwrap();
    let result: String = lua
        .load(r#"return regex.replace_all("\\d+", "a1 b2 c3", "X")"#)
        .eval()
        .unwrap();
    assert_eq!(result, "aX bX cX");
}

#[test]
fn test_regex_split() {
    let lua = create_crew_lua().unwrap();
    let result: Vec<String> = lua
        .load(
            r#"
        local parts = regex.split("[,;]\\s*", "a, b; c,d")
        local out = {}
        for i = 1, #parts do out[i] = parts[i] end
        return out
        "#,
        )
        .eval()
        .unwrap();
    assert_eq!(result, vec!["a", "b", "c", "d"]);
}

#[test]
fn test_regex_available_in_tool_lua() {
    let lua = create_tool_lua().unwrap();
    let result: bool = lua
        .load(r#"return regex.match("[a-z]+", "hello")"#)
        .eval()
        .unwrap();
    assert!(result);
}

#[test]
fn test_validate_json_lua_global() {
    let lua = create_crew_lua().unwrap();
    let result: bool = lua
        .load(
            r#"
        local result = validate_json(
            '{"name": "Alice", "age": 30}',
            {type = "object", properties = {name = {type = "string"}, age = {type = "integer"}}, required = {"name", "age"}}
        )
        return result.valid
    "#,
        )
        .eval()
        .unwrap();
    assert!(result);
}

#[test]
fn test_validate_json_lua_invalid() {
    let lua = create_crew_lua().unwrap();
    let result: bool = lua
        .load(
            r#"
        local result = validate_json(
            '{"name": 123}',
            {type = "object", properties = {name = {type = "string"}}, required = {"name"}}
        )
        return result.valid
    "#,
        )
        .eval()
        .unwrap();
    assert!(!result);
}

#[test]
fn test_template_global() {
    ironcrew::tools::template_render::configure_worker_executable(
        env!("CARGO_BIN_EXE_ironcrew").into(),
    )
    .unwrap();
    let lua = create_crew_lua().unwrap();
    let result: String = lua
        .load(r#"return template("Hello {{ name }}, you have {{ count }} items.", {name = "Alice", count = 42})"#)
        .eval()
        .unwrap();
    assert_eq!(result, "Hello Alice, you have 42 items.");
}

#[test]
fn test_template_with_loop() {
    ironcrew::tools::template_render::configure_worker_executable(
        env!("CARGO_BIN_EXE_ironcrew").into(),
    )
    .unwrap();
    let lua = create_crew_lua().unwrap();
    let result: String = lua
        .load(r#"return template("{% for item in items %}{{ item }},{% endfor %}", {items = {"a", "b", "c"}})"#)
        .eval()
        .unwrap();
    assert_eq!(result, "a,b,c,");
}

#[test]
fn test_template_available_in_tool_lua() {
    ironcrew::tools::template_render::configure_worker_executable(
        env!("CARGO_BIN_EXE_ironcrew").into(),
    )
    .unwrap();
    let lua = create_tool_lua().unwrap();
    let result: String = lua
        .load(r#"return template("{{ x }} + {{ y }}", {x = 1, y = 2})"#)
        .eval()
        .unwrap();
    assert_eq!(result, "1 + 2");
}
