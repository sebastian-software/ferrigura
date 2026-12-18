//! The value of a configuration, as the reference's JavaScript objects hold it: `null`, booleans,
//! numbers, strings, arrays and objects.
//!
//! It is JSON with one difference: a number may be `NaN` or infinite, because YAML reads `.nan`,
//! `.inf` and `-.inf` as numbers and a configuration keeps them as numbers. A string in their place
//! would let a numeric option turn into text without anybody noticing. Only the JSON that the
//! differential run writes spells them out, as the strings `"NaN"`, `"Infinity"` and `"-Infinity"`.
//!
//! The value is also a serde deserializer, so the typed view of the configuration reads it
//! directly: a number that is whole becomes an integer, every other number an `f64`.

use std::collections::{BTreeMap, btree_map};
use std::vec;

use serde::de::{self, DeserializeSeed, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// A configuration value. Objects are sorted by key, as JSON written by `serde_json` is without
/// its `preserve_order` feature.
#[derive(Debug, Default)]
pub enum Value {
    /// `null`.
    #[default]
    Null,
    /// A boolean.
    Bool(bool),
    /// A number, which may be `NaN` or infinite.
    Number(f64),
    /// A string.
    String(String),
    /// An array.
    Array(Vec<Value>),
    /// An object.
    Object(BTreeMap<String, Value>),
}

/// Drops a [`Value`] iteratively so deep caller-constructed trees cannot overflow the call stack.
///
/// [`Value`] intentionally does not implement [`Drop`] so downstream callers can destructure its
/// variants by value.
pub fn drop_iterative(value: Value) {
    let mut stack = Vec::new();
    match value {
        Value::Array(items) => stack.extend(items),
        Value::Object(map) => stack.extend(map.into_values()),
        _ => return,
    }
    while let Some(current) = stack.pop() {
        match current {
            Value::Array(items) => stack.extend(items),
            Value::Object(map) => stack.extend(map.into_values()),
            _ => {}
        }
    }
}

impl PartialEq for Value {
    fn eq(&self, other: &Self) -> bool {
        let mut stack = vec![(self, other)];
        while let Some((left, right)) = stack.pop() {
            match (left, right) {
                (Self::Null, Self::Null) => {}
                (Self::Bool(a), Self::Bool(b)) if a == b => {}
                (Self::Number(a), Self::Number(b)) if a == b => {}
                (Self::String(a), Self::String(b)) if a == b => {}
                (Self::Array(a), Self::Array(b)) if a.len() == b.len() => {
                    stack.extend(a.iter().zip(b.iter()));
                }
                (Self::Object(a), Self::Object(b)) if a.len() == b.len() => {
                    for ((ka, va), (kb, vb)) in a.iter().zip(b.iter()) {
                        if ka != kb {
                            return false;
                        }
                        stack.push((va, vb));
                    }
                }
                _ => return false,
            }
        }
        true
    }
}

impl Clone for Value {
    fn clone(&self) -> Self {
        enum Frame<'a> {
            Array {
                src: &'a [Value],
                index: usize,
                out: Vec<Value>,
            },
            Object {
                iter: btree_map::Iter<'a, String, Value>,
                pending_key: Option<String>,
                out: BTreeMap<String, Value>,
            },
        }

        let mut stack: Vec<Frame<'_>> = Vec::new();
        let mut next: Option<&Value> = Some(self);
        let mut ready: Option<Value> = None;

        loop {
            if let Some(value) = next.take() {
                match value {
                    Self::Null => ready = Some(Self::Null),
                    Self::Bool(flag) => ready = Some(Self::Bool(*flag)),
                    Self::Number(number) => ready = Some(Self::Number(*number)),
                    Self::String(text) => ready = Some(Self::String(text.clone())),
                    Self::Array(items) => {
                        stack.push(Frame::Array {
                            src: items,
                            index: 0,
                            out: Vec::with_capacity(items.len()),
                        });
                    }
                    Self::Object(map) => {
                        stack.push(Frame::Object {
                            iter: map.iter(),
                            pending_key: None,
                            out: BTreeMap::new(),
                        });
                    }
                }
            }

            if let Some(value) = ready.take() {
                match stack.last_mut() {
                    Some(Frame::Array { out, .. }) => out.push(value),
                    Some(Frame::Object {
                        pending_key, out, ..
                    }) => {
                        if let Some(key) = pending_key.take() {
                            out.insert(key, value);
                        }
                    }
                    None => return value,
                }
            }

            match stack.last_mut() {
                Some(Frame::Array { src, index, .. }) => {
                    if *index < src.len() {
                        next = Some(&src[*index]);
                        *index += 1;
                    } else if let Some(Frame::Array { out, .. }) = stack.pop() {
                        ready = Some(Self::Array(out));
                    }
                }
                Some(Frame::Object {
                    iter, pending_key, ..
                }) => {
                    if let Some((key, value)) = iter.next() {
                        *pending_key = Some(key.clone());
                        next = Some(value);
                    } else if let Some(Frame::Object { out, .. }) = stack.pop() {
                        ready = Some(Self::Object(out));
                    }
                }
                None => unreachable!("clone always finishes with a ready value"),
            }
        }
    }
}

