/// A trait for types that have a byte length.
pub trait ByteLen {
    /// Returns the byte length.
    /// 
    /// If `Self` also implements `AsRef<[u8]>`, this should return the same value as `self.as_ref().len() as u64`.
    fn byte_len(&self) -> u64;
}

/// A trait for types that are byte slices with a known backed capacity.
pub trait ByteSubSlice: ByteLen + AsRef<[u8]> {
    /// Returns the full byte length of the allocated region this is a subslice over.
    /// 
    /// For example:
    /// - For a subslice of a memmapped file the byte length would be the length of the entire mapped region.
    /// - For a subslice of a `Vec<u8>` the length would be the capacity of the vector.
    ///
    /// This is different from the `byte_len` method, which may return the length of the current view or slice.
    /// The intent is to show how much memory is held by the underlying allocation as long as `Self` is a view over it.
    /// 
    /// The reason this is a `u64` is that the underlying allocation could potentially be very large and swapped out of memory to disk.
    fn alloc_len(&self) -> u64;
}

// Implementations for primitive/core types

impl ByteLen for [u8] {
    #[inline]
    fn byte_len(&self) -> u64 {
        self.len() as u64
    }
}

impl ByteLen for str {
    #[inline]
    fn byte_len(&self) -> u64 {
        self.len() as u64
    }
}

impl<T: ByteLen + ?Sized> ByteLen for &T {
    #[inline]
    fn byte_len(&self) -> u64 {
        (**self).byte_len()
    }
}

impl<T: ByteSubSlice + ?Sized> ByteSubSlice for &T {
    #[inline]
    fn alloc_len(&self) -> u64 {
        (**self).alloc_len()
    }
}

impl<T: ByteLen + ?Sized> ByteLen for core::cell::RefCell<T> {
    #[inline]
    fn byte_len(&self) -> u64 {
        self.borrow().byte_len()
    }
}

impl<T: ByteSubSlice + ?Sized> ByteSubSlice for core::cell::RefCell<T> where Self: AsRef<[u8]> {
    #[inline]
    fn alloc_len(&self) -> u64 {
        self.borrow().alloc_len()
    }
}

// Implementations for `crate` types

impl ByteLen for crate::ByteChunk {
    #[inline]
    fn byte_len(&self) -> u64 {
        self.len() as u64
    }
}

impl ByteSubSlice for crate::ByteChunk {
    #[inline]
    fn alloc_len(&self) -> u64 {
        Self::LEN as u64
    }
}

impl ByteLen for crate::ByteData<'_> {
    #[inline]
    fn byte_len(&self) -> u64 {
        self.len() as u64
    }
}

impl ByteLen for crate::StringData<'_> {
    #[inline]
    fn byte_len(&self) -> u64 {
        self.len() as u64
    }
}

#[cfg(feature = "queue")]
impl ByteLen for crate::ByteQueue<'_> {
    #[inline]
    fn byte_len(&self) -> u64 {
        self.len() as u64
    }
}

#[cfg(feature = "queue")]
impl ByteLen for crate::StringQueue<'_> {
    #[inline]
    fn byte_len(&self) -> u64 {
        self.len() as u64
    }
}

// Implementations for `crate` types that require the `alloc` feature

#[cfg(feature = "alloc")]
mod crate_alloc {
    use super::{ByteLen, ByteSubSlice};

    impl ByteLen for crate::SharedBytes {
        #[inline]
        fn byte_len(&self) -> u64 {
            self.len() as u64
        }
    }

    impl ByteSubSlice for crate::SharedBytes {
        #[inline]
        fn alloc_len(&self) -> u64 {
            let Some(meta) = self.meta() else {
                return 0;
            };
            u64::from(meta.len)
        }
    }

    impl ByteLen for crate::SharedBytesBuilder {
        #[inline]
        fn byte_len(&self) -> u64 {
            self.len() as u64
        }
    }

