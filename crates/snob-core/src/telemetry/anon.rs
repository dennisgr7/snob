//! What may be a field of what snob records: [`Anonymous`], and the one
//! list of the types that are.
//!
//! **This is the only file that says `impl Anonymous for`**, besides the
//! bodies of [`anonymous!`] and `closed!`, and the list below is held word for
//! word by `crates/snob-core/tests/telemetry.rs`. A type joins it only if no
//! value of it can hold a name, an address, a path or free text: an integer,
//! a flag, a moment, a closed set of tokens, or a container of those.

/// A value that can hold no name, address, path or free text.
pub trait Anonymous {}

impl Anonymous for bool {}
impl Anonymous for u8 {}
impl Anonymous for u16 {}
impl Anonymous for u32 {}
impl Anonymous for u64 {}
impl Anonymous for i32 {}
impl Anonymous for i64 {}
impl Anonymous for crate::EpochMs {}
impl Anonymous for crate::outcome::Outcome {}
impl Anonymous for crate::doc::error::Reason {}
impl Anonymous for super::keys::Key {}
impl Anonymous for super::machine::Tag {}
impl Anonymous for super::skeleton::ShapeId {}
impl Anonymous for super::event::SourceId {}
impl<T: Anonymous> Anonymous for Option<T> {}
impl<T: Anonymous> Anonymous for Vec<T> {}
impl<T: Anonymous> Anonymous for Box<T> {}

/// Declares a struct, or an enum whose variants have named fields or none,
/// with the derives every telemetry record takes, and proves at compile time
/// that every field's type is [`Anonymous`]: a field of any other type does
/// not build.
macro_rules! anonymous {
    (
        $(#[$meta:meta])*
        $vis:vis struct $name:ident {
            $( $(#[$field_meta:meta])* $field_vis:vis $field:ident : $ty:ty ),* $(,)?
        }
    ) => {
        #[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
        $(#[$meta])*
        $vis struct $name {
            $( $(#[$field_meta])* $field_vis $field: $ty ),*
        }

        impl $crate::telemetry::anon::Anonymous for $name {}

        const _: () = {
            const fn held<T: $crate::telemetry::anon::Anonymous>() {}
            $( held::<$ty>(); )*
        };
    };
    (
        $(#[$meta:meta])*
        $vis:vis enum $name:ident {
            $(
                $(#[$variant_meta:meta])*
                $variant:ident $({
                    $( $(#[$field_meta:meta])* $field:ident : $ty:ty ),* $(,)?
                })?
            ),* $(,)?
        }
    ) => {
        #[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
        $(#[$meta])*
        $vis enum $name {
            $(
                $(#[$variant_meta])*
                $variant $({ $( $(#[$field_meta])* $field: $ty ),* })?
            ),*
        }

        impl $crate::telemetry::anon::Anonymous for $name {}

        const _: () = {
            const fn held<T: $crate::telemetry::anon::Anonymous>() {}
            $( $( $( held::<$ty>(); )* )? )*
        };
    };
}

pub(crate) use anonymous;
