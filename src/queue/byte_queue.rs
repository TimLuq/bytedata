use core::{ops::RangeBounds, panic};

use crate::ByteData;

use super::byte_iter::{ByteIter, OwnedByteIter};
use super::linked_root::LinkedRoot;
use crate::queue::ChunkIter;

/// A queue of byte chunks.
#[cfg_attr(docsrs, doc(cfg(feature = "queue")))]
#[derive(Clone)]
#[repr(C)]
#[allow(private_interfaces)]
pub struct ByteQueue<'a> {
    pub(crate) queue: LinkedRoot<'a>,
    pub(crate) remain: usize,
}

impl<'a> ByteQueue<'a> {
    /// Create a new empty `ByteQueue`.
    #[inline]
    #[must_use]
    pub const fn new() -> Self {
        Self {
            queue: LinkedRoot::new(),
            remain: 0,
        }
    }

    /// Create a new `ByteQueue` with a single chunk.
    #[inline]
    #[must_use]
    pub const fn with_item(data: ByteData<'a>) -> Self {
        let remain = data.len();
        Self {
            queue: LinkedRoot::with_item(data),
            remain,
        }
    }

    #[cfg(feature = "alloc")]
    /// Checks if the queue is full. When the feature `alloc` is enabled, this will always return `false`.
    #[inline]
    #[must_use]
    pub const fn is_full(&self) -> bool {
        false
    }

    #[cfg(not(feature = "alloc"))]
    /// Checks if the queue is full. When the feature `alloc` is enabled, this will always return `false`.
    #[inline]
    #[must_use]
    pub const fn is_full(&self) -> bool {
        self.queue.len() == self.queue.data.data.len()
    }

