use std::cell::Cell;

use mlua::{Error, FromLua, Function, Lua, LuaString, MultiValue, Result, Table, Value};

use crate::lua::limits::charge_native_work;

mod pattern_alternatives;
mod pattern_work;

const MAX_RESULT_BYTES: usize = 8 * 1024 * 1024;
const MAX_FORMAT_BYTES: usize = 64 * 1024;

#[derive(Clone, Copy)]
enum PatternCall {
    Find,
    Match,
    Iterate,
    Replace,
}

pub(super) fn install(lua: &Lua) -> Result<()> {
    let strings = lua.globals().get::<Table>("string")?;
    for (name, kind) in [
        ("find", PatternCall::Find),
        ("match", PatternCall::Match),
        ("gmatch", PatternCall::Iterate),
        ("gsub", PatternCall::Replace),
    ] {
        let original = strings.get::<Function>(name)?;
        strings.set(
            name,
            lua.create_function(move |lua, mut args: MultiValue| {
                let subject = string_arg(lua, &args, 0)?;
                let pattern = string_arg(lua, &args, 1)?;
                let subject_data = subject.as_bytes();
                let pattern_data = pattern.as_bytes();
                let subject_bytes = subject_data.len();
                let pattern_data = pattern_data.as_ref();
                pattern_work::check_size(subject_bytes, pattern_data.len())?;
                let plain = matches!(kind, PatternCall::Find) && args.get(3).is_some_and(truthy);
                let allow_anchor = !matches!(kind, PatternCall::Iterate);
                let work = match pattern_work::estimate(
                    subject_bytes,
                    pattern_data,
                    allow_anchor,
                    plain,
                ) {
                    Ok(work) => work,
                    Err(limit) if !plain => {
                        // Translation can examine all 256 bytes for a class.
                        charge_native_work(lua, pattern_data.len() * 256)?;
                        let alternative =
                            pattern_alternatives::Pattern::translate(pattern_data, allow_anchor)
                                .ok_or(limit)?;
                        if matches!(kind, PatternCall::Find | PatternCall::Match) {
                            let init = match args.get(2) {
                                None | Some(Value::Nil) => None,
                                _ => Some(integer_arg(lua, &args, 2)?),
                            };
                            return alternative.search(
                                lua,
                                subject_data.as_ref(),
                                init,
                                matches!(kind, PatternCall::Find),
                            );
                        }
                        charge_native_work(lua, subject_bytes)?;
                        alternative
                            .iteration_cost(pattern_data.len(), subject_data.as_ref())
                            .ok_or_else(pattern_work::work_limit)?
                    }
                    Err(error) => return Err(error),
                };
                charge_native_work(lua, work)?;
                if matches!(kind, PatternCall::Replace) {
                    bound_replacement(lua, &mut args, subject_bytes)?;
                }
                original.call::<MultiValue>(args)
            })?,
        )?;
    }

    let original = strings.get::<Function>("rep")?;
    strings.set(
        "rep",
        lua.create_function(move |lua, args: MultiValue| {
            let item = string_arg(lua, &args, 0)?;
            let count = integer_arg(lua, &args, 1)?;
            let separator = match args.get(2) {
                None | Some(Value::Nil) => 0,
                Some(_) => string_arg(lua, &args, 2)?.as_bytes().len(),
            };
            let item_len = item.as_bytes().len();
            if count <= 0 || (item_len == 0 && separator == 0) {
                return lua.create_string(b"");
            }
            let count = usize::try_from(count).unwrap_or(usize::MAX);
            let output = item_len
                .saturating_mul(count)
                .saturating_add(separator.saturating_mul(count - 1));
            charge_result(lua, output)?;
            original.call::<LuaString>(args)
        })?,
    )?;

    let original = strings.get::<Function>("format")?;
    strings.set(
        "format",
        lua.create_function(move |lua, args: MultiValue| {
            let format = string_arg(lua, &args, 0)?;
            let mut size = format.as_bytes().len();
            if size > MAX_FORMAT_BYTES {
                return Err(Error::runtime("Lua string.format source exceeds 64 KiB"));
            }
            for value in args.iter().skip(1) {
                // Lua limits field width/precision to two digits. A string
                // passed to %q can instead expand to four bytes per byte.
                let expansion = match value {
                    Value::String(value) => value.as_bytes().len().saturating_mul(4),
                    Value::Nil | Value::Boolean(_) | Value::Integer(_) | Value::Number(_) => 0,
                    _ => {
                        return Err(Error::runtime(
                            "Lua string.format requires scalar arguments",
                        ));
                    }
                };
                size = size.saturating_add(expansion.max(512));
            }
            charge_result(lua, size)?;
            original.call::<LuaString>(args)
        })?,
    )?;
    Ok(())
}

