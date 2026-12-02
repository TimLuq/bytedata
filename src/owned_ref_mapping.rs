

/// A mapping that owns a value and provides a mapped reference to it.
#[cfg_attr(docsrs, doc(cfg(feature = "alloc")))]
pub struct OwnedRefMapping<'a, T: Unpin + 'a, I: 'a> {
    owned: *mut T,
    mapped: Option<I>,
    _marker: core::marker::PhantomData<&'a ()>,
}

impl<'a, T: Unpin + 'a, I: 'a> OwnedRefMapping<'a, T, I> {
    /// Creates a new `OwnedRefMapping` by boxing a value and initializing the mapped reference.
    #[inline]
    pub fn new<B: Into<alloc::boxed::Box<T>>, F: FnOnce(&'a mut T) -> I>(owned: B, init: F) -> Self {
        let owned = alloc::boxed::Box::into_raw(owned.into());
        // SAFETY: We just converted the Box into a raw pointer, so it is valid, and it is dropped after the `I` is no longer used.
        let mapped = Some(init(unsafe { &mut *owned }));
        Self {
            mapped,
            owned,
            _marker: core::marker::PhantomData,
        }
    }
}

impl<'a, T: Unpin + 'a, I: core::fmt::Debug + 'a> core::fmt::Debug for OwnedRefMapping<'a, T, I> {
    #[allow(clippy::missing_inline_in_public_items)]
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("OwnedRefMapping")
            .field("owned", &self.owned)
            .field("mapped", self.mapped.as_ref().unwrap())
            .finish()
    }
}

impl<'a, T: Unpin + 'a, I: 'a> Drop for OwnedRefMapping<'a, T, I> {
    #[inline]
    fn drop(&mut self) {
        core::mem::drop(self.mapped.take());
        if !self.owned.is_null() {
            // SAFETY: We are converting the raw pointer back into a Box to properly drop it.
            core::mem::drop(unsafe {
                alloc::boxed::Box::from_raw(self.owned)
            });
            self.owned = core::ptr::null_mut();
        }
    }
}

impl<'a, T: Unpin + 'a, I: Iterator + 'a> Iterator for OwnedRefMapping<'a, T, I> where I::Item: 'static {
    type Item = I::Item;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        self.mapped.as_mut()?.next()
    }
}

impl<'a, T: Unpin + 'a, I: AsRef<R> + 'a, R> AsRef<R> for OwnedRefMapping<'a, T, I> {
    #[inline]
    #[allow(clippy::expect_used)]
    fn as_ref(&self) -> &R {
        self.mapped.as_ref().expect("OwnedRefMapping has been dropped").as_ref()
    }
}
