use core::{
    ops::{Deref, Index, RangeBounds},
    slice::SliceIndex,
};

#[cfg(feature = "alloc")]
use alloc::{borrow::Cow, vec::Vec};

#[cfg(feature = "alloc")]
use crate::SharedBytes;

#[repr(C)]
#[derive(Clone, Copy)]
#[allow(clippy::redundant_pub_crate)]
pub(crate) struct ByteSlice<'a> {
    len: u64,
    addr: *const u8,
    _marker: core::marker::PhantomData<&'a u8>,
}

// SAFETY: This is safe because the the data persists for `'a`.
unsafe impl Send for ByteSlice<'_> {}
// SAFETY: This is safe because the the data persists for `'a`.
unsafe impl Sync for ByteSlice<'_> {}

impl<'a> ByteSlice<'a> {
    #[inline]
    const fn new(data: &[u8], is_static: bool) -> Self {
        let mask = if is_static { 0b1000_1111 } else { 0b0000_1111 };
        let len = (((data.len() as u64) << 8) | mask).to_le();
        ByteSlice {
            addr: data.as_ptr(),
            len,
            _marker: core::marker::PhantomData,
        }
    }

    #[inline]
    pub(crate) const fn is_static(&self) -> bool {
        // SAFETY: This is safe because the `is_static` field is the first bit in the struct.
        //         Also the data is non-zero and initialized so this always works.
        let pv = unsafe { core::mem::transmute_copy::<Self, u8>(self) };
        (pv & 0b1000_0000) != 0
    }

    #[inline]
    pub(crate) const fn is_empty(&self) -> bool {
        self.len() == 0
    }

    #[inline]
    pub(crate) const fn len(&self) -> usize {
        let aa = self.len.to_le() >> 8_u16;
        aa as usize
    }

    #[inline]
    pub(crate) const fn as_slice(&self) -> &'a [u8] {
        let len = self.len();
        // SAFETY: This is safe because the data is valid for the length.
        unsafe { core::slice::from_raw_parts(self.addr, len) }
    }

    #[allow(dead_code)]
    #[inline]
    pub(crate) const fn as_static(&self) -> Option<&'static [u8]> {
        if self.is_static() {
            // SAFETY: This is safe because if `is_static` is set, then the data is actually static.
            Some(unsafe { core::mem::transmute::<&[u8], &'static [u8]>(self.as_slice()) })
        } else {
            None
        }
    }
}

impl ByteSlice<'static> {
    #[inline]
    fn make_static(&mut self) {
        let ptr = (self as *mut Self).cast::<u8>();
        // SAFETY: This is safe because the `is_static` field is the first bit in the struct.
        unsafe { *ptr |= 0b1000_0000 };
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
#[allow(clippy::redundant_pub_crate)]
pub(crate) struct DataKind<T: Copy> {
    pub(crate) kind: u8,
    pub(crate) data: T,
}

impl<T: Copy> DataKind<T> {
    #[inline]
    pub(crate) const fn kind(&self) -> Kind {
        #[allow(clippy::panic)]
        #[cold]
        const fn unsupported_kind(base_kind: u8) -> ! {
            match base_kind & 0xF {
                0b0001 => panic!("no path should trigger this: 0x1"),
                0b0101 => panic!("no path should trigger this: 0x5"),
                0b0110 => panic!("no path should trigger this: 0x6"),
                0b1001 => panic!("no path should trigger this: 0x9"),
                0b1010 => panic!("no path should trigger this: 0xA"),
                0b1011 => panic!("no path should trigger this: 0xB"),
                0b1100 => panic!("no path should trigger this: 0xC"),
                0b1101 => panic!("no path should trigger this: 0xD"),
                0b1110 => panic!("no path should trigger this: 0xE"),
                _ => panic!("no path should trigger this"),
            }
        }

        let base_kind = self.kind & 0b0000_1111;
        if base_kind == 0b0000_0111 {
            return Kind::Chunk;
        }
        if base_kind == 0b0000_1111 {
            return Kind::Slice;
        }

        #[cfg(feature = "alloc")]
        if base_kind == crate::external::KIND_EXT_BYTES_INLINE {
            return Kind::ExternalInline;
        }

        #[cfg(feature = "alloc")]
        if base_kind == crate::external::KIND_EXT_BYTES_BOXED {
            return Kind::ExternalBoxed;
        }

        // in alloc mode `zeroed` are treated as `Shared`.
        #[cfg(feature = "alloc")]
        if base_kind.trailing_zeros() >= 2 {
            return Kind::Shared;
        }

        // in non-alloc mode, a zeroed 16-byte struct is treated as a Chunk.
        #[cfg(not(feature = "alloc"))]
        if const { core::mem::size_of::<Self>() == 16 }
            && crate::const_eq(
                unsafe { &*(self as *const Self).cast::<[u8; 16]>() }.as_slice(),
                [0_u8; 16].as_slice(),
            )
        {
            return Kind::Chunk;
        }

        #[cfg(not(feature = "alloc"))]
        if base_kind.trailing_zeros() >= 2
            || base_kind == crate::external::KIND_EXT_BYTES_INLINE
            || base_kind == crate::external::KIND_EXT_BYTES_BOXED
        {
            panic!("alloc feature is not enabled, so no path should trigger this");
        }
        
        unsupported_kind(base_kind);
    }
}

#[allow(clippy::redundant_pub_crate)]
pub(crate) enum Kind {
    Chunk,
    Slice,
    #[cfg(feature = "alloc")]
    Shared,
    #[cfg(feature = "alloc")]
    ExternalBoxed,
    #[cfg(feature = "alloc")]
    ExternalInline,
}

const KIND_CHUNK_MASK: u8 = 0b0000_0111;

type WrappedChunk = DataKind<crate::byte_chunk::ByteChunk>;

/// A container of bytes that can be either static, borrowed, or shared.
#[repr(C)]
pub union ByteData<'a> {
    /// A chunk of bytes that is 14 bytes or less.
    pub(crate) chunk: WrappedChunk,
    /// A byte slice.
    pub(crate) slice: ByteSlice<'a>,
    #[cfg(feature = "alloc")]
    /// A shared byte slice.
    #[cfg_attr(docsrs, doc(cfg(feature = "alloc")))]
    pub(crate) shared: core::mem::ManuallyDrop<SharedBytes>,
    #[cfg(feature = "alloc")]
    /// A boxed wrapper for externally managed bytes.
    #[cfg_attr(docsrs, doc(cfg(feature = "alloc")))]
    pub(crate) external_boxed: core::mem::ManuallyDrop<crate::external::ExtBytesBoxed>,
    #[cfg(feature = "alloc")]
    /// An inline wrapper for externally managed bytes.
    #[cfg_attr(docsrs, doc(cfg(feature = "alloc")))]
    pub(crate) external_inline: core::mem::ManuallyDrop<crate::external::ExtBytesInline>,
}

