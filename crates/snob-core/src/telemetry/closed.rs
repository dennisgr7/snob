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
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];

            pub const TOKENS: &'static [&'static str] = &[$($token),+];

            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $token),+
                }
            }

            pub fn parse(token: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|value| value.as_str() == token)
            }
        }

        impl $crate::telemetry::anon::Anonymous for $name {}
    };
}

pub(crate) use closed;
