use std::sync::Arc;

use indexmap::IndexMap;
use serde_json::Value;
use uncut_compat::json::{self, Object};

/// A value that doesn't fit the type it is read into.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{}: expected {expected}", if path.is_empty() { "/" } else { path })]
pub struct FieldError {
    pub path: String,
    pub expected: &'static str,
}

impl FieldError {
    pub fn new(expected: &'static str) -> Self {
        Self {
            path: String::new(),
            expected,
        }
    }

    pub fn under(mut self, key: impl std::fmt::Display) -> Self {
        self.path = format!("/{key}{}", self.path);
        self
    }
}

/// A type with a place in the project's JSON.
pub trait JsonField: Sized {
    fn from_value(value: Value) -> Result<Self, FieldError>;
    fn to_value(&self) -> Value;
}

impl JsonField for Value {
    fn from_value(value: Value) -> Result<Self, FieldError> {
        Ok(value)
    }

    fn to_value(&self) -> Value {
        self.clone()
    }
}

impl JsonField for Object {
    fn from_value(value: Value) -> Result<Self, FieldError> {
        match value {
            Value::Object(object) => Ok(object),
            _ => Err(FieldError::new("an object")),
        }
    }

    fn to_value(&self) -> Value {
        Value::Object(self.clone())
    }
}

impl JsonField for f64 {
    fn from_value(value: Value) -> Result<Self, FieldError> {
        value.as_f64().ok_or(FieldError::new("a number"))
    }

    fn to_value(&self) -> Value {
        json::number(*self)
    }
}

impl JsonField for bool {
    fn from_value(value: Value) -> Result<Self, FieldError> {
        value.as_bool().ok_or(FieldError::new("true or false"))
    }

    fn to_value(&self) -> Value {
        Value::Bool(*self)
    }
}

impl JsonField for String {
    fn from_value(value: Value) -> Result<Self, FieldError> {
        match value {
            Value::String(text) => Ok(text),
            _ => Err(FieldError::new("a text")),
        }
    }

    fn to_value(&self) -> Value {
        Value::String(self.clone())
    }
}

impl<T: JsonField> JsonField for Arc<T> {
    fn from_value(value: Value) -> Result<Self, FieldError> {
        T::from_value(value).map(Arc::new)
    }

    fn to_value(&self) -> Value {
        T::to_value(self)
    }
}

impl<T: JsonField> JsonField for Vec<T> {
    fn from_value(value: Value) -> Result<Self, FieldError> {
        let Value::Array(items) = value else {
            return Err(FieldError::new("a list"));
        };
        items
            .into_iter()
            .enumerate()
            .map(|(index, item)| T::from_value(item).map_err(|error| error.under(index)))
            .collect()
    }

    fn to_value(&self) -> Value {
        self.iter().map(T::to_value).collect()
    }
}

impl<T: JsonField> JsonField for IndexMap<String, T> {
    fn from_value(value: Value) -> Result<Self, FieldError> {
        Object::from_value(value)?
            .into_iter()
            .map(|(key, value)| match T::from_value(value) {
                Ok(value) => Ok((key, value)),
                Err(error) => Err(error.under(key)),
            })
            .collect()
    }

    fn to_value(&self) -> Value {
        let object: Object = self
            .iter()
            .map(|(key, value)| (key.clone(), value.to_value()))
            .collect();
        Value::Object(object)
    }
}

pub(crate) fn read_required<T: JsonField>(
    object: &mut Object,
    key: &'static str,
) -> Result<T, FieldError> {
    read_optional(object, key)?.ok_or_else(|| FieldError::new("a value").under(key))
}

pub(crate) fn read_optional<T: JsonField>(
    object: &mut Object,
    key: &'static str,
) -> Result<Option<T>, FieldError> {
    object
        .shift_remove(key)
        .map(|value| T::from_value(value).map_err(|error| error.under(key)))
        .transpose()
}

/// The order of an object's keys in the file, kept so that a load and a save change nothing.
/// Two orders are always equal: the order says nothing about the project.
#[derive(Clone, Debug, Default)]
pub struct KeyOrder(Option<Arc<[Box<str>]>>);

impl PartialEq for KeyOrder {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

impl KeyOrder {
    /// Of an object made with these keys. Any others come after them.
    pub fn listed(keys: &[&str]) -> Self {
        Self(Some(keys.iter().map(|key| (*key).into()).collect()))
    }