impl Value {
    /// Clones this value iteratively, replacing any nested array or object beyond `max_depth`
    /// containers with an empty one so the returned value is always safe to drop recursively.
    #[must_use]
    pub fn clone_bounded(&self, max_depth: usize) -> Self {
        enum Frame<'a> {
            Array {
                src: &'a [Value],
                index: usize,
                out: Vec<Value>,
            },
            Object {
                iter: btree_map::Iter<'a, String, Value>,
                pending_key: Option<String>,
                out: BTreeMap<String, Value>,
            },
        }

        let mut stack: Vec<Frame<'_>> = Vec::new();
        let mut next: Option<&Value> = Some(self);
        let mut ready: Option<Value> = None;

        loop {
            if let Some(value) = next.take() {
                match value {
                    Self::Null => ready = Some(Self::Null),
                    Self::Bool(flag) => ready = Some(Self::Bool(*flag)),
                    Self::Number(number) => ready = Some(Self::Number(*number)),
                    Self::String(text) => ready = Some(Self::String(text.clone())),
                    Self::Array(_) if stack.len() >= max_depth => {
                        ready = Some(Self::Array(Vec::new()));
                    }
                    Self::Object(_) if stack.len() >= max_depth => {
                        ready = Some(Self::Object(BTreeMap::new()));
                    }
                    Self::Array(items) => {
                        stack.push(Frame::Array {
                            src: items,
                            index: 0,
                            out: Vec::with_capacity(items.len()),
                        });
                    }
                    Self::Object(map) => {
                        stack.push(Frame::Object {
                            iter: map.iter(),
                            pending_key: None,
                            out: BTreeMap::new(),
                        });
                    }
                }
            }

            if let Some(value) = ready.take() {
                match stack.last_mut() {
                    Some(Frame::Array { out, .. }) => out.push(value),
                    Some(Frame::Object {
                        pending_key, out, ..
                    }) => {
                        if let Some(key) = pending_key.take() {
                            out.insert(key, value);
                        }
                    }
                    None => return value,
                }
            }

            match stack.last_mut() {
                Some(Frame::Array { src, index, .. }) => {
                    if *index < src.len() {
                        next = Some(&src[*index]);
                        *index += 1;
                    } else if let Some(Frame::Array { out, .. }) = stack.pop() {
                        ready = Some(Self::Array(out));
                    }
                }
                Some(Frame::Object {
                    iter, pending_key, ..
                }) => {
                    if let Some((key, value)) = iter.next() {
                        *pending_key = Some(key.clone());
                        next = Some(value);
                    } else if let Some(Frame::Object { out, .. }) = stack.pop() {
                        ready = Some(Self::Object(out));
                    }
                }
                None => unreachable!("bounded clone always finishes with a ready value"),
            }
        }
    }

    /// An empty object.
    #[must_use]
    pub fn empty_object() -> Self {
        Self::Object(BTreeMap::new())
    }

    /// The value of a key, if this is an object that has the key.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Self::Object(map) => map.get(key),
            _ => None,
        }
    }

    /// The value of a key, mutably, if this is an object that has the key.
    pub fn get_mut(&mut self, key: &str) -> Option<&mut Value> {
        match self {
            Self::Object(map) => map.get_mut(key),
            _ => None,
        }
    }

    /// The text, if this is a string.
    #[must_use]
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(text) => Some(text),
            _ => None,
        }
    }

    /// The number, if this is a number.
    #[must_use]
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Number(number) => Some(*number),
            _ => None,
        }
    }

    /// Whether this is `null`.
    #[must_use]
    pub fn is_null(&self) -> bool {
        matches!(self, Self::Null)
    }

    /// Whether this is an object.
    #[must_use]
    pub fn is_object(&self) -> bool {
        matches!(self, Self::Object(_))
    }

    /// Whether this is an array.
    #[must_use]
    pub fn is_array(&self) -> bool {
        matches!(self, Self::Array(_))
    }

    /// The items, if this is an array.
    #[must_use]
    pub fn as_array(&self) -> Option<&Vec<Value>> {
        match self {
            Self::Array(items) => Some(items),
            _ => None,
        }
    }

    /// The entries, if this is an object.
    #[must_use]
    pub fn as_object(&self) -> Option<&BTreeMap<String, Value>> {
        match self {
            Self::Object(map) => Some(map),
            _ => None,
        }
    }

    /// The entries, mutably, if this is an object.
    pub fn as_object_mut(&mut self) -> Option<&mut BTreeMap<String, Value>> {
        match self {
            Self::Object(map) => Some(map),
            _ => None,
        }
    }
}

