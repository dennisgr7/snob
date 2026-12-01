//! Safe filesystem permissions, lock files, scratch sweeps, and careful
//! replacement/removal helpers.

pub use crate::store::fs_security::{
    create_fresh_private_dir, create_fresh_scratch_dir, create_private_dir, is_safe_to_remove,
    lock_file, lock_is_held, remove_tree, remove_tree_patiently, rename_patiently, replace_private,
    replace_private_alone, sweep_old_scratch, try_lock_file,
};
