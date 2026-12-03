use std::future::poll_fn;
use std::task::Poll;

use mlua::{Lua, LuaString, Result, Table};
use tokio::runtime::{Handle, RuntimeFlavor};

use super::{MAX_LUA_TEMPLATE_BYTES, MAX_LUA_TEMPLATE_OUTPUT_BYTES, ensure_input_limit};
use crate::lua::json::lua_table_to_json_with_limits;
use crate::lua::json_policy::JsonLimits;
use crate::tools::template_render::{render_for_lua, render_for_lua_async};

pub(super) fn install(lua: &Lua, limits: JsonLimits) -> Result<()> {
    let prepare = move |template: LuaString, data: Table| -> Result<_> {
        let template = template.to_str()?;
        ensure_input_limit(&template, MAX_LUA_TEMPLATE_BYTES, "template source")?;
        Ok((
            template.to_owned(),
            lua_table_to_json_with_limits(&data, limits)?,
        ))
    };
    let template =
        lua.create_async_function(move |lua, (template, data): (LuaString, Table)| {
            let inputs = prepare(template, data);
            let single_thread = Handle::try_current()
                .is_ok_and(|runtime| runtime.runtime_flavor() == RuntimeFlavor::CurrentThread);
            // Read the active thread while mlua holds its lock.
            let yieldable = single_thread
                && lua.exec_raw_lua(|raw| unsafe { mlua::ffi::lua_isyieldable(raw.state()) != 0 });
            async move {
                let (template, data) = inputs?;
                // mlua polls with its no-op waker during a plain Lua resume.
                // A single-thread Tokio host can wait only when Rust drives
                // the coroutine and can schedule another poll.
                let can_wait_async = yieldable
                    && poll_fn(|context| {
                        Poll::Ready(!context.waker().will_wake(futures::task::noop_waker_ref()))
                    })
                    .await;
                let rendered = if can_wait_async {
                    render_for_lua_async(template, data, MAX_LUA_TEMPLATE_OUTPUT_BYTES).await
                } else {
                    render_for_lua(template, data, MAX_LUA_TEMPLATE_OUTPUT_BYTES)
                };
                rendered.map_err(mlua::Error::external)
            }
        })?;
    lua.globals().set("template", template)
}
