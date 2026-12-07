use super::{KIND_EXT_BYTES_BOXED, ExtBytesWrapper, TakeExtBytesInner, common::drop_ref};

/// An instance of an external byte data reference.
/// 
/// This struct is one level of indirection between the full frozen shared object
/// and the tiny `ByteData` struct as it stores only a small inline representation of the data.
pub(crate) struct ExtBytesRef {
    data: *const ExtBytesWrapper,
    ptr: *const u8,
    len: usize,
}

impl ExtBytesRef {
    #[inline]
    pub(crate) const fn new(data: core::ptr::NonNull<ExtBytesWrapper>, ptr: *const u8, len: usize) -> Self {
        Self { data: data.as_ptr(), ptr, len }
    }

    #[inline]
    pub(crate) const fn as_slice(&self) -> &[u8] {
        // SAFETY: `ptr` is a valid pointer to `u8`.
        unsafe { core::slice::from_raw_parts(self.ptr, self.len) }
    }

    #[inline]
    pub(crate) const fn len(&self) -> usize {
        self.len
    }
}

/// A union enforcing the layout of the external boxed byte data.
/// `data` is always a valid pointer to an `ExtBytesRef` or null.
#[repr(C)]
union ExtBytesData {
    data: *mut ExtBytesRef,
    _placeholder: u64,
}
// SAFETY: `ExtBytesData` contains a reference counted raw pointer to the heap
unsafe impl Send for ExtBytesData {}
// SAFETY: `ExtBytesData` contains a reference counted raw pointer to the heap
unsafe impl Sync for ExtBytesData {}
impl ExtBytesData {
    #[inline(always)]
    const fn data(&self) -> *mut ExtBytesRef {
        // SAFETY: `data` is always a valid pointer to an `ExtBytesRef` or null.
        unsafe { self.data }
    }
}

#[repr(C)]
pub(crate) struct ExtBytesBoxed {
    magic: [u8; 8],
    data: ExtBytesData,
}

impl ExtBytesBoxed {
    const MAGIC: [u8; 8] = [KIND_EXT_BYTES_BOXED, 0, 0, 0, 0, 0, 0, 0];

    #[inline(always)]
    const fn clear_data(&mut self) {
        self.data = ExtBytesData { data: core::ptr::null_mut() };
    }
    #[inline(always)]
    const fn data(&self) -> *const ExtBytesRef {
        self.data.data()
    }
    #[inline(always)]
    const unsafe fn data_ref(&self) -> &ExtBytesRef {
        // SAFETY: `data` is reference counted and always a valid pointer to `ExtBytesRef`.
        unsafe { &*self.data.data() }
    }
    #[inline(always)]
    const unsafe fn data_mut(&mut self) -> *mut ExtBytesRef {
        self.data.data()
    }
    #[inline(always)]
    const fn is_null(&self) -> bool {
        self.data.data().is_null()
    }

    #[inline]
    pub(crate) const fn wrapper(&self) -> Option<&ExtBytesWrapper> {
        // SAFETY: `data` is a valid pointer to `ExtBytesRef`.
        let Some(data) = (unsafe { self.data().as_ref() }) else {
            return None;
        };
        // SAFETY: `data.data` is a valid pointer to `ExtBytesWrapper`.
        unsafe { data.data.as_ref() }
    }

    #[inline(always)]
    pub(super) const fn new(data: *mut ExtBytesRef) -> Self {
        Self {
            magic: Self::MAGIC,
            data: ExtBytesData { data },
        }
    }

    #[inline]
    pub(crate) const fn as_slice(&self) -> &[u8] {
        // SAFETY: `data` is a valid pointer to `ExtBytesRef`.
        unsafe { (*self.data()).as_slice() }
    }

    #[inline]
    pub(crate) const fn len(&self) -> usize {
        // SAFETY: `data` is a valid pointer to `ExtBytesRef`.
        unsafe { (*self.data()).len() }
    }

