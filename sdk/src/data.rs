//! Convert Serde data directly into Typst values. In particular, a JSON
//! intermediary would silently turn non-finite floats into null.

use serde::Serialize;
use serde::de::value::Error;
use serde::ser::{self, Error as _};
use typst_library::foundations::{Array, Bytes, Dict, Str, Value};

pub(super) fn value<T: Serialize + ?Sized>(data: &T) -> Result<Value, crate::Error> {
    data.serialize(Serializer)
        .map_err(|e| crate::Error(vec![format!("invalid template data: {e}")]))
}

struct Serializer;

macro_rules! integers {
    ($($method:ident: $ty:ty),*) => {$(
        fn $method(self, n: $ty) -> Result<Value, Error> {
            i64::try_from(n).map(Value::Int)
                .map_err(|_| Error::custom("integer outside the signed 64-bit range"))
        }
    )*};
}

impl ser::Serializer for Serializer {
    type Ok = Value;
    type Error = Error;
    type SerializeSeq = Sequence;
    type SerializeTuple = Sequence;
    type SerializeTupleStruct = Sequence;
    type SerializeTupleVariant = Sequence;
    type SerializeMap = Object;
    type SerializeStruct = Object;
    type SerializeStructVariant = Object;

    integers!(
        serialize_i8: i8, serialize_i16: i16, serialize_i32: i32, serialize_i64: i64,
        serialize_i128: i128, serialize_u8: u8, serialize_u16: u16, serialize_u32: u32,
        serialize_u64: u64, serialize_u128: u128
    );

    fn serialize_bool(self, v: bool) -> Result<Value, Error> {
        Ok(Value::Bool(v))
    }

    fn serialize_f32(self, n: f32) -> Result<Value, Error> {
        self.serialize_f64(n.into())
    }

    fn serialize_f64(self, n: f64) -> Result<Value, Error> {
        if !n.is_finite() {
            return Err(Error::custom("non-finite floating-point number"));
        }
        Ok(Value::Float(n))
    }

    fn serialize_char(self, c: char) -> Result<Value, Error> {
        Ok(Value::Str(c.into()))
    }

    fn serialize_str(self, s: &str) -> Result<Value, Error> {
        Ok(Value::Str(s.into()))
    }

    fn serialize_bytes(self, bytes: &[u8]) -> Result<Value, Error> {
        Ok(Value::Bytes(Bytes::new(bytes.to_vec())))
    }

    fn serialize_none(self) -> Result<Value, Error> {
        Ok(Value::None)
    }

    fn serialize_some<T: Serialize + ?Sized>(self, v: &T) -> Result<Value, Error> {
        v.serialize(self)
    }

    fn serialize_unit(self) -> Result<Value, Error> {
        Ok(Value::None)
    }

    fn serialize_unit_struct(self, _: &'static str) -> Result<Value, Error> {
        self.serialize_unit()
    }

    fn serialize_unit_variant(
        self,
        _: &'static str,
        _: u32,
        variant: &'static str,
    ) -> Result<Value, Error> {
        self.serialize_str(variant)
    }

    fn serialize_newtype_struct<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        v: &T,
    ) -> Result<Value, Error> {
        v.serialize(self)
    }

    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        _: u32,
        variant: &'static str,
        v: &T,
    ) -> Result<Value, Error> {
        Ok(tagged(Some(variant), v.serialize(self)?))
    }

    fn serialize_seq(self, _: Option<usize>) -> Result<Sequence, Error> {
        Ok(Sequence::default())
    }

    fn serialize_tuple(self, len: usize) -> Result<Sequence, Error> {
        self.serialize_seq(Some(len))
    }

    fn serialize_tuple_struct(
        self,
        _: &'static str,
        len: usize,
    ) -> Result<Sequence, Error> {
        self.serialize_tuple(len)
    }

    fn serialize_tuple_variant(
        self,
        _: &'static str,
        _: u32,
        variant: &'static str,
        _: usize,
    ) -> Result<Sequence, Error> {
        Ok(Sequence { variant: Some(variant), ..Sequence::default() })
    }

    fn serialize_map(self, _: Option<usize>) -> Result<Object, Error> {
        Ok(Object::default())
    }

    fn serialize_struct(self, _: &'static str, len: usize) -> Result<Object, Error> {
        self.serialize_map(Some(len))
    }

    fn serialize_struct_variant(
        self,
        _: &'static str,
        _: u32,
        variant: &'static str,
        _: usize,
    ) -> Result<Object, Error> {
        Ok(Object { variant: Some(variant), ..Object::default() })
    }
}

/// Preserve Serde's externally tagged enum representation.
fn tagged(variant: Option<&str>, value: Value) -> Value {
    let Some(name) = variant else { return value };
    let mut dict = Dict::new();
    dict.insert(name.into(), value);
    Value::Dict(dict)
}

#[derive(Default)]
struct Sequence {
    items: Array,
    variant: Option<&'static str>,
}

macro_rules! sequence {
    ($trait:ident, $method:ident) => {
        impl ser::$trait for Sequence {
            type Ok = Value;
            type Error = Error;

            fn $method<T: Serialize + ?Sized>(&mut self, v: &T) -> Result<(), Error> {
                self.items.push(v.serialize(Serializer)?);
                Ok(())
            }

            fn end(self) -> Result<Value, Error> {
                Ok(tagged(self.variant, Value::Array(self.items)))
            }
        }
    };
}

sequence!(SerializeSeq, serialize_element);
sequence!(SerializeTuple, serialize_element);
sequence!(SerializeTupleStruct, serialize_field);
sequence!(SerializeTupleVariant, serialize_field);

#[derive(Default)]
struct Object {
    fields: Dict,
    variant: Option<&'static str>,
    key: Option<Str>,
}

impl Object {
    fn field<T: Serialize + ?Sized>(&mut self, key: Str, v: &T) -> Result<(), Error> {
        if self.fields.contains(&key) {
            return Err(Error::custom("duplicate dictionary key"));
        }
        self.fields.insert(key, v.serialize(Serializer)?);
        Ok(())
    }
}

impl ser::SerializeMap for Object {
    type Ok = Value;
    type Error = Error;

    fn serialize_key<T: Serialize + ?Sized>(&mut self, key: &T) -> Result<(), Error> {
        let Value::Str(key) = key.serialize(Serializer)? else {
            return Err(Error::custom("dictionary keys must be strings"));
        };
        if self.key.replace(key).is_some() {
            return Err(Error::custom("missing dictionary value"));
        }
        Ok(())
    }

    fn serialize_value<T: Serialize + ?Sized>(&mut self, v: &T) -> Result<(), Error> {
        let key = self
            .key
            .take()
            .ok_or_else(|| Error::custom("missing dictionary key"))?;
        self.field(key, v)
    }

    fn end(self) -> Result<Value, Error> {
        if self.key.is_some() {
            return Err(Error::custom("missing dictionary value"));
        }
        Ok(Value::Dict(self.fields))
    }
}

macro_rules! object {
    ($trait:ident) => {
        impl ser::$trait for Object {
            type Ok = Value;
            type Error = Error;

            fn serialize_field<T: Serialize + ?Sized>(
                &mut self,
                key: &'static str,
                v: &T,
            ) -> Result<(), Error> {
                self.field(key.into(), v)
            }

            fn end(self) -> Result<Value, Error> {
                Ok(tagged(self.variant, Value::Dict(self.fields)))
            }
        }
    };
}

object!(SerializeStruct);
object!(SerializeStructVariant);
