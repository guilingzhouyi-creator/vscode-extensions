//! Test-only JSON serializer/deserializer helper for [`super::EliasFano`] serde round-trip
//! verification without introducing a `serde_json` dependency on `fg-algorithms`.

use serde::de::value::{MapDeserializer, SeqDeserializer};
use serde::de::{self, IntoDeserializer, Visitor};
use serde::ser::{self, Impossible, SerializeSeq, SerializeStruct};
use serde::Serialize;
use std::fmt::{self, Write as _};

#[derive(Debug)]
pub(super) struct JsonErr(String);

impl fmt::Display for JsonErr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for JsonErr {}

impl ser::Error for JsonErr {
    fn custom<T: fmt::Display>(msg: T) -> Self {
        Self(msg.to_string())
    }
}

impl de::Error for JsonErr {
    fn custom<T: fmt::Display>(msg: T) -> Self {
        Self(msg.to_string())
    }
}

pub(super) fn to_string<T: Serialize>(value: &T) -> Result<String, JsonErr> {
    let mut ser = JsonSer { out: String::new() };
    value.serialize(&mut ser)?;
    Ok(ser.out)
}

pub(super) fn from_str<T: de::DeserializeOwned>(input: &str) -> Result<T, JsonErr> {
    let mut rest = input
        .trim()
        .strip_prefix('{')
        .and_then(|s| s.strip_suffix('}'))
        .ok_or_else(|| JsonErr("expected JSON object".into()))?
        .trim();
    let mut fields = Vec::new();
    while !rest.is_empty() {
        let key_start = rest
            .strip_prefix('"')
            .ok_or_else(|| JsonErr("expected key quote".into()))?;
        let key_end = key_start
            .find('"')
            .ok_or_else(|| JsonErr("unterminated key".into()))?;
        let after_colon = key_start[key_end + 1..]
            .trim_start()
            .strip_prefix(':')
            .ok_or_else(|| JsonErr("expected ':'".into()))?
            .trim_start();
        let (val, next) = if let Some(arr) = after_colon.strip_prefix('[') {
            let end = arr
                .find(']')
                .ok_or_else(|| JsonErr("unterminated array".into()))?;
            let nums = arr[..end]
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| s.parse::<u64>().map_err(|e| JsonErr(e.to_string())))
                .collect::<Result<Vec<_>, _>>()?;
            (FieldVal::Arr(nums), &arr[end + 1..])
        } else {
            let digits = after_colon
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(after_colon.len());
            let num = after_colon[..digits]
                .parse::<u64>()
                .map_err(|e| JsonErr(e.to_string()))?;
            (FieldVal::Num(num), &after_colon[digits..])
        };
        fields.push((&key_start[..key_end], val));
        rest = next
            .trim_start()
            .strip_prefix(',')
            .unwrap_or(next)
            .trim_start();
    }
    T::deserialize(MapDeserializer::new(fields.into_iter()))
}

enum FieldVal {
    Num(u64),
    Arr(Vec<u64>),
}

impl<'de> IntoDeserializer<'de, JsonErr> for FieldVal {
    type Deserializer = Self;
    fn into_deserializer(self) -> Self {
        self
    }
}

impl<'de> de::Deserializer<'de> for FieldVal {
    type Error = JsonErr;
    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, JsonErr> {
        match self {
            Self::Num(n) => visitor.visit_u64(n),
            Self::Arr(items) => visitor.visit_seq(SeqDeserializer::new(items.into_iter())),
        }
    }
    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
        bytes byte_buf option unit unit_struct newtype_struct seq tuple tuple_struct
        map struct enum identifier ignored_any
    }
}

struct JsonSer {
    out: String,
}

macro_rules! ser_unsupported {
    ($($name:ident($($arg:ty),*) -> $ret:ty),* $(,)?) => {
        $(fn $name(self, $(_: $arg),*) -> Result<$ret, JsonErr> {
            Err(JsonErr("unsupported".into()))
        })*
    };
}

macro_rules! ser_uints {
    ($($name:ident($t:ty)),* $(,)?) => {
        $(fn $name(self, v: $t) -> Result<(), JsonErr> {
            self.serialize_u64(u64::from(v))
        })*
    };
}