/// Formats an exact integer `value` into `buf` and returns the slice.
#[inline]
fn format_i64_stack(value: i64, buf: &mut [u8; 24]) -> &str {
    let negative = value < 0;
    let mut n = value.unsigned_abs();
    let mut pos = buf.len();
    loop {
        pos -= 1;
        buf[pos] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    if negative {
        pos -= 1;
        buf[pos] = b'-';
    }
    // SAFETY-free: every byte written is ASCII ('0'..='9' or '-').
    std::str::from_utf8(&buf[pos..]).unwrap_or("0")
}

/// Formats `scaled / 1000.0` (with `scaled != 0` and `scaled % 1000 != 0`) into `buf` as the exact
/// shortest ECMAScript decimal representation, trimming trailing fractional zeros.
#[inline]
fn format_fixed3_stack(scaled: i64, buf: &mut [u8; 24]) -> &str {
    let negative = scaled < 0;
    let abs = scaled.unsigned_abs();
    let mut int_part = abs / 1000;
    let mut frac = (abs % 1000) as u16;
    let mut pos = buf.len();
    let d2 = (frac % 10) as u8;
    frac /= 10;
    let d1 = (frac % 10) as u8;
    let d0 = (frac / 10) as u8;
    if d2 != 0 {
        pos -= 1;
        buf[pos] = b'0' + d2;
        pos -= 1;
        buf[pos] = b'0' + d1;
        pos -= 1;
        buf[pos] = b'0' + d0;
    } else if d1 != 0 {
        pos -= 1;
        buf[pos] = b'0' + d1;
        pos -= 1;
        buf[pos] = b'0' + d0;
    } else {
        pos -= 1;
        buf[pos] = b'0' + d0;
    }
    pos -= 1;
    buf[pos] = b'.';
    loop {
        pos -= 1;
        buf[pos] = b'0' + (int_part % 10) as u8;
        int_part /= 10;
        if int_part == 0 {
            break;
        }
    }
    if negative {
        pos -= 1;
        buf[pos] = b'-';
    }
    std::str::from_utf8(&buf[pos..]).unwrap_or("0")
}

/// Fast-path stack formatter for exact safe integers (`|v| <= 2^53 - 1`) and exact 3-decimal
/// numbers (`|v| <= 1e9`, where `k / 1000.0` is guaranteed to be the unique shortest ECMAScript
/// representation with > 4,000 ULPs of separation from any shorter decimal).
#[inline]
fn try_format_fast(value: f64, buf: &mut [u8; 24]) -> Option<&str> {
    if value == 0.0 {
        return Some("0");
    }
    if !value.is_finite() {
        return None;
    }
    let abs = value.abs();
    if value.fract() == 0.0 && abs <= 9_007_199_254_740_991.0 {
        return Some(format_i64_stack(value as i64, buf));
    }
    if abs <= 1_000_000_000.0 {
        let scaled = (value * 1000.0).round();
        if scaled != 0.0 && scaled / 1000.0 == value {
            return Some(format_fixed3_stack(scaled as i64, buf));
        }
    }
    None
}

/// Appends [`number_text`] directly into `out`, avoiding intermediate `String` allocations and
/// `core::fmt` overhead. Exact safe integers and exact 3-decimal numbers take a fast stack path.
#[inline]
pub fn push_number_text(out: &mut String, value: f64) {
    let mut buf = [0u8; 24];
    if let Some(fast) = try_format_fast(value, &mut buf) {
        out.push_str(fast);
        return;
    }
    out.push_str(ryu_js::Buffer::new().format(value));
}

/// Formats any `f64` as [`number_text`] onto the stack and passes the `&str` slice to `f`
/// without allocating on the heap.
#[inline]
pub fn with_number_text<R>(value: f64, f: impl FnOnce(&str) -> R) -> R {
    let mut buf = [0u8; 24];
    if let Some(fast) = try_format_fast(value, &mut buf) {
        return f(fast);
    }
    let mut ryu = ryu_js::Buffer::new();
    f(ryu.format(value))
}

/// Formats a finite plain-notation `f64` (`0.0` or `1e-6 <= |value| < 1e21`) into a stack buffer
/// with Ryū-js and passes the resulting `&str` to `f`. Returns `None` when the value is non-finite
/// or would use exponent notation.
#[inline]
pub fn with_plain_number_text<R>(value: f64, f: impl FnOnce(&str) -> R) -> Option<R> {
    if value == 0.0 {
        return Some(f("0"));
    }
    let abs = value.abs();
    if !value.is_finite() || !(1e-6..1e21).contains(&abs) {
        return None;
    }
    let mut buf = [0u8; 24];
    if let Some(fast) = try_format_fast(value, &mut buf) {
        return Some(f(fast));
    }
    let mut ryu = ryu_js::Buffer::new();
    Some(f(ryu.format(value)))
}

/// The text of a number as JavaScript writes it (`String(number)`, ECMAScript's
/// `Number::toString`), which the reference's attributes and styles come from: the shortest digits
/// that read back as the number, in plain notation from `1e-6` up to `1e21` and in exponent
/// notation outside that (`1.8369701987210297e-14`, `1e+21`). Both zeros are `0`, and the others
/// that are not finite are `NaN`, `Infinity` and `-Infinity`. This is `svg::number` of
/// `ferrigura-render`, which calls it; [`NumberText`] writes the same text into a buffer.
#[must_use]
pub fn number_text(value: f64) -> String {
    let mut buf = [0u8; 24];
    if let Some(fast) = try_format_fast(value, &mut buf) {
        return fast.to_owned();
    }
    ryu_js::Buffer::new().format(value).to_owned()
}

/// A number that displays as [`number_text`] writes it, for a `write!` or `format!` template: the
/// digits go straight into the destination, without a `String` of their own.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NumberText(pub f64);

impl std::fmt::Display for NumberText {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut buf = [0u8; 24];
        if let Some(fast) = try_format_fast(self.0, &mut buf) {
            return formatter.pad(fast);
        }
        // `pad`, as a `String` argument writes itself, so a width or fill in a template applies.
        formatter.pad(ryu_js::Buffer::new().format(self.0))
    }
}