    /// Append bytes to the queue.
    #[inline]
    pub fn push_back<I: Into<ByteData<'a>>>(&mut self, data: I) {
        let data = data.into();
        if data.is_empty() {
            return;
        }
        self.remain += data.len();
        self.queue.push_back(data);
    }

    /// Prepend bytes into the queue.
    #[inline]
    pub fn push_front<I: Into<ByteData<'a>>>(&mut self, data: I) {
        let data = data.into();
        if data.is_empty() {
            return;
        }
        self.remain += data.len();
        self.queue.push_front(data);
    }

    /// Remove bytes from the front of the queue.
    #[inline]
    #[must_use]
    pub fn pop_front(&mut self) -> Option<ByteData<'a>> {
        let aa = self.queue.pop_front()?;
        self.remain -= aa.len();
        Some(aa)
    }

    /// Remove bytes from the back of the queue.
    #[inline]
    #[must_use]
    pub fn pop_back(&mut self) -> Option<ByteData<'a>> {
        let aa = self.queue.pop_back()?;
        self.remain -= aa.len();
        Some(aa)
    }

    /// Get the first non-empty chunk in the queue.
    #[inline]
    #[must_use]
    pub fn front(&self) -> Option<&ByteData<'a>> {
        self.queue.front()
    }

    /// Get the last non-empty chunk in the queue.
    #[inline]
    #[must_use]
    pub fn back(&self) -> Option<&ByteData<'a>> {
        self.queue.back()
    }

    /// Check if there are no bytes in the queue.
    #[inline]
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.remain == 0
    }

    /// The total amount of bytes in the queue.
    #[inline]
    #[must_use]
    pub const fn len(&self) -> usize {
        self.remain
    }

    /// The amount of non-empty chunks in the queue.
    #[inline]
    #[must_use]
    pub const fn chunk_len(&self) -> usize {
        self.queue.len()
    }

    /// Iterates over each non-empty chunk in the queue.
    #[inline]
    #[must_use]
    pub const fn chunks(&self) -> super::LinkedIter<'a, '_> {
        self.queue.iter()
    }

    /// Iterates over each non-empty chunk in the queue.
    #[cfg(feature = "alloc")]
    #[cfg_attr(docsrs, doc(cfg(feature = "alloc")))]
    #[inline]
    #[must_use]
    pub const fn chunks_exact(&self, chunk_size: usize) -> super::QueueChunksExact<'a, '_> {
        super::QueueChunksExact::new(self, chunk_size)
    }

    /// Advance the queue by a certain amount of bytes.
    ///
    /// # Panics
    ///
    /// Panics if the index is out of bounds.
    #[inline]
    pub fn consume(&mut self, mut cnt: usize) {
        assert!(cnt <= self.len(), "ByteData::advance: index out of bounds");
        while cnt > 0 {
            #[allow(clippy::unwrap_used)]
            let mut front = self.pop_front().unwrap();
            let len = front.len();
            if len > cnt {
                front.make_sliced(cnt..);
                self.push_front(front);
                return;
            }
            cnt -= len;
        }
    }

    /// Check if there are remaining bytes in the queue.
    ///
    /// # Panics
    ///
    /// Panics if the range is out of bounds.
    pub(super) fn check_range(&self, range: impl RangeBounds<usize>) -> (usize, usize) {
        let max = match range.end_bound() {
            core::ops::Bound::Excluded(&0) => 0,
            core::ops::Bound::Included(vv) if *vv < self.remain => *vv + 1,
            #[allow(clippy::panic)]
            core::ops::Bound::Included(vv) => panic!(
                "slicing outside of max bound `..={}` where the maximum is {}",
                *vv, self.remain
            ),
            core::ops::Bound::Excluded(vv) if *vv <= self.remain => *vv,
            #[allow(clippy::panic)]
            core::ops::Bound::Excluded(vv) => panic!(
                "slicing outside of max bound `..{}` where the maximum is {}",
                *vv, self.remain
            ),
            core::ops::Bound::Unbounded => self.remain,
        };
        let start = match range.start_bound() {
            core::ops::Bound::Included(vv) => *vv,
            core::ops::Bound::Excluded(vv) => crate::bound_excluded_start(*vv),
            core::ops::Bound::Unbounded => 0,
        };
        assert!(
            start <= max,
            "slicing starting outside of maximum bound `{}..` where the maximum is {}",
            start,
            self.remain
        );
        (start, max)
    }

    /// Return a slice of the buffer.
    #[allow(clippy::missing_inline_in_public_items)]
    #[must_use]
    pub fn slice<R: RangeBounds<usize>>(&self, range: R) -> Self {
        let (mut start, mut max) = self.check_range(range);
        if max == 0 {
            return const { Self::new() };
        }
        max -= start;
        let mut out = const { Self::new() };
        for vv in self.chunks() {
            if max == 0 {
                return out;
            }
            let len = vv.len();
            if start >= len {
                start -= len;
                continue;
            }
            if start != 0 || max < len {
                let sl = vv.sliced(start..(max + start).min(len));
                let bb = sl.len();
                out.push_back(sl);
                max -= bb;
                start = 0;
                continue;
            }
            out.push_back(vv.clone());
            max -= len;
        }
        out
    }

    /// Check if the queue starts with a certain byte sequence.
    #[inline]
    #[must_use]
    pub fn starts_with(&self, data: &[u8]) -> bool {
        if data.len() > self.len() {
            return false;
        }
        self.exists_at(0, data)
    }

    /// Check if the queue ends with a certain byte sequence.
    #[inline]
    #[must_use]
    pub fn ends_with(&self, data: &[u8]) -> bool {
        if data.len() > self.len() {
            return false;
        }
        self.exists_at(self.len() - data.len(), data)
    }

    /// Check if the queue contains a certain byte sequence at a certain index.
    #[allow(clippy::missing_inline_in_public_items)]
    #[must_use]
    pub fn exists_at(&self, mut index: usize, mut data: &[u8]) -> bool {
        for chunk in self.chunks() {
            let chunk = chunk.as_slice();
            let len = chunk.len();
            if index >= len {
                index -= len;
                continue;
            }
            if len - index >= data.len() {
                return &chunk[index..index + data.len()] == data;
            }
            if chunk[index..] != data[..len - index] {
                return false;
            }
            data = &data[len - index..];
            index = 0;
        }
        index == 0 && data.is_empty()
    }

    /// Check if the queue contains a certain byte sequence and return its starting position.
    #[inline]
    pub fn find_byte<F: FnMut(u8) -> bool>(&self, mut predicate: F) -> Option<usize> {
        let mut offset = 0;
        for chunk in self.chunks() {
            let chunk = chunk.as_slice();
            if let Some(pos) = chunk.iter().position(|&by| predicate(by)) {
                return Some(offset + pos);
            }
            offset += chunk.len();
        }
        None
    }

    /// Check if the queue contains a certain byte sequence and return its starting position.
    #[inline]
    #[must_use]
    pub fn find_slice(&self, data: &[u8]) -> Option<usize> {
        self.find_slice_after(data, 0)
    }

    /// Check if the queue contains a certain byte sequence at or after the byte position `start` and return its starting position.
    ///
    /// An empty `data` matches at `start` as long as `start <= self.len()`.
    #[inline]
    #[must_use]
    pub fn find_slice_after(&self, data: &[u8], start: usize) -> Option<usize> {
        if data.is_empty() {
            return (start <= self.remain).then_some(start);
        }
        if start >= self.remain || data.len() > self.remain - start {
            return None;
        }
        let cursor = QueueCursor::new(self);
        cursor.find(data, start).map(|found| found.abs)
    }

    /// Split the queue on a certain byte sequence.
    #[inline]
    #[must_use]
    pub const fn split_on<'b>(&'b self, needle: &'b [u8], mode: crate::NeedleSplitMode) -> super::SplitOn<'a, 'b> {
        super::SplitOn::new(self, needle, mode, 0)
    }

    /// Split the queue at most `max` times on a certain byte sequence.
    /// The last segment may contain the remainder, including any unmatched needles.
    #[inline]
    #[must_use]
    pub const fn splitn_on<'b>(&'b self, needle: &'b [u8], mode: crate::NeedleSplitMode, max: usize) -> super::SplitOn<'a, 'b> {
        super::SplitOn::new(self, needle, mode, max)
    }

    /// Iterates over each chunk of bytedata in the queue.
    #[inline]
    #[must_use]
    #[allow(clippy::should_implement_trait)]
    pub const fn into_iter(self) -> ChunkIter<'a> {
        #[repr(C)]
        struct Destruct<'a> {
            queue: core::mem::ManuallyDrop<LinkedRoot<'a>>,
            remain: usize,
        }
        // SAFETY: `Self` and `Destruct` have the same memory layout due to `#[repr(C)]`.
        let Destruct { queue, .. } = unsafe { core::mem::transmute::<Self, Destruct<'a>>(self) };
        let queue = core::mem::ManuallyDrop::into_inner(queue);
        queue.into_iter()
    }

    /// Iterates over each borrowed chunk of bytedata in the queue.
    #[inline]
    #[must_use]
    pub const fn iter(&self) -> crate::queue::LinkedIter<'a, '_> {
        self.queue.iter()
    }

    /// Iterates over each byte in the queue.
    #[inline]
    #[must_use]
    pub fn bytes(&self) -> ByteIter<'a, '_> {
        ByteIter::new(self)
    }

    /// Iterates over each byte in the queue.
    #[inline]
    #[must_use]
    pub const fn into_bytes(self) -> OwnedByteIter<'a> {
        OwnedByteIter::new(self)
    }

    #[cfg(feature = "alloc")]
    /// Ensures that all chunks in the queue are shared so they can be used for any lifetime.
    #[cfg_attr(docsrs, doc(cfg(feature = "alloc")))]
    #[inline]
    #[must_use]
    pub fn into_shared<'o>(self) -> ByteQueue<'o> {
        let mut this = self;
        this.queue.make_shared();
        // SAFETY: all chunks are now shared and can be used for any lifetime.
        unsafe { core::mem::transmute::<ByteQueue<'a>, ByteQueue<'o>>(this) }
    }

    #[cfg(feature = "alloc")]
    /// Ensures that all chunks in the queue are shared so they can be used for any lifetime.
    #[cfg_attr(docsrs, doc(cfg(feature = "alloc")))]
    #[inline]
    pub fn make_shared(&mut self) {
        self.queue.make_shared();
    }

    /// Adds another `ByteQueue`'s chunks to this queue.
    #[inline]
    #[cfg(not(feature = "alloc"))]
    pub fn append(&mut self, other: Self) {
        self.extend(other.into_iter());
    }

    /// Adds another `ByteQueue`'s chunks to this queue.
    #[inline]
    #[cfg(feature = "alloc")]
    pub fn append(&mut self, mut other: Self) {
        self.remain += other.remain;
        other.remain = 0;
        #[allow(clippy::mem_replace_with_default)]
        self.queue
            .append(core::mem::replace(&mut other.queue, LinkedRoot::new()));
    }

    /// Split the queue at a certain index.
    /// This will return the part of the queue after the index `[at, len)` and keep everything before the position in the original queue `[0, at)`.
    ///
    /// # Panics
    ///
    /// Panics if the index is out of bounds.
    #[inline]
    #[must_use = "use `drain` if the result is unused"]
    pub fn split_off(&mut self, at: usize) -> Self {
        fn inner<'a>(this: &mut ByteQueue<'a>, at: usize) -> ByteQueue<'a> {
            let mut out = ByteQueue::new();
            let mut remain = this.len() - at;
            while let Some(av) = this.pop_back() {
                let len = av.len();
                if len > remain {
                    let (av, bv) = av.split_at(len - remain);
                    this.push_back(av);
                    out.push_front(bv);
                    return out;
                }
                remain -= len;
                out.push_front(av);
                if remain != 0 {
                    continue;
                }
                break;
            }
            out
        }
        if at == 0 {
            #[allow(clippy::mem_replace_with_default)]
            return core::mem::replace(self, Self::new());
        }
        let len = self.len();
        if at == len {
            return Self::new();
        }
        assert!(at <= len, "ByteQueue::split_off: index out of bounds");
        inner(self, at)
    }

    /// Drain a range of bytes from the queue. The returned iterator will remove the bytes from the queue when dropped.
    #[inline]
    pub fn drain<R: RangeBounds<usize>>(&mut self, range: R) -> super::DrainBytes<'a, '_> {
        let (start, end) = self.check_range(range);
        super::DrainBytes::new(self, start, end)
    }

    /// Move data to the returned `ByteQueue` until the byte predicate returns `false`.
    #[inline]
    #[must_use]
    pub fn take_while<F: FnMut(u8) -> bool>(&mut self, mut fun: F) -> Self {
        let Some(position) = self.find_byte(|bte| !fun(bte)) else {
            #[allow(clippy::mem_replace_with_default)]
            return core::mem::replace(self, Self::new());
        };
        if position == 0 {
            return Self::new();
        }
        let mut ret: Self = self.split_off(position);
        core::mem::swap(self, &mut ret);
        ret
    }

    /// Replaces a range of bytes with another `ByteData`.
    ///
    /// # Panics
    ///
    /// Panics if the range is out of bounds.
    #[inline]
    pub fn replace_range<R: RangeBounds<usize>>(&mut self, range: R, replace_with: ByteData<'a>) {
        let (start, end) = self.check_range(range);
        self.replace_range_inner(start, end, replace_with);
    }

    pub(super) fn replace_range_inner(
        &mut self,
        start: usize,
        end: usize,
        replace_with: ByteData<'a>,
    ) {
        if start == 0 {
            self.consume(end);
            self.push_front(replace_with);
            return;
        }
        if end == self.len() {
            core::mem::drop(self.drain(start..end));
            self.push_back(replace_with);
            return;
        }
        let mut out = self.split_off(start);
        out.consume(end - start);
        self.push_back(replace_with);
        self.append(out);
    }
}

