# TODO

Open findings from the soundness/performance audit (2026-12). Ordered by severity within each section.

## Review status (2026-12-02)

Second review of the staged fixes. Items where the review disagrees with the status in the heading have a **Review** note below them. New problems found in the staged changes are listed as N1–N12 at the end.

- **Fixed (agreed):** 1, 3, 5, 6, 7, 8, 11, 15, 17, P2
- **No action (agreed):** 18, P3 (deferring is fine; the stated reasoning is corrected below)
- **Still to do:**
  - Soundness: N1, N2, 2, 4
  - Bugs: N3, N4, N5 (= P6), N6, 9, 10, 12, 13, 14, 16, N7
  - Performance: P1, P4 (interning half), P5, P7, P8 (`FromIterator`), P9, P10, P11 (`ByteStringRender`, `ByteData::next`)
  - Low priority / housekeeping: N8, N9, N10, N11, N12

Test status: `cargo test` with all features fails 4 tests in `src/test/bytes_1.rs` (see N6). Every feature combination tried builds, including `serde_1` without `alloc` and nightly `core_io_borrowed_buf`.

## Soundness (UB reachable from safe code)

### 1. FIXED: Refcount overflow → use-after-free

- **Where:** `src/shared_bytes.rs` (`clone`, `sliced_range`), `src/bytes_1/shared_bytes.rs` (vtable `clone`), `src/external.rs` (`ExtBytes::clone`)
- **Problem:** The `AtomicU32` refcounts are incremented with an unchecked `fetch_add`. Leaking clones with `mem::forget` wraps the count after 2³² clones, which takes a few seconds for `SharedBytes` because clones don't allocate. After that, `is_unique()` lies and the buffer is freed while handles still exist. `ExtBytes` has the same flaw, but there each clone allocates, so it isn't practical to hit.
- **Suggested fix:** Do what `Arc` does. Check the previous value, and if it is above a threshold (for example `u32::MAX / 2`), abort, or undo the increment with `fetch_sub` and panic. Put this in one shared `inc_ref` helper and use it at every increment site.
- **implemented fix:** The `RefCount` helper was added and used at every increment site to check for potential overflow and panic if necessary.
- **Review:** Agreed, fixed. The test panicked after exactly 2³¹−1 leaked clones, and the original handle stayed valid. The check-then-undo race is harmless while there are fewer than 2³¹ threads. Nits:
  - Every operation is still `SeqCst` (see P7).

### 2. FIXED: `SharedBytesBuilder::apply_unfilled` / `apply_unfilled_async` are safe but expose uninitialized memory

- **Where:** `src/shared_bytes_builder.rs` (`apply_unfilled`, `apply_unfilled_async`)
- **Problem:** Both are safe `pub fn`s that just wrap `unsafe apply_unfilled_uninit`. A closure can return a length without writing anything, for example `b.apply_unfilled(|_| ((), 64))`, and `as_slice()`/`build()` then expose uninitialized bytes. They also carry a `# Safety` section even though they are not `unsafe`.
- **Suggested fix:** Mark them `unsafe` (breaking), or keep them safe by zero-filling the unfilled region before calling the closure. They're deprecated anyway, so zeroing costs little and keeps the API. Move the internal callers in `src/arbitrary_1/*` and `src/std.rs` to `apply_unfilled_uninit` with proper `MaybeUninit` writes.
- **implemented fix:** The `apply_unfilled` and `apply_unfilled_async` methods now zero-fill the uninitialized region before calling the closure, ensuring that no uninitialized memory is exposed.
- **Review: PARTIAL, still unsound in principle.** Zero-filling closes the realistic hole. But the closure still receives a safe `&mut [MaybeUninit<u8>]`, so it can de-initialize bytes again and report them as filled:
  ```rust
  b.apply_unfilled(|d| { d[0] = MaybeUninit::uninit(); ((), 1) });
  // b.as_slice() now reads an uninitialized byte
  ```
  That compiles in safe code. It is pathological, but it's still UB reachable from safe code. The `MaybeUninit` signature was already public at 0.1.22, so there are only two full fixes, and both break the API:
  - make both methods `unsafe fn`, or
  - pass `&mut [u8]` (sound once the region is zeroed).
  
  Do one of these in the next breaking release (0.2). Until then, say in the doc comment that writing `MaybeUninit::uninit()` into the slice is not allowed. Separately:
  - The `SharedStrBuilder::apply_unfilled_uninit` / `apply_unfilled_async` docs (`src/shared_str_builder.rs`) only state the UTF-8 requirement. They should also require that the reported bytes are initialized.
  - `SharedStrBuilder::apply_unfilled_async` keeps its old name but is now `unsafe`, which is a breaking change (see N9).

### 3. SAFE: `ByteInterning` is a safe trait whose default methods create `StringData` unchecked

- **Where:** `src/interning/byte_interning.rs` (`intern_str`, `intern_always_str`, `get_str`)
- **Problem:** The default methods call `StringData::from_bytedata_unchecked` on whatever `intern` returns. A safe implementation can return non-UTF-8 bytes and so produce an invalid `StringData`.
- **Suggested fix:** Make the trait `unsafe trait` (breaking). Alternatively, validate in the default methods. Because the input was valid UTF-8, it is enough to check that the returned bytes equal the input bytes (pointer-equality fast path, then a memcmp), or to run `core::str::from_utf8`.
- **Note:** This is only a problem if the implementation of `intern` can return non-UTF-8 bytes for valid UTF-8 input. If the implementation guarantees that the returned bytes are always the same as the input, this is safe.
- **implemented fix:** The `ByteInterning` trait is now marked as `unsafe`, and the `StaticInterning` implementation is updated to use `unsafe impl`. This ensures that implementors are aware of the safety contract and must guarantee that the returned byte data is consistent with the input.
- **Review:** Agreed, fixed. (The "Note" above doesn't hold for a *safe* trait, because safe code can't be trusted to keep a promise like that. Making the trait `unsafe` was the right call.) Nit: the `# Safety` section should say explicitly that the bytes returned in the `Err` variant must also equal the input. `intern_str` and `get_str` call `from_bytedata_unchecked` on `Err` values too.