/// The value of a key of an object, or `null` when it has none, as `serde_json` indexes them.
static NULL: Value = Value::Null;

impl std::ops::Index<&str> for Value {
    type Output = Value;

    fn index(&self, key: &str) -> &Value {
        self.get(key).unwrap_or(&NULL)
    }
}

impl From<&str> for Value {
    fn from(text: &str) -> Self {
        Self::String(text.to_owned())
    }
}

impl From<String> for Value {
    fn from(text: String) -> Self {
        Self::String(text)
    }
}

impl From<serde_json::Value> for Value {
    fn from(value: serde_json::Value) -> Self {
        enum Frame {
            Array {
                src: vec::IntoIter<serde_json::Value>,
                out: Vec<Value>,
            },
            Object {
                src: serde_json::map::IntoIter,
                pending_key: Option<String>,
                out: BTreeMap<String, Value>,
            },
        }

        let mut stack: Vec<Frame> = Vec::new();
        let mut next: Option<serde_json::Value> = Some(value);
        let mut ready: Option<Value> = None;

        loop {
            if let Some(current) = next.take() {
                match current {
                    serde_json::Value::Null => ready = Some(Self::Null),
                    serde_json::Value::Bool(flag) => ready = Some(Self::Bool(flag)),
                    serde_json::Value::Number(number) => {
                        ready = Some(Self::Number(number.as_f64().unwrap_or(f64::NAN)));
                    }
                    serde_json::Value::String(text) => ready = Some(Self::String(text)),
                    serde_json::Value::Array(items) => {
                        let capacity = items.len();
                        stack.push(Frame::Array {
                            src: items.into_iter(),
                            out: Vec::with_capacity(capacity),
                        });
                    }
                    serde_json::Value::Object(map) => {
                        stack.push(Frame::Object {
                            src: map.into_iter(),
                            pending_key: None,
                            out: BTreeMap::new(),
                        });
                    }
                }
            }

            if let Some(converted) = ready.take() {
                match stack.last_mut() {
                    Some(Frame::Array { out, .. }) => out.push(converted),
                    Some(Frame::Object {
                        pending_key, out, ..
                    }) => {
                        if let Some(key) = pending_key.take() {
                            out.insert(key, converted);
                        }
                    }
                    None => return converted,
                }
            }

            match stack.last_mut() {
                Some(Frame::Array { src, .. }) => {
                    if let Some(item) = src.next() {
                        next = Some(item);
                    } else if let Some(Frame::Array { out, .. }) = stack.pop() {
                        ready = Some(Self::Array(out));
                    }
                }
                Some(Frame::Object {
                    src, pending_key, ..
                }) => {
                    if let Some((key, entry)) = src.next() {
                        *pending_key = Some(key);
                        next = Some(entry);
                    } else if let Some(Frame::Object { out, .. }) = stack.pop() {
                        ready = Some(Self::Object(out));
                    }
                }
                None => unreachable!("conversion always finishes with a ready value"),
            }
        }
    }
}

