use super::StringQueue;

/// An iterator over the characters of a [`StringQueue`].
#[allow(missing_debug_implementations)]
#[derive(Clone)]
pub struct CharIter<'a, 'b> {
    bytes: super::ByteIter<'a, 'b>,
}

impl<'a, 'b> CharIter<'a, 'b> {
    #[inline]
    pub(super) fn new(queue: &'b StringQueue<'a>) -> Self {
        Self {
            bytes: super::ByteIter::new(queue.as_bytequeue()),
        }
    }
    #[inline]
    pub(super) const unsafe fn from_byte_iter(bytes: super::ByteIter<'a, 'b>) -> Self {
        Self { bytes }
    }
}

#[allow(
    single_use_lifetimes,
    clippy::needless_lifetimes,
    clippy::elidable_lifetime_names
)]
impl<'a, 'b> Iterator for CharIter<'a, 'b> {
    type Item = char;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        // SAFETY: the chunks are made up of strings
        unsafe { self.bytes.next_char() }.map(|(ch, _)| ch)
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        // this is the absolute bounds where the lower bound is the number of chars if all bytes were 4 byte chars
        // and the upper bound assumes all bytes are ASCII-7 chars.
        let av = self.bytes.len();
        ((av + 3) >> 2, Some(av))
    }
}

/// Alias for `CharIndices`. Use `CharIndices` instead.
#[deprecated(note = "Use `CharIndices` instead", since = "0.1.23")]
pub type CharIndecies<'a, 'b> = CharIndices<'a, 'b>;

/// An iterator over the characters of a [`StringQueue`].
#[allow(missing_debug_implementations)]
#[derive(Clone)]
pub struct CharIndices<'a, 'b> {
    bytes: super::ByteIter<'a, 'b>,
    offset: usize,
}

impl<'a, 'b> CharIndices<'a, 'b> {
    #[inline]
    pub(super) fn new(queue: &'b StringQueue<'a>) -> Self {
        Self {
            bytes: super::ByteIter::new(queue.as_bytequeue()),
            offset: 0,
        }
    }
}

#[allow(
    single_use_lifetimes,
    clippy::needless_lifetimes,
    clippy::elidable_lifetime_names
)]
impl<'a, 'b> Iterator for CharIndices<'a, 'b> {
    type Item = (usize, char);

    #[allow(clippy::missing_inline_in_public_items)]
    fn next(&mut self) -> Option<Self::Item> {
        // SAFETY: the chunks are made up of strings
        let (ch, ln) = unsafe { self.bytes.next_char()? };
        let pre = self.offset;
        self.offset = pre + ln as usize;
        Some((pre, ch))
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        // this is the absolute bounds where the lower bound is the number of chars if all bytes were 4 byte chars
        // and the upper bound assumes all bytes are ASCII-7 chars.
        let aa = self.bytes.len();
        ((aa + 3) >> 2, Some(aa))
    }
}

/// An iterator over the characters of a [`StringQueue`].
#[allow(missing_debug_implementations)]
#[derive(Clone)]
pub struct OwnedCharIter<'a> {
    bytes: super::OwnedByteIter<'a>,
}

impl<'a> OwnedCharIter<'a> {
    #[inline]
    pub(super) const fn new(queue: StringQueue<'a>) -> Self {
        Self {
            bytes: super::OwnedByteIter::new(queue.into_bytequeue()),
        }
    }
}

impl Iterator for OwnedCharIter<'_> {
    type Item = char;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        // SAFETY: the chunks are made up of strings
        Some(unsafe { self.bytes.next_char() }?.0)
    }
}

/// An iterator over the characters of a [`StringQueue`].
#[allow(missing_debug_implementations)]
#[derive(Clone)]
pub struct OwnedCharIndices<'a> {
    bytes: super::OwnedByteIter<'a>,
    offset: usize,
}

impl<'a> OwnedCharIndices<'a> {
    #[inline]
    pub(super) const fn new(queue: StringQueue<'a>) -> Self {
        Self {
            bytes: super::OwnedByteIter::new(queue.into_bytequeue()),
            offset: 0,
        }
    }
}

impl Iterator for OwnedCharIndices<'_> {
    type Item = (usize, char);

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        // SAFETY: the chunks are made up of strings
        let (ch, ln) = unsafe { self.bytes.next_char() }?;
        let pre = self.offset;
        self.offset = pre + ln as usize;
        Some((pre, ch))
    }
}