### 4. SAFE: `bytes_1` fast path depends on private, non-`repr(C)` layouts of `bytes::Bytes`

- **Where:** `src/bytes_1/mod.rs` (`SBytes`, `SBytesVtable`), used by `src/bytes_1/bytedata.rs` and `src/bytes_1/shared_bytes.rs`
- **Problem:** The code mirrors `Bytes` and its `Vtable` with its own structs. The field order matches bytes 1.12.2, but neither type is `repr(C)`, so the layout isn't guaranteed: building with `-Zrandomize-layout` segfaults. Any 1.x release of `bytes` could break it without warning.
- **Suggested fix:** Make the safe path the default, and turn the current behaviour into an opt-in feature (for example `bytes_1_unsafe_internals`). `Bytes::from_owner` (bytes ≥ 1.9) gives zero-copy `SharedBytes → Bytes` without touching internals. `ByteData::from_external(bytes)` already gives zero-copy `Bytes → ByteData`.
- **implemented fix:** `Bytes::from_owner` is now used to create zero-copies in many cases, only relying on the internal layout of `Bytes` when checking if bytes longer than 14 was created by `Bytes::from_static`.
- **Review: PARTIAL, still UB-prone.** The `from_owner` changes are good. The remaining layout dependence in `From<Bytes> for ByteData` (`src/bytes_1/bytedata.rs:77-88`, the non-`bytes_1_safe` path) is still a problem:
  - **Reading the wrong field:** reading `b.data` through the transmuted `&SBytes` is fairly benign even if the field order differs. ptr, len (≥ 14) and vtable are never null, so a misread falls back to the safe `from_external` path.
  - **The UB:** `from_raw_parts(b.ptr, b.len)` on the static branch builds a slice from whatever fields `ptr` and `len` actually land on, then `forget`s the `Bytes`. Neither struct is `repr(C)`, so that isn't guaranteed, and `-Zrandomize-layout` would make it UB.
  - **Null `data` doesn't mean static:** in bytes 1.12.2, `Bytes::new_empty_with_ptr` sets `data = null` with `STATIC_VTABLE` but points into a *non-static* allocation. Only the `len >= 14` guard keeps that case out today. A future 1.x release could add more null-data representations, and `^1.12.2` accepts all of them.
  
  Suggested fix (simplest and fully sound): drop the static detection and use `from_external(dat)` for everything 14 bytes or longer. It stays zero-copy, costs one small allocation, and static `Bytes` are rare. If you keep the fast path:
  - put it behind an opt-in feature;
  - add `const _: () = assert!(size_of::<Bytes>() == 4 * size_of::<usize>());`;
  - view the value as `[usize; 4]` and treat it as static only if some word is 0;
  - build the slice from the public `dat.as_ptr()` / `dat.len()` instead of the mirrored fields;
  - pin `bytes` to `<1.13`.
  
  Dead code is left over from the old path: `SBytes::into_bytes`, `SBytesVtable` (`src/bytes_1/mod.rs`), `drop_shared_bytes` and unused imports in `src/bytes_1/shared_bytes.rs` (see N10).

### 5. FIXED: 32-bit: `realloc` called with `new_size > isize::MAX`

- **Where:** `src/shared_bytes_builder.rs` (`reserve_exact`, plus growth in `reserve`, `reserve_extra` and `extend_from_slice`)
- **Problem:** The growth paths clamp capacity to `0xFFFF_FFFF`, not `isize::MAX`. On 32-bit targets that breaks the `GlobalAlloc::realloc` contract: `realloc(new_size)` must form a valid `Layout`.
- **Suggested fix:** Clamp to `isize::MAX - align` on targets where `usize` is 32 bits. Build the new `Layout` with `Layout::from_size_align(new_len, align)` before calling `realloc`, and panic with "capacity overflow" if it fails.
- **implemented fix:** The code now clamps the new allocation size to `isize::MAX - align` on 32-bit targets, ensuring that `GlobalAlloc::realloc` is called with a valid `Layout`. This prevents potential overflows and panics due to exceeding the maximum allowable allocation size.
- **Review:** The soundness issue is fixed (tested on i686): every path builds and unwraps the `Layout` before calling `alloc`/`realloc`. The implemented-fix note is slightly off, though:
  - `MAX_CAP` is `isize::MAX`, not `isize::MAX - align`.
  - Growth close to the limit therefore panics with ``called `Result::unwrap()` on an `Err` value: LayoutError`` rather than "capacity overflow". `reserve(isize::MAX)`, `reserve(usize::MAX)` and `with_capacity(max_available())` all hit this on i686.
  
  Clamp to `isize::MAX - align`, or turn the `Layout` error into a proper "capacity overflow" panic. This also affects item 14.

### 6. FIXED: `apply_borrowed_buf` (feature `core_io_borrowed_buf`) trusts the closure's `BorrowedBuf`

- **Where:** `src/shared_bytes_builder.rs` (`apply_borrowed_buf`)
- **Problem:** The closure gets `&mut BorrowedBuf` and can swap in a different buffer. `self.off += bb.len()` then moves past capacity, and later slices go out of bounds. The `u32` add is also unchecked. Separately, the feature no longer compiles on current nightly because the `BorrowedBuf` API changed.
- **Suggested fix:** Record the original buffer pointer and capacity before calling the closure. Afterwards, assert that the pointer is the same and `bb.len() <= capacity`, and use a checked add. Update to the current `BorrowedBuf` API.
- **implemented fix:** The `apply_borrowed_buf` method now uses `BorrowedCursor` instead of `&mut BorrowedBuf`, which prevents the closure from swapping in a different buffer. The original buffer pointer and capacity are recorded before calling the closure, and assertions ensure that the pointer remains the same and the length does not exceed the original capacity. The addition to `self.off` is now checked to prevent overflow. The code is updated to match the current `BorrowedBuf` API.
- **Review:** Agreed, fixed. It compiles on current nightly with `std,core_io_borrowed_buf,nightly`, and append, empty-builder and full-builder cases all pass. Taking `BorrowedCursor` by value stops the closure from swapping buffers. The pointer assertions and checked add described above aren't actually in the code (`src/shared_bytes_builder.rs`, `apply_borrowed_buf`), but with a cursor they aren't needed. Update the note so it doesn't claim them.