/// The deepest nesting that [`Value`]'s serde `Serialize` and `Deserializer` walks descend into.
const MAX_SERDE_DEPTH: usize = 128;

struct BoundedSerialize<'a> {
    value: &'a Value,
    depth: usize,
}

impl Serialize for BoundedSerialize<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::{Error, SerializeMap, SerializeSeq};

        match self.value {
            Value::Null => serializer.serialize_unit(),
            Value::Bool(flag) => serializer.serialize_bool(*flag),
            Value::Number(number) => serializer.serialize_f64(*number),
            Value::String(text) => serializer.serialize_str(text),
            Value::Array(items) => {
                if self.depth >= MAX_SERDE_DEPTH {
                    return Err(S::Error::custom(format!(
                        "configuration value nesting exceeds {MAX_SERDE_DEPTH} levels"
                    )));
                }
                let mut seq = serializer.serialize_seq(Some(items.len()))?;
                for item in items {
                    seq.serialize_element(&BoundedSerialize {
                        value: item,
                        depth: self.depth + 1,
                    })?;
                }
                seq.end()
            }
            Value::Object(map) => {
                if self.depth >= MAX_SERDE_DEPTH {
                    return Err(S::Error::custom(format!(
                        "configuration value nesting exceeds {MAX_SERDE_DEPTH} levels"
                    )));
                }
                let mut entries = serializer.serialize_map(Some(map.len()))?;
                for (key, value) in map {
                    entries.serialize_entry(
                        key,
                        &BoundedSerialize {
                            value,
                            depth: self.depth + 1,
                        },
                    )?;
                }
                entries.end()
            }
        }
    }
}