impl<'a> ser::Serializer for &'a mut JsonSer {
    type Ok = ();
    type Error = JsonErr;
    type SerializeSeq = SeqSer<'a>;
    type SerializeTuple = Impossible<(), JsonErr>;
    type SerializeTupleStruct = Impossible<(), JsonErr>;
    type SerializeTupleVariant = Impossible<(), JsonErr>;
    type SerializeMap = Impossible<(), JsonErr>;
    type SerializeStruct = StructSer<'a>;
    type SerializeStructVariant = Impossible<(), JsonErr>;

    ser_unsupported!(
        serialize_bool(bool) -> (),
        serialize_i8(i8) -> (),
        serialize_i16(i16) -> (),
        serialize_i32(i32) -> (),
        serialize_i64(i64) -> (),
        serialize_f32(f32) -> (),
        serialize_f64(f64) -> (),
        serialize_char(char) -> (),
        serialize_bytes(&[u8]) -> (),
        serialize_none() -> (),
        serialize_unit() -> (),
        serialize_unit_struct(&'static str) -> (),
        serialize_unit_variant(&'static str, u32, &'static str) -> (),
        serialize_tuple(usize) -> Self::SerializeTuple,
        serialize_tuple_struct(&'static str, usize) -> Self::SerializeTupleStruct,
        serialize_tuple_variant(&'static str, u32, &'static str, usize) -> Self::SerializeTupleVariant,
        serialize_map(Option<usize>) -> Self::SerializeMap,
        serialize_struct_variant(&'static str, u32, &'static str, usize) -> Self::SerializeStructVariant,
    );
    ser_uints!(serialize_u8(u8), serialize_u16(u16), serialize_u32(u32));

    fn serialize_some<T: ?Sized + Serialize>(self, v: &T) -> Result<(), JsonErr> {
        v.serialize(self)
    }
    fn serialize_newtype_struct<T: ?Sized + Serialize>(
        self,
        _: &'static str,
        v: &T,
    ) -> Result<(), JsonErr> {
        v.serialize(self)
    }
    fn serialize_newtype_variant<T: ?Sized + Serialize>(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        _: &T,
    ) -> Result<(), JsonErr> {
        Err(JsonErr("unsupported".into()))
    }
    fn serialize_u64(self, v: u64) -> Result<(), JsonErr> {
        let _ = write!(self.out, "{v}");
        Ok(())
    }
    fn serialize_str(self, v: &str) -> Result<(), JsonErr> {
        let _ = write!(self.out, "\"{v}\"");
        Ok(())
    }
    fn serialize_seq(self, _: Option<usize>) -> Result<Self::SerializeSeq, JsonErr> {
        self.out.push('[');
        Ok(SeqSer {
            ser: self,
            first: true,
        })
    }
    fn serialize_struct(self, _: &'static str, _: usize) -> Result<Self::SerializeStruct, JsonErr> {
        self.out.push('{');
        Ok(StructSer {
            ser: self,
            first: true,
        })
    }
}

struct SeqSer<'a> {
    ser: &'a mut JsonSer,
    first: bool,
}

impl SerializeSeq for SeqSer<'_> {
    type Ok = ();
    type Error = JsonErr;
    fn serialize_element<T: ?Sized + Serialize>(&mut self, v: &T) -> Result<(), JsonErr> {
        if !self.first {
            self.ser.out.push(',');
        }
        self.first = false;
        v.serialize(&mut *self.ser)
    }
    fn end(self) -> Result<(), JsonErr> {
        self.ser.out.push(']');
        Ok(())
    }
}

struct StructSer<'a> {
    ser: &'a mut JsonSer,
    first: bool,
}

impl SerializeStruct for StructSer<'_> {
    type Ok = ();
    type Error = JsonErr;
    fn serialize_field<T: ?Sized + Serialize>(
        &mut self,
        k: &'static str,
        v: &T,
    ) -> Result<(), JsonErr> {
        if !self.first {
            self.ser.out.push(',');
        }
        self.first = false;
        let _ = write!(self.ser.out, "\"{k}\":");
        v.serialize(&mut *self.ser)
    }
    fn end(self) -> Result<(), JsonErr> {
        self.ser.out.push('}');
        Ok(())
    }
}