impl Clone for ByteData<'_> {
    #[allow(clippy::missing_inline_in_public_items)]
    fn clone(&self) -> Self {
        match self.kind() {
            Kind::Chunk => Self {
                // SAFETY: Chunk state has been checked, and it is `Copy`.
                chunk: unsafe { self.chunk },
            },
            Kind::Slice => Self {
                // SAFETY: Slice state has been checked, and it is `Copy`.
                slice: unsafe { self.slice },
            },
            #[cfg(feature = "alloc")]
            Kind::Shared => Self {
                // SAFETY: Shared state has been checked.
                shared: core::mem::ManuallyDrop::new(unsafe { SharedBytes::clone(&self.shared) }),
            },
            #[cfg(feature = "alloc")]
            Kind::ExternalBoxed => Self {
                // SAFETY: ExternalBoxed state has been checked.
                external_boxed: core::mem::ManuallyDrop::new(unsafe {
                    crate::external::ExtBytesBoxed::clone(&self.external_boxed)
                }),
            },
            #[cfg(feature = "alloc")]
            Kind::ExternalInline => Self {
                // SAFETY: ExternalInline state has been checked.
                external_inline: core::mem::ManuallyDrop::new(unsafe {
                    crate::external::ExtBytesInline::clone(&self.external_inline)
                }),
            },
        }
    }
}

const fn empty_chunk() -> WrappedChunk {
    WrappedChunk {
        kind: KIND_CHUNK_MASK,
        // SAFETY: a chunk filled with zeros is always valid with a len of 0.
        data: unsafe { core::mem::zeroed() },
    }
}

impl Drop for ByteData<'_> {
    #[allow(clippy::missing_inline_in_public_items)]
    fn drop(&mut self) {
        match self.kind() {
            Kind::Chunk | Kind::Slice => (),
            #[cfg(feature = "alloc")]
            // SAFETY: Shared state has been checked.
            Kind::Shared => unsafe {
                core::mem::ManuallyDrop::drop(&mut self.shared);
                self.chunk = empty_chunk();
            },
            #[cfg(feature = "alloc")]
            // SAFETY: External state has been checked.
            Kind::ExternalBoxed => unsafe {
                core::mem::ManuallyDrop::drop(&mut self.external_boxed);
                self.chunk = empty_chunk();
            },
            #[cfg(feature = "alloc")]
            // SAFETY: External state has been checked.
            Kind::ExternalInline => unsafe {
                core::mem::ManuallyDrop::drop(&mut self.external_inline);
                self.chunk = empty_chunk();
            },
        }
    }
}

