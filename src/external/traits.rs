/// A structure describing the operations that can be performed on an external byte data type.
#[allow(missing_debug_implementations)]
pub struct ExternalOps<T> {
    pub(super) drop: Option<unsafe fn(*mut T)>,
    pub(super) as_slice: fn(&T) -> &[u8],
}

impl<T: Sized> ExternalOps<T> {
    /// Create a new `ExternalOps` instance.
    #[inline]
    pub const fn new(as_slice: fn(&T) -> &[u8]) -> Self {
        let drop: Option<unsafe fn(*mut T)> = if core::mem::needs_drop::<T>() {
            Some(core::ptr::drop_in_place::<T>)
        } else {
            None
        };
        Self { drop, as_slice }
    }
}

/// A trait for types that can be used as external byte data.
pub trait IntoExternalBytes: Sized {
    /// The external byte data type.
    type External: ExternalBytes + From<Self>;
}

impl<T: ExternalBytes> IntoExternalBytes for T {
    type External = T;
}

impl IntoExternalBytes for alloc::string::String {
    type External = alloc::vec::Vec<u8>;
}

/// A trait for types that can be used as external byte data.
/// 
/// # Safety
///
/// Implementors must guarantee that the `as_slice` method returns a valid slice for the lifetime of the value.
/// The slice must remain valid even if the value is moved in memory if `ALWAYS_STABLE` is `true`.
/// When `ALWAYS_STABLE` is `false` multiple calls to `as_slice` may return different addresses to the same bytes depending of the address of `Self` in memory.
/// 
/// The slice must not change its contents from the first time it is returned by `as_slice` for the duration of its validity.
pub unsafe trait ExternalBytes: core::any::Any + Send + Sync + Sized + 'static {
    /// The operations that can be performed on this type.
    const OPS: ExternalOps<Self>;

    /// Indicates whether the `as_slice` method always returns a stable reference to the underlying byte data.
    ///
    /// If `true`, this guarantees the `as_slice` method will always return a reference unpinned by location of `Self` itself,
    /// probably pointing to the heap or some other stable memory location that isn't affected by moving `Self` on the stack.
    const ALWAYS_STABLE: bool = false;
}

unsafe impl ExternalBytes for alloc::boxed::Box<[u8]> {
    const OPS: ExternalOps<Self> = ExternalOps::new(|x| x);
    const ALWAYS_STABLE: bool = true;
}

unsafe impl ExternalBytes for alloc::sync::Arc<[u8]> {
    const OPS: ExternalOps<Self> = ExternalOps::new(|x| x);
    const ALWAYS_STABLE: bool = true;
}

unsafe impl ExternalBytes for alloc::vec::Vec<u8> {
    const OPS: ExternalOps<Self> = ExternalOps::new(Self::as_slice);
    const ALWAYS_STABLE: bool = true;
}

unsafe impl ExternalBytes for alloc::sync::Arc<str> {
    const OPS: ExternalOps<Self> = ExternalOps::new(|x| x.as_bytes());
    const ALWAYS_STABLE: bool = true;
}

unsafe impl ExternalBytes for alloc::boxed::Box<str> {
    const OPS: ExternalOps<Self> = ExternalOps::new(|x| x.as_bytes());
    const ALWAYS_STABLE: bool = true;
}
