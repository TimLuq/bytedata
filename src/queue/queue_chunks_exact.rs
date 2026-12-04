use crate::ByteData;


pub struct QueueChunksExact<'a, 'b> {
    iter: super::LinkedIter<'a, 'b>,
    chunk_size: usize,
    offset: usize,
    len: usize,
}

impl<'a, 'b> QueueChunksExact<'a, 'b> {
    pub(crate) const fn new(queue: &'b crate::ByteQueue<'a>, chunk_size: usize) -> Self {
        assert!(chunk_size > 0, "chunk_size must be greater than 0");
        assert!(chunk_size <= crate::shared_bytes_builder::MAX_CAP, "chunk_size must not exceed the shared bytes builder's MAX_CAP");
        let len = queue.len();
        let iter = queue.iter();
        Self { iter, chunk_size, offset: 0, len }
    }

    #[inline]
    pub fn skip(mut self, n: usize) -> Self
    where
        Self: Sized,
    {
        let max_skip = (self.remaining_bytes() / self.chunk_size).min(n);
        self.offset += max_skip * self.chunk_size;
        self
    }

    /// Returns the number of remaining bytes in the queue that have not been consumed yet.
    #[inline]
    pub const fn remaining_bytes(&self) -> usize {
        self.len - self.offset
    }

    /// Returns the number of remaining chunks of the specified chunk size in the queue.
    #[inline]
    pub const fn count(&self) -> usize {
        self.remaining_bytes() / self.chunk_size
    }

    /// Returns the remainder of the queue as a `ByteData` that has not been consumed yet.
    /// 
    /// This includes any leftover bytes from partially consumed chunks.
    pub fn remainder(self) -> ByteData<'a> {
        let Self { mut iter, mut offset, len, .. } = self;
        let left = len - offset;
        if left == 0 {
            ByteData::empty()
        } else if left > crate::ByteChunk::LEN {
            while let Some(front) = iter.peek() && front.len() <= offset {
                offset -= front.len();
                _ = iter.next();
            }
            if iter.item_len() == 1 {
                let front = iter.next().unwrap();
                return front.sliced(offset..);
            }
            let mut buf = crate::SharedBytesBuilder::with_capacity(left);
            for chunk in iter {
                if offset >= chunk.len() {
                    offset -= chunk.len();
                    continue;
                }
                buf.extend_from_slice(&chunk.as_slice()[offset..]);
                offset = 0;
            }
            ByteData::from_shared(buf.build())
        } else {
            let mut buf = crate::ByteChunk::default();
            for chunk in iter {
                if offset >= chunk.len() {
                    offset -= chunk.len();
                    continue;
                }
                for by in &chunk.as_slice()[offset..] {
                    buf.push(*by);
                }
                offset = 0;
            }
            ByteData::from_byte_chunk(buf)
        }
    }
}

impl<'a> Iterator for QueueChunksExact<'a, '_> {
    type Item = ByteData<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        let mut consume = false;
        
        // buffer to handle chunks that are smaller than the chunk_size or leftover bytes from previous chunks.
        let mut buf = Option::<crate::SharedBytesBuilder>::None;
        let ret = loop {
            if consume {
                _ = self.iter.next();
                consume = false;
            }
            let Some(front) = self.iter.peek() else {
                return None;
            };
            if buf.is_none() {
                let len = (front.len().saturating_sub(self.offset)).min(self.chunk_size);
                if len == self.chunk_size {
                    let pre_offs = self.offset;
                    self.offset += len;
                    if self.offset == front.len() {
                        consume = true;
                        self.len -= self.offset;
                        self.offset = 0;
                    }
                    break front.sliced(pre_offs..self.offset);
                } else if len == 0 && self.offset != 0 {
                    consume = true;
                    self.len -= front.len();
                    self.offset -= front.len();
                    continue;
                } else {
                    let mut buff = crate::SharedBytesBuilder::with_capacity(self.chunk_size);
                    buff.extend_from_slice(&front.as_slice()[self.offset..self.offset + len]);
                    buf = Some(buff);
                    consume = true;
                    self.len -= self.offset;
                    self.offset = 0;
                    continue;
                }
            } else {
                let buf = buf.as_mut().unwrap();
                let len = (front.len().saturating_sub(self.offset)).min(self.chunk_size - buf.len());
                if len == 0 {
                    consume = true;
                    self.len -= front.len();
                    self.offset -= front.len();
                    continue;
                }
                buf.extend_from_slice(&front.as_slice()[self.offset..self.offset + len]);
                self.offset += len;
                if self.offset == front.len() {
                    consume = true;
                    self.len -= front.len();
                    self.offset = 0;
                }
                if buf.len() == self.chunk_size {
                    let ret = if self.chunk_size <= crate::ByteChunk::LEN {
                        ByteData::from_chunk_slice(&buf)
                    } else {
                        ByteData::from_shared(core::mem::take(buf).build())
                    };
                    break ret;
                }
                continue;
            }
        };
        if consume {
            _ = self.iter.next();
        }
        Some(ret)
    }

    #[inline]
    fn count(self) -> usize {
        self.remaining_bytes() / self.chunk_size
    }

    #[inline]
    fn last(mut self) -> Option<Self::Item> {
        let pl = self.remaining_bytes() / self.chunk_size;
        if pl == 0 {
            None
        } else {
            Some(self.nth(pl - 1).unwrap())
        }
    }

    #[inline]
    fn nth(&mut self, n: usize) -> Option<Self::Item> {
        let pl = self.remaining_bytes() / self.chunk_size;
        if n >= pl {
            self.offset += pl * self.chunk_size;
            None
        } else {
            self.offset += n * self.chunk_size;
            Some(self.next().unwrap())
        }
    }
}