    pub(crate) fn make_sliced_range<
        R: core::ops::RangeBounds<usize> + core::slice::SliceIndex<[u8], Output = [u8]>,
    >(
        &mut self,
        range: R,
    ) {
        debug_assert_eq!(
            self.magic[0], KIND_EXT_BYTES_BOXED,
            "invalid magic number in ExtBytesBoxed"
        );
        debug_assert!(!self.is_null(), "null pointer in ExtBytesBoxed");

        // SAFETY: `data` is a valid pointer to `ExtBytesRef`.
        let dd = unsafe { &mut *self.data().cast_mut() };
        let len = dd.len();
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
        let new_len = end - start;
        // SAFETY: `dd.ptr` is a valid pointer to `u8`.
        dd.ptr = unsafe { dd.ptr.add(start) };
        dd.len = new_len;
    }

    pub(crate) fn sliced_range<
        's,
        R: core::ops::RangeBounds<usize> + core::slice::SliceIndex<[u8], Output = [u8]>,
    >(
        &self,
        range: R,
    ) -> crate::ByteData<'s> {
        debug_assert_eq!(
            self.magic[0], KIND_EXT_BYTES_BOXED,
            "invalid magic number in ExtBytesBoxed"
        );
        debug_assert!(!self.is_null(), "null pointer in ExtBytesBoxed");
        // SAFETY: `data` is a valid pointer to `ExtBytesRef`.
        let dd = unsafe { self.data_ref() };
        let len = dd.len();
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
            // SAFETY: `dd.ptr` is a valid pointer to `u8`.
            let ptr = unsafe { dd.ptr.add(start) };
            // SAFETY: `ptr` is a valid pointer to `u8`.
            return crate::ByteData::from_chunk_slice(unsafe {
                core::slice::from_raw_parts(ptr, new_len)
            });
        }
        let mut ret = self.clone();
        // SAFETY: `ret.data` is a valid pointer to `ExtBytesRef`.
        let bref = unsafe { &mut *ret.data_mut() };
        // SAFETY: `bref.ptr` is a valid pointer to `u8`.
        bref.ptr = unsafe { bref.ptr.add(start) };
        bref.len = new_len;
        crate::ByteData {
            external_boxed: core::mem::ManuallyDrop::new(ret),
        }
    }

    #[allow(dead_code)]
    pub(crate) fn with_inner<T: core::any::Any, R, F: FnOnce(&T, &[u8]) -> R>(
        &self,
        fun: F,
    ) -> Option<R> {
        debug_assert_eq!(
            self.magic[0], KIND_EXT_BYTES_BOXED,
            "invalid magic number in ExtBytesBoxed"
        );
        debug_assert!(!self.is_null(), "null pointer in ExtBytesBoxed");
        // SAFETY: `data` is a valid pointer to `ExtBytesRef`.
        let dd = unsafe { self.data_ref() };
        if dd.data.is_null() {
            return None;
        }
        // SAFETY: `ExtBytesRef.data` is a valid pointer to `ExtBytesWrapper`.
        let ee = unsafe { &*dd.data };
        if ee.kind != core::any::TypeId::of::<T>() {
            return None;
        }
        let mut offset = core::mem::size_of::<ExtBytesWrapper>();
        let align_mod = offset % ee.align as usize;
        if align_mod != 0 {
            offset += ee.align as usize - align_mod;
        }
        // SAFETY: `dd.data` is a valid pointer to the container data located at `offset`.
        let t_val = unsafe { dd.data.cast::<u8>().add(offset) };
        // SAFETY: `t_val` should now be cast to `*const T`.
        let t_val = unsafe { &*t_val.cast::<T>() };
        // SAFETY: `dd.ptr` is a valid pointer to the slice start.
        Some(fun(t_val, unsafe {
            core::slice::from_raw_parts(dd.ptr, dd.len)
        }))
    }

    /// Take the inner value of the `ExtBytesBoxed` instance if the type matches and there is only one reference.
    pub(crate) fn take_inner<
        T: core::any::Any,
        R,
        F: for<'a> FnOnce(TakeExtBytesInner<'a, T>) -> R,
    >(
        self,
        fun: F,
    ) -> Result<R, Self> {
        debug_assert_eq!(
            self.magic[0], KIND_EXT_BYTES_BOXED,
            "invalid magic number in ExtBytesBoxed"
        );
        debug_assert!(!self.is_null(), "null pointer in ExtBytesBoxed");
        // SAFETY: `data` is a valid pointer to `ExtBytesRef`.
        let dd = unsafe { self.data_ref() };
        if dd.data.is_null() {
            return Err(self);
        }
        // SAFETY: `ExtBytesRef.data` is a valid pointer to `ExtBytesWrapper`.
        let ee = unsafe { &*dd.data };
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
        let t_val = unsafe { dd.data.cast::<u8>().add(offset) };
        // SAFETY: `t_val` should now be cast to `*const T`.
        let t_val = unsafe { &mut *t_val.cast::<T>().cast_mut() };
        // SAFETY: `dd.ptr` is a valid pointer to the slice start.
        let slic = unsafe { core::slice::from_raw_parts(dd.ptr, dd.len) };
        let dat = fun(TakeExtBytesInner {
            data: t_val,
            slice: slic,
        });
        core::mem::drop(self);
        Ok(dat)
    }
}


