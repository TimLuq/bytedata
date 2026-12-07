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
#[cfg(feature = "alloc")]
pub use queue_chunks_exact::QueueChunksExact;

/// Feeds the concatenation of `chunks` to `state` in 64-byte blocks (plus a final partial block),
/// so the sequence of `Hasher::write` calls only depends on the content, not on how it is chunked.
#[allow(single_use_lifetimes)]
fn hash_chunked<'x, H: core::hash::Hasher>(chunks: impl Iterator<Item = &'x [u8]>, state: &mut H) {
    const BLOCK: usize = 64;
    let mut buf = [0_u8; BLOCK];
    let mut filled = 0;
    for mut chunk in chunks {
        if filled != 0 {
            let take = chunk.len().min(BLOCK - filled);
            buf[filled..filled + take].copy_from_slice(&chunk[..take]);
            filled += take;
            chunk = &chunk[take..];
            if filled < BLOCK {
                continue;
            }
            state.write(&buf);
        }
        let (blocks, rest) = chunk.as_chunks::<BLOCK>();
        for block in blocks {
            state.write(block);
        }
        buf[..rest.len()].copy_from_slice(rest);
        filled = rest.len();
    }
    if filled != 0 {
        state.write(&buf[..filled]);
    }
}