impl<'a> From<ByteData<'a>> for ByteQueue<'a> {
    #[inline]
    fn from(data: ByteData<'a>) -> Self {
        Self::with_item(data)
    }
}

impl<'a> From<&'a [u8]> for ByteQueue<'a> {
    #[inline]
    fn from(data: &'a [u8]) -> Self {
        Self::with_item(data.into())
    }
}

#[cfg(feature = "alloc")]
#[cfg_attr(docsrs, doc(cfg(feature = "queue")))]
#[cfg_attr(docsrs, doc(cfg(feature = "alloc")))]
impl From<alloc::vec::Vec<u8>> for ByteQueue<'_> {
    #[inline]
    fn from(data: alloc::vec::Vec<u8>) -> Self {
        Self::with_item(data.into())
    }
}

#[cfg(feature = "alloc")]
#[cfg_attr(docsrs, doc(cfg(feature = "queue")))]
#[cfg_attr(docsrs, doc(cfg(feature = "alloc")))]
impl From<ByteQueue<'_>> for alloc::vec::Vec<u8> {
    #[inline]
    fn from(mut data: ByteQueue<'_>) -> Self {
        let len = data.chunk_len();
        if len == 0 {
            return const { Self::new() };
        }
        if len == 1 {
            // SAFETY: we just checked that the queue contains exactly one chunk.
            return unsafe { data.pop_front().unwrap_unchecked() }.into();
        }
        let mut coll = Self::with_capacity(data.len());
        for i in data {
            coll.extend_from_slice(i.as_slice());
        }
        coll
    }
}

