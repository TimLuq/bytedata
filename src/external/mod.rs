//! # `ExternalBytes`
//!
//! External bytes are byte data that is not owned by the `bytedata` crate.
//! This can be used to create `ByteData` instances from byte data that is owned by another crate.

mod traits;
pub use traits::*;

mod common;

mod inline;
pub(crate) use inline::*;

mod boxed;
pub(crate) use boxed::*;

pub(crate) const KIND_EXT_BYTES_BOXED: u8 = 0b0000_0011;
pub(crate) const KIND_EXT_BYTES_INLINE: u8 = 0b0000_0010;

/// A wrapper for external bytes that contains metadata and a pointer to the actual data.
/// 
/// An alignment of 16 bytes is needed for the address to be tagged correctly.
#[repr(align(16))]
pub(crate) struct ExtBytesWrapper {
    kind: core::any::TypeId,
    drop: Option<unsafe fn(*mut ())>,
    alloc: usize,
    data_start: *const u8,
    pub(crate) data_len: usize,
    ref_count: crate::refcount::RefCount,
    align: u32,
}


pub(crate) fn create<'a, T: IntoExternalBytes>(ext_bytes: T) -> crate::ByteData<'a> {
    let ext_bytes = ext_bytes.into();
    let as_slice = <T::External>::OPS.as_slice;
    {
        // Try to use the data as a short chunk
        let sl = as_slice(&ext_bytes);
        let len = sl.len();
        if len <= crate::ByteChunk::LEN {
            return crate::ByteData::from_chunk_slice(sl);
        }
    }

    let align =
        core::mem::align_of::<T::External>().max(core::mem::align_of::<ExtBytesWrapper>());
    let mut offset = core::mem::size_of::<ExtBytesWrapper>();
    // padding to align the external data correctly in memory
    if !offset.is_multiple_of(align) {
        offset += align - (offset % align);
    }
    let mut alloc = offset + core::mem::size_of::<T::External>();
    // padding to align the total allocation as a multiple of `align`
    if !alloc.is_multiple_of(align) {
        alloc += align - (alloc % align);
    }

    let (data, len, ptr) = {
        #[allow(clippy::unwrap_used)]
        let layout = core::alloc::Layout::from_size_align(alloc, align).unwrap();
        // SAFETY: `layout` is a valid layout.
        let data = unsafe { alloc::alloc::alloc(layout) };
        let Some(data) = core::ptr::NonNull::new(data) else {
            alloc::alloc::handle_alloc_error(layout);
        };

        // SAFETY: `data` is a valid pointer to an allocated area.
        let payload = unsafe { data.add(offset).cast::<T::External>() };
        // SAFETY: writing to the location we just calculated is safe.
        unsafe {
            payload.write(ext_bytes);
        };

        // SAFETY: `payload` is a valid pointer to `T::External` as we just wrote to it.
        let sl = as_slice(unsafe { payload.as_ref() });
        let len = sl.len();
        let ptr = sl.as_ptr();

        #[allow(clippy::cast_ptr_alignment)]
        let header = data.cast::<ExtBytesWrapper>();
        let item = ExtBytesWrapper {
            // SAFETY: `T::OPS.drop` is an optional function pointer.
            drop: unsafe {
                core::mem::transmute::<
                    Option<unsafe fn(*mut T::External)>,
                    Option<unsafe fn(*mut ())>,
                >(<T::External>::OPS.drop)
            },
            alloc,
            ref_count: crate::refcount::RefCount::new(1),
            #[allow(clippy::cast_possible_truncation)]
            align: align as u32,
            kind: core::any::TypeId::of::<T::External>(),
            data_start: ptr,
            data_len: len,
        };
        // SAFETY: `header` is a valid pointer to `ExtBytesWrapper`.
        unsafe { header.write(item) };

        (header, len, ptr)
    };

    if let Ok(len) = u32::try_from(len) && len <= inline::ExtBytesInline::MAX_INLINE_LEN {
        return crate::ByteData {
            // SAFETY: `len` is guaranteed to fit into a `u32` by the `if let Ok(len)` check.
            external_inline: core::mem::ManuallyDrop::new(unsafe {
                ExtBytesInline::new(data, len)
            }),
        };
    }

    let data =
        alloc::boxed::Box::into_raw(alloc::boxed::Box::new(ExtBytesRef::new(data, ptr, len)));

    crate::ByteData {
        external_boxed: core::mem::ManuallyDrop::new(ExtBytesBoxed::new(data)),
    }
}


pub(crate) struct TakeExtBytesInner<'a, T> {
    data: &'a mut T,
    slice: &'a [u8],
}
impl<'a, T> TakeExtBytesInner<'a, T> {
    #[inline]
    pub(crate) fn with_slice_ref<'b, F: FnOnce(&'b T, &'b [u8]) -> R, R>(&'b self, fun: F) -> R
    where
        'a: 'b,
    {
        fun(self.data, self.slice)
    }
    #[inline]
    pub(crate) const fn into_inner(self) -> &'a mut T {
        self.data
    }
}

#[cfg(test)]
mod test {
    use crate::ByteData;

    #[test]
    /// Check if zero copy works for `Vec<u8>`.
    fn test_bytedata_ext_vec() {
        use alloc::vec::Vec;
        let mut data = Vec::<u8>::with_capacity(64);
        for i in 0..48 {
            data.push(i);
        }
        let data_copy = data.clone();
        let ptr = data.as_slice().as_ptr();
        let mut data = ByteData::from_external(data);
        data.make_sliced(..32);
        assert_eq!(data.len(), 32);
        let data = Vec::<u8>::from(data);
        assert_eq!(data, &data_copy[..32]);
        let check_ptr = data.as_slice().as_ptr();
        assert!(
            core::ptr::addr_eq(ptr, check_ptr),
            "pointers should be equal"
        );
    }
}
