//! # Queue
//!
//! This module contains the queue data structure and its iterators.
//!
//! The queue is a list of byte slices, which allows for efficient appending and consuming of byte data.

mod byte_queue;
mod string_queue;

mod byte_iter;
mod char_iter;
mod chunk_iter;
mod drain;
mod split;

mod linked_iter;
mod linked_node_data;
#[cfg(feature = "alloc")]
mod linked_node_leaf;
mod linked_root;
#[cfg(feature = "alloc")]
mod queue_chunks_exact;

pub use byte_iter::{ByteIter, OwnedByteIter};
pub use byte_queue::ByteQueue;
#[allow(deprecated)]
pub use char_iter::{CharIndecies, CharIndices, CharIter, OwnedCharIndices, OwnedCharIter};
pub use chunk_iter::{ChunkIter, StrChunkIter};
pub use drain::{DrainBytes, DrainChars};
pub use linked_iter::{LinkedIter, LinkedStrIter};
pub use split::{SplitOn, SplitOnStr};
pub use string_queue::StringQueue;
pub use queue_chunks_exact::QueueChunksExact;