#[cfg(feature = "alloc")]
#[cfg_attr(docsrs, doc(cfg(feature = "queue")))]
#[cfg_attr(docsrs, doc(cfg(feature = "alloc")))]
impl From<alloc::string::String> for ByteQueue<'_> {
    #[inline]
    fn from(data: alloc::string::String) -> Self {
        Self::with_item(data.into())
    }
}

#[cfg(feature = "alloc")]
#[cfg_attr(docsrs, doc(cfg(feature = "queue")))]
#[cfg_attr(docsrs, doc(cfg(feature = "alloc")))]
impl<'a> From<alloc::borrow::Cow<'a, [u8]>> for ByteQueue<'a> {
    #[inline]
    fn from(data: alloc::borrow::Cow<'a, [u8]>) -> Self {
        Self::with_item(ByteData::from_cow(data))
    }
}

#[cfg(feature = "alloc")]
#[cfg_attr(docsrs, doc(cfg(feature = "queue")))]
#[cfg_attr(docsrs, doc(cfg(feature = "alloc")))]
impl<'a> From<alloc::borrow::Cow<'a, str>> for ByteQueue<'a> {
    #[inline]
    fn from(data: alloc::borrow::Cow<'a, str>) -> Self {
        Self::with_item(match data {
            alloc::borrow::Cow::Borrowed(val) => ByteData::from_borrowed(val.as_bytes()),
            alloc::borrow::Cow::Owned(val) => ByteData::from_owned(val.into_bytes()),
        })
    }
}

#[cfg(feature = "alloc")]
#[cfg_attr(docsrs, doc(cfg(feature = "queue")))]
#[cfg_attr(docsrs, doc(cfg(feature = "alloc")))]
impl<'a> From<ByteQueue<'a>> for ByteData<'a> {
    #[inline]
    fn from(mut data: ByteQueue<'a>) -> Self {
        let Some(fst) = data.pop_front() else {
            return ByteData::empty();
        };
        if data.is_empty() {
            return fst;
        }
        let mut out = crate::SharedBytesBuilder::with_capacity(fst.len() + data.len());
        out.extend_from_slice(fst.as_slice());
        for i in data {
            out.extend_from_slice(i.as_slice());
        }
        ByteData::from_shared(out.build())
    }
}

