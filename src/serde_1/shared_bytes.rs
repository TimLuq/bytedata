use serde_1 as serde;

use crate::SharedBytes;

#[cfg_attr(docsrs, doc(cfg(feature = "alloc")))]
#[cfg_attr(docsrs, doc(cfg(feature = "serde_1")))]
impl serde::ser::Serialize for SharedBytes {
    #[inline]
    fn serialize<S: serde::ser::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_bytes(self.as_slice())
    }
}

struct ByteDataVisitor;

impl<'de> serde::de::Visitor<'de> for ByteDataVisitor {
    type Value = SharedBytes;

    #[inline]
    fn expecting(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter.write_str("a byte array")
    }

    #[allow(clippy::min_ident_chars)]
    #[inline]
    fn visit_bytes<E: serde::de::Error>(self, v: &[u8]) -> Result<Self::Value, E> {
        Ok(v.into())
    }

    #[allow(clippy::min_ident_chars)]
    #[inline]
    fn visit_byte_buf<E>(self, v: alloc::vec::Vec<u8>) -> Result<Self::Value, E>
    where
        E: serde::de::Error,
    {
        Ok(v.into())
    }

    #[inline]
    fn visit_seq<A>(self, seq: A) -> Result<Self::Value, A::Error>
    where
        A: serde_1::de::SeqAccess<'de>,
    {
        visit_seq_impl(seq)
    }
}

fn visit_seq_impl<'de, A>(mut seq: A) -> Result<SharedBytes, A::Error>
where
    A: serde_1::de::SeqAccess<'de>,
{
    let Some(mut byte) = seq.next_element::<u8>()? else {
        return Ok(SharedBytes::default());
    };
    let mut chunk = crate::ByteChunk::default();
    let cap = seq.size_hint().unwrap_or(32).min(4096).saturating_add(2);
    let mut shared = crate::SharedBytesBuilder::with_capacity(cap);
    loop {
        if !chunk.push(byte) {
            shared.extend_from_slice(&chunk);
            chunk.clear();
            _ = chunk.push(byte);
        }
        if let Some(next_byte) = seq.next_element::<u8>()? {
            byte = next_byte;
        } else {
            shared.extend_from_slice(&chunk);
            break;
        }
    }
    Ok(shared.build())
}

#[cfg_attr(docsrs, doc(cfg(feature = "alloc")))]
#[cfg_attr(docsrs, doc(cfg(feature = "serde_1")))]
impl<'de> serde::de::Deserialize<'de> for SharedBytes {
    #[inline]
    fn deserialize<D: serde::de::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_bytes(ByteDataVisitor)
    }
}