impl<'a> ByteData<'a> {
    /// Returns an empty `ByteData`.
    #[inline]
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            chunk: empty_chunk(),
        }
    }

    #[inline]
    #[must_use]
    pub(crate) const fn kind(&self) -> Kind {
        // SAFETY: This is safe because the `kind` field is always the first field in the union.
        unsafe { self.chunk.kind() }
    }

    /// Creates a `ByteData` from a slice of bytes.
    #[inline]
    #[must_use]
    pub const fn from_static(dat: &'static [u8]) -> Self {
        if dat.len() <= crate::byte_chunk::ByteChunk::LEN {
            Self {
                chunk: WrappedChunk {
                    kind: KIND_CHUNK_MASK,
                    data: crate::byte_chunk::ByteChunk::from_slice(dat),
                },
            }
        } else {
            Self {
                slice: ByteSlice::new(dat, true),
            }
        }
    }

    /// Creates a `ByteData` from a slice of bytes. The slice must be 14 bytes or less. If the slice is larger, this will panic.
    ///
    /// # Panics
    ///
    /// Panics if the slice is larger than 14.
    #[inline]
    #[must_use]
    pub const fn from_chunk_slice(dat: &[u8]) -> Self {
        if dat.is_empty() {
            Self::empty()
        } else {
            Self {
                chunk: WrappedChunk {
                    kind: KIND_CHUNK_MASK,
                    data: crate::byte_chunk::ByteChunk::from_slice(dat),
                },
            }
        }
    }

    /// Creates a `ByteData` from a single byte.
    #[inline(always)]
    #[must_use]
    pub const fn from_byte(b0: u8) -> Self {
        Self {
            chunk: WrappedChunk {
                kind: KIND_CHUNK_MASK,
                data: crate::byte_chunk::ByteChunk::from_byte(b0),
            },
        }
    }

    /// Creates a `ByteData` from an array of bytes. The array must be 14 bytes or less. If the array is larger, this will panic.
    ///
    /// # Panics
    ///
    /// Panics if the array is larger than 14.
    #[inline(always)]
    #[must_use]
    pub const fn from_chunk<const L: usize>(dat: &[u8; L]) -> Self {
        if L == 0 {
            Self::empty()
        } else {
            Self {
                chunk: WrappedChunk {
                    kind: KIND_CHUNK_MASK,
                    data: crate::byte_chunk::ByteChunk::from_array(dat),
                },
            }
        }
    }

    /// Creates a `ByteData` from a prepared [`ByteChunk`].
    ///
    /// [`ByteChunk`]: crate::ByteChunk
    #[inline]
    #[must_use]
    pub const fn from_byte_chunk(data: crate::ByteChunk) -> Self {
        if data.is_empty() {
            Self::empty()
        } else {
            Self {
                chunk: WrappedChunk {
                    kind: KIND_CHUNK_MASK,
                    data,
                },
            }
        }
    }

    /// Creates a `ByteData` from a borrowed slice of bytes.
    #[inline]
    #[must_use]
    pub const fn from_borrowed(dat: &'a [u8]) -> Self {
        if dat.is_empty() {
            Self {
                chunk: empty_chunk(),
            }
        } else if dat.len() <= crate::byte_chunk::ByteChunk::LEN {
            Self {
                chunk: WrappedChunk {
                    kind: KIND_CHUNK_MASK,
                    data: crate::byte_chunk::ByteChunk::from_slice(dat),
                },
            }
        } else {
            Self {
                slice: ByteSlice::new(dat, false),
            }
        }
    }

    #[cfg(feature = "alloc")]
    /// Creates a `ByteData` from a `SharedBytes`.
    #[cfg_attr(docsrs, doc(cfg(feature = "alloc")))]
    #[inline]
    #[must_use]
    pub const fn from_shared(dat: SharedBytes) -> Self {
        Self {
            shared: core::mem::ManuallyDrop::new(dat),
        }
    }

    #[cfg(feature = "alloc")]
    /// Creates a `ByteData` from a `Vec<u8>` using zero copy.
    #[cfg_attr(docsrs, doc(cfg(feature = "alloc")))]
    #[inline]
    #[must_use]
    pub fn from_owned(dat: Vec<u8>) -> Self {
        if dat.is_empty() {
            return Self::empty();
        }
        if dat.len() <= crate::byte_chunk::ByteChunk::LEN {
            return Self {
                chunk: WrappedChunk {
                    kind: KIND_CHUNK_MASK,
                    data: crate::byte_chunk::ByteChunk::from_slice(dat.as_slice()),
                },
            };
        }
        crate::external::create(dat)
    }

    #[cfg(feature = "alloc")]
    /// Creates a `ByteData` from a slice of borrowed byte slices.
    #[inline]
    #[must_use]
    #[cfg_attr(docsrs, doc(cfg(feature = "alloc")))]
    pub fn from_concat(dat: &[&'a [u8]]) -> Self {
        fn from_concat_inner<'a>(dat: &[&'a [u8]]) -> ByteData<'a> {
            let mut len = 0_u64;
            for xv in dat {
                len = len.saturating_add(xv.len() as u64);
            }
            let mut buf = crate::SharedBytesBuilder::new();
            assert!(
                (buf.max_available() as u64) >= len && len < (usize::MAX as u64),
                "Not enough capacity in SharedBytesBuilder"
            );
            #[allow(clippy::cast_possible_truncation)]
            let len = len as usize;
            if len <= crate::ByteChunk::LEN {
                #[allow(clippy::shadow_unrelated)]
                let mut buf = [0_u8; crate::ByteChunk::LEN];
                let mut at = 0;
                for x in dat {
                    buf[at..at + x.len()].copy_from_slice(x);
                    at += x.len();
                }
                return ByteData::from_chunk_slice(&buf[..at]);
            }
            buf.reserve(len);
            for x in dat {
                buf.extend_from_slice(x);
            }
            ByteData::from_shared(buf.build())
        }
        if dat.is_empty() {
            return Self::empty();
        }
        if dat.len() == 1 {
            return Self::from_borrowed(dat[0]);
        }
        from_concat_inner(dat)
    }

    #[cfg(feature = "alloc")]
    /// Creates a `ByteData` from an externally kept byte sequence.
    #[cfg_attr(docsrs, doc(cfg(feature = "alloc")))]
    #[inline]
    pub fn from_external<E: crate::external::IntoExternalBytes>(dat: E) -> Self {
        crate::external::create(dat)
    }

    #[cfg(feature = "alloc")]
    /// Creates a `ByteData` from a `Cow<'_, [u8]>`.
    #[cfg_attr(docsrs, doc(cfg(feature = "alloc")))]
    #[must_use]
    #[inline]
    pub fn from_cow(dat: Cow<'a, [u8]>) -> Self {
        match dat {
            Cow::Borrowed(borr) => Self::from_borrowed(borr),
            Cow::Owned(ow) => Self::from_owned(ow),
        }
    }

    #[cfg(feature = "alloc")]
    /// Creates a `ByteData` from a `Cow<'static, [u8]>`.
    #[cfg_attr(docsrs, doc(cfg(feature = "alloc")))]
    #[must_use]
    #[inline]
    pub fn from_cow_static(dat: Cow<'static, [u8]>) -> Self {
        match dat {
            Cow::Borrowed(borr) => Self::from_static(borr),
            Cow::Owned(ow) => Self::from_owned(ow),
        }
    }

    /// Returns the underlying byte slice.
    #[must_use]
    #[allow(clippy::missing_inline_in_public_items)]
    pub const fn as_slice(&self) -> &[u8] {
        match self.kind() {
            // SAFETY: Chunk state has been checked.
            Kind::Chunk => unsafe { self.chunk.data.as_slice() },
            // SAFETY: Slice state has been checked.
            Kind::Slice => unsafe { self.slice.as_slice() },
            #[cfg(feature = "alloc")]
            // SAFETY: Shared state has been checked.
            Kind::Shared => unsafe {
                core::mem::transmute::<&core::mem::ManuallyDrop<SharedBytes>, &SharedBytes>(
                    &self.shared,
                )
            }
            .as_slice(),
            #[cfg(feature = "alloc")]
            // SAFETY: External state has been checked.
            Kind::ExternalBoxed => unsafe {
                core::mem::transmute::<
                    &core::mem::ManuallyDrop<crate::external::ExtBytesBoxed>,
                    &crate::external::ExtBytesBoxed,
                >(&self.external_boxed)
            }
            .as_slice(),
            #[cfg(feature = "alloc")]
            // SAFETY: External state has been checked.
            Kind::ExternalInline => unsafe {
                core::mem::transmute::<
                    &core::mem::ManuallyDrop<crate::external::ExtBytesInline>,
                    &crate::external::ExtBytesInline,
                >(&self.external_inline)
            }
            .as_slice(),
        }
    }

    /// Returns the borrowed slice of bytes if it is borrowed or static.
    #[must_use]
    #[inline]
    pub const fn as_borrowed(&self) -> Option<&'a [u8]> {
        if matches!(self.kind(), Kind::Slice) {
            // SAFETY: Slice state has been checked.
            return Some(unsafe { self.slice.as_slice() });
        }
        None
    }

    /// Returns the length of the underlying byte slice.
    #[allow(clippy::missing_inline_in_public_items)]
    #[must_use]
    pub const fn len(&self) -> usize {
        match self.kind() {
            // SAFETY: Chunk state has been checked.
            Kind::Chunk => unsafe { self.chunk.data.len() },
            // SAFETY: Slice state has been checked.
            Kind::Slice => unsafe { self.slice.len() },
            #[cfg(feature = "alloc")]
            // SAFETY: Shared state has been checked.
            Kind::Shared => unsafe {
                core::mem::transmute::<&core::mem::ManuallyDrop<SharedBytes>, &SharedBytes>(
                    &self.shared,
                )
            }
            .len(),
            #[cfg(feature = "alloc")]
            // SAFETY: External state has been checked.
            Kind::ExternalBoxed => unsafe {
                core::mem::transmute::<
                    &core::mem::ManuallyDrop<crate::external::ExtBytesBoxed>,
                    &crate::external::ExtBytesBoxed,
                >(&self.external_boxed)
            }
            .len(),
            #[cfg(feature = "alloc")]
            // SAFETY: External state has been checked.
            Kind::ExternalInline => unsafe {
                core::mem::transmute::<
                    &core::mem::ManuallyDrop<crate::external::ExtBytesInline>,
                    &crate::external::ExtBytesInline,
                >(&self.external_inline)
            }
            .len() as usize,
        }
    }

    /// Returns `true` if the underlying byte slice is empty.
    #[allow(clippy::missing_inline_in_public_items)]
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        match self.kind() {
            // SAFETY: Chunk state has been checked.
            Kind::Chunk => unsafe { self.chunk.data.is_empty() },
            // SAFETY: Slice state has been checked.
            Kind::Slice => unsafe { self.slice.is_empty() },
            #[cfg(feature = "alloc")]
            // SAFETY: Shared state has been checked.
            Kind::Shared => unsafe {
                core::mem::transmute::<&core::mem::ManuallyDrop<SharedBytes>, &SharedBytes>(
                    &self.shared,
                )
            }
            .is_empty(),
            #[cfg(feature = "alloc")]
            Kind::ExternalBoxed | Kind::ExternalInline => false,
        }
    }

    /// Check if the underlying byte slice is equal to another. This can be used in a `const` context.
    #[inline]
    #[must_use]
    pub const fn eq_const(&self, other: &ByteData<'_>) -> bool {
        crate::const_eq(self.as_slice(), other.as_slice())
    }

    /// Check if the underlying byte slice is equal to another. This can be used in a `const` context.
    #[inline]
    #[must_use]
    pub const fn eq_slice(&self, other: &[u8]) -> bool {
        crate::const_eq(self.as_slice(), other)
    }

    /// Check if the ending of a `SharedBytes` matches the given bytes.
    #[inline]
    #[must_use]
    pub const fn ends_with(&self, needle: &[u8]) -> bool {
        crate::const_ends_with(self.as_slice(), needle)
    }

    /// Check if the beginning of a `SharedBytes` matches the given bytes.
    #[inline]
    #[must_use]
    pub const fn starts_with(&self, needle: &[u8]) -> bool {
        crate::const_starts_with(self.as_slice(), needle)
    }

    /// Returns a `ByteData` with the given range of bytes.
    #[allow(clippy::missing_inline_in_public_items)]
    #[must_use]
    pub fn sliced<R: RangeBounds<usize> + SliceIndex<[u8], Output = [u8]>>(
        &self,
        range: R,
    ) -> Self {
        match self.kind() {
            // SAFETY: Chunk state has been checked.
            Kind::Chunk => Self::from_chunk_slice(unsafe { &self.chunk.data.as_slice()[range] }),
            Kind::Slice => {
                // SAFETY: Slice state has been checked.
                let aa = unsafe { &self.slice };
                let bb = &aa.as_slice()[range];
                if bb.len() <= crate::byte_chunk::ByteChunk::LEN {
                    Self::from_chunk_slice(bb)
                } else {
                    Self {
                        slice: ByteSlice::new(bb, aa.is_static()),
                    }
                }
            }
            #[cfg(feature = "alloc")]
            Kind::Shared => {
                // SAFETY: Shared state has been checked.
                let dat = unsafe { &self.shared };
                // SAFETY: safe dereference because the data is valid on the line above. Why isn't there a safe const `core::mem::ManuallyDrop::as_ref`?
                let dat = unsafe {
                    &*(dat as *const core::mem::ManuallyDrop<SharedBytes>).cast::<SharedBytes>()
                };
                let dat = dat.sliced_range(range);
                if dat.len() <= crate::byte_chunk::ByteChunk::LEN {
                    Self::from_chunk_slice(dat.as_slice())
                } else {
                    Self::from_shared(dat)
                }
            }
            #[cfg(feature = "alloc")]
            Kind::ExternalBoxed => {
                // SAFETY: External state has been checked.
                let dat = unsafe { &self.external_boxed };
                // SAFETY: safe dereference because the data is valid on the line above. Why isn't there a safe const `core::mem::ManuallyDrop::as_ref`?
                let dat = unsafe {
                    &*(dat as *const core::mem::ManuallyDrop<crate::external::ExtBytesBoxed>)
                        .cast::<crate::external::ExtBytesBoxed>()
                };
                dat.sliced_range(range)
            }
            #[cfg(feature = "alloc")]
            Kind::ExternalInline => {
                // SAFETY: External state has been checked.
                let dat = unsafe { &self.external_inline };
                // SAFETY: safe dereference because the data is valid on the line above. Why isn't there a safe const `core::mem::ManuallyDrop::as_ref`?
                let dat = unsafe {
                    &*(dat as *const core::mem::ManuallyDrop<crate::external::ExtBytesInline>)
                        .cast::<crate::external::ExtBytesInline>()
                };
                dat.sliced_range(range)
            }
        }
    }

    /// Transform the range of bytes this `ByteData` represents.
    #[allow(clippy::missing_inline_in_public_items)]
    #[must_use]
    pub fn into_sliced<R: RangeBounds<usize> + SliceIndex<[u8], Output = [u8]>>(
        mut self,
        range: R,
    ) -> Self {
        match self.kind() {
            Kind::Chunk => {
                // SAFETY: Chunk state has been checked.
                unsafe { self.chunk.data.make_sliced(range) };
                self
            }
            Kind::Slice => {
                // SAFETY: Slice state has been checked.
                let aa = unsafe { &mut self.slice };
                *aa = ByteSlice::new(&aa.as_slice()[range], aa.is_static());
                self
            }
            #[cfg(feature = "alloc")]
            Kind::Shared => {
                // SAFETY: Shared state has been checked.
                let dat = unsafe { &mut self.shared };
                // SAFETY: safe dereference because the data is valid on the line above. Why isn't there a safe const `core::mem::ManuallyDrop::as_mut`?
                let dat = unsafe {
                    &mut *(dat as *mut core::mem::ManuallyDrop<SharedBytes>).cast::<SharedBytes>()
                };
                dat.make_sliced_range(range);
                if dat.len() <= crate::byte_chunk::ByteChunk::LEN {
                    let ret = Self::from_chunk_slice(dat.as_slice());
                    // SAFETY: safe drop because the data is valid on the line above.
                    unsafe { core::ptr::drop_in_place(dat) };
                    core::mem::forget(self);
                    ret
                } else {
                    self
                }
            }
            #[cfg(feature = "alloc")]
            Kind::ExternalBoxed => {
                // SAFETY: External state has been checked.
                let dat = unsafe { &mut self.external_boxed };
                // SAFETY: safe dereference because the data is valid on the line above. Why isn't there a safe const `core::mem::ManuallyDrop::as_mut`?
                let dat = unsafe {
                    &mut *(dat as *mut core::mem::ManuallyDrop<crate::external::ExtBytesBoxed>)
                        .cast::<crate::external::ExtBytesBoxed>()
                };
                dat.make_sliced_range(range);
                if dat.len() <= crate::byte_chunk::ByteChunk::LEN {
                    let ret = Self::from_chunk_slice(dat.as_slice());
                    // SAFETY: safe drop because the data is valid on the line above.
                    unsafe { core::ptr::drop_in_place(dat) };
                    core::mem::forget(self);
                    ret
                } else {
                    self
                }
            }
            #[cfg(feature = "alloc")]
            Kind::ExternalInline => {
                // SAFETY: External state has been checked.
                let dat = unsafe { &mut self.external_inline };
                // SAFETY: safe dereference because the data is valid on the line above. Why isn't there a safe const `core::mem::ManuallyDrop::as_mut`?
                let dat = unsafe {
                    &mut *(dat as *mut core::mem::ManuallyDrop<crate::external::ExtBytesInline>)
                        .cast::<crate::external::ExtBytesInline>()
                };
                dat.make_sliced_range(range);
                if dat.len() as usize <= crate::byte_chunk::ByteChunk::LEN {
                    let ret = Self::from_chunk_slice(dat.as_slice());
                    // SAFETY: safe drop because the data is valid on the line above.
                    unsafe { core::ptr::drop_in_place(dat) };
                    core::mem::forget(self);
                    ret
                } else {
                    self
                }
            }
        }
    }

    /// Transform the range of bytes this `ByteData` represents.
    #[allow(clippy::missing_inline_in_public_items)]
    pub fn make_sliced<R: RangeBounds<usize> + SliceIndex<[u8], Output = [u8]>>(
        &'_ mut self,
        range: R,
    ) {
        match self.kind() {
            Kind::Chunk => {
                // SAFETY: Chunk state has been checked.
                unsafe { self.chunk.data.make_sliced(range) };
            }
            Kind::Slice => {
                // SAFETY: Slice state has been checked.
                let aa = unsafe { &mut self.slice };
                *aa = ByteSlice::new(&aa.as_slice()[range], aa.is_static());
            }
            #[cfg(feature = "alloc")]
            Kind::Shared => {
                // SAFETY: Shared state has been checked.
                let dat = unsafe { &mut self.shared };
                // SAFETY: safe dereference because the data is valid on the line above. Why isn't there a safe const `core::mem::ManuallyDrop::as_mut`?
                let dat = unsafe {
                    &mut *(dat as *mut core::mem::ManuallyDrop<SharedBytes>).cast::<SharedBytes>()
                };
                dat.make_sliced_range(range);
                if dat.len() > crate::byte_chunk::ByteChunk::LEN {
                    return;
                }
                let ret = crate::ByteChunk::from_slice(dat.as_slice());
                // SAFETY: safe drop because the data is valid on the lines above.
                unsafe {
                    core::ptr::drop_in_place(dat);
                };
                self.chunk = DataKind {
                    kind: KIND_CHUNK_MASK,
                    data: ret,
                };
            }
            #[cfg(feature = "alloc")]
            Kind::ExternalBoxed => {
                // SAFETY: External state has been checked.
                let dat = unsafe { &mut self.external_boxed };
                // SAFETY: safe dereference because the data is valid on the line above. Why isn't there a safe const `core::mem::ManuallyDrop::as_mut`?
                let dat = unsafe {
                    &mut *(dat as *mut core::mem::ManuallyDrop<crate::external::ExtBytesBoxed>)
                        .cast::<crate::external::ExtBytesBoxed>()
                };
                dat.make_sliced_range(range);
                if dat.len() > crate::byte_chunk::ByteChunk::LEN {
                    return;
                }
                let ret = crate::ByteChunk::from_slice(dat.as_slice());
                // SAFETY: safe drop because the data is valid on the lines above.
                unsafe {
                    core::ptr::drop_in_place(dat);
                };
                self.chunk = DataKind {
                    kind: KIND_CHUNK_MASK,
                    data: ret,
                };
            }
            #[cfg(feature = "alloc")]
            Kind::ExternalInline => {
                // SAFETY: External state has been checked.
                let dat = unsafe { &mut self.external_inline };
                // SAFETY: safe dereference because the data is valid on the line above. Why isn't there a safe const `core::mem::ManuallyDrop::as_mut`?
                let dat = unsafe {
                    &mut *(dat as *mut core::mem::ManuallyDrop<crate::external::ExtBytesInline>)
                        .cast::<crate::external::ExtBytesInline>()
                };
                dat.make_sliced_range(range);
                if dat.len() as usize > crate::byte_chunk::ByteChunk::LEN {
                    return;
                }
                let ret = crate::ByteChunk::from_slice(dat.as_slice());
                // SAFETY: safe drop because the data is valid on the lines above.
                unsafe {
                    core::ptr::drop_in_place(dat);
                };
                self.chunk = DataKind {
                    kind: KIND_CHUNK_MASK,
                    data: ret,
                };
            }
        }
    }

    #[cfg(feature = "alloc")]
    /// Transform any borrowed data into shared data. This is useful when you wish to change the lifetime of the data.
    #[cfg_attr(docsrs, doc(cfg(feature = "alloc")))]
    #[inline]
    #[must_use]
    pub fn into_shared<'s>(self) -> ByteData<'s> {
        let mut this = self;
        this.make_shared(false);
        // SAFETY: the Shared state is owned, so it can be transformed to any lifetime.
        unsafe { core::mem::transmute::<ByteData<'a>, ByteData<'s>>(this) }
    }

    #[cfg(feature = "alloc")]
    /// Transform any borrowed data into shared data. This is useful when you wish to change the lifetime of the data.
    #[cfg_attr(docsrs, doc(cfg(feature = "alloc")))]
    #[inline]
    #[must_use]
    #[allow(dead_code)]
    pub(crate) fn into_shared_trunc<'s>(self) -> ByteData<'s> {
        let mut this = self;
        this.make_shared(true);
        // SAFETY: the Shared state is owned, so it can be transformed to any lifetime.
        unsafe { core::mem::transmute::<ByteData<'a>, ByteData<'s>>(this) }
    }

    #[cfg(feature = "alloc")]
    /// Transform any borrowed data into shared data. This is useful when you wish to change the lifetime of the data.
    #[cfg_attr(docsrs, doc(cfg(feature = "alloc")))]
    #[inline]
    pub(crate) fn make_shared(&mut self, trunc: bool) {
        fn mdrop<'c, T: crate::ByteSubSlice, F: for<'d> FnOnce(&'d mut ByteData<'c>) -> &'d mut core::mem::ManuallyDrop<T>>(slf: &mut ByteData<'c>, trunc: bool, acc: F) {
            let md = acc(slf);
            let len = md.byte_len();
            if len <= crate::byte_chunk::ByteChunk::LEN as u64 {
                let ret = crate::byte_chunk::ByteChunk::from_slice(md.as_ref());
                // SAFETY: the Shared state is owned, so it can be safely dropped.
                unsafe { core::mem::ManuallyDrop::drop(md) };
                slf.chunk = DataKind {
                    kind: KIND_CHUNK_MASK,
                    data: ret,
                };
                return;
            }
            if !trunc {
                return;
            }
            if len < 0xFFFF && len < (md.alloc_len() >> 3_u8) {
                let realloc = crate::SharedBytes::from_slice(md.as_ref());
                // SAFETY: the Shared state is owned, so it can be safely dropped.
                unsafe { core::mem::ManuallyDrop::drop(md) };
                slf.shared = core::mem::ManuallyDrop::new(realloc);
            }
        }
        match self.kind() {
            Kind::Chunk => (),
            Kind::Slice => {
                // SAFETY: Slice state has been checked.
                let aa = unsafe { &self.slice };
                if aa.len() <= crate::byte_chunk::ByteChunk::LEN {
                    let ret = crate::byte_chunk::ByteChunk::from_slice(aa.as_slice());
                    self.chunk = DataKind {
                        kind: KIND_CHUNK_MASK,
                        data: ret,
                    };
                    return;
                }
                if aa.is_static() {
                    return;
                }
                let ret = SharedBytes::from_slice(aa.as_slice());
                self.shared = core::mem::ManuallyDrop::new(ret);
            }
            Kind::Shared => {
                mdrop(self, trunc, |slf| {
                    // SAFETY: the caller ensures that `slf.shared` is valid and owned.
                    unsafe { &mut slf.shared }
                });
            }
            Kind::ExternalBoxed => {
                mdrop(self, trunc, |slf| {
                    // SAFETY: the caller ensures that `slf.external_boxed` is valid and owned.
                    unsafe { &mut slf.external_boxed }
                });
            }
            Kind::ExternalInline => {
                mdrop(self, trunc, |slf| {
                    // SAFETY: the caller ensures that `slf.external_inline` is valid and owned.
                    unsafe { &mut slf.external_inline }
                });
            }
        }
    }

    #[cfg(feature = "alloc")]
    /// Transform any borrowed data into shared data of a specific range. This is useful when you wish to change the lifetime of the data.
    ///
    /// This is essentially the same as `into_shared().into_sliced(range)`, but it is more efficient.
    #[cfg_attr(docsrs, doc(cfg(feature = "alloc")))]
    #[allow(clippy::missing_inline_in_public_items)]
    #[must_use]
    pub fn into_shared_range<'s, R: RangeBounds<usize> + SliceIndex<[u8], Output = [u8]>>(
        mut self,
        range: R,
    ) -> ByteData<'s> {
        match self.kind() {
            Kind::Chunk => {
                // SAFETY: Chunk state has been checked.
                unsafe {
                    self.chunk.data.make_sliced(range);
                };
                // SAFETY: the Chunk state is owned, so it can be transformed to any lifetime.
                unsafe { core::mem::transmute::<ByteData<'a>, ByteData<'s>>(self) }
            }
            Kind::Shared => {
                // SAFETY: Shared state has been checked.
                let shared = unsafe { &mut (*self.shared) };
                shared.make_sliced_range(range);
                if shared.len() <= crate::byte_chunk::ByteChunk::LEN {
                    let res = ByteData::from_chunk_slice(shared.as_slice());
                    // SAFETY: the Shared state is owned, so it can be safely dropped.
                    let shared_d = unsafe { &mut self.shared };
                    // SAFETY: the Shared state is owned, so it can be safely dropped.
                    unsafe { core::mem::ManuallyDrop::drop(shared_d) };
                    core::mem::forget(self);
                    return res;
                }
                // SAFETY: the Shared state is owned, so it can be transformed to any lifetime.
                unsafe { core::mem::transmute::<ByteData<'a>, ByteData<'s>>(self) }
            }
            Kind::ExternalBoxed => {
                // SAFETY: External state has been checked.
                let external = unsafe { &mut *self.external_boxed };
                external.make_sliced_range(range);
                if external.len() <= crate::byte_chunk::ByteChunk::LEN {
                    let res = ByteData::from_chunk_slice(external.as_slice());
                    // SAFETY: the External state is owned, so it can be safely dropped.
                    let external_d = unsafe { &mut self.external_boxed };
                    // SAFETY: the External state is owned, so it can be safely dropped.
                    unsafe { core::mem::ManuallyDrop::drop(external_d) };
                    core::mem::forget(self);
                    return res;
                }
                // SAFETY: the External state is owned, so it can be transformed to any lifetime.
                unsafe { core::mem::transmute::<ByteData<'a>, ByteData<'s>>(self) }
            }
            Kind::ExternalInline => {
                // SAFETY: External state has been checked.
                let external = unsafe { &mut *self.external_inline };
                external.make_sliced_range(range);
                if external.len() as usize <= crate::byte_chunk::ByteChunk::LEN {
                    let res = ByteData::from_chunk_slice(external.as_slice());
                    // SAFETY: the External state is owned, so it can be safely dropped.
                    let external_d = unsafe { &mut self.external_inline };
                    // SAFETY: the External state is owned, so it can be safely dropped.
                    unsafe { core::mem::ManuallyDrop::drop(external_d) };
                    core::mem::forget(self);
                    return res;
                }
                // SAFETY: the External state is owned, so it can be transformed to any lifetime.
                unsafe { core::mem::transmute::<ByteData<'a>, ByteData<'s>>(self) }
            }
            Kind::Slice => {
                // SAFETY: Slice state has been checked.
                let aa = unsafe { &self.slice };
                let data = &aa.as_slice()[range];
                if data.len() <= crate::byte_chunk::ByteChunk::LEN {
                    let data = crate::byte_chunk::ByteChunk::from_slice(data);
                    core::mem::forget(self);
                    return ByteData {
                        chunk: DataKind {
                            kind: KIND_CHUNK_MASK,
                            data,
                        },
                    };
                }
                if aa.is_static() {
                    core::mem::forget(self);
                    return ByteData {
                        slice: ByteSlice::new(data, true),
                    };
                }
                let ret = SharedBytes::from_slice(data);
                self.shared = core::mem::ManuallyDrop::new(ret);
                // SAFETY: the Shared state is owned, so it can be transformed to any lifetime.
                unsafe { core::mem::transmute::<ByteData<'a>, ByteData<'s>>(self) }
            }
        }
    }

    /// Split the `ByteData` at the given position.
    #[inline]
    #[allow(clippy::return_self_not_must_use)]
    pub fn take_bytes(&mut self, position: usize) -> Self {
        if position == 0 {
            return ByteData::empty();
        }
        if position == self.len() {
            return core::mem::replace(self, const { ByteData::empty() });
        }
        let aa = self.sliced(0..position);
        self.make_sliced(position..);
        aa
    }

    /// Consume the `ByteData` until the byte condition is triggered.
    #[inline]
    #[allow(clippy::return_self_not_must_use)]
    pub fn take_while<F: FnMut(u8) -> bool>(&mut self, mut fun: F) -> Self {
        let mut i = 0;
        let aa = self.as_slice();
        while i < aa.len() && fun(aa[i]) {
            i += 1;
        }
        self.take_bytes(i)
    }

    /// Split the `ByteData` at the given position.
    #[inline]
    #[must_use]
    pub fn split_at(mut self, position: usize) -> (Self, Self) {
        let aa = self.take_bytes(position);
        (aa, self)
    }

    /// Split the `ByteData` at the first occurrence of the given byte sequence.
    /// The second item will start with the needle.
    ///
    /// # Errors
    ///
    /// If the byte sequence is not found, the original `ByteData` is returned.
    #[inline]
    pub fn split_once_on(self, needle: &[u8]) -> Result<(Self, Self), Self> {
        let Some(aa) = crate::find_bytes(self.as_slice(), needle) else {
            return Err(self);
        };
        Ok(self.split_at(aa))
    }

    /// Split the `ByteData` on every occurrence of the given byte sequence.
    ///
    /// An empty `ByteData` yields no items.
    /// An empty needle yields the whole `ByteData` as a single item.
    #[must_use]
    #[inline]
    pub const fn split_on<'b>(self, needle: ByteData<'b>, mode: crate::NeedleSplitMode) -> SplitOnBytes<'a, 'b> {
        self.splitn_on(needle, mode, 0)
    }

    /// Split the `ByteData` on every occurrence of the given byte sequence.
    ///
    /// An empty `ByteData` yields no items.
    /// An empty needle yields the whole `ByteData` as a single item.
    /// 
    /// A `limit` of `0` means no limit.
    #[must_use]
    #[inline]
    pub const fn splitn_on<'b>(self, needle: ByteData<'b>, mode: crate::NeedleSplitMode, limit: usize) -> SplitOnBytes<'a, 'b> {
        let done = self.is_empty();
        SplitOnBytes {
            rest: self,
            needle,
            max: limit,
            mode,
            done,
            first: true
        }
    }
}