impl Drop for ExtBytesBoxed {
    fn drop(&mut self) {
        debug_assert_eq!(
            self.magic[0], KIND_EXT_BYTES_BOXED,
            "invalid magic number in ExtBytesBoxed"
        );
        debug_assert!(!self.is_null(), "null pointer in ExtBytesBoxed");

        // SAFETY: `data` is a valid pointer to a boxed `ExtBytesRef`.
        let ext_ref = unsafe { &mut *self.data_mut() };
        debug_assert!(!ext_ref.data.is_null(), "null pointer in ExtBytesBoxed");
        // SAFETY: `header` is a valid pointer to an `ExtBytesWrapper` that has been ref counted.
        unsafe { drop_ref(ext_ref.data) }
        // SAFETY: `ext_ref` is a valid pointer to a boxed `ExtBytesRef`.
        core::mem::drop(unsafe { alloc::boxed::Box::from_raw(ext_ref) });
        self.clear_data();
    }
}

impl Clone for ExtBytesBoxed {
    #[track_caller]
    fn clone(&self) -> Self {
        debug_assert_eq!(
            self.magic[0], KIND_EXT_BYTES_BOXED,
            "invalid magic number in ExtBytesBoxed"
        );
        debug_assert!(!self.is_null(), "null pointer in ExtBytesBoxed");

        // SAFETY: `data` is a valid pointer to a boxed `ExtBytesRef`.
        let ext_ref = unsafe { self.data_ref() };
        debug_assert!(!ext_ref.data.is_null(), "null pointer in ExtBytesBoxed");

        // SAFETY: `ext_ref.data` is a valid pointer to a `ExtBytesWrapper`.
        let header = unsafe { &*(ext_ref.data) };
        #[allow(clippy::panic)]
        if !header
            .ref_count
            .increment() {
            panic!("ExtBytesBoxed::clone: reference count overflow");
        }

        // allocate `3*size_of(usize)` for the ExtBytesRef fields (data, ptr, len)
        let ret = alloc::boxed::Box::new(ExtBytesRef {
            data: ext_ref.data,
            ptr: ext_ref.ptr,
            len: ext_ref.len,
        });

        Self::new(alloc::boxed::Box::into_raw(ret))
    }
}

impl AsRef<[u8]> for ExtBytesBoxed {
    fn as_ref(&self) -> &[u8] {
        self.as_slice()
    }
}
