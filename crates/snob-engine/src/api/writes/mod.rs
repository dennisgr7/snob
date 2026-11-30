//! The writes snob makes: a follow, an unfollow, a reel's like and its undoing,
//! and the card a yes to one may be asked with.

pub mod card;
pub mod follow;
pub mod like;

pub use card::Card;
pub use follow::Follow;
pub use like::Like;
