use super::{KIND_EXT_BYTES_INLINE, ExtBytesWrapper, common::drop_ref};

#[cfg(target_endian = "little")]
const fn check_tag(off: u32) -> bool {
    (off & 0xF) == KIND_EXT_BYTES_INLINE as u32
}

#[cfg(not(target_endian = "little"))]
fn check_tag(off: u32) -> bool {
    (off >> 28) == KIND_EXT_BYTES_INLINE as u32
}

/// Similarly to `SharedBytes`, an optimized representation of external byte data less than 4G in total size.
/// Will be stored on stack instead of boxed.
#[repr(C)]
pub(crate) struct ExtBytesInline {
    off: u32,
    len: u32,
    dat: *const ExtBytesWrapper,
}

// SAFETY: `ExtBytesInline` contains only raw pointers to heap and primitive types, which are safe to send and share between threads.
unsafe impl Send for ExtBytesInline {}
// SAFETY: `ExtBytesInline` contains only raw pointers to heap and primitive types, which are safe to send and share between threads.
unsafe impl Sync for ExtBytesInline {}

impl ExtBytesInline {
    pub(crate) const MAX_INLINE_LEN: u32 = u32::MAX >> 4;

    #[inline]
    pub(super) const unsafe fn new(dat: core::ptr::NonNull<ExtBytesWrapper>, len: u32) -> Self {
        #[cfg(target_endian = "little")]
        let off = KIND_EXT_BYTES_INLINE as u32;
        #[cfg(not(target_endian = "little"))]
        let off = (KIND_EXT_BYTES_INLINE as u32) << 28;
        Self {
            // SAFETY: `dat` is a valid pointer to `ExtBytesWrapper` based on the param, and `encode_addr` produces a valid `TaggedAddr` pointer.
            dat: dat.as_ptr(),
            len,
            off,
        }
    }
    #[cfg(target_endian = "little")]
    #[inline]
    const fn offset(&self) -> u32 {
        self.off >> 4
    }
    #[cfg(not(target_endian = "little"))]
    #[inline]
    const fn offset(&self) -> u32 {
        self.off & Self::MAX_INLINE_LEN
    }
    #[cfg(target_endian = "little")]
    #[inline]
    const fn offset_add(&mut self, add: u32) {
        self.off += add << 4_u8;
    }
    #[cfg(not(target_endian = "little"))]
    #[inline]
    const fn offset_add(&mut self, add: u32) {
        self.off += add;
    }
    #[inline]
    pub(crate) const fn len(&self) -> u32 {
        self.len
    }
    #[inline]
    pub(crate) const fn dat(&self) -> *const ExtBytesWrapper {
        self.dat
    }

    #[inline]
    pub(crate) const fn as_slice(&self) -> &[u8] {
        // SAFETY: `self.dat()` returns a valid pointer to `ExtBytesWrapper` or null.
        let Some(wrapper) = (unsafe { self.dat().as_ref() }) else {
            return &[];
        };
        let ptr = wrapper.data_start;
        // SAFETY: `ptr` is a valid pointer to the start of the data.
        let ptr = unsafe { ptr.add(self.offset() as usize) };
        // SAFETY: `ptr` is a valid pointer to the start of the slice.
        unsafe { core::slice::from_raw_parts(ptr, self.len as usize) }
    }

    #[allow(dead_code)]
    pub(crate) fn with_inner<T: core::any::Any, R, F: FnOnce(&T, &[u8]) -> R>(
        &self,
        fun: F,
    ) -> Option<R> {
        debug_assert!(
            check_tag(self.off),
            "invalid magic number in ExtBytesInline"
        );
        let header = self.dat();
        debug_assert!(!header.is_null(), "null pointer in ExtBytesInline");
        if header.is_null() {
            return None;
        }
        // SAFETY: `header` is a valid pointer to `ExtBytesWrapper`.
        let ee = unsafe { &*header };
        if ee.kind != core::any::TypeId::of::<T>() {
            return None;
        }
        let mut offset = core::mem::size_of::<ExtBytesWrapper>();
        let align_mod = offset % ee.align as usize;
        if align_mod != 0 {
            offset += ee.align as usize - align_mod;
        }
        // SAFETY: `header` is a valid pointer to the container data located at `offset`.
        let t_val = unsafe { header.cast::<u8>().add(offset) };
        // SAFETY: `t_val` should now be cast to `*const T`.
        let t_val = unsafe { &*t_val.cast::<T>() };
        // SAFETY: `self.as_slice()` is a valid pointer to the slice start.
        Some(fun(t_val, self.as_slice()))
    }