impl<'a> FromIterator<ByteData<'a>> for ByteQueue<'a> {
    #[inline]
    fn from_iter<T: IntoIterator<Item = ByteData<'a>>>(iter: T) -> Self {
        let mut out = const { Self::new() };
        for i in iter {
            out.push_back(i);
        }
        out
    }
}

impl<'a> IntoIterator for ByteQueue<'a> {
    type Item = ByteData<'a>;
    type IntoIter = ChunkIter<'a>;

    #[inline]
    fn into_iter(self) -> Self::IntoIter {
        ChunkIter::new(self.queue)
    }
}

impl<'a: 'b, 'b> IntoIterator for &'b ByteQueue<'a> {
    type Item = &'b ByteData<'a>;
    type IntoIter = crate::queue::LinkedIter<'a, 'b>;

    #[inline]
    fn into_iter(self) -> Self::IntoIter {
        self.queue.iter()
    }
}

impl<'a> Extend<ByteData<'a>> for ByteQueue<'a> {
    #[inline]
    fn extend<T: IntoIterator<Item = ByteData<'a>>>(&mut self, iter: T) {
        for i in iter {
            self.push_back(i);
        }
    }
}

impl<'a> Extend<&'a [u8]> for ByteQueue<'a> {
    #[inline]
    fn extend<T: IntoIterator<Item = &'a [u8]>>(&mut self, iter: T) {
        for i in iter {
            self.push_back(i);
        }
    }
}

#[cfg(feature = "alloc")]
#[cfg_attr(docsrs, doc(cfg(feature = "queue")))]
#[cfg_attr(docsrs, doc(cfg(feature = "alloc")))]
impl Extend<alloc::vec::Vec<u8>> for ByteQueue<'_> {
    #[inline]
    fn extend<T: IntoIterator<Item = alloc::vec::Vec<u8>>>(&mut self, iter: T) {
        for i in iter {
            self.push_back(i);
        }
    }
}

impl<'a> Extend<crate::StringData<'a>> for ByteQueue<'a> {
    #[inline]
    fn extend<T: IntoIterator<Item = crate::StringData<'a>>>(&mut self, iter: T) {
        for i in iter {
            let len = i.len();
            if len == 0 {
                continue;
            }
            self.queue.push_back(i.into_bytedata());
            self.remain += len;
        }
    }
}

impl<'a> Extend<&'a str> for ByteQueue<'a> {
    #[inline]
    fn extend<T: IntoIterator<Item = &'a str>>(&mut self, iter: T) {
        for i in iter {
            let len = i.len();
            if len == 0 {
                continue;
            }
            self.queue.push_back(ByteData::from_borrowed(i.as_bytes()));
            self.remain += len;
        }
    }
}

#[cfg(feature = "alloc")]
#[cfg_attr(docsrs, doc(cfg(feature = "queue")))]
#[cfg_attr(docsrs, doc(cfg(feature = "alloc")))]
impl Extend<alloc::string::String> for ByteQueue<'_> {
    #[inline]
    fn extend<T: IntoIterator<Item = alloc::string::String>>(&mut self, iter: T) {
        for i in iter {
            let len = i.len();
            if len == 0 {
                continue;
            }
            self.queue.push_back(ByteData::from_owned(i.into_bytes()));
            self.remain += len;
        }
    }
}

impl<'b> PartialEq<ByteQueue<'b>> for ByteQueue<'_> {
    #[inline]
    fn eq(&self, other: &ByteQueue<'b>) -> bool {
        let mut ai = self.queue.iter().map(crate::ByteData::as_slice);
        let mut bi = other.queue.iter().map(crate::ByteData::as_slice);
        let mut ad = ai.next().unwrap_or_default();
        let mut bd = bi.next().unwrap_or_default();
        loop {
            match (ad, bd) {
                (b"", b"") => return true,
                (b"", _) | (_, b"") => return false,
                (mut av, mut bv) => {
                    let len = av.len().min(bv.len());
                    if av.len() == len {
                        ad = ai.next().unwrap_or_default();
                    } else {
                        ad = &av[len..];
                        av = &av[..len];
                    }
                    if bv.len() == len {
                        bd = bi.next().unwrap_or_default();
                    } else {
                        bd = &bv[len..];
                        bv = &bv[..len];
                    }
                    if av == bv {
                        continue;
                    }
                    return false;
                }
            }
        }
    }
}

