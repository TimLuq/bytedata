#[cfg(all(not(feature = "bytes_1_safe"), feature = "bytes_1_unsafe", feature = "alloc"))]
use core::sync::atomic::AtomicPtr;

#[cfg(all(not(feature = "bytes_1_safe"), feature = "bytes_1_unsafe", feature = "alloc"))]
use ::bytes_1 as bytes;

mod bytedata;

#[cfg(feature = "alloc")]
mod external;
#[cfg(feature = "queue")]
mod queue;
#[cfg(feature = "alloc")]
mod shared_bytes;
#[cfg(feature = "alloc")]
mod shared_bytes_builder;

#[cfg(all(not(feature = "bytes_1_safe"), feature = "bytes_1_unsafe", feature = "alloc"))]
/// A struct containing (hopefully) the same ABI as `Bytes` from the `bytes` crate.
#[allow(dead_code)]
struct SBytes {
    ptr: *const u8,
    len: usize,
    data: AtomicPtr<()>,
    vtable: *const (),
}

#[cfg(all(not(feature = "bytes_1_safe"), feature = "bytes_1_unsafe", feature = "alloc"))]
unsafe impl Sync for SBytes {}
