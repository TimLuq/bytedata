//! Differential tests of `ByteQueue::chunks_exact` and of chunking-independent queue hashing.
#![cfg(all(feature = "alloc", feature = "queue"))]

use bytedata::{ByteData, ByteQueue, StringQueue};

fn data() -> Vec<u8> {
    (0..300_u32).map(|x| (x % 251) as u8).collect()
}

/// Builds a queue from `data`, split into items of alternating lengths `a` and `b`.
fn queue(data: &[u8], a: usize, b: usize) -> ByteQueue<'static> {
    let mut q = ByteQueue::new();
    let (mut i, mut k) = (0, 0);
    while i < data.len() {
        let n = if k % 2 == 0 { a } else { b }.min(data.len() - i);
        q.push_back(ByteData::from_owned(data[i..i + n].to_vec()));
        i += n;
        k += 1;
    }
    q
}

#[test]
fn chunks_exact_matches_slice() {
    let data = data();
    for a in [1_usize, 3, 10, 17, 50] {
        for b in [2_usize, 7, 33, 300] {
            let q = queue(&data, a, b);
            for cs in [1_usize, 3, 5, 14, 15, 64, 299, 300, 301] {
                let expected: Vec<&[u8]> = data.chunks_exact(cs).collect();
                let expected_rem = data.chunks_exact(cs).remainder();

                let mut it = q.chunks_exact(cs);
                assert_eq!(it.len(), expected.len(), "len a={a} b={b} cs={cs}");
                let got: Vec<ByteData<'_>> = it.by_ref().collect();
                assert_eq!(got.len(), expected.len(), "count a={a} b={b} cs={cs}");
                for (g, e) in got.iter().zip(&expected) {
                    assert_eq!(g.as_slice(), *e, "item a={a} b={b} cs={cs}");
                }
                assert_eq!(it.remainder().as_slice(), expected_rem, "remainder a={a} b={b} cs={cs}");

                // skipping and `nth` must not lose bytes either
                let mut it = q.chunks_exact(cs);
                if let Some(second) = it.nth(1) {
                    assert_eq!(second.as_slice(), expected[1]);
                }
                assert_eq!(it.count(), expected.len().saturating_sub(2));
                assert_eq!(
                    q.chunks_exact(cs).last().map(|x| x.as_slice().to_vec()),
                    expected.last().map(|x| x.to_vec())
                );
            }
        }
    }
}

/// Records every `write` call, so that hashing is checked to be independent of the queue's chunking
/// even for hashers that do not stream (where `write(b"ab"); write(b"c")` differs from `write(b"abc")`).
#[derive(Default)]
struct RecordingHasher(Vec<Vec<u8>>);

impl core::hash::Hasher for RecordingHasher {
    fn finish(&self) -> u64 {
        0
    }
    fn write(&mut self, bytes: &[u8]) {
        self.0.push(bytes.to_vec());
    }
}

#[test]
fn hash_is_independent_of_chunking() {
    use core::hash::Hash;
    let data = data();
    let text: String = data.iter().map(|b| char::from(b'a' + b % 26)).collect();
    let (mut bytes_base, mut str_base) = (None, None);
    for (a, b) in [(1, 1), (7, 63), (64, 64), (65, 3), (100, 300), (300, 300)] {
        let mut h = RecordingHasher::default();
        queue(&data, a, b).hash(&mut h);
        match &bytes_base {
            None => bytes_base = Some(h.0),
            Some(base) => assert_eq!(base, &h.0, "ByteQueue a={a} b={b}"),
        }

        let mut sq = StringQueue::new();
        for part in queue(text.as_bytes(), a, b).chunks() {
            sq.push_back(bytedata::StringData::from_owned(String::from_utf8(part.as_slice().to_vec()).unwrap()));
        }
        let mut h = RecordingHasher::default();
        sq.hash(&mut h);
        match &str_base {
            None => str_base = Some(h.0),
            Some(base) => assert_eq!(base, &h.0, "StringQueue a={a} b={b}"),
        }
    }
}