    impl ByteSubSlice for crate::SharedBytesBuilder {
        #[inline]
        fn alloc_len(&self) -> u64 {
            u64::from(self.len)
        }
    }

    impl ByteLen for crate::SharedStrBuilder {
        #[inline]
        fn byte_len(&self) -> u64 {
            self.len() as u64
        }
    }

    impl ByteLen for crate::external::ExtBytesBoxed {
        #[inline]
        fn byte_len(&self) -> u64 {
            self.len() as u64
        }
    }

    impl ByteSubSlice for crate::external::ExtBytesBoxed {
        #[inline]
        fn alloc_len(&self) -> u64 {
            let Some(wrapper) = self.wrapper() else {
                return 0;
            };
            wrapper.data_len as u64
        }
    }

    impl ByteLen for crate::external::ExtBytesInline {
        #[inline]
        fn byte_len(&self) -> u64 {
            u64::from(self.len())
        }
    }

    impl ByteSubSlice for crate::external::ExtBytesInline {
        #[inline]
        fn alloc_len(&self) -> u64 {
            // SAFETY: `self.dat()` returns a valid pointer to `ExtBytesWrapper`.
            let Some(wrapper) = (unsafe { self.dat().as_ref() }) else {
                return 0;
            };
            wrapper.data_len as u64
        }
    }
}

// Implementations for `::alloc` types

#[cfg(feature = "alloc")]
mod alloc_impls {
    use super::{ByteLen, ByteSubSlice};

    impl<T: ByteLen + ?Sized> ByteLen for alloc::rc::Rc<T> {
        #[inline]
        fn byte_len(&self) -> u64 {
            (**self).byte_len()
        }
    }

    impl<T: ByteSubSlice + ?Sized> ByteSubSlice for alloc::rc::Rc<T> where Self: AsRef<[u8]> {
        #[inline]
        fn alloc_len(&self) -> u64 {
            (**self).alloc_len()
        }
    }

    impl<T: ByteLen + ?Sized> ByteLen for alloc::sync::Arc<T> {
        #[inline]
        fn byte_len(&self) -> u64 {
            (**self).byte_len()
        }
    }

    impl<T: ByteSubSlice + ?Sized> ByteSubSlice for alloc::sync::Arc<T> where Self: AsRef<[u8]> {
        #[inline]
        fn alloc_len(&self) -> u64 {
            (**self).alloc_len()
        }
    }

    impl ByteLen for alloc::string::String {
        #[inline]
        fn byte_len(&self) -> u64 {
            self.len() as u64
        }
    }

    impl ByteSubSlice for alloc::string::String {
        #[inline]
        fn alloc_len(&self) -> u64 {
            self.capacity() as u64
        }
    }

    impl ByteLen for alloc::vec::Vec<u8> {
        #[inline]
        fn byte_len(&self) -> u64 {
            self.len() as u64
        }
    }

    impl ByteSubSlice for alloc::vec::Vec<u8> {
        #[inline]
        fn alloc_len(&self) -> u64 {
            self.capacity() as u64
        }
    }

    impl<T: ByteLen + ?Sized> ByteLen for alloc::boxed::Box<T> {
        #[inline]
        fn byte_len(&self) -> u64 {
            (**self).byte_len()
        }
    }
    
    impl<T: ByteSubSlice + ?Sized> ByteSubSlice for alloc::boxed::Box<T> where Self: AsRef<[u8]> {
        #[inline]
        fn alloc_len(&self) -> u64 {
            (**self).alloc_len()
        }
    }
}

// Implementations for `std` types

#[cfg(feature = "std")]
mod std_impls {
    use super::ByteLen;
    
    impl ByteLen for std::fs::Metadata {
        #[inline]
        fn byte_len(&self) -> u64 {
            self.len()
        }
    }
}

// Implementations for other features

#[cfg(feature = "bytes_1")]
impl ByteLen for bytes_1::Bytes {
    #[inline]
    fn byte_len(&self) -> u64 {
        self.len() as u64
    }
}