impl PartialEq<[u8]> for ByteQueue<'_> {
    #[inline]
    fn eq(&self, mut other: &[u8]) -> bool {
        let mut ai = self.queue.iter().map(crate::ByteData::as_slice);
        let mut ad = ai.next().unwrap_or_default();
        loop {
            match (ad, other) {
                (b"", b"") => return true,
                (b"", _) | (_, b"") => return false,
                (mut av, mut bv) => {
                    let len = av.len().min(bv.len());
                    if av.len() == len {
                        ad = ai.next().unwrap_or_default();
                    } else {
                        ad = &av[len..];
                        av = &av[..len];
                    }
                    if bv.len() == len {
                        other = b"";
                    } else {
                        other = &bv[len..];
                        bv = &bv[..len];
                    }
                    if av == bv {
                        continue;
                    }
                    return false;
                }
            }
        }
    }
}

impl<'b> PartialEq<crate::ByteData<'b>> for ByteQueue<'_> {
    #[inline]
    fn eq(&self, other: &crate::ByteData<'b>) -> bool {
        self.eq(other.as_slice())
    }
}

impl<'b> PartialEq<ByteQueue<'b>> for crate::ByteData<'_> {
    #[inline]
    fn eq(&self, other: &ByteQueue<'b>) -> bool {
        other.eq(self.as_slice())
    }
}

impl<'b> PartialEq<crate::StringData<'b>> for ByteQueue<'_> {
    #[inline]
    fn eq(&self, other: &crate::StringData<'b>) -> bool {
        self.eq(other.as_bytes())
    }
}

impl<'b> PartialEq<ByteQueue<'b>> for crate::StringData<'_> {
    #[inline]
    fn eq(&self, other: &ByteQueue<'b>) -> bool {
        other.eq(self.as_bytes())
    }
}

impl<'b> PartialEq<&'b [u8]> for ByteQueue<'_> {
    #[inline]
    fn eq(&self, other: &&'b [u8]) -> bool {
        self.eq(*other)
    }
}

impl PartialEq<ByteQueue<'_>> for [u8] {
    #[inline]
    fn eq(&self, other: &ByteQueue<'_>) -> bool {
        other.eq(self)
    }
}

impl<'a> PartialEq<ByteQueue<'a>> for &'_ [u8] {
    #[inline]
    fn eq(&self, other: &ByteQueue<'a>) -> bool {
        other.eq(self)
    }
}

impl<'b> PartialEq<&'b str> for ByteQueue<'_> {
    #[inline]
    fn eq(&self, other: &&'b str) -> bool {
        self.eq(other.as_bytes())
    }
}

impl PartialEq<str> for ByteQueue<'_> {
    #[inline]
    fn eq(&self, other: &str) -> bool {
        self.eq(other.as_bytes())
    }
}

impl PartialEq<ByteQueue<'_>> for str {
    #[inline]
    fn eq(&self, other: &ByteQueue<'_>) -> bool {
        other.eq(self.as_bytes())
    }
}

impl<'a> PartialEq<ByteQueue<'a>> for &'_ str {
    #[inline]
    fn eq(&self, other: &ByteQueue<'a>) -> bool {
        other.eq(self.as_bytes())
    }
}

#[cfg(feature = "alloc")]
#[cfg_attr(docsrs, doc(cfg(feature = "alloc")))]
#[cfg_attr(docsrs, doc(cfg(feature = "queue")))]
impl PartialEq<alloc::vec::Vec<u8>> for ByteQueue<'_> {
    #[inline]
    fn eq(&self, other: &alloc::vec::Vec<u8>) -> bool {
        self.eq(other.as_slice())
    }
}

#[cfg(feature = "alloc")]
#[cfg_attr(docsrs, doc(cfg(feature = "alloc")))]
#[cfg_attr(docsrs, doc(cfg(feature = "queue")))]
impl PartialEq<ByteQueue<'_>> for alloc::vec::Vec<u8> {
    #[inline]
    fn eq(&self, other: &ByteQueue<'_>) -> bool {
        other.eq(self.as_slice())
    }
}

impl Eq for ByteQueue<'_> {}

impl core::hash::Hash for ByteQueue<'_> {
    #[inline]
    fn hash<H: core::hash::Hasher>(&self, state: &mut H) {
        state.write_usize(self.len());
        let mut it = self.chunks_exact(64);
        for chunk in it.by_ref() {
            state.write(chunk.as_slice());
        }
        let chunk = it.remainder();
        if !chunk.is_empty() {
            state.write(chunk.as_slice());
        }
    }
}

impl core::cmp::Ord for ByteQueue<'_> {
    #[allow(clippy::missing_inline_in_public_items)]
    fn cmp(&self, other: &Self) -> core::cmp::Ordering {
        let mut ai = self.queue.iter().map(crate::ByteData::as_slice);
        let mut bi = other.queue.iter().map(crate::ByteData::as_slice);
        let mut ad = ai.next().unwrap_or_default();
        let mut bd = bi.next().unwrap_or_default();
        loop {
            match (ad, bd) {
                (b"", b"") => return core::cmp::Ordering::Equal,
                (b"", _) => return core::cmp::Ordering::Less,
                (_, b"") => return core::cmp::Ordering::Greater,
                (mut av, mut bv) => {
                    let len = av.len().min(bv.len());
                    if av.len() == len {
                        ad = ai.next().unwrap_or_default();
                    } else {
                        ad = &av[len..];
                        av = &av[..len];
                    }
                    if bv.len() == len {
                        bd = bi.next().unwrap_or_default();
                    } else {
                        bd = &bv[len..];
                        bv = &bv[..len];
                    }
                    #[allow(clippy::wildcard_enum_match_arm)]
                    match av.cmp(bv) {
                        core::cmp::Ordering::Equal => (),
                        x => return x,
                    }
                }
            }
        }
    }
}

