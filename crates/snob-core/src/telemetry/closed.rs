//! A closed set of words: a fieldless enum whose every value is a token
//! written here, so what it can say is listed in the source and nowhere else.

/// Declares a fieldless enum whose variants each name their token
/// (`Variant = "token"`), with `ALL`, `TOKENS`, `as_str` and `parse`, the
/// derives every telemetry word takes, and `Anonymous`: a value of it is
/// one of the tokens and nothing more.
///
/// The token is what serde writes, so `as_str` and the JSON can never say
/// two things. A token, once written, is never renamed or removed (the
/// vocabulary's snapshot pins them).
macro_rules! closed {
    (
        $(#[$meta:meta])*
        $vis:vis enum $name:ident {
            $( $(#[$variant_meta:meta])* $variant:ident = $token:tt ),+ $(,)?
        }
    ) => {
        #[derive(
            Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord,
            serde::Serialize, serde::Deserialize,
        )]
        $(#[$meta])*
        $vis enum $name {
            $( $(#[$variant_meta])* #[serde(rename = $token)] $variant ),+
        }

        impl $name {
            /// Every value, in the order declared.
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];

            /// Every token, in the order declared.
            pub const TOKENS: &'static [&'static str] = &[$($token),+];

            /// The token, as serde writes it.
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $token),+
                }
            }

            /// The value `token` names; `None` for one this build does not
            /// write.
            pub fn parse(token: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|value| value.as_str() == token)
            }
        }

        impl $crate::telemetry::anon::Anonymous for $name {}
    };
}

pub(crate) use closed;
