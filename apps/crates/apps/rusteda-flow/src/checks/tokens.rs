// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

use crate::{
    design::ResourceLimits,
    error::{Error, Result},
};

#[derive(Clone, Copy, Debug)]
pub(super) struct Token<'a> {
    pub text: &'a str,
    pub start: usize,
    pub end: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Format {
    Verilog,
    Layout,
    Liberty,
}

pub(super) fn lex<'a>(
    source: &'a str,
    format: Format,
    limits: &ResourceLimits,
) -> Result<Vec<Token<'a>>> {
    if source.len() as u64 > limits.max_text_bytes || source.as_bytes().contains(&0) {
        return Err(Error::new(
            "CHECK_INPUT",
            "source exceeds text bounds or contains NUL",
        ));
    }
    let bytes = source.as_bytes();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let start = i;
        let byte = bytes[i];
        let tail = &source[i..];
        if byte.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if (format == Format::Layout && byte == b'#')
            || (format != Format::Layout && tail.starts_with("//"))
        {
            i += tail.find('\n').unwrap_or(tail.len());
            continue;
        }
        if format != Format::Layout && tail.starts_with("/*") {
            i += delimited(tail, "*/", "comment")?;
            continue;
        }
        if format == Format::Verilog
            && tail.starts_with("(*")
            && !tail[2..].trim_start().starts_with(')')
        {
            i += delimited(tail, "*)", "attribute")?;
            continue;
        }
        if byte == b'"' {
            i = quoted(bytes, i)?;
        } else if format == Format::Verilog && byte == b'\\' {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_graphic() {
                i += 1;
            }
            if i == start + 1 || bytes.get(i).is_none_or(|b| !b.is_ascii_whitespace()) {
                return Err(Error::new("CHECK_VERILOG", "invalid escaped identifier"));
            }
        } else if punctuation(byte, format) {
            i += 1;
        } else {
            while i < bytes.len()
                && !bytes[i].is_ascii_whitespace()
                && bytes[i] != b'"'
                && !punctuation(bytes[i], format)
                && !(format != Format::Layout
                    && bytes[i] == b'/'
                    && matches!(bytes.get(i + 1), Some(b'/' | b'*')))
            {
                i += 1;
            }
        }
        if i == start {
            return Err(Error::new("CHECK_INPUT", "invalid token"));
        }
        if tokens.len() == limits.max_tokens {
            return Err(Error::new("DESIGN_BUDGET", "token limit exceeded"));
        }
        tokens.push(Token {
            text: &source[start..i],
            start,
            end: i,
        });
    }
    Ok(tokens)
}

fn punctuation(byte: u8, format: Format) -> bool {
    match format {
        Format::Layout => matches!(byte, b'(' | b')' | b';'),
        Format::Liberty => matches!(byte, b'(' | b')' | b';' | b':' | b',' | b'{' | b'}'),
        Format::Verilog => {
            byte.is_ascii() && !byte.is_ascii_alphanumeric() && !matches!(byte, b'_' | b'$' | b'\'')
        }
    }
}

fn delimited(text: &str, end: &str, kind: &str) -> Result<usize> {
    text[2..]
        .find(end)
        .map(|pos| pos + 2 + end.len())
        .ok_or_else(|| Error::new("CHECK_INPUT", format!("unterminated {kind}")))
}

fn quoted(bytes: &[u8], mut i: usize) -> Result<usize> {
    i += 1;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => return Ok(i + 1),
            b'\\' => i += 2,
            _ => i += 1,
        }
    }
    Err(Error::new("CHECK_INPUT", "unterminated quoted string"))
}

pub(super) fn name(text: &str) -> &str {
    text.strip_prefix('\\').unwrap_or(text)
}

pub(super) fn word(text: &str) -> &str {
    text.strip_prefix('"')
        .and_then(|t| t.strip_suffix('"'))
        .unwrap_or(text)
}

pub(super) fn at<'a>(tokens: &[Token<'a>], i: usize) -> &'a str {
    tokens.get(i).map_or("", |t| t.text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verilog_star_sensitivity_is_not_an_attribute() {
        let limits = ResourceLimits::default();
        for src in [
            "module m; always @(*) y = a; endmodule",
            "module m; always @ (*) y = a; endmodule",
            "module m; always @ ( * ) y = a; endmodule",
            "module m; (* full_case *) case (s) 1'b0: y = a; endcase endmodule",
        ] {
            let toks = lex(src, Format::Verilog, &limits).expect(src);
            assert!(!toks.is_empty());
        }
    }
}
