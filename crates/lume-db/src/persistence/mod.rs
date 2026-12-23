//! Persistence helpers shared by the stores that write files: atomic replacement and serialized
//! writes per key.

pub mod atomic_file;
pub mod write_queue;