    pub(crate) fn of(object: &Object, declared: &[&str]) -> Self {
        let present = declared
            .iter()
            .copied()
            .filter(|key| object.contains_key(*key));
        let others = object
            .keys()
            .map(String::as_str)
            .filter(|key| !declared.contains(key));
        if object.keys().eq(present.chain(others)) {
            return Self(None);
        }
        Self(Some(object.keys().map(|key| key.as_str().into()).collect()))
    }

    pub(crate) fn arrange(&self, mut object: Object) -> Object {
        let Some(order) = &self.0 else { return object };
        let mut arranged = Object::with_capacity(object.len());
        for key in order.iter() {
            if let Some((key, value)) = object.shift_remove_entry(&**key) {
                arranged.insert(key, value);
            }
        }
        arranged.extend(object);
        arranged
    }
}

/// A struct of the project's JSON: fields that must be there, then fields that may be. Keys it
/// doesn't know stay in `extra`, and are saved again.
macro_rules! json_struct {
    (
        $(#[$meta:meta])*
        $name:ident {
            $($(#[$required_meta:meta])* $required:ident: $required_type:ty = $required_key:literal,)*
            ;
            $($(#[$optional_meta:meta])* $optional:ident: $optional_type:ty = $optional_key:literal,)*
        }
    ) => {
        $(#[$meta])*
        #[derive(Clone, Debug, PartialEq)]
        pub struct $name {
            $($(#[$required_meta])* pub $required: $required_type,)*
            $($(#[$optional_meta])* pub $optional: Option<$optional_type>,)*
            pub extra: $crate::Object,
            pub key_order: $crate::KeyOrder,
        }

        impl $name {
            const KEYS: &'static [&'static str] = &[$($required_key,)* $($optional_key,)*];

            #[allow(clippy::new_without_default)]
            pub fn new($($required: $required_type),*) -> Self {
                Self {
                    $($required,)*
                    $($optional: None,)*
                    extra: $crate::Object::new(),
                    key_order: $crate::KeyOrder::default(),
                }
            }

            /// Puts the keys it didn't have before after those it had, as setting them on an object
            /// does in the TypeScript app.
            pub fn put_new_keys_last(&mut self, before: &Self) {
                let (serde_json::Value::Object(now), serde_json::Value::Object(before)) = (
                    $crate::JsonField::to_value(self),
                    $crate::JsonField::to_value(before),
                ) else {
                    return;
                };
                let new = now.keys().filter(|key| !before.contains_key(*key));
                let keys: Vec<_> = before.keys().chain(new).map(String::as_str).collect();
                self.key_order = $crate::KeyOrder::listed(&keys);
            }
        }

        impl $crate::JsonField for $name {
            fn from_value(value: serde_json::Value) -> Result<Self, $crate::FieldError> {
                #[allow(unused_mut)]
                let mut object = <$crate::Object as $crate::JsonField>::from_value(value)?;
                let key_order = $crate::KeyOrder::of(&object, Self::KEYS);
                Ok(Self {
                    $($required: $crate::fields::read_required(&mut object, $required_key)?,)*
                    $($optional: $crate::fields::read_optional(&mut object, $optional_key)?,)*
                    extra: object,
                    key_order,
                })
            }

            fn to_value(&self) -> serde_json::Value {
                let mut object = $crate::Object::new();
                $(object.insert($required_key.to_string(), $crate::JsonField::to_value(&self.$required));)*
                $(if let Some(value) = &self.$optional {
                    object.insert($optional_key.to_string(), $crate::JsonField::to_value(value));
                })*
                object.extend(self.extra.clone());
                serde_json::Value::Object(self.key_order.arrange(object))
            }
        }
    };
}

/// An enum of the texts a field takes.
macro_rules! json_texts {
    (
        $(#[$meta:meta])*
        $name:ident: $expected:literal { $($variant:ident = $text:literal,)* }
    ) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum $name {
            $($variant,)*
        }

        impl $name {
            pub fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $text,)*
                }
            }

            pub fn parse(text: &str) -> Option<Self> {
                match text {
                    $($text => Some(Self::$variant),)*
                    _ => None,
                }
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str(self.as_str())
            }
        }

        impl $crate::JsonField for $name {
            fn from_value(value: serde_json::Value) -> Result<Self, $crate::FieldError> {
                value
                    .as_str()
                    .and_then(Self::parse)
                    .ok_or($crate::FieldError::new($expected))
            }

            fn to_value(&self) -> serde_json::Value {
                serde_json::Value::from(self.as_str())
            }
        }
    };
}

pub(crate) use {json_struct, json_texts};