impl<'a, 'b> PartialOrd<ByteQueue<'b>> for ByteQueue<'a> {
    #[inline]
    fn partial_cmp(&self, other: &ByteQueue<'b>) -> Option<core::cmp::Ordering> {
        // SAFETY: for the purpose of comparison, the lifetime of the other queue is temporarily extended to the lifetime of the self queue
        let other = unsafe { core::mem::transmute::<&ByteQueue<'b>, &ByteQueue<'a>>(other) };
        Some(self.cmp(other))
    }
}

impl PartialOrd<[u8]> for ByteQueue<'_> {
    #[inline]
    fn partial_cmp(&self, mut other: &[u8]) -> Option<core::cmp::Ordering> {
        let mut ai = self.queue.iter().map(crate::ByteData::as_slice);
        let mut ad = ai.next().unwrap_or_default();
        loop {
            match (ad, other) {
                (b"", b"") => return Some(core::cmp::Ordering::Equal),
                (b"", _) => return Some(core::cmp::Ordering::Less),
                (_, b"") => return Some(core::cmp::Ordering::Greater),
                (mut av, mut bv) => {
                    let len = av.len().min(bv.len());
                    if av.len() == len {
                        ad = ai.next().unwrap_or_default();
                    } else {
                        ad = &av[len..];
                        av = &av[..len];
                    }
                    if bv.len() == len {
                        other = b"";
                    } else {
                        other = &bv[len..];
                        bv = &bv[..len];
                    }
                    #[allow(clippy::wildcard_enum_match_arm)]
                    match av.cmp(bv) {
                        core::cmp::Ordering::Equal => (),
                        xy => return Some(xy),
                    }
                }
            }
        }
    }
}

impl PartialOrd<ByteQueue<'_>> for [u8] {
    #[inline]
    fn partial_cmp(&self, other: &ByteQueue<'_>) -> Option<core::cmp::Ordering> {
        match other.partial_cmp(self) {
            Some(core::cmp::Ordering::Less) => Some(core::cmp::Ordering::Greater),
            Some(core::cmp::Ordering::Greater) => Some(core::cmp::Ordering::Less),
            x => x,
        }
    }
}

#[cfg(feature = "alloc")]
#[cfg_attr(docsrs, doc(cfg(feature = "alloc")))]
#[cfg_attr(docsrs, doc(cfg(feature = "queue")))]
impl PartialOrd<alloc::vec::Vec<u8>> for ByteQueue<'_> {
    #[inline]
    fn partial_cmp(&self, other: &alloc::vec::Vec<u8>) -> Option<core::cmp::Ordering> {
        self.partial_cmp(other.as_slice())
    }
}

#[cfg(feature = "alloc")]
#[cfg_attr(docsrs, doc(cfg(feature = "alloc")))]
#[cfg_attr(docsrs, doc(cfg(feature = "queue")))]
impl PartialOrd<ByteQueue<'_>> for alloc::vec::Vec<u8> {
    #[inline]
    fn partial_cmp(&self, other: &ByteQueue<'_>) -> Option<core::cmp::Ordering> {
        self.as_slice().partial_cmp(other)
    }
}

impl core::fmt::Debug for ByteQueue<'_> {
    #[inline]
    #[allow(clippy::min_ident_chars)]
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let r = crate::MultiByteStringRender::new(self);
        core::fmt::Debug::fmt(&r, f)
    }
}

impl core::fmt::LowerHex for ByteQueue<'_> {
    #[allow(clippy::missing_inline_in_public_items)]
    #[allow(clippy::min_ident_chars)]
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        if let Some(w) = f.width() {
            if w > self.len() * 2 {
                for _ in 0..w - self.len() * 2 {
                    core::fmt::Write::write_str(f, "0")?;
                }
            }
        }
        for s in self.chunks() {
            let s = s.as_slice();
            let mut i = 0;
            while i < s.len() {
                write!(f, "{:02x}", s[i])?;
                i += 1;
            }
        }
        Ok(())
    }
}

impl core::fmt::UpperHex for ByteQueue<'_> {
    #[allow(clippy::missing_inline_in_public_items)]
    #[allow(clippy::min_ident_chars)]
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        if let Some(w) = f.width() {
            if w > self.len() * 2 {
                for _ in 0..w - self.len() * 2 {
                    core::fmt::Write::write_str(f, "0")?;
                }
            }
        }
        for s in self.chunks() {
            let s = s.as_slice();
            let mut i = 0;
            while i < s.len() {
                write!(f, "{:02X}", s[i])?;
                i += 1;
            }
        }
        Ok(())
    }
}

