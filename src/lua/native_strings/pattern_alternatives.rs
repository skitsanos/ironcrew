use mlua::{Error, Lua, MultiValue, Result, Value};

use super::pattern_work::{MAX_PATTERN_WORK, work_limit};
use crate::lua::limits::charge_native_work;

mod syntax;

pub(super) struct Pattern {
    regex: String,
    linear_iteration: bool,
    terminal_literal: Option<u8>,
    captures: usize,
}

impl Pattern {
    pub(super) fn translate(pattern: &[u8], allow_anchor: bool) -> Option<Self> {
        syntax::translate(pattern, allow_anchor)
    }

    /// Fixed prefixes can fail at each start. A terminal repeat advances
    /// past the bytes it scans, except for an end assertion which can be
    /// bounded separately for a single repeated literal. The global loops
    /// can revisit each start once for duplicate empty matches.
    pub(super) fn iteration_cost(&self, pattern_bytes: usize, subject: &[u8]) -> Option<usize> {
        let per_position = (pattern_bytes + 1) * 4 + 2 * self.captures * self.captures;
        let repeat_factor = if self.linear_iteration {
            1
        } else {
            // A repeat followed by an end anchor can backtrack. For a
            // single literal atom, each attempt can only inspect or retry
            // the actual run of that byte at the attempted start.
            let byte = self.terminal_literal?;
            let mut current = 0;
            let mut longest = 0;
            for &value in subject {
                current = if value == byte { current + 1 } else { 0 };
                longest = longest.max(current);
            }
            longest + 1
        };
        let work = (subject.len() + 1)
            .saturating_mul(per_position)
            .saturating_mul(repeat_factor);
        (work <= MAX_PATTERN_WORK).then_some(work)
    }

    /// Translate a single search to a byte regex with bounded compile size
    /// and worst-case search proportional to pattern size times input size.
    pub(super) fn search(
        &self,
        lua: &Lua,
        subject: &[u8],
        init: Option<i64>,
        find: bool,
    ) -> Result<MultiValue> {
        let start = initial_offset(subject.len(), init.unwrap_or(1));
        if start > subject.len() {
            return Ok(MultiValue::from_vec(vec![Value::Nil]));
        }
        let work = (self.regex.len() + 1).saturating_mul(subject.len() - start + 1);
        if work > MAX_PATTERN_WORK {
            return Err(work_limit());
        }
        charge_native_work(lua, work)?;
        let regex = regex::bytes::RegexBuilder::new(&self.regex)
            .unicode(false)
            .dot_matches_new_line(true)
            .nest_limit(64)
            .size_limit(256 * 1024)
            .dfa_size_limit(256 * 1024)
            .build()
            .map_err(|_| work_limit())?;
        let Some(captures) = regex.captures(&subject[start..]) else {
            return Ok(MultiValue::from_vec(vec![Value::Nil]));
        };
        let matched = captures.get(0).expect("a match includes the full span");
        let mut output = MultiValue::new();
        if find {
            output.push_back(Value::Integer((start + matched.start() + 1) as i64));
            output.push_back(Value::Integer((start + matched.end()) as i64));
        }
        for group in captures
            .iter()
            .skip(usize::from(find || captures.len() > 1))
        {
            let group = group.ok_or_else(|| Error::runtime("invalid Lua pattern capture"))?;
            output.push_back(Value::String(lua.create_string(group.as_bytes())?));
        }
        Ok(output)
    }
}

/// Lua uses one-based positions. Negative indexes count backward from the
/// end, and sufficiently negative indexes start at the beginning.
fn initial_offset(subject_len: usize, init: i64) -> usize {
    if init < 0 {
        subject_len.saturating_sub(usize::try_from(init.unsigned_abs()).unwrap_or(usize::MAX))
    } else {
        usize::try_from(init.saturating_sub(1).max(0)).unwrap_or(usize::MAX)
    }
}
