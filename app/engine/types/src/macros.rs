//! Small macros that keep the type files short and their behaviour equal.

/// An enum that describes hardware. The value after `or` is the fallback: it is
/// the default, and any name we do not know in a file becomes it.
macro_rules! hw_enum {
    ($(#[$meta:meta])* $name:ident { $($(#[$vmeta:meta])* $variant:ident),+ $(,)? } or $fallback:ident) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
        #[serde(rename_all = "camelCase")]
        pub enum $name {
            $($(#[$vmeta])* $variant,)+
            /// Not recognised, or not known. Never read this as "no".
            #[default]
            #[serde(other)]
            $fallback,
        }

        impl $name {
            /// Every value, the fallback last.
            pub const ALL: &'static [$name] = &[$($name::$variant,)+ $name::$fallback];
        }

        impl $crate::UnknownValue for $name {
            const UNKNOWN: Self = $name::$fallback;
        }
    };
}

/// Store a type as its text form. It needs `Display` and `FromStr`.
macro_rules! serde_as_text {
    ($($name:ty),+ $(,)?) => {$(
        impl serde::Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.collect_str(self)
            }
        }

        impl<'de> serde::Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let text = <String as serde::Deserialize>::deserialize(deserializer)?;
                text.parse().map_err(serde::de::Error::custom)
            }
        }
    )+};
}

/// A short, stable key that is looked up elsewhere, such as a rule number.
macro_rules! key_type {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(std::borrow::Cow<'static, str>);

        impl $name {
            /// For keys written in our own code. Use only `A-Z a-z 0-9 . _ -`,
            /// because reading the key back from a file accepts nothing else.
            pub const fn from_static(key: &'static str) -> Self {
                Self(std::borrow::Cow::Borrowed(key))
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl std::str::FromStr for $name {
            type Err = $crate::ParseError;

            fn from_str(text: &str) -> Result<Self, Self::Err> {
                let ok = (1..=80).contains(&text.len())
                    && text.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
                if ok {
                    Ok(Self(std::borrow::Cow::Owned(text.to_owned())))
                } else {
                    Err($crate::ParseError::new(stringify!($name), text))
                }
            }
        }

        serde_as_text!($name);
    };
}
