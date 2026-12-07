use super::ExtBytesWrapper;

/// Drops a reference to an `ExtBytesWrapper` and deallocates it if it was the last reference.
/// 
/// # Safety
/// 
/// `header` must be a valid pointer to an `ExtBytesWrapper`.
pub(super) unsafe fn drop_ref(header_ptr: *const ExtBytesWrapper) {
    // SAFETY: `header` must be a valid pointer to an `ExtBytesWrapper`.
    let Some(header) = (unsafe { header_ptr.as_ref() }) else {
        return;
    };
    let ref_count = header
        .ref_count
        .decrement();
    if !ref_count {
        // more references exist, no cleanup
        return;
    }
    
    #[allow(clippy::unwrap_used)]
    let layout =
        core::alloc::Layout::from_size_align(header.alloc, header.align as usize).unwrap();
    let drop = header.drop;
    
    // last reference, need to clean up the data and deallocate
    #[allow(clippy::shadow_unrelated)]
    let header = header_ptr.cast::<u8>().cast_mut();

    if let Some(drop) = drop {
        let mut offset = core::mem::size_of::<ExtBytesWrapper>();
        let align_mod = offset % layout.align();
        if align_mod != 0 {
            offset += layout.align() - align_mod;
        }
        // SAFETY: `header` is a valid pointer to the container data located at `offset`.
        let ptr = unsafe { header.add(offset) };
        // SAFETY: `ptr` is a valid pointer to the data, which should be dropped.
        unsafe { drop(ptr.cast()) };
    }

    // SAFETY: `header` is a valid pointer to an allocated area.
    unsafe { alloc::alloc::dealloc(header, layout) };
}