impl ByteData<'static> {
    /// Forces any borrowed slice to be marked as static.
    #[inline]
    #[must_use]
    pub fn statically_borrowed(mut self) -> Self {
        if matches!(self.kind(), Kind::Slice) {
            // SAFETY: Slice state has been checked.
            unsafe { self.slice.make_static() };
        }
        self
    }
}

/// Iterator returned by `ByteData::split_on`.
#[derive(Debug, Clone)]
pub struct SplitOnBytes<'a, 'b> {
    rest: ByteData<'a>,
    needle: ByteData<'b>,
    max: usize,
    mode: crate::NeedleSplitMode,
    done: bool,
    first: bool,
}
impl<'a> Iterator for SplitOnBytes<'a, '_> {
    type Item = ByteData<'a>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        fn inner<'a>(slf: &mut SplitOnBytes<'a, '_>) -> ByteData<'a> {
            let needle = slf.needle.as_slice();
            let found = {
                let mut slic = slf.rest.as_slice();
                if !slf.first && matches!(slf.mode, crate::NeedleSplitMode::KeepStart) {
                    // SAFETY: As this is not the first iteration, we can safely skip past the length of the needle.
                    slic = unsafe { slic.get_unchecked(needle.len()..) };
                    crate::find_bytes(slic, needle).map(|pos| pos + needle.len())
                } else {
                    crate::find_bytes(slic, needle)
                }
            };
            let Some(mut pos) = found else {
                slf.done = true;
                return core::mem::replace(&mut slf.rest, const { ByteData::empty() });
            };
            if slf.max != 0 {
                slf.max -= 1;
            }
            if slf.first {
                slf.first = false;
            }
            if matches!(slf.mode, crate::NeedleSplitMode::KeepEnd) {
                pos += needle.len();
                if pos == slf.rest.len() {
                    slf.done = true;
                }
            }
            let item = slf.rest.take_bytes(pos);
            if matches!(slf.mode, crate::NeedleSplitMode::Remove) {
                slf.rest.make_sliced(needle.len()..);
            }
            item
        }

        if self.done {
            return None;
        }
        if self.needle.is_empty() || self.rest.is_empty() || self.max == 1 {
            self.done = true;
            return Some(core::mem::replace(&mut self.rest, const { ByteData::empty() }));
        }
        Some(inner(self))
    }

    #[allow(clippy::integer_division)]
    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        if self.done {
            (0, Some(0))
        } else if self.needle.is_empty() || self.rest.len() < self.needle.len() {
            (1, Some(1))
        } else {
            (1, Some(self.rest.len() / self.needle.len() + 1))
        }
    }
}
impl core::iter::FusedIterator for SplitOnBytes<'_, '_> {}

