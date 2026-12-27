//! Optional local vector backend. Keep Lance and Arrow out of the default workspace.
pub use triai_search::{catalog, chunks, embedding, retrieve};
#[cfg(feature = "text")]
pub use triai_search::text;

#[path = "../src/vector.rs"]
pub mod vector;
