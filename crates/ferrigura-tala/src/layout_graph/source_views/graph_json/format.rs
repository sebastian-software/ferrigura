// SPDX-License-Identifier: MPL-2.0
// Source: Go encoding/json marshal semantics used by D2 b463ea5, internal/graphjson/codec.go.

use std::io::{self, Write};

use serde::Serialize;
use serde_json::ser::{Formatter, Serializer};

use super::{GraphJsonError, wire};

pub(super) fn marshal(graph: &wire::Graph) -> Result<Vec<u8>, GraphJsonError> {
    if let Some(value) = graph.invalid_number() {
        let value = if value.is_nan() {
            "NaN"
        } else if value.is_sign_negative() {
            "-Inf"
        } else {
            "+Inf"
        };
        return Err(GraphJsonError::invalid(format!(
            "json: unsupported value: {value}"
        )));
    }
    let mut bytes = Vec::new();
    graph
        .serialize(&mut Serializer::with_formatter(&mut bytes, GoJson))
        .map_err(GraphJsonError::Json)?;
    Ok(bytes)
}

struct GoJson;

impl Formatter for GoJson {
    fn write_f64<W: ?Sized + Write>(&mut self, writer: &mut W, value: f64) -> io::Result<()> {
        if value == 0.0 && value.is_sign_negative() {
            writer.write_all(b"-0")
        } else {
            writer.write_all(ryu_js::Buffer::new().format_finite(value).as_bytes())
        }
    }

    fn write_string_fragment<W: ?Sized + Write>(
        &mut self,
        writer: &mut W,
        fragment: &str,
    ) -> io::Result<()> {
        let mut start = 0;
        for (index, character) in fragment.char_indices() {
            let escaped = match character {
                '<' => "\\u003c",
                '>' => "\\u003e",
                '&' => "\\u0026",
                '\u{2028}' => "\\u2028",
                '\u{2029}' => "\\u2029",
                _ => continue,
            };
            writer.write_all(&fragment.as_bytes()[start..index])?;
            writer.write_all(escaped.as_bytes())?;
            start = index + character.len_utf8();
        }
        writer.write_all(&fragment.as_bytes()[start..])
    }
}
