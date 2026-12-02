#[repr(transparent)]
pub(super) struct RefCount {
    count: core::sync::atomic::AtomicU32,
}

impl RefCount {
    #[inline]
    pub(super) const fn new(val: u32) -> Self {
        Self {
            count: core::sync::atomic::AtomicU32::new(val),
        }
    }

    /// Increments the reference count.
    /// Returns `true` if the increment was successful, `false` if it would overflow.
    #[must_use]
    #[inline]
    pub(super) fn increment(&self) -> bool {
        if self.count.fetch_add(1, core::sync::atomic::Ordering::SeqCst) & 0x8000_0000 == 0 {
            true
        } else {
            self.count.fetch_sub(1, core::sync::atomic::Ordering::SeqCst);
            false
        }
    }

    /// Decrements the reference count.
    /// Returns `true` if the reference count reached zero, `false` otherwise.
    #[must_use]
    #[inline]
    pub(super) fn decrement(&self) -> bool {
        self.count.fetch_sub(1, core::sync::atomic::Ordering::SeqCst) == 1
    }

    /// Returns the current reference count.
    #[inline]
    pub(super) fn get(&self) -> u32 {
        self.count.load(core::sync::atomic::Ordering::Acquire)
    }
}