impl AsRef<[u8]> for ByteData<'_> {
    #[inline]
    fn as_ref(&self) -> &[u8] {
        self.as_slice()
    }
}

impl Deref for ByteData<'_> {
    type Target = [u8];
    #[inline]
    fn deref(&self) -> &Self::Target {
        self.as_slice()
    }
}

impl From<crate::ByteChunk> for ByteData<'_> {
    #[inline]
    fn from(dat: crate::ByteChunk) -> Self {
        Self::from_byte_chunk(dat)
    }
}

impl<'a> From<&'a [u8]> for ByteData<'a> {
    #[inline]
    fn from(dat: &'a [u8]) -> Self {
        Self::from_borrowed(dat)
    }
}

impl<'a> From<&'a str> for ByteData<'a> {
    #[inline]
    fn from(dat: &'a str) -> Self {
        Self::from_borrowed(dat.as_bytes())
    }
}

#[cfg(feature = "alloc")]
#[cfg_attr(docsrs, doc(cfg(feature = "alloc")))]
impl From<SharedBytes> for ByteData<'_> {
    #[inline]
    fn from(dat: SharedBytes) -> Self {
        if dat.len() <= crate::byte_chunk::ByteChunk::LEN {
            Self::from_chunk_slice(&dat)
        } else {
            Self::from_shared(dat)
        }
    }
}