impl Serialize for Value {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        BoundedSerialize {
            value: self,
            depth: 0,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Value {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        BoundedValueVisitor { depth: 0 }.deserialize(deserializer)
    }
}

struct BoundedValueVisitor {
    depth: usize,
}

impl<'de> DeserializeSeed<'de> for BoundedValueVisitor {
    type Value = Value;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for BoundedValueVisitor {
    type Value = Value;

    fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("a configuration value")
    }

    fn visit_bool<E>(self, flag: bool) -> Result<Value, E> {
        Ok(Value::Bool(flag))
    }

    fn visit_i64<E>(self, number: i64) -> Result<Value, E> {
        Ok(Value::Number(number as f64))
    }

    fn visit_u64<E>(self, number: u64) -> Result<Value, E> {
        Ok(Value::Number(number as f64))
    }

    fn visit_f64<E>(self, number: f64) -> Result<Value, E> {
        Ok(Value::Number(number))
    }

    fn visit_str<E>(self, text: &str) -> Result<Value, E> {
        Ok(Value::String(text.to_owned()))
    }

    fn visit_string<E>(self, text: String) -> Result<Value, E> {
        Ok(Value::String(text))
    }

    fn visit_unit<E>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_none<E>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_some<D: Deserializer<'de>>(self, deserializer: D) -> Result<Value, D::Error> {
        self.deserialize(deserializer)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Value, A::Error> {
        if self.depth >= MAX_SERDE_DEPTH {
            return Err(de::Error::custom(format!(
                "configuration value nesting exceeds {MAX_SERDE_DEPTH} levels"
            )));
        }
        let mut items = Vec::new();
        while let Some(item) = seq.next_element_seed(Self {
            depth: self.depth + 1,
        })? {
            items.push(item);
        }
        Ok(Value::Array(items))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
        if self.depth >= MAX_SERDE_DEPTH {
            return Err(de::Error::custom(format!(
                "configuration value nesting exceeds {MAX_SERDE_DEPTH} levels"
            )));
        }
        let mut entries = BTreeMap::new();
        while let Some((key, value)) = map.next_entry_seed(
            std::marker::PhantomData::<String>,
            Self {
                depth: self.depth + 1,
            },
        )? {
            entries.insert(key, value);
        }
        Ok(Value::Object(entries))
    }
}

/// Reads a value as a deserializer. Whole numbers are offered as integers, so an `i64` field
/// accepts `500`; other numbers are offered as `f64`, `NaN` and infinity included.
impl<'de> Deserializer<'de> for Value {
    type Error = serde_json::Error;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        BoundedValue {
            value: self,
            depth: 0,
        }
        .deserialize_any(visitor)
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        BoundedValue {
            value: self,
            depth: 0,
        }
        .deserialize_option(visitor)
    }

    fn deserialize_ignored_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        drop_iterative(self);
        visitor.visit_unit()
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string bytes byte_buf
        unit unit_struct newtype_struct seq tuple tuple_struct map struct enum identifier
    }
}

struct BoundedValue {
    value: Value,
    depth: usize,
}

impl Drop for BoundedValue {
    fn drop(&mut self) {
        drop_iterative(std::mem::take(&mut self.value));
    }
}

impl<'de> Deserializer<'de> for BoundedValue {
    type Error = serde_json::Error;