impl Default for ByteQueue<'_> {
    #[inline]
    fn default() -> Self {
        ByteQueue::new()
    }
}

#[cfg(feature = "alloc")]
impl core::fmt::Write for crate::ByteQueue<'_> {
    #[inline]
    #[allow(clippy::min_ident_chars)]
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        self.push_back(crate::ByteData::from_borrowed(s.as_bytes()).into_shared());
        Ok(())
    }
}

/// A byte position within a `ByteQueue`, used for searching and splitting without rescanning from the head.
#[derive(Clone)]
pub(super) struct QueueCursor<'a, 'b> {
    /// Iterator whose next item is the chunk containing the current position.
    pub(super) rest: super::LinkedIter<'a, 'b>,
    /// Byte offset within the current chunk. Always less than the chunk length unless at the end of the queue.
    offset: usize,
    /// Absolute byte offset within the queue.
    pub(super) abs: usize,
}

impl<'a, 'b> QueueCursor<'a, 'b> {
    /// Create a cursor positioned at the start of the queue.
    #[inline]
    pub(super) const fn new(queue: &'b ByteQueue<'a>) -> Self {
        let mut this = Self {
            rest: queue.chunks(),
            offset: 0,
            abs: 0,
        };
        this.normalize();
        this
    }

    /// Make sure `offset` points into the current chunk (or that the cursor is at the end).
    #[inline]
    const fn normalize(&mut self) {
        while let Some(chunk) = self.rest.peek() {
            let len = chunk.len();
            if self.offset < len {
                return;
            }
            self.offset -= len;
            let _ = self.rest.next();
        }
        // past the end; only reachable when advancing beyond the queue length, which callers avoid
        self.offset = 0;
    }

    /// The chunk the cursor currently points into.
    #[inline]
    const fn current(&mut self) -> Option<&'b ByteData<'a>> {
        self.rest.peek()
    }

    /// Move the cursor forward by `n` bytes.
    #[inline]
    pub(super) const fn advance(&mut self, n: usize) {
        self.offset += n;
        self.abs += n;
        self.normalize();
    }

    /// Check if `needle` matches at the current position.
    /// Returns `None` if the queue ends before the needle could be fully compared.
    fn matches_here(&self, mut needle: &[u8]) -> Option<bool> {
        let mut chunks = self.rest.clone();
        let mut offset = self.offset;
        while !needle.is_empty() {
            let chunk = &chunks.next()?.as_slice()[offset..];
            let n = chunk.len().min(needle.len());
            if chunk[..n] != needle[..n] {
                return Some(false);
            }
            needle = &needle[n..];
            offset = 0;
        }
        Some(true)
    }

    /// Find the next occurrence of `needle` at or after the cursor position.
    /// Returns a cursor positioned at the start of the match.
    pub(super) fn find(&self, needle: &[u8], offset: usize) -> Option<Self> {
        debug_assert!(!needle.is_empty(), "needle is empty");
        let first_byte = needle[0];
        let mut cur = self.clone();
        if offset != 0 {
            cur.advance(offset);
        }
        loop {
            let chunk = &cur.current()?.as_slice()[cur.offset..];
            let Some(pos) = memchr::memchr(first_byte, chunk) else {
                cur.advance(chunk.len());
                continue;
            };
            cur.offset += pos;
            cur.abs += pos;
            // fast path for when the whole needle is within the current chunk
            let in_chunk = &chunk[pos..];
            let matched = if in_chunk.len() >= needle.len() {
                in_chunk.starts_with(needle)
            } else {
                // if the queue ends before the needle fits, no later position can match either
                cur.matches_here(needle)?
            };
            if matched {
                return Some(cur);
            }
            cur.advance(1);
        }
    }

    /// Take the next `n` bytes as a new queue and move the cursor past them.
    pub(super) fn take_queue(&mut self, mut n: usize) -> ByteQueue<'a> {
        let mut out = ByteQueue::new();
        while n != 0 {
            let Some(chunk) = self.current() else {
                break;
            };
            let take = (chunk.len() - self.offset).min(n);
            out.push_back(chunk.sliced(self.offset..self.offset + take));
            n -= take;
            self.advance(take);
        }
        out
    }

    /// Collect all remaining bytes as a new queue.
    pub(super) fn rest_queue(&self) -> ByteQueue<'a> {
        let mut out = ByteQueue::new();
        let mut chunks = self.rest.clone();
        if let Some(first) = chunks.next() {
            if self.offset == 0 {
                out.push_back(first.clone());
            } else {
                out.push_back(first.sliced(self.offset..));
            }
        }
        for chunk in chunks {
            out.push_back(chunk.clone());
        }
        out
    }
}