#[cfg(feature = "alloc")]
#[cfg_attr(docsrs, doc(cfg(feature = "alloc")))]
impl From<Vec<u8>> for ByteData<'_> {
    #[inline]
    fn from(dat: Vec<u8>) -> Self {
        let len = dat.len();
        if len <= crate::byte_chunk::ByteChunk::LEN {
            Self::from_chunk_slice(&dat)
        } else if len < 32 || (dat.capacity() >> 2) > len {
            Self::from_shared(dat.into())
        } else {
            Self::from_external(dat)
        }
    }
}

#[cfg(feature = "alloc")]
#[cfg_attr(docsrs, doc(cfg(feature = "alloc")))]
impl<'a> From<alloc::borrow::Cow<'a, [u8]>> for ByteData<'a> {
    #[inline]
    fn from(data: alloc::borrow::Cow<'a, [u8]>) -> Self {
        ByteData::from_cow(data)
    }
}

#[cfg(feature = "alloc")]
#[cfg_attr(docsrs, doc(cfg(feature = "alloc")))]
impl<'a> From<alloc::borrow::Cow<'a, str>> for ByteData<'a> {
    #[inline]
    fn from(data: alloc::borrow::Cow<'a, str>) -> Self {
        match data {
            alloc::borrow::Cow::Borrowed(borr) => Self::from_borrowed(borr.as_bytes()),
            alloc::borrow::Cow::Owned(ow) => Self::from(ow),
        }
    }
}