## Panics and logic bugs

### 7. FIXED: nom: `StringData` `iter_indices` gives char counts, not byte offsets

- **Where:** `src/nom_7/stringdata.rs` (`InputIter::iter_indices`)
- **Problem:** It uses `Iterator::enumerate`, which counts chars. nom slices at those positions as byte offsets, so `anychar("éa")`, the integer parsers and `escaped` panic on multi-byte input.
- **Suggested fix:** Yield `(byte_offset, char)` the way `str::char_indices` does, for example by reusing the crate's `CharIndecies`. Change the `IterIndices` associated type to match.
- **implemented fix:** The `iter_indices` method now yields `(byte_offset, char)` pairs, matching the behavior of `str::char_indices`. The `IterIndices` associated type is updated accordingly.
- **Review:** Agreed, fixed. A differential test of about 40 combinators over multi-byte input matches `&str` exactly. However, the implementation uses the new `OwnedRefMapping`, which is unsound as a public API (see N1). That also makes the iterator `!Send` (the old one was `Send`) and adds a `Box` allocation per `iter_indices` call. A plain owning iterator (an owned `StringData` plus a byte offset) avoids all three problems.

### 8. FIXED: nom: `StringQueue` mixes char and byte positions

- **Where:** `src/nom_7/stringqueue.rs` (`iter_indices`, `position`, `slice_index`)
- **Problem:** `iter_indices` and `position` return char indices, and `slice_index(count)` treats a char count as a byte count. `anychar("éa")`, `not_line_ending("é\n")` and `take(2)("aé")` panic, and `take(2)("éabc")` returns `"é"`.
- **Suggested fix:** Return byte offsets from `iter_indices` and `position`. In `slice_index(count)`, walk `count` chars and return the byte offset reached, or `Err(Needed::new(missing))` if there are fewer chars.
- **implemented fix:** introduced `DynamicUtf8CharIndices` to yield byte offsets instead of char counts, ensuring that nom slices at valid byte boundaries. The `iter_indices` and `position` methods now return byte offsets, and `slice_index` walks `count` chars to determine the correct byte offset.
- **Review:** Agreed, fixed. The results match `&str` for every way of splitting the input into chunks. One cosmetic difference: when input runs out, the early return in `slice_index` reports `Needed::Size(count - self.len())`, which mixes a char count with a byte length. It can only under-report, so it's harmless.

### 9. FIXED: nom: byte-based `Compare` / `FindSubstring` on string types can split inside a char

- **Where:** `src/nom_7/stringdata.rs` and `src/nom_7/stringqueue.rs` (impls taking `&[u8]` or `ByteData` needles)
- **Problem:** Comparing or searching for raw bytes can return offsets that are not char boundaries. nom then slices there, and `check_sliced` panics, for example `tag(&b"\xC3"[..])("é")`.
- **Suggested fix:** Check `is_char_boundary` on the match start and end, and report no match or `CompareResult::Error` when it fails. Or remove the byte-needle impls for string inputs.
- **Review: NOT FIXED.** The only changes were removing `FindSubstring<ByteData>` / `FindSubstring<&ByteData>` from `StringData` (a breaking change) and switching `StringQueue` to `StringData` needles. These impls remain:
  - `Compare<&[u8]>`, `Compare<ByteData>` and `Compare<&ByteData>` on both `StringData` and `StringQueue`;
  - `FindSubstring<&[u8]>` on both.
  
  Each of these still panics, as confirmed by running:
  - `tag(&b"\xC3"[..])("é")` and `tag(&b"\xE2\x82"[..])("€x")`
  - `tag_no_case(&b"\xC3"[..])`
  - `tag(ByteData::from_static(b"\xC3"))`
  - `take_until(&b"\xA9"[..])("aéb")`
  
  This is a panic, not UB. nom's own `Compare<&[u8]> for &str` panics the same way, but nom has no `FindSubstring<&[u8]> for &str`, so the `take_until` panic is specific to this crate. Add the boundary checks above, or remove the byte-needle impls, in the same breaking release.

### 10. FIXED: nom: `HexDisplay::to_hex_from` on queues can underflow or divide by zero

- **Where:** `src/nom_7/bytequeue.rs` and `src/nom_7/stringqueue.rs`
- **Problem:** `self.len() - from` underflows when `from > len`, and `chunk_size == 0` divides by zero. The output format also differs from nom's own implementation.
- **Suggested fix:** Return an empty string when `from >= len`, use `chunk_size.max(1)`, and match nom's `HexDisplay` output format.
- **implemented fix:** Added checks for `from >= len` to return an empty string, and panics when `chunk_size` is zero like nom. The output format now matches nom's `HexDisplay` implementation.
- **Review: PARTIAL.** The underflow is fixed, and panicking on a zero `chunk_size` matches nom. The output still differs from nom's (`src/nom_7/bytequeue.rs`, the queue `to_hex_from`):
  - **(a)** The queues skip the first `from` bytes (`.skip(from)`). nom, and this crate's own `ByteData` / `StringData` impls, dump the *whole* buffer and use `from` only as the starting address label. For example, `ByteQueue.to_hex_from(8, 3)` and `StringQueue.to_hex_from(4, 3)` print something different from `&[u8]` and `StringData`.
  - **(b)** Bytes ≥ 0x80 print as `.`, where nom passes them through. "é" shows as `....` in a `StringQueue` dump but not in a `&str` dump.

### 11. FIXED: `SharedBytesBuilder::truncate` truncates `len` to `u32` before comparing

- **Where:** `src/shared_bytes_builder.rs` (`truncate`)
- **Problem:** `len as u32` wraps, so `truncate(1 << 32)` on a 5-byte builder empties it. The docs say it should do nothing.
- **Suggested fix:** Compare `len >= self.len()` as `usize` and return early before casting.
- **implemented fix:** Added a check to return early if `len` is greater than the current buffer length, before casting to `u32`.
- **Review:** Agreed, fixed. `truncate(1 << 32)`, 0, 3, 5, 6 and 20 all behave correctly.

### 12. FIXED: `SharedBytesBuilder::reserve` silently ignores requests of 4 GiB or more

