/// Borrow each literal or braced expression from the original template so
/// validation and expansion interpret the same source boundaries.
pub(super) enum Part<'a> {
    Literal(&'a str),
    Expression(&'a str),
}

pub(super) fn parts(mut input: &str) -> impl Iterator<Item = Part<'_>> {
    std::iter::from_fn(move || {
        if input.is_empty() {
            return None;
        }
        let Some(offset) = input.find("${") else {
            return Some(Part::Literal(std::mem::take(&mut input)));
        };
        if offset != 0 {
            let (literal, rest) = input.split_at(offset);
            input = rest;
            return Some(Part::Literal(literal));
        }

        let expression = &input[2..];
        let mut depth = 1;
        for (index, byte) in expression.bytes().enumerate() {
            if byte == b'{' {
                depth += 1;
            } else if byte == b'}' {
                depth -= 1;
                if depth == 0 {
                    input = &expression[index + 1..];
                    return Some(Part::Expression(&expression[..index]));
                }
            }
        }
        // Keep the existing behavior for an unterminated placeholder. The
        // remaining input is consumed as the expression.
        input = "";
        Some(Part::Expression(expression))
    })
}