    /// Take the inner value of the `ExtBytesInline` instance if the type matches and there is only one reference.
    pub(crate) fn take_inner<
        T: super::ExternalBytes,
        R,
        F: for<'a> FnOnce(super::TakeExtBytesInner<'a, T>) -> R,
    >(
        self,
        fun: F,
    ) -> Result<R, Self> {
        debug_assert!(
            check_tag(self.off),
            "invalid magic number in ExtBytesInline"
        );
        let header = self.dat();
        debug_assert!(!header.is_null(), "null pointer in ExtBytesInline");
        if header.is_null() {
            return Err(self);
        }
        // SAFETY: `header` is a valid pointer to `ExtBytesWrapper`.
        let ee = unsafe { &*header };
        if ee.kind != core::any::TypeId::of::<T>()
            || ee.ref_count.get() != 1
        {
            return Err(self);
        }
        let mut offset = core::mem::size_of::<ExtBytesWrapper>();
        let align_mod = offset % ee.align as usize;
        if align_mod != 0 {
            offset += ee.align as usize - align_mod;
        }
        // SAFETY: `dd.data` is a valid pointer to the container data located at `offset`.
        let t_val = unsafe { header.cast::<u8>().add(offset) };
        // SAFETY: `t_val` should now be cast to `*const T`.
        let t_val = unsafe { &mut *t_val.cast::<T>().cast_mut() };

        // SAFETY: `data_start + off` is a valid pointer to the slice start.
        let ptr = unsafe { ee.data_start.add(self.offset() as usize) };
        // SAFETY: the offset and length should be in scope of the allocated slice.
        let slic = unsafe { core::slice::from_raw_parts(ptr, self.len as usize) };
        let dat = fun(crate::external::TakeExtBytesInner {
            data: t_val,
            slice: slic,
        });
        core::mem::drop(self);
        Ok(dat)
    }
    
    pub(crate) fn make_sliced_range<
        R: core::ops::RangeBounds<usize> + core::slice::SliceIndex<[u8], Output = [u8]>,
    >(
        &mut self,
        range: R,
    ) {
        debug_assert!(
            check_tag(self.off),
            "invalid magic number in ExtBytesInline"
        );

        let len = self.len() as usize;
        let start = match range.start_bound() {
            core::ops::Bound::Included(&st) => st,
            core::ops::Bound::Excluded(&st) => crate::bound_excluded_start(st),
            core::ops::Bound::Unbounded => 0,
        };
        let end = match range.end_bound() {
            core::ops::Bound::Included(&end) => crate::bound_included_end(end),
            core::ops::Bound::Excluded(&end) => end,
            core::ops::Bound::Unbounded => len,
        };
        assert!(end <= len && start <= len, "index out of bounds");
        assert!(end >= start, "end < start");
        #[allow(clippy::cast_possible_truncation)]
        {
            let new_len = (end - start) as u32;
            self.offset_add(start as u32);
            self.len = new_len;
        }
    }

    pub(crate) fn sliced_range<
        's,
        R: core::ops::RangeBounds<usize> + core::slice::SliceIndex<[u8], Output = [u8]>,
    >(
        &self,
        range: R,
    ) -> crate::ByteData<'s> {
        debug_assert!(
            check_tag(self.off),
            "invalid magic number in ExtBytesInline"
        );

        let len = self.len() as usize;
        let start = match range.start_bound() {
            core::ops::Bound::Included(&start) => start,
            core::ops::Bound::Excluded(&start) => crate::bound_excluded_start(start),
            core::ops::Bound::Unbounded => 0,
        };
        let end = match range.end_bound() {
            core::ops::Bound::Included(&end) => crate::bound_included_end(end),
            core::ops::Bound::Excluded(&end) => end,
            core::ops::Bound::Unbounded => len,
        };
        assert!(end <= len && start <= len, "index out of bounds");
        assert!(end >= start, "end < start");
        let new_len = end - start;
        if new_len <= crate::byte_chunk::ByteChunk::LEN {
            let slic = &self.as_slice()[start..end];
            return crate::ByteData::from_chunk_slice(slic);
        }
        let mut ret = self.clone();
        #[allow(clippy::cast_possible_truncation)]
        {
            ret.offset_add(start as u32);
            ret.len = new_len as u32;
        };
        crate::ByteData {
            external_inline: core::mem::ManuallyDrop::new(ret),
        }
    }
}

impl Clone for ExtBytesInline {
    #[track_caller]
    fn clone(&self) -> Self {
        debug_assert!(
            check_tag(self.off),
            "invalid magic number in ExtBytesInline"
        );
        let header = self.dat();
        debug_assert!(!header.is_null(), "null pointer in ExtBytesInline");

        // SAFETY: `ext_ref.data` is a valid pointer to a `ExtBytesWrapper`.
        let header = unsafe { &*header };
        #[allow(clippy::panic)]
        if !header
            .ref_count
            .increment() {
            panic!("ExtBytesBoxed::clone: reference count overflow");
        }

        Self {
            dat: self.dat,
            len: self.len,
            off: self.off,
        }
    }
}

impl Drop for ExtBytesInline {
    fn drop(&mut self) {
        debug_assert!(
            check_tag(self.off),
            "invalid magic number in ExtBytesInline"
        );

        #[allow(clippy::panic)]
        let header = self.dat();

        debug_assert!(!header.is_null(), "null pointer in ExtBytesInline");

        // SAFETY: `header` is a valid pointer to an `ExtBytesWrapper` that has been ref counted.
        unsafe { drop_ref(header) }
        self.dat = core::ptr::null();
        self.len = 0;
        #[cfg(target_endian = "little")]
        {
            self.off &= 0xF;
        }
        #[cfg(not(target_endian = "little"))]
        {
            self.off &= 0xF000_0000;
        }
    }
}

impl AsRef<[u8]> for ExtBytesInline {
    #[inline]
    fn as_ref(&self) -> &[u8] {
        self.as_slice()
    }
}