fn string_arg(lua: &Lua, args: &MultiValue, index: usize) -> Result<LuaString> {
    LuaString::from_lua(args.get(index).cloned().unwrap_or(Value::Nil), lua)
}

fn integer_arg(lua: &Lua, args: &MultiValue, index: usize) -> Result<i64> {
    i64::from_lua(args.get(index).cloned().unwrap_or(Value::Nil), lua)
}

fn truthy(value: &Value) -> bool {
    !matches!(value, Value::Nil | Value::Boolean(false))
}

fn charge_result(lua: &Lua, estimated_bytes: usize) -> Result<()> {
    if estimated_bytes > MAX_RESULT_BYTES {
        return Err(Error::runtime("Lua string result exceeds the 8 MiB limit"));
    }
    charge_native_work(lua, estimated_bytes)
}

fn bound_replacement(lua: &Lua, args: &mut MultiValue, subject_bytes: usize) -> Result<()> {
    let replacement = args.get(2).cloned().unwrap_or(Value::Nil);
    match replacement {
        Value::String(_) | Value::Number(_) | Value::Integer(_) => {
            let replacement = string_arg(lua, args, 2)?;
            let bytes = replacement.as_bytes();
            charge_result(lua, bytes.len())?;
            let substitutions = match args.get(3) {
                None | Some(Value::Nil) => subject_bytes + 1,
                Some(_) => {
                    let limit = integer_arg(lua, args, 3)?.max(0);
                    (usize::try_from(limit).unwrap_or(usize::MAX)).min(subject_bytes + 1)
                }
            };
            // Matches do not overlap. For every capture reference in the
            // replacement, all its expansions together are bounded by the
            // subject, plus the digits of a possible position capture.
            let (mut literals, mut captures) = (0usize, 0usize);
            let mut input = bytes.iter();
            while let Some(&next) = input.next() {
                if next == b'%' && matches!(input.next(), Some(b'0'..=b'9')) {
                    captures += 1;
                } else {
                    literals += 1;
                }
            }
            let size = subject_bytes
                .saturating_add(literals.saturating_mul(substitutions))
                .saturating_add(
                    captures.saturating_mul(subject_bytes.saturating_add(substitutions * 7)),
                );
            charge_result(lua, size)
        }
        Value::Function(_) | Value::Table(_) => {
            let total = Cell::new(subject_bytes);
            let replacement = lua.create_function(move |lua, args: MultiValue| {
                let value = match &replacement {
                    Value::Function(function) => function.call::<Value>(args)?,
                    Value::Table(table) => {
                        table.get::<Value>(args.front().cloned().unwrap_or(Value::Nil))?
                    }
                    _ => unreachable!("checked replacement kind"),
                };
                if let Some(string) = lua.coerce_string(value.clone())? {
                    let bytes = string.as_bytes().len();
                    let next = total.get().saturating_add(bytes);
                    if next > MAX_RESULT_BYTES {
                        return Err(Error::runtime("Lua string result exceeds the 8 MiB limit"));
                    }
                    charge_native_work(lua, bytes)?;
                    total.set(next);
                }
                Ok(value)
            })?;
            args[2] = Value::Function(replacement);
            Ok(())
        }
        _ => Ok(()), // Let Lua report an invalid replacement argument.
    }
}

#[cfg(test)]
mod tests;