#[cfg(feature = "alloc")]
#[cfg_attr(docsrs, doc(cfg(feature = "alloc")))]
impl<'a> From<ByteData<'a>> for Vec<u8> {
    #[allow(clippy::missing_inline_in_public_items)]
    fn from(dat: ByteData<'a>) -> Self {
        fn with_inner(inner: crate::external::TakeExtBytesInner<'_, Vec<u8>>) -> Vec<u8> {
            let (off, len) = inner.with_slice_ref(|vec, slic| {
                // SAFETY: the slice should be a valid subslice.
                let offset = unsafe { slic.as_ptr().byte_offset_from(vec.as_slice().as_ptr()) };
                #[allow(clippy::cast_sign_loss)]
                let offset = offset as usize;
                let len = slic.len();
                debug_assert!(
                    offset <= vec.len(),
                    "ByteData::into_vec: offset out of bounds"
                );
                debug_assert!(
                    offset + len <= vec.len(),
                    "ByteData::into_vec: len out of bounds"
                );
                (offset, len)
            });
            let inner = inner.into_inner();
            inner.truncate(len + off);
            let mut inner = core::mem::take(inner);
            if off != 0 {
                core::mem::drop(inner.drain(0..off));
            }
            inner
        }
        match dat.kind() {
            Kind::ExternalBoxed => {
                // SAFETY: External state has been checked.
                let dat = unsafe { core::mem::transmute::<ByteData<'a>, crate::external::ExtBytesBoxed>(dat) };
                let res = dat.take_inner::<Self, Self, _>(with_inner);
                match res {
                    Ok(ok) => ok,
                    Err(err) => err.as_slice().to_vec(),
                }
            }
            Kind::ExternalInline => {
                // SAFETY: External state has been checked.
                let dat = unsafe { core::mem::transmute::<ByteData<'a>, crate::external::ExtBytesInline>(dat) };
                let res = dat.take_inner::<Self, Self, _>(with_inner);
                match res {
                    Ok(ok) => ok,
                    Err(err) => err.as_slice().to_vec(),
                }
            }
            _ => dat.as_slice().to_vec(),
        }
    }
}

#[cfg(feature = "alloc")]
#[cfg_attr(docsrs, doc(cfg(feature = "alloc")))]
impl<'a> From<ByteData<'a>> for alloc::borrow::Cow<'a, [u8]> {
    #[inline]
    fn from(dat: ByteData<'a>) -> Self {
        if matches!(dat.kind(), Kind::Slice) {
            // SAFETY: Slice state has been checked.
            return alloc::borrow::Cow::Borrowed(unsafe { dat.slice }.as_slice());
        }
        alloc::borrow::Cow::Owned(dat.into())
    }
}

#[cfg(feature = "alloc")]
#[cfg_attr(docsrs, doc(cfg(feature = "alloc")))]
impl From<alloc::string::String> for ByteData<'_> {
    #[inline]
    fn from(dat: alloc::string::String) -> Self {
        Self::from(dat.into_bytes())
    }
}

impl Index<usize> for ByteData<'_> {
    type Output = u8;

    #[inline]
    fn index(&self, index: usize) -> &Self::Output {
        let sl = self.as_slice();
        assert!(index < sl.len(), "ByteData::index: index out of bounds");
        // SAFETY: the index has been checked.
        let ptr = unsafe { sl.as_ptr().add(index) };
        // SAFETY: the index has been checked.
        unsafe { &*ptr }
    }
}

impl<'b> PartialEq<ByteData<'b>> for ByteData<'_> {
    #[inline]
    fn eq(&self, other: &ByteData<'b>) -> bool {
        self.as_slice().eq(other.as_slice())
    }
}

impl PartialEq<[u8]> for ByteData<'_> {
    #[inline]
    fn eq(&self, other: &[u8]) -> bool {
        self.as_slice().eq(other)
    }
}

impl<'b> PartialEq<&'b [u8]> for ByteData<'_> {
    #[inline]
    fn eq(&self, other: &&'b [u8]) -> bool {
        self.as_slice().eq(*other)
    }
}

impl PartialEq<ByteData<'_>> for [u8] {
    #[inline]
    fn eq(&self, other: &ByteData<'_>) -> bool {
        self.eq(other.as_slice())
    }
}

impl<'a> PartialEq<ByteData<'a>> for &'_ [u8] {
    #[inline]
    fn eq(&self, other: &ByteData<'a>) -> bool {
        (*self).eq(other.as_slice())
    }
}

