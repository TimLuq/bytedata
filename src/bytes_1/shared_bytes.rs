use ::bytes_1 as bytes;

use crate::SharedBytes;

#[cfg_attr(docsrs, doc(cfg(feature = "bytes_1")))]
impl From<SharedBytes> for bytes::Bytes {
    #[inline]
    fn from(dat: SharedBytes) -> Self {
        // always copy small SharedBytes to avoid overhead
        if dat.len < 256 {
            return Self::copy_from_slice(dat.as_slice());
        }
        // SAFETY: SharedBytes is already checked to be large enough and properly aligned
        #[allow(clippy::cast_ptr_alignment)]
        let meta = unsafe { &*dat.dat().cast::<crate::SharedBytesMeta>() };
        // if the bytestring only covers 1/4 of the allocated space, copy it instead.
        if (meta.len >> 2_u8) >= dat.len {
            return Self::copy_from_slice(dat.as_slice());
        }
        // wrap the SharedBytes into a bytes::Bytes without copying
        Self::from_owner(dat)
    }
}

#[cfg_attr(docsrs, doc(cfg(feature = "bytes_1")))]
impl From<bytes::Bytes> for SharedBytes {
    #[inline]
    fn from(dat: bytes::Bytes) -> Self {
        Self::from_slice(dat.as_ref())
    }
}

#[cfg_attr(docsrs, doc(cfg(feature = "bytes_1")))]
impl bytes::Buf for SharedBytes {
    #[inline]
    fn remaining(&self) -> usize {
        self.len as usize
    }

    #[inline]
    fn chunk(&self) -> &[u8] {
        self.as_slice()
    }

    #[inline]
    fn advance(&mut self, cnt: usize) {
        assert!(
            cnt <= self.len as usize,
            "SharedBytes::advance: index out of bounds"
        );
        #[allow(clippy::cast_possible_truncation)]
        let cnt = cnt as u32;
        self.off += cnt;
        self.len -= cnt;
    }

    #[inline]
    fn has_remaining(&self) -> bool {
        self.len > 0
    }

    #[inline]
    fn copy_to_bytes(&mut self, len: usize) -> bytes::Bytes {
        let currlen = self.len as usize;
        assert!(
            len <= currlen,
            "SharedBytes::copy_to_bytes: index out of bounds"
        );
        if len == 0 {
            return bytes::Bytes::new();
        }
        if len == currlen {
            return core::mem::replace(self, Self::empty()).into();
        }
        let ret = self.sliced(0, len).into();
        #[allow(clippy::cast_possible_truncation)]
        let len = len as u32;
        self.off += len;
        self.len -= len;
        ret
    }
}
