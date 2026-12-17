//! The writes snob makes: a follow, an unfollow, a reel's like and its
//! undoing, a post's like, its save, its repost and their undoing, and the
//! card a yes to one may be asked with.

pub mod card;
pub mod follow;
pub mod like;
pub mod like_post;
pub mod repost;
pub mod save_post;

pub use card::Card;
pub use follow::Follow;
pub use like::Like;
pub use like_post::LikePost;
pub use repost::Repost;
pub use save_post::SavePost;
