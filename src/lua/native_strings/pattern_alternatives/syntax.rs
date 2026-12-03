use std::fmt::Write;

use super::Pattern;

const MAX_REGEX_BYTES: usize = 32 * 1024;

/// Recognize the regular part of Lua's byte-pattern grammar. Constructs
/// whose semantics require the native matcher return None.
pub(super) fn translate(mut input: &[u8], allow_anchor: bool) -> Option<Pattern> {
    let mut regex = String::new();
    if allow_anchor && input.first() == Some(&b'^') {
        regex.push_str(r"\A");
        input = &input[1..];
    }
    let mut captures = 0;
    let mut depth = 0;
    let mut saw_repeat = false;
    let mut linear_iteration = true;
    let mut atom_count = 0;
    let mut repeated_literal = None;
    let mut terminal_literal = None;
    while let Some((&token, rest)) = input.split_first() {
        if regex.len() >= MAX_REGEX_BYTES {
            return None;
        }
        match token {
            b'(' => {
                if rest.starts_with(b")") || captures == 32 {
                    return None; // Lua position capture, or too many captures.
                }
                depth += 1;
                captures += 1;
                regex.push('(');
                input = rest;
                continue;
            }
            b')' => {
                if depth == 0 {
                    return None;
                }
                depth -= 1;
                regex.push(')');
                input = rest;
                continue;
            }
            b'$' if rest.is_empty() => {
                regex.push_str(r"\z");
                linear_iteration = false;
                if atom_count == 1 {
                    terminal_literal = repeated_literal;
                }
                break;
            }
            _ => {}
        }

        linear_iteration &= !saw_repeat;
        atom_count += 1;
        let mut literal_atom = None;
        input = match token {
            b'.' => {
                regex.push('.');
                rest
            }
            b'%' => {
                let (&escaped, remaining) = rest.split_first()?;
                if matches!(escaped, b'b' | b'f' | b'0'..=b'9') {
                    return None;
                }
                if escaped.is_ascii_alphabetic() {
                    let set = byte_set(|byte| matches_escape(escaped, byte));
                    write_set(&mut regex, &set);
                } else {
                    literal_atom = Some(escaped);
                    write_byte(&mut regex, escaped);
                }
                remaining
            }
            b'[' => {
                let (set, remaining) = bracket_set(rest)?;
                write_set(&mut regex, &set);
                remaining
            }
            literal => {
                literal_atom = Some(literal);
                write_byte(&mut regex, literal);
                rest
            }
        };
        if let Some((&repeat, remaining)) = input
            .split_first()
            .filter(|(token, _)| matches!(token, b'*' | b'+' | b'?' | b'-'))
        {
            saw_repeat = true;
            repeated_literal = literal_atom;
            if repeat == b'-' {
                regex.push_str("*?");
            } else {
                regex.push(char::from(repeat));
            }
            input = remaining;
        }
    }
    (depth == 0 && regex.len() <= MAX_REGEX_BYTES).then_some(Pattern {
        regex,
        linear_iteration,
        terminal_literal,
        captures,
    })
}

fn bracket_set(mut input: &[u8]) -> Option<([bool; 256], &[u8])> {
    let negated = input.starts_with(b"^");
    if negated {
        input = &input[1..];
    }
    let mut set = [false; 256];
    // Lua treats ']' at the first position as a literal member.
    loop {
        let (&item, rest) = input.split_first()?;
        input = if item == b'%' {
            let (&escaped, remaining) = rest.split_first()?;
            for byte in u8::MIN..=u8::MAX {
                set[usize::from(byte)] |= matches_escape(escaped, byte);
            }
            remaining
        } else if let [b'-', end, remaining @ ..] = rest
            && *end != b']'
        {
            for byte in item..=*end {
                set[usize::from(byte)] = true;
            }
            remaining
        } else {
            set[usize::from(item)] = true;
            rest
        };
        if let Some(remaining) = input.strip_prefix(b"]") {
            if negated {
                for member in &mut set {
                    *member = !*member;
                }
            }
            return Some((set, remaining));
        }
    }
}

fn byte_set(predicate: impl Fn(u8) -> bool) -> [bool; 256] {
    std::array::from_fn(|index| predicate(index as u8))
}

fn matches_escape(escaped: u8, byte: u8) -> bool {
    let matched = match escaped.to_ascii_lowercase() {
        b'a' => byte.is_ascii_alphabetic(),
        b'c' => byte.is_ascii_control(),
        b'd' => byte.is_ascii_digit(),
        b'g' => byte.is_ascii_graphic(),
        b'l' => byte.is_ascii_lowercase(),
        b'p' => byte.is_ascii_punctuation(),
        b's' => matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | 11 | 12),
        b'u' => byte.is_ascii_uppercase(),
        b'w' => byte.is_ascii_alphanumeric(),
        b'x' => byte.is_ascii_hexdigit(),
        b'z' => byte == 0,
        _ => return escaped == byte,
    };
    matched != escaped.is_ascii_uppercase()
}

fn write_byte(output: &mut String, byte: u8) {
    if byte.is_ascii_alphanumeric() {
        output.push(char::from(byte));
    } else {
        write!(output, r"\x{byte:02x}").expect("writing to a String cannot fail");
    }
}

fn write_set(output: &mut String, set: &[bool; 256]) {
    // The Rust byte-regex empty set is expressed as a subtraction.
    if !set.iter().any(|member| *member) {
        output.push_str(r"[\x00--\x00]");
        return;
    }
    output.push('[');
    let mut bytes = (u8::MIN..=u8::MAX).peekable();
    while let Some(first) = bytes.next() {
        if !set[usize::from(first)] {
            continue;
        }
        let mut last = first;
        while bytes.peek().is_some_and(|next| set[usize::from(*next)]) {
            last = bytes.next().unwrap();
        }
        write_byte(output, first);
        if last != first {
            output.push('-');
            write_byte(output, last);
        }
    }
    output.push(']');
}