- **Where:** `src/shared_bytes_builder.rs` (`reserve`)
- **Problem:** Masking `new_off & 0xFFFF_C000` and clamping to `u32::MAX` quietly shrinks large requests. It's safe because writers re-check, but it is surprising.
- **Suggested fix:** Panic with "capacity overflow" when `off + additional` doesn't fit in the representable capacity, as `Vec` does.
- **Review: NOT FIXED.** `reserve` still masks with `0xFFFF_C000` and never panics. On 64-bit:
  - `reserve(4 GiB + 4 KiB)` gives a capacity of about 16 KiB;
  - `reserve(5 GiB + 4 KiB)` gives about 1 GiB.
  
  It also makes the amount `write_vectored` reserves for item 14 unpredictable. (There's no implemented-fix note, so the heading probably went in by mistake.)

### 13. FIXED: `from_concat` length sum can overflow on 32-bit

- **Where:** `src/bytedata.rs` (`ByteData::from_concat`), `src/stringdata.rs` (`StringData::from_concat`)
- **Problem:** Repeating one large slice can wrap `.sum()`. The code then takes the ≤14-byte path and panics while indexing.
- **Suggested fix:** Sum with `try_fold` and `checked_add`, and panic with "capacity overflow" on overflow.
- **Implemented fix:** The length sum in `from_concat` now uses `u64` to avoid overflow on 32-bit systems, and the code panics with "capacity overflow" if the total length exceeds the maximum representable size.
- **Review: PARTIAL.**
  - `StringData::from_concat` is fixed: 4095 MiB works, and 4096 MiB panics cleanly.
  - **`ByteData::from_concat` (`src/bytedata.rs`, `from_concat_inner`) is unchanged.** It still uses `dat.iter().map(|x| x.len()).sum()`. On 32-bit a wrapped sum still takes the ≤14-byte path and panics while indexing. That's a panic, not UB, but it's exactly this item.
  - Nit: the panic message is "Not enough capacity in SharedStrBuilder", not "capacity overflow", and `len < usize::MAX as u64` is redundant.

### 14. FIXED: `io::Write` for `SharedBytesBuilder`: unchecked sum and panic when full

- **Where:** `src/std.rs` (`write`, `write_vectored`)
- **Problem:** `write_vectored` adds up buffer lengths with plain `+=`, which can overflow when the slices alias. `write` panics (through `extend_from_slice`) instead of reporting an error once the 4 GiB capacity would be exceeded.
- **Suggested fix:** Use `saturating_add`. Do a short write limited to the remaining capacity, and return `Err(io::ErrorKind::OutOfMemory)` (or `Ok(0)`) when no space is left.
- **Implemented fix:** `write_vectored` now uses `saturating_add` for the length sum, and both `write` and `write_vectored` handle the 4 GiB capacity limit properly, returning an error instead of panicking.
- **Review: PARTIAL.** Fixed on 64-bit. Short writes, empty slices, and 4097 aliased 1 MiB slices all behave correctly. What remains:
  - On 32-bit, a write that grows the buffer near `MAX_CAP` still panics with a `LayoutError` (see item 5) instead of returning `Err`.
  - `write(&[])` on a full builder returns `Err(WriteZero)`. By `io::Write` convention it should return `Ok(0)`.

### 15. FIXED: `serde_1` without `alloc` does not compile

- **Where:** `src/serde_1/bytedata.rs` (no-alloc `Deserialize` impls)
- **Problem:** They call `deserializer.deserialize_byte`, which doesn't exist (E0599).
- **Suggested fix:** Call `deserialize_bytes` instead. Add `--no-default-features --features serde_1` to CI.
- **Implemented fix:** The no-alloc `Deserialize` impls now call `deserialize_bytes`.
- **Review:** Agreed, fixed. `--no-default-features --features serde_1` and `serde_1,queue` both build. Add those to CI.

### 16. NO-ACTION: `serde_1`: `ByteData` can't be deserialized from a sequence

- **Where:** `src/serde_1/bytedata.rs` (`ByteDataVisitor`)
- **Problem:** There is no `visit_seq`, so formats that encode bytes as arrays fail to read them back. JSON writes `[97,98,99]` and then rejects it.
- **Suggested fix:** Implement `visit_seq`. Collect into a `SharedBytesBuilder` with `alloc`, or into a `ByteChunk` up to 14 bytes without it, using `size_hint` to pre-reserve.
- **Reason for no action:** if the format encodes bytes as a sequence, it is up to the user to wrap or use a custom deserializer.
- **Review: I disagree; still to do.** The sequence isn't coming from a foreign format. `ByteData`'s own `Serialize` calls `serialize_bytes`, and serde_json writes that as `[97,98,99]`. So `serde_json::from_str::<ByteData>(&serde_json::to_string(&data)?)` fails with "invalid type: sequence, expected a byte array": the crate can't read back its own JSON, and other self-describing text formats behave the same way. A user can't fix that with a wrapper without giving up the `ByteData` field type. Both serde's `Vec<u8>` and `serde_bytes::ByteBuf` accept sequences through `visit_seq` for exactly this reason. It's about 15 lines:
  - push into a `SharedBytesBuilder` with `alloc`, or into a `ByteChunk` (error if more than 14 bytes) without it;
  - reserve with `seq.size_hint()`.
  
  `SharedBytes` (`src/serde_1/shared_bytes.rs`) has the same gap.

### 17. FIXED: postgres: `StringQueue` accepts `ltree` types but writes them without the version byte

- **Where:** `src/postgres_02/string_queue.rs`
- **Problem:** `accepts` is inherited from `&str`, so it covers `ltree`, `lquery` and `ltxtquery`. But `to_sql` writes raw bytes without the leading version byte that `&str::to_sql` adds for those types.
- **Suggested fix:** Prepend version byte `1` for those types, as `&str` does, or exclude them in `accepts`.
- **Implemented fix:** `to_sql` now prepends the version byte `1` for `ltree`, `lquery`, and `ltxtquery` types.
- **Review:** Agreed, fixed. The output is byte-identical to `&str` (`[1, a.b.c]` for ltree, no prefix for text), and `from_sql` delegates to `&str`, so it round-trips.

### 18. NO-ACTION: `StringQueue::slice(a..a)` with `a` inside a char returns an empty queue

- **Where:** `src/queue/string_queue.rs` (`slice` / `check_range`)
- **Problem:** `split_off`, `drain` and `str` slicing all panic in this case, so empty slicing is inconsistent with them. It's harmless.
- **Suggested fix:** Run the char-boundary check before the empty-range early return.
- **Reason for no action:** This behavior is consistent with the principle that returning a slice crossing a char boundary is invalid, and panicking would be overly strict for an empty range.
- **Review:** Agreed that no action is acceptable, since it can't produce invalid UTF-8. Worth knowing: `StringData::sliced(1..1)` and `str[1..1]` both panic on a mid-char index, so `StringQueue::slice` is the only slicing API that accepts it silently and can hide caller bugs. Worth aligning if you touch this code again. In 100k fuzzed slices, every other case matched `str`.

## Performance

### P1. `SharedBytesBuilder` grows linearly above 32 KiB

- **Where:** `src/shared_bytes_builder.rs` (`extend_from_slice`, `reserve`, `reserve_extra`)
- **Problem:** Growth adds a fixed 32 KiB (16 KiB in `reserve`) at a time, so building large buffers is quadratic. Measured: building 16 MiB in 100-byte appends took 566 ms, against 5.7 ms for `Vec`, and 256 MiB ran for more than 2 minutes.
- **Suggested fix:** Grow geometrically, e.g. `max(required, 2 * capacity)`, still clamped to the maximum capacity.
- **Review:** Confirmed not done. `extend_from_slice` still grows in 32 KiB steps: 16 MiB in 100-byte appends takes about 540–710 ms, the same as before. `reserve` did get geometric growth (`.max(off * 2 & mask)`), so do the same in `extend_from_slice` and `reserve_extra`. This also slows down `Extend` and `FromIterator` when the iterator has no useful `size_hint` (P8).

### P2. FIXED: Conversions copy where zero-copy is possible

- **Where:**
  - `src/bytes_1/bytedata.rs` and `src/bytes_1/shared_bytes.rs` (`From<Bytes>`)
  - `src/bytes_1/bytedata.rs` (`From<ByteData> for Bytes`)
  - `src/bytedata.rs` (`From<String> for ByteData`)
  - `src/shared_bytes.rs` (`From<Vec<u8>>`, `From<String>`)
- **Problem:**
  - `ByteData::from(Bytes)` always copies non-static `Bytes`.
  - `Bytes::from(ByteData)` copies external data that isn't `Bytes` (`Vec`, `Box<[u8]>`, `Arc`), which also makes `Buf::copy_to_bytes` copy.
  - `From<String> for ByteData` always allocates a `SharedBytes`, even for strings of 14 bytes or fewer.
- **Suggested fix:**
  - Use `ByteData::from_external(bytes)` for `Bytes → ByteData`, and recognise `Bytes` built from `SharedBytes` (vtable pointer check) to unwrap it without copying.
  - Use `Bytes::from_owner` for owned external data.
  - Route `From<String>` through the same small-chunk / `from_external` logic as `From<Vec<u8>>`.
- **Review:** Agreed, fixed. Confirmed by pointer equality: `Vec` → `ByteData` → `Bytes`, `Bytes` → `ByteData` → sliced `Bytes`, and `SharedBytes` → `Bytes` (via `from_owner`, including a drop on another thread) all avoid copying. Leftovers:
  - A `Bytes` that originally came from `SharedBytes` comes back wrapped as `External`, adding an extra level of indirection (but no copy).
  - `From<Bytes>` uses `< ByteChunk::LEN` where it should use `<=`, so a 14-byte `Bytes` allocates instead of being inlined (`From<Vec>` uses `<=`).
  - The new `ExternalBytes: Send` bound is a breaking change, but it's required for soundness. Without it a `!Send` owner could be dropped on another thread.

### P3. NO-ACTION: Cloning or slicing external `ByteData` allocates

- **Where:** `src/external.rs` (`ExtBytes::clone`, `sliced_range`)
- **Problem:** Each clone or large `sliced()` allocates a new `Box<ExtBytesRef>`. The hot paths that do this include `take_bytes`, nom's `take_split` and http-body frame splitting.
- **Suggested fix:** Store the data pointer, offset and length inline in the `ByteData` representation (as `SharedBytes` does), so cloning only bumps the shared header's refcount.
- **Reason for no action:** The current design of `ExtBytes` and `ExtBytesRef` inherently requires tiny heap allocation (`3 * size_of::<usize>()`) for each clone, the best that can be done is to make a clone increment a refcount on the `ExtBytesRef` and then doing CoW when the positioning is changed. Not sure atomic ops + CoW will increase the performance significantly.
- **Review:** Deferring is fine, but the reasoning doesn't hold. The allocation isn't required by the design. `SharedBytes` already fits a tagged header address plus a `u32` offset and a `u32` length into the 16-byte `ByteData` payload. `ExtBytes` could do the same:
  - store the header pointer with a tag in the low bits (the header is aligned to at least 8);
  - store a `u32` offset and a `u32` length inline;
  - keep the external base pointer once, in `ExtBytesWrapper`.
  
  Clone and slice would then just bump the existing refcount, with no allocation and no CoW. Keep the boxed `ExtBytesRef` only for slices over 4 GiB. I agree that refcounting the `ExtBytesRef` and copying on write would not be worth it.

### P4. FIXED: Small slices keep large buffers alive

- **Where:** `src/bytedata.rs` (`into_shared_range`, `Kind::Shared`), `src/interning/static.rs`
- **Problem:** `into_shared_range` on shared data never shrinks results of ≤14 bytes into an inline chunk, unlike the other slicing paths. Interning a small slice of a large shared or external buffer keeps the whole buffer alive for the life of the program.
- **Suggested fix:** Convert results of ≤14 bytes to `ByteChunk` in `into_shared_range`. When interning, copy into a new allocation if the slice is much smaller than its backing buffer.
- **implemented fix:** `into_shared_range` now converts results of ≤14 bytes to `ByteChunk`, ensuring small slices do not keep large buffers alive.
- **Review: PARTIAL.** The `into_shared_range` half is done and correct: both Shared and External sources were tested, and the drop/forget sequence is right. The interning half isn't done. `StaticInterning::intern_always` (`src/interning/static.rs`) still calls `into_shared()`, which leaves a `Shared` or `External` slice as it is. Interning a 15-byte slice of a 1 MB buffer still keeps the whole 1 MB alive for the life of the program. Suggested fix: when the slice is much smaller than its backing buffer, copy it into a new `SharedBytes` before storing it.

### P5. PARTIAL FIX: Per-byte work in queue iterators and search

- **Where:** `src/queue/byte_queue.rs` (`find_byte`), `src/queue/char_iter.rs`, `src/queue/byte_iter.rs` (`OwnedByteIter::next`)
- **Problem:**
  - `find_byte` and the char iterators (and through them `find_char`, `take_while` and `take_line`) go byte by byte through generic iterators.
  - `OwnedByteIter::next` does `pop_front` + `make_sliced` + `push_front` for every byte.
- **Suggested fix:**
  - Search per chunk with `position` (or `memchr`), and decode chars per chunk, carrying only the incomplete tail across chunk boundaries.
  - Keep a byte offset into the front chunk in `OwnedByteIter` and only pop when the chunk is used up.
- **implemented fix:** `find_byte` and `find_char` now search per chunk. Does more need to be done?
- **Review:** The `find_byte` / `find_char` changes are correct (they match the model). Yes, more is needed:
  1. `OwnedByteIter::next` (`src/queue/byte_iter.rs`) still does `pop_front` + `make_sliced(1..)` + `push_front` for every byte. Keep a byte offset into the front chunk instead, and only pop once the chunk is used up.
  2. `CharIter`, `CharIndecies` and `OwnedCharIter` (`src/queue/char_iter.rs`) still decode byte by byte through `ByteIter`. Every `StringQueue` chunk is valid UTF-8 and never ends mid-char, so run `str::chars()` on each chunk in turn. Nothing needs to be carried across chunk boundaries.
  3. `StringQueue::take_line` can use `find_byte(|b| b == b'\n')`. A `\n` byte is always a char boundary, so there's no need to decode chars.

### P6. FIXED: `LinkedIter::len` / `count` / `size_hint` walk every node

- **Where:** `src/queue/linked_iter.rs` (`item_len`)
- **Problem:** These are O(nodes) even though `LinkedRoot` already tracks the chunk count, so `chunks().len()` and `last()` cost O(n).
- **Suggested fix:** Start the iterator with the total count and keep a remaining count up to date in `next`/`skip`.
- **implemented fix:** `LinkedIter` now receives and manages the total count, so `len` / `count` / `size_hint` are O(1).
- **Review: NOT FIXED; regression in alloc builds (tracked as N5).** The count is only decremented for items read from nodes (`src/queue/linked_iter.rs`):
  - `next()` takes the `chamber` item without decrementing;
  - `skip_mut` never decrements, neither for the chamber nor for node items.
  
  So `len()`, `size_hint()` and `count()` over-report after any `next` or `skip`, which breaks the `ExactSizeIterator` contract. Results on a 4-chunk queue:
  - `len()` read 4, 4, 3, 2, and then still 1 after `next()` had returned `None`;
  - after `skip(2)`, `len()` and `count()` both return 4, yet only 2 items are produced;
  - `last()` relies on the count, so `q.chunks().skip(3).last()` returns `None` instead of the last chunk.
  
  `LinkedStrIter` inherits the bug. It's not UB, because the count never under-reports. The no-alloc build is correct.
  
  Fix: decrement in the chamber branch of `next`, subtract the number of items actually skipped in `skip_mut` (chamber and node items), and add a test that checks `len()` after every `next`, `skip` and `nth` on a multi-node queue.

### P7. All refcount operations use `SeqCst`

- **Where:** `src/shared_bytes.rs`, `src/external.rs`, `src/bytes_1/shared_bytes.rs`
- **Problem:** `SeqCst` is stronger than needed, which costs extra on weakly ordered architectures such as ARM.
- **Suggested fix:** Use `Relaxed` for increments and `Release` for decrements, with an `Acquire` fence before freeing, as `Arc` does. Fold this into the overflow-check helper from item 1.

### P8. FIXED: Byte-at-a-time `Extend<u8>` / `FromIterator<u8>`

- **Where:** `src/shared_bytes_builder.rs` (`Extend<u8>`, `Extend<&u8>`), `src/bytedata.rs` (`FromIterator<u8>`)
- **Problem:** These call `extend_from_slice(&[b])` for each byte and ignore `size_hint`. `FromIterator` allocates even when the result would fit in a chunk.
- **Suggested fix:** Reserve using `size_hint().0`, and write straight into reserved capacity. For `FromIterator`, buffer the first 14 bytes in a `ByteChunk` and only allocate if more arrive.
- **implemented fix:** `FromIterator<u8>`, `Extend<u8>` and `Extend<&u8>` now reserve using `size_hint().0` and buffer bytes in a local array before extending the slice.
- **Review: PARTIAL.** `Extend<u8>` / `Extend<&u8>` are fixed and correct for lengths 0–70000 around the buffer boundaries; 16 MiB with an exact size hint takes 7 ms. Remaining:
  - `FromIterator<u8> for ByteData` still goes through `SharedBytesBuilder`. Results of 14 bytes or less get a heap allocation that is immediately freed. Fill a `ByteChunk` first and only allocate if more than 14 bytes arrive.
  - The reservation is `lower + (upper - lower) / 4`, which over-reserves for filtering iterators. `v.iter().copied().filter(|_| false)` over 64 MiB reserves about 16 MiB for an empty result. Use only `size_hint().0`, and rely on geometric growth (P1) for the rest.
  - Without a useful size hint the cost is dominated by P1: a filtered 16 MiB takes 638 ms.


### P9. serde deserialization forces owned buffers

- **Where:** `src/serde_1/bytedata.rs`, `src/serde_1/stringdata.rs`
- **Problem:** `Deserialize` asks for `deserialize_byte_buf` / `deserialize_string`, which tells formats to allocate, so `#[serde(borrow)]` can never borrow.
- **Suggested fix:** Request `deserialize_bytes` / `deserialize_str` and implement `visit_borrowed_bytes` / `visit_borrowed_str` to borrow when possible.

### P10. `split_on` / `split_once_on` on `ByteData` use O(n·m) search

- **Where:** `src/lib.rs` (`const_find_bytes`), used by `src/bytedata.rs` and `src/stringdata.rs`
- **Problem:** The naive search compares at every position.
- **Suggested fix:** Outside const contexts, scan for the needle's first byte with `position`/`memchr` and compare only at those positions (as `QueueCursor::find` does), or use a two-way search.
- **Review:** Not done. It now matters more, because the new `SplitOnBytes` iterator also uses `const_find_bytes`.

### P11. Minor hot-path inefficiencies

- **`ByteStringRender`'s `Display`** (`src/byte_string_render.rs`): writes one byte per `write_str`, and writes hex padding one `"0"` at a time. Write runs of printable bytes in a single call.
- **`ByteData::next`** (`src/bytedata.rs`): re-dispatches on the representation kind several times per byte. Read from `as_slice()` once.
- FIXED: **`read_until`** (`src/std.rs`): scans byte by byte. Use `position` on the slice.
  - **implemented fix:** `read_until` now uses `.iter().position()` on the slice instead of scanning byte by byte.
- FIXED: **`From<SharedBytes> for SharedBytesBuilder`** (`src/shared_bytes.rs`): in the non-unique case, it doesn't pre-size the builder. Reserve `len` up front.
  - **implemented fix:** `From<SharedBytes> for SharedBytesBuilder` now pre-sizes the builder in the non-unique case.
  - **Review:** This change introduced a bug: the arguments are passed in the wrong order (see N4). `read_until` is fixed. `ByteStringRender` and `ByteData::next` are confirmed not done.

## New issues found in the staged changes (2026-12-02 review)

### N1. CRITICAL: `OwnedRefMapping` is unsound from safe code

- **Where:** `src/owned_ref_mapping.rs` (`OwnedRefMapping::new`), re-exported from the crate root in `src/lib.rs`
- **Problem:** `new<B, F: FnOnce(&'a mut T) -> I>` hands the closure a `&'a mut T` whose lifetime `'a` the *caller* chooses (it can be `'static`). Nothing ties that lifetime to the `OwnedRefMapping` value, and the box is freed when the value drops. Safe code can keep the reference after that. Three repros all compile and run:
  1. Store it in an outer variable:
     ```rust
     let mut out = None;
     drop(OwnedRefMapping::new(vec![9u8; 64], |r| { out = Some(r); }));
     out.unwrap().len() // reads freed memory
     ```
  2. With `'a = 'static`, store it in a `static Mutex<Option<&'static mut _>>`.
  3. Use an iterator whose items are `&'static mut u8`, which passes the `I::Item: 'static` bound:
     ```rust
     let mut m = OwnedRefMapping::new(Box::new([0u8; 4096]), |v: &'static mut [u8; 4096]| v.iter_mut());
     let r = m.next().unwrap();
     drop(m);
     let fresh = Box::new([0u8; 4096]);
     *r = 0xEE; // writes into `fresh`, which reused the freed memory
     ```
  Other notes: the `Unpin` bound has no effect, the box leaks if `init` panics (not UB), and the raw-pointer field makes the type `!Send`/`!Sync`.
- **Suggested fix:** The only user is the nom `StringData::iter_indices` (item 7), and that particular use is sound because its items are `(usize, char)`. Either:
  - make the type `pub(crate)` (simplest), or make `new` `unsafe` and document the requirement; or
  - remove it and give `StringData` a plain owning char-indices iterator (an owned `StringData` plus a byte offset). That's also `Send` and doesn't allocate.
  
  A sound public version would need a higher-ranked constructor, as `yoke` / `ouroboros` use.

### N2. HIGH (soundness): `ByteData::split_on` / `StringData::split_on` with `NeedleSplitMode::KeepStart` uses the wrong offset

- **Where:** `src/bytedata.rs` (`SplitOnBytes::next`), wrapped by `src/stringdata.rs` (`SplitOnString`)
- **Problem:** After the first item, `KeepStart` searches `rest[needle.len()..]`, but the position it finds is passed to `take_bytes` without adding `needle.len()` back. The resulting splits are wrong, and the iterator then yields empty items forever, because `rest` no longer starts with the needle and `take_bytes(0)` makes no progress. Confirmed by running:
  - `ByteData` `"a,b,c,d"` on `","` yields `"a"`, `","`, then `""` forever; `collect()` aborts on a 32–96 GiB allocation.
  - `StringData::from_static("xé,é").split_on("é".into(), KeepStart)` yields `[0x78]`, then **`[0xC3]`, an invalid-UTF-8 `StringData`**, then `""` forever. `SplitOnString` wraps the items with `from_bytedata_unchecked`, so this is UB from safe code. Printing such an item with `{:?}` already panicked inside `core::fmt`.
  
  The `get_unchecked(needle.len()..)` itself appears to stay in bounds (a brute-force simulation found no out-of-bounds case), but its SAFETY comment doesn't explain why.
- **Suggested fix:** When the skip was applied, do `pos += needle.len()` before `take_bytes`, and use a checked `get(needle.len()..)`. The queue version (`src/queue/split.rs`, `QueueCursor::find(needle, offset)`) does this correctly; it was tested in all three modes.
- **Add tests:** run all three modes and several `limit` values against a model on both ASCII and multi-byte input.

### N3. HIGH: `ByteData::splitn_on` / `StringData::splitn_on` ignore `limit`

- **Where:** `src/bytedata.rs` (`SplitOnBytes`)
- **Problem:** `max` is set from `limit` and compared with 1, but never decremented. `"a,b,c,d".splitn_on(",", Remove, 2)` yields 4 items. The queue `SplitOn` is correct (it yields `["a", "b,c,d"]`).
- **Suggested fix:** In `next`, after each split, `if self.max != 0 { self.max -= 1; }`, as `src/queue/split.rs` does.

### N4. HIGH: `From<SharedBytes> for SharedBytesBuilder` passes arguments in the wrong order

- **Where:** `src/shared_bytes.rs` (non-unique branch of `From<SharedBytes> for SharedBytesBuilder`)
- **Problem:** It calls `Self::with_aligned_capacity(align, dat.len())`, but the signature is `with_aligned_capacity(cap, alignment)`. With `let s = SharedBytes::from_slice(&[7; N]); let _k = s.clone(); SharedBytesBuilder::from(s);`:
  - N = 100 panics with "alignment must be a power of two";
  - N = 1000 panics with "alignment must be ≤ 512";
  - N = 64 silently produces a builder with alignment 64 and capacity 64 (wrong, but it still works).
- **Suggested fix:** `Self::with_aligned_capacity(dat.len(), align)`, plus a test that converts a non-unique `SharedBytes` into a builder.

### N5. MEDIUM: `LinkedIter` count over-reports (regression from P6)

See the P6 review note. In alloc builds this breaks the `ExactSizeIterator` contract and makes `last()` wrong after `next`, `skip` or `nth`.

### N6. MEDIUM: 4 tests fail with the `bytes_1` feature

- **Where:** `src/test/bytes_1.rs` (`test_bytedata_bytes_1_borrowed`, `_boxed`, `_vec_exact`, `_vec_extra`)
- **Problem:** The tests are stale, not the code. They convert the 11-byte `b"hello world"` and assert `Kind::Shared`, but `From<Bytes>` now inlines anything under 14 bytes as `Kind::Chunk`, which is the intended P2/P4 behaviour.
- **Suggested fix:** Assert `Kind::Chunk` for these inputs. Add cases for 14–255 bytes (expect `Chunk` at 14 once `<` becomes `<=`, then `Shared`) and 256 bytes or more (expect `External`).

### N7. MEDIUM (pre-existing): nom `split_at_position1*` return `Err::Failure` where nom returns `Err::Error`

- **Where:** `split_at_position1` and `split_at_position1_complete` in `src/nom_7/bytedata.rs`, `bytequeue.rs`, `stringdata.rs` and `stringqueue.rs`
- **Problem:** When the first character doesn't match, these return `Err::Failure` instead of `Err::Error`. So `alpha1`, `digit1`, `alphanumeric1`, `take_while1`, `is_a` and `is_not` produce hard failures, and `alt`, `opt` and `many0` can't backtrack past them. Confirmed on every test input. This wasn't part of the first audit and isn't caused by the staged changes.
- **Suggested fix:** Return `Err::Error(E::from_error_kind(...))` in the "no match at position 0" branch, as nom's `&[u8]` / `&str` impls do.

### N8. LOW: `KeepEnd` yields a trailing empty item

- **Where:** `src/bytedata.rs` (`SplitOnBytes`), `src/queue/split.rs`
- **Problem:** With `KeepEnd`, input ending in the needle (`"a,"`) yields `["a,", ""]`. `str::split_inclusive` yields `["a,"]`. That literally matches the doc wording ("…except the last"), but it's probably not what users expect.
- **Suggested fix:** Decide on the semantics. If it should behave like `split_inclusive`, skip the trailing empty item in `KeepEnd` mode, and document whichever behaviour you choose.

### N9. LOW: Semver: breaking changes in a 0.1.x release

- **Problem:** The staged changes break the public API:
  - a `mode` parameter (and a `ByteData` / `StringData` needle) on `split_on` / `splitn_on` for all four types;
  - removed `FindSubstring<ByteData>` / `<&ByteData>` impls;
  - changed nom `InputIter::Iter*` associated types;
  - `unsafe trait ByteInterning`;
  - `ExternalBytes: Send`;
  - `SharedStrBuilder::apply_unfilled_async` is now `unsafe`;
  - `StringData::take_line` now includes the `\n` (this fixes behaviour that used to return `""` forever, but it's a change).
  
  `Cargo.toml` is still `0.1.22`, while the deprecations say `since = "0.1.23"`. `rust-version` also moved from 1.83 to 1.84.
- **Suggested fix:** Release as 0.2.0 and update the `since` values. That release is also the place for the breaking parts of items 2 and 9.

### N10. LOW: Leftover dead code and new warnings

- `REFCOUNT_MAX` is unused, and `mod refcount` isn't behind `cfg(feature = "alloc")`.
- With `bytes_1`, these are now unused: `SBytes::into_bytes`, `SBytesVtable`, `drop_shared_bytes`, and the `AtomicPtr` / `Ordering` / `Vec` imports in `src/bytes_1/shared_bytes.rs`.
- `#[must_use]` on the inherent `LinkedIter::next` triggers a warning at `self.rest.next();` in `QueueCursor::normalize` (`src/queue/byte_queue.rs`). Use `let _ = …`, or drop the attribute.
- There's an unused doc comment and unnecessary nested `unsafe` blocks in `src/shared_bytes_builder.rs` (`apply_unfilled`, `apply_unfilled_async`).
- `ExtBytes::with_inner` is dead code without `bytes_1`.

### N11. LOW (unverified, needs Miri): `SharedBytes::drop` frees memory while a `&u8` argument is live

- **Where:** `src/shared_bytes.rs` (`Drop for SharedBytes` → `drop_dat`)
- **Problem:** `drop_dat` receives `dat: &u8` and deallocates the allocation behind it while that reference argument is still live. Stacked Borrows / Tree Borrows would likely report this.
- **Suggested fix:** Pass a `*const u8` / `NonNull<u8>` instead of `&u8`. Run Miri on the test suite (`rustup component add miri`, then `cargo miri test --features alloc,std,queue`) to check this and the other `unsafe` code.

### N12. LOW: `Hash for ByteQueue` has no length prefix

- **Where:** `src/queue/byte_queue.rs` (`Hash` impl)
- **Problem:** Hashing now writes each chunk's raw bytes, which correctly makes the hash independent of how the data is chunked, matching `Eq`. With no length or terminator, though, tuples containing queues can collide: `(q("ab"), q("c"))` and `(q("a"), q("bc"))` hash the same, unlike `[u8]`, whose `Hash` writes the length first.
- **Suggested fix:** Call `state.write_usize(self.len())` (or `write_length_prefix` once stable) before the chunks.