#[cfg(feature = "alloc")]
#[cfg_attr(docsrs, doc(cfg(feature = "alloc")))]
impl PartialEq<Vec<u8>> for ByteData<'_> {
    #[inline]
    fn eq(&self, other: &Vec<u8>) -> bool {
        self.as_slice().eq(other)
    }
}

#[cfg(feature = "alloc")]
#[cfg_attr(docsrs, doc(cfg(feature = "alloc")))]
impl PartialEq<ByteData<'_>> for Vec<u8> {
    #[inline]
    fn eq(&self, other: &ByteData<'_>) -> bool {
        self.eq(other.as_slice())
    }
}

impl Eq for ByteData<'_> {}

impl core::hash::Hash for ByteData<'_> {
    #[inline]
    fn hash<H: core::hash::Hasher>(&self, state: &mut H) {
        self.as_slice().hash(state);
    }
}

impl<'b> PartialOrd<ByteData<'b>> for ByteData<'_> {
    #[inline]
    fn partial_cmp(&self, other: &ByteData<'b>) -> Option<core::cmp::Ordering> {
        self.as_slice().partial_cmp(other.as_slice())
    }
}

impl PartialOrd<[u8]> for ByteData<'_> {
    #[inline]
    fn partial_cmp(&self, other: &[u8]) -> Option<core::cmp::Ordering> {
        self.as_slice().partial_cmp(other)
    }
}

impl PartialOrd<ByteData<'_>> for [u8] {
    #[inline]
    fn partial_cmp(&self, other: &ByteData<'_>) -> Option<core::cmp::Ordering> {
        self.partial_cmp(other.as_slice())
    }
}

#[cfg(feature = "alloc")]
#[cfg_attr(docsrs, doc(cfg(feature = "alloc")))]
impl PartialOrd<Vec<u8>> for ByteData<'_> {
    #[inline]
    fn partial_cmp(&self, other: &Vec<u8>) -> Option<core::cmp::Ordering> {
        self.as_slice().partial_cmp(AsRef::<[u8]>::as_ref(other))
    }
}

#[cfg(feature = "alloc")]
#[cfg_attr(docsrs, doc(cfg(feature = "alloc")))]
impl PartialOrd<ByteData<'_>> for Vec<u8> {
    #[inline]
    fn partial_cmp(&self, other: &ByteData<'_>) -> Option<core::cmp::Ordering> {
        AsRef::<[u8]>::as_ref(self).partial_cmp(other.as_slice())
    }
}

impl Ord for ByteData<'_> {
    #[inline]
    fn cmp(&self, other: &Self) -> core::cmp::Ordering {
        self.as_slice().cmp(other.as_slice())
    }
}

impl core::fmt::Debug for ByteData<'_> {
    #[inline]
    #[allow(clippy::min_ident_chars)]
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        core::fmt::Debug::fmt(&crate::ByteStringRender::from_slice(self.as_slice()), f)
    }
}

impl core::fmt::LowerHex for ByteData<'_> {
    #[inline]
    #[allow(clippy::min_ident_chars)]
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        crate::byte_string_render::lower_hex_slice(self.as_slice(), f)
    }
}

impl core::fmt::UpperHex for ByteData<'_> {
    #[inline]
    #[allow(clippy::min_ident_chars)]
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        crate::byte_string_render::upper_hex_slice(self.as_slice(), f)
    }
}

impl Iterator for ByteData<'_> {
    type Item = u8;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        unsafe fn next_chunk(this: &mut ByteData<'_>) -> Option<u8> {
            // SAFETY: The caller ensures that `this.chunk` is valid and mutable.
            let chunk = unsafe { &mut this.chunk };
            let ret = *chunk.data.first()?;
            chunk.data = crate::ByteChunk::from_slice(&chunk.data[1..]);
            Some(ret)
        }
        unsafe fn next_slice(this: &mut ByteData<'_>) -> Option<u8> {
            // SAFETY: The caller ensures that `this.slice` is valid and mutable.
            let slice = unsafe {
                &mut this.slice
            };
            let (ret, re) = slice.as_slice().split_first()?;
            let ret = *ret;
            *slice = ByteSlice::new(re, slice.is_static());
            Some(ret)
        }
        #[cfg(feature = "alloc")]
        unsafe fn next_shared(this: &mut ByteData<'_>) -> Option<u8> {
            // SAFETY: The caller ensures that `this.shared` is valid and mutable.
            let shared = unsafe { &mut this.shared };
            let len = shared.len();
            let (ret, _) = shared.as_slice().split_first()?;
            let ret = *ret;
            shared.make_sliced(1, len - 1);
            Some(ret)
        }
        #[cfg(feature = "alloc")]
        unsafe fn next_external_boxed(this: &mut ByteData<'_>) -> Option<u8> {
            // SAFETY: The caller ensures that `this.external_boxed` is valid and mutable.
            let ext = unsafe { &mut this.external_boxed };
            let len = ext.len();
            if len == 0 {
                return None;
            }
            let (ret, _) = ext.as_slice().split_first()?;
            let ret = *ret;
            ext.make_sliced_range(1..len);
            Some(ret)
        }
        #[cfg(feature = "alloc")]
        unsafe fn next_external_inline(this: &mut ByteData<'_>) -> Option<u8> {
            // SAFETY: The caller ensures that `this.external_inline` is valid and mutable.
            let ext = unsafe { &mut this.external_inline };
            let len = ext.len();
            if len == 0 {
                return None;
            }
            let (ret, _) = ext.as_slice().split_first()?;
            let ret = *ret;
            ext.make_sliced_range(1..len as usize);
            Some(ret)
        }

        #[allow(clippy::undocumented_unsafe_blocks)]
        match self.kind() {
            Kind::Chunk => unsafe { next_chunk(self) },
            Kind::Slice => unsafe { next_slice(self) },
            #[cfg(feature = "alloc")]
            Kind::Shared => unsafe { next_shared(self) },
            #[cfg(feature = "alloc")]
            Kind::ExternalBoxed => unsafe { next_external_boxed(self) },
            #[cfg(feature = "alloc")]
            Kind::ExternalInline => unsafe { next_external_inline(self) },
        }
    }
}

impl core::borrow::Borrow<[u8]> for ByteData<'_> {
    #[inline]
    fn borrow(&self) -> &[u8] {
        self.as_slice()
    }
}

impl Default for ByteData<'_> {
    #[inline]
    fn default() -> Self {
        ByteData::empty()
    }
}

#[cfg(feature = "alloc")]
#[cfg_attr(docsrs, doc(cfg(feature = "alloc")))]
impl FromIterator<u8> for ByteData<'_> {
    #[inline]
    fn from_iter<T: IntoIterator<Item = u8>>(iter: T) -> Self {
        let mut it = iter.into_iter();
        let Some(by) = it.next() else {
            return Self::empty();
        };
        let mut buf = crate::ByteChunk::from_byte(by);
        while buf.len() < crate::ByteChunk::LEN && let Some(byte) = it.next() {
            _ = buf.push(byte);
        }
        if buf.len() < crate::ByteChunk::LEN {
            return Self::from_byte_chunk(buf);
        }
        let siz = match it.size_hint() {
            (0, Some(0)) => return Self::from_byte_chunk(buf),
            (siz, _) => siz,
        };
        let mut builder = crate::shared_bytes_builder::SharedBytesBuilder::with_capacity(siz.saturating_add(buf.len()).max(64));
        builder.extend_from_slice(buf.as_slice());
        builder.extend(it);
        Self::from(builder.build())
    }
}