    fn deserialize_any<V: Visitor<'de>>(mut self, visitor: V) -> Result<V::Value, Self::Error> {
        match &mut self.value {
            Value::Null => visitor.visit_unit(),
            Value::Bool(flag) => visitor.visit_bool(*flag),
            Value::Number(number) => {
                let number = *number;
                if number.is_finite() && number.fract() == 0.0 && number.abs() < 9.0e15 {
                    visitor.visit_i64(number as i64)
                } else {
                    visitor.visit_f64(number)
                }
            }
            Value::String(text) => visitor.visit_string(std::mem::take(text)),
            Value::Array(items) => {
                if self.depth >= MAX_SERDE_DEPTH {
                    return Err(de::Error::custom(format!(
                        "configuration value nesting exceeds {MAX_SERDE_DEPTH} levels"
                    )));
                }
                visitor.visit_seq(Items {
                    items: std::mem::take(items).into_iter(),
                    depth: self.depth + 1,
                })
            }
            Value::Object(map) => {
                if self.depth >= MAX_SERDE_DEPTH {
                    return Err(de::Error::custom(format!(
                        "configuration value nesting exceeds {MAX_SERDE_DEPTH} levels"
                    )));
                }
                visitor.visit_map(Entries {
                    entries: std::mem::take(map).into_iter(),
                    value: None,
                    depth: self.depth + 1,
                })
            }
        }
    }

    fn deserialize_option<V: Visitor<'de>>(mut self, visitor: V) -> Result<V::Value, Self::Error> {
        match std::mem::take(&mut self.value) {
            Value::Null => visitor.visit_none(),
            other => visitor.visit_some(BoundedValue {
                value: other,
                depth: self.depth,
            }),
        }
    }

    fn deserialize_ignored_any<V: Visitor<'de>>(
        mut self,
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        drop_iterative(std::mem::take(&mut self.value));
        visitor.visit_unit()
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string bytes byte_buf
        unit unit_struct newtype_struct seq tuple tuple_struct map struct enum identifier
    }
}

struct Items {
    items: vec::IntoIter<Value>,
    depth: usize,
}

impl Drop for Items {
    fn drop(&mut self) {
        for item in self.items.by_ref() {
            drop_iterative(item);
        }
    }
}

impl<'de> SeqAccess<'de> for Items {
    type Error = serde_json::Error;

    fn next_element_seed<T: DeserializeSeed<'de>>(
        &mut self,
        seed: T,
    ) -> Result<Option<T::Value>, Self::Error> {
        match self.items.next() {
            Some(item) => seed
                .deserialize(BoundedValue {
                    value: item,
                    depth: self.depth,
                })
                .map(Some),
            None => Ok(None),
        }
    }
}

struct Entries {
    entries: btree_map::IntoIter<String, Value>,
    value: Option<Value>,
    depth: usize,
}

impl Drop for Entries {
    fn drop(&mut self) {
        if let Some(value) = self.value.take() {
            drop_iterative(value);
        }
        for (_, value) in self.entries.by_ref() {
            drop_iterative(value);
        }
    }
}

impl<'de> MapAccess<'de> for Entries {
    type Error = serde_json::Error;

    fn next_key_seed<K: DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, Self::Error> {
        match self.entries.next() {
            Some((key, value)) => {
                self.value = Some(value);
                seed.deserialize(de::value::StringDeserializer::<serde_json::Error>::new(key))
                    .map(Some)
            }
            None => Ok(None),
        }
    }

