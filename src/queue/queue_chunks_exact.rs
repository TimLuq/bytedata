use crate::ByteData;

/// An iterator over a [`ByteQueue`](crate::ByteQueue) in non-overlapping chunks of exactly `chunk_size` bytes,
/// similar to [`slice::chunks_exact`].
///
/// Chunks that lie within a single queue item are zero-copy slices of it; chunks that span several items are copied.
/// The trailing bytes that do not fill a whole chunk are available through [`QueueChunksExact::remainder`].
#[allow(missing_debug_implementations)]
#[derive(Clone)]
pub struct QueueChunksExact<'a, 'b> {
    iter: super::LinkedIter<'a, 'b>,
    /// The current queue item, if any.
    front: Option<&'b ByteData<'a>>,
    /// Offset into `front` of the first byte not yet yielded.
    offset: usize,
    /// Number of bytes not yet yielded.
    remaining: usize,
    chunk_size: usize,
}

impl<'a, 'b> QueueChunksExact<'a, 'b> {
    pub(crate) const fn new(queue: &'b crate::ByteQueue<'a>, chunk_size: usize) -> Self {
        assert!(chunk_size > 0, "chunk_size must be greater than 0");
        assert!(
            chunk_size <= crate::shared_bytes_builder::MAX_CAP,
            "chunk_size must not exceed the shared bytes builder's MAX_CAP"
        );
        Self {
            iter: queue.iter(),
            front: None,
            offset: 0,
            remaining: queue.len(),
            chunk_size,
        }
    }

    /// Skips the next `n` chunks (or all remaining whole chunks if there are fewer).
    #[inline]
    #[must_use]
    pub fn skip(mut self, n: usize) -> Self {
        #[allow(clippy::integer_division)]
        let n = n.min(self.remaining / self.chunk_size);
        self.advance(n * self.chunk_size);
        self
    }

    /// Returns the number of remaining bytes in the queue that have not been yielded yet.
    #[inline]
    #[must_use]
    pub const fn remaining_bytes(&self) -> usize {
        self.remaining
    }

    /// Returns the number of remaining chunks of the specified chunk size in the queue.
    #[inline]
    #[must_use]
    #[allow(clippy::integer_division)]
    pub const fn count(&self) -> usize {
        self.remaining / self.chunk_size
    }

    /// Moves `front`/`offset` to the item containing the next unyielded byte.
    /// Returns that item, or `None` if no bytes remain.
    #[inline]
    fn current(&mut self) -> Option<&'b ByteData<'a>> {
        if self.remaining == 0 {
            return None;
        }
        loop {
            if let Some(front) = self.front {
                if self.offset < front.len() {
                    return Some(front);
                }
                self.offset -= front.len();
            }
            self.front = Some(self.iter.next()?);
        }
    }

    /// Skips `n` bytes without yielding them. `n` must not exceed `self.remaining`.
    #[inline]
    fn advance(&mut self, n: usize) {
        debug_assert!(n <= self.remaining, "advance past the end");
        self.offset += n;
        self.remaining -= n;
    }

    /// Copies the next `n` bytes (`n <= self.remaining`) into a new `ByteData`, advancing past them.
    fn take_copy(&mut self, n: usize) -> ByteData<'a> {
        if n <= crate::ByteChunk::LEN {
            let mut buf = [0_u8; crate::ByteChunk::LEN];
            let mut filled = 0;
            while filled < n {
                #[allow(clippy::unwrap_used)]
                let front = self.current().unwrap();
                let avail = &front.as_slice()[self.offset..];
                let take = avail.len().min(n - filled);
                buf[filled..filled + take].copy_from_slice(&avail[..take]);
                filled += take;
                self.advance(take);
            }
            return ByteData::from_chunk_slice(&buf[..n]);
        }
        let mut buf = crate::SharedBytesBuilder::with_capacity(n);
        while buf.len() < n {
            #[allow(clippy::unwrap_used)]
            let front = self.current().unwrap();
            let avail = &front.as_slice()[self.offset..];
            let take = avail.len().min(n - buf.len());
            buf.extend_from_slice(&avail[..take]);
            self.advance(take);
        }
        ByteData::from_shared(buf.build())
    }

    /// Takes the next `n` bytes (`n <= self.remaining`), zero-copy if they lie within a single queue item.
    fn take_bytes(&mut self, n: usize) -> ByteData<'a> {
        if n == 0 {
            return ByteData::empty();
        }
        #[allow(clippy::unwrap_used)]
        let front = self.current().unwrap();
        if front.len() - self.offset >= n {
            let start = self.offset;
            self.advance(n);
            return front.sliced(start..start + n);
        }
        self.take_copy(n)
    }

    /// Returns the bytes that have not been yielded yet.
    ///
    /// After the iterator is exhausted, these are the trailing bytes that do not fill a whole chunk.
    #[inline]
    #[must_use]
    pub fn remainder(mut self) -> ByteData<'a> {
        let n = self.remaining;
        self.take_bytes(n)
    }
}

impl<'a> Iterator for QueueChunksExact<'a, '_> {
    type Item = ByteData<'a>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining < self.chunk_size {
            return None;
        }
        Some(self.take_bytes(self.chunk_size))
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        #[allow(clippy::integer_division)]
        let n = self.remaining / self.chunk_size;
        (n, Some(n))
    }

    #[inline]
    #[allow(clippy::integer_division)]
    fn count(self) -> usize {
        self.remaining / self.chunk_size
    }

    #[inline]
    fn last(mut self) -> Option<Self::Item> {
        #[allow(clippy::integer_division)]
        let n = self.remaining / self.chunk_size;
        if n == 0 {
            return None;
        }
        self.nth(n - 1)
    }

    #[inline]
    fn nth(&mut self, n: usize) -> Option<Self::Item> {
        #[allow(clippy::integer_division)]
        let whole = self.remaining / self.chunk_size;
        self.advance(n.min(whole) * self.chunk_size);
        self.next()
    }
}

impl ExactSizeIterator for QueueChunksExact<'_, '_> {}

impl core::iter::FusedIterator for QueueChunksExact<'_, '_> {}
