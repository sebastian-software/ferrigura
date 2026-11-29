// SPDX-License-Identifier: MPL-2.0 AND MIT
// Source: mazznoer/csscolorparser 0.2.0, calc.go.

const MAX_DEPTH: u8 = 64;
const PREFIX_BINDING: u8 = 5;

pub(super) fn component(value: &str, alpha: f64) -> Option<(f64, bool)> {
    if value == "none" {
        return Some((0.0, false));
    }
    if value == "alpha" {
        return Some((alpha, false));
    }
    if let Some(number) = value.strip_suffix('%') {
        return decimal(number).map(|number| (number / 100.0, true));
    }
    if let Some(expression) = value
        .strip_prefix("calc(")
        .and_then(|expression| expression.strip_suffix(')'))
    {
        let mut parser = Parser {
            input: expression,
            token: Token::End,
            alpha,
        };
        parser.advance();
        let result = parser.expression(0, 0)?;
        return (parser.token == Token::End && result.is_finite()).then_some((result, false));
    }
    decimal(value).map(|number| (number, false))
}

fn decimal(raw: &str) -> Option<f64> {
    let unsigned = raw.strip_prefix(['+', '-']).unwrap_or(raw);
    if raw.contains('_') || unsigned.starts_with("0x") {
        return None;
    }
    let value: f64 = raw.parse().ok()?;
    value.is_finite().then_some(value)
}

pub(super) const fn is_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\x0c' | b'\r')
}

#[derive(Clone, Copy, PartialEq)]
enum Token {
    End,
    Invalid,
    Number(f64),
    Alpha,
    Operator(Operator),
    Open,
    Close,
}

#[derive(Clone, Copy, PartialEq)]
enum Operator {
    Add,
    Subtract,
    Multiply,
    Divide,
}

impl Operator {
    const fn binding(self) -> (u8, u8) {
        match self {
            Self::Add | Self::Subtract => (1, 2),
            Self::Multiply | Self::Divide => (3, 4),
        }
    }

    fn evaluate(self, left: f64, right: f64) -> f64 {
        match self {
            Self::Add => left + right,
            Self::Subtract => left - right,
            Self::Multiply => left * right,
            Self::Divide => left / right,
        }
    }
}

struct Parser<'a> {
    input: &'a str,
    token: Token,
    alpha: f64,
}

impl Parser<'_> {
    fn advance(&mut self) {
        self.input = self
            .input
            .trim_start_matches(|ch: char| ch.is_ascii() && is_space(ch as u8));
        let Some(&first) = self.input.as_bytes().first() else {
            self.token = Token::End;
            return;
        };
        let (token, consumed) = match first {
            b'+' => (Token::Operator(Operator::Add), 1),
            b'-' => (Token::Operator(Operator::Subtract), 1),
            b'*' => (Token::Operator(Operator::Multiply), 1),
            b'/' => (Token::Operator(Operator::Divide), 1),
            b'(' => (Token::Open, 1),
            b')' => (Token::Close, 1),
            b'0'..=b'9' | b'.' => number(self.input),
            b'a'..=b'z' => identifier(self.input),
            _ => (Token::Invalid, 0),
        };
        self.token = token;
        self.input = &self.input[consumed..];
    }

    fn expression(&mut self, minimum: u8, depth: u8) -> Option<f64> {
        if depth > MAX_DEPTH {
            return None;
        }
        let mut left = self.operand(depth + 1)?;
        while let Token::Operator(operator) = self.token {
            let (left_binding, right_binding) = operator.binding();
            if left_binding < minimum {
                break;
            }
            self.advance();
            left = operator.evaluate(left, self.expression(right_binding, depth + 1)?);
        }
        Some(left)
    }

    fn operand(&mut self, depth: u8) -> Option<f64> {
        let token = self.token;
        self.advance();
        match token {
            Token::Number(number) => Some(number),
            Token::Alpha => Some(self.alpha),
            Token::Operator(Operator::Add) => self.expression(PREFIX_BINDING, depth),
            Token::Operator(Operator::Subtract) => {
                self.expression(PREFIX_BINDING, depth).map(|n| -n)
            }
            Token::Open => {
                let result = self.expression(0, depth)?;
                if self.token != Token::Close {
                    return None;
                }
                self.advance();
                Some(result)
            }
            _ => None,
        }
    }
}

fn number(input: &str) -> (Token, usize) {
    let mut dot = false;
    let consumed = input
        .bytes()
        .take_while(|&byte| {
            if byte == b'.' && !dot {
                dot = true;
                true
            } else {
                byte.is_ascii_digit()
            }
        })
        .count();
    let token = input[..consumed]
        .parse()
        .map_or(Token::Invalid, Token::Number);
    (token, consumed)
}

fn identifier(input: &str) -> (Token, usize) {
    let consumed = input.bytes().take_while(u8::is_ascii_lowercase).count();
    let token = match &input[..consumed] {
        "alpha" => Token::Alpha,
        _ => Token::Invalid,
    };
    (token, consumed)
}