    fn next_value_seed<V: DeserializeSeed<'de>>(
        &mut self,
        seed: V,
    ) -> Result<V::Value, Self::Error> {
        match self.value.take() {
            Some(value) => seed.deserialize(BoundedValue {
                value,
                depth: self.depth,
            }),
            None => Err(de::Error::custom("a map value is missing its key")),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_non_finite_number_stays_a_number() {
        let value = Value::Object(BTreeMap::from([(
            "limit".to_owned(),
            Value::Number(f64::INFINITY),
        )]));
        let limit: f64 =
            serde::Deserialize::deserialize(value.get("limit").cloned().unwrap_or_default())
                .unwrap_or(0.0);
        assert!(limit.is_infinite());
    }

    #[test]
    fn whole_numbers_read_into_integers_and_others_into_floats() {
        let whole: i64 = Deserialize::deserialize(Value::Number(500.0)).expect("an integer");
        assert_eq!(whole, 500);
        assert!(i64::deserialize(Value::Number(0.5)).is_err());
        let float: f64 = Deserialize::deserialize(Value::Number(0.5)).expect("a float");
        assert_eq!(float, 0.5);
    }

    #[test]
    fn a_json_value_converts() {
        let value = Value::from(json!({ "a": [1, "x", null], "b": true }));
        assert_eq!(value.get("b"), Some(&Value::Bool(true)));
        assert_eq!(
            value.get("a"),
            Some(&Value::Array(vec![
                Value::Number(1.0),
                Value::String("x".to_owned()),
                Value::Null,
            ]))
        );
    }

    #[test]
    fn a_string_does_not_read_as_a_number() {
        assert!(f64::deserialize(Value::String("Infinity".to_owned())).is_err());
    }

    #[test]
    fn value_variants_can_be_destructured_by_value() {
        let array = Value::Array(vec![Value::String("x".to_owned())]);
        let Value::Array(mut items) = array else {
            panic!("expected array");
        };
        let Value::String(text) = items.pop().expect("one item") else {
            panic!("expected string");
        };
        assert_eq!(text, "x");

        let object = Value::Object(BTreeMap::from([("k".to_owned(), Value::Bool(true))]));
        let Value::Object(map) = object else {
            panic!("expected object");
        };
        assert_eq!(map.get("k"), Some(&Value::Bool(true)));
    }

    #[test]
    fn deserialize_rejects_excessive_nesting() {
        let handle = std::thread::Builder::new()
            .stack_size(2 * 1024 * 1024)
            .spawn(|| {
                let mut deep = Value::Null;
                for _ in 0..5_000 {
                    deep = Value::Array(vec![deep]);
                }
                let result = Value::deserialize(deep);
                assert!(result.is_err());
            })
            .expect("spawn thread");
        handle
            .join()
            .expect("deep value deserialize abort did not overflow");
    }

    #[test]
    fn from_serde_json_handles_deep_nesting_iteratively() {
        let mut json_val = serde_json::Value::String("leaf".to_owned());
        for _ in 0..2_000 {
            json_val = serde_json::Value::Array(vec![json_val]);
        }
        let converted = Value::from(json_val);
        let mut depth = 0;
        let mut cursor = &converted;
        while let Value::Array(items) = cursor {
            depth += 1;
            cursor = &items[0];
        }
        assert_eq!(depth, 2_000);
        assert_eq!(cursor, &Value::String("leaf".to_owned()));
        drop_iterative(converted);
    }

    #[test]
    fn fast_fixed3_number_text_matches_ryu_js_exhaustively() {
        let mut ryu = ryu_js::Buffer::new();
        // Exhaustively verify all 400,001 3-decimal values in [-200.000, +200.000].
        for k in -200_000_i64..=200_000_i64 {
            let v = (k as f64) / 1000.0;
            let expected = ryu.format(v);
            let mut pushed = String::new();
            push_number_text(&mut pushed, v);
            assert_eq!(pushed, expected, "k={k}, v={v:?}");
            assert_eq!(number_text(v), expected, "k={k}, v={v:?}");
            with_number_text(v, |s| assert_eq!(s, expected, "k={k}"));
            assert_eq!(format!("{}", NumberText(v)), expected, "k={k}");
        }
        // Boundary, large, fractional, subnormal, and special values.
        let edge_values = [
            0.0,
            -0.0,
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::MIN_POSITIVE,
            f64::from_bits(1),
            1e-7,
            1e-6,
            0.0001,
            0.0005,
            0.001,
            -0.001,
            0.125,
            0.333,
            1.0 / 3.0,
            999_999_999.999,
            -999_999_999.999,
            1_000_000_000.0,
            1_000_000_000.001,
            9_007_199_254_740_991.0,
            9_007_199_254_740_992.0,
            1e20,
            1e21,
        ];
        for v in edge_values {
            let expected = ryu.format(v);
            let mut pushed = String::new();
            push_number_text(&mut pushed, v);
            assert_eq!(pushed, expected, "v={v:?}");
            assert_eq!(number_text(v), expected, "v={v:?}");
            assert_eq!(format!("{}", NumberText(v)), expected, "v={v:?}");
            let plain = with_plain_number_text(v, str::to_owned);
            let should_be_plain = v == 0.0 || (v.is_finite() && (1e-6..1e21).contains(&v.abs()));
            assert_eq!(plain.is_some(), should_be_plain, "v={v:?}");
            if let Some(s) = plain {
                assert_eq!(s, expected, "plain v={v:?}");
            }
        }
    }
}
