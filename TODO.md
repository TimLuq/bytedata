# TODO

Open findings from the soundness/performance audit (2026-12). Ordered by severity within each section.

## Review status (2026-12-03, third review)

Items where the review disagrees with the heading have a **Review (3rd)** note. New problems are N13–N18 at the end. Small fixes made during this review are listed under "Fixes applied during the third review" just below.

- **Fixed (agreed):** 1, 3, 4, 5, 6, 7, 8, 11, 12, 13, 14, 15, 16, 17, P2, P4, P6 / N5, P8, P9, N1, N2, N3, N4, N6, N7, N8, N11
  - The third review applied small fixes to 5, 14, 16, P4 and N8 (listed below).
- **No action (agreed):** 18, N9, N14 (checked, not an issue)
- **Still to do:**
  - Soundness: N13 (Miri: `drop_ref`), 2 (remaining hole, docs only until 0.2)
  - Bugs: 9, 10, N16, N18
  - Performance: P1, P3 (leftovers), P5 (leftovers), P7 (decrement ordering), P10 (worst case), P11 (`ByteStringRender`, `ByteData::next`)
  - Low priority / housekeeping: N10, N12, N15, N17

**Test status:**
- `cargo test` passes with all features, with `--no-default-features --features queue`, and with `bytes_1_unsafe`.
- Every feature combination tried builds, including no-alloc, no-queue and nightly `core_io_borrowed_buf`. Several of these did not build before this review's fixes.
- `cargo miri test --lib` (with `MIRIFLAGS=-Zmiri-permissive-provenance`) has one failure left: `external::test::test_bytedata_ext_vec`, which is N13.

### Why Miri failed when the normal tests passed

Most of the Miri errors were Stacked Borrows violations, not crashes. The code took a raw pointer from a `&`/`&mut` reference, used the parent reference again (which invalidates the raw pointer under the aliasing model), then wrote or freed memory through the stale pointer. The compiled code happens to do the right thing, so normal tests pass, but the optimiser may legally assume these accesses don't happen.

One bug was real on any allocator: `ByteData::kind()` checked 4 tag bits for `ExternalInline`, but only 2 are tag bits. Miri's allocator often returns 8- or 16-aligned addresses, so bit 2 or 3 of the header pointer could be set, the kind was misdetected, and the program aborted or read garbage. A native allocator that hands out such addresses for this header size triggers it too.

### Fixes applied during the third review (unstaged, please review)

Each is one or two lines:

- **`src/bytedata.rs` `kind()`:** `base_kind & 0b11 == KIND_EXT_BYTES_INLINE`. Only the low two bits are the tag; bits 2–3 belong to the 4-aligned header pointer. This was the misdetection described above.
- **`src/external/inline.rs` `dat()`:** returns a raw pointer built from `u64::from_le(self.dat) & !3`. It used to apply `.to_le()` after masking, which gives the wrong address on big-endian, and it built a `&` reference first (Miri: SB).
- **`src/byte_chunk.rs` `slice()`:** both the source and the destination pointer now come from one `as_mut_ptr()` (Miri: SB, the copy went through a pointer derived from a shared borrow).
- **`src/queue/linked_root.rs`** `append`, `push_back_alloc`, `push_front_alloc`, `pop_back`, `pop_front`: the code read the neighbour links through stale `&mut` borrows, and writes now go through the node pointer (Miri: SB).
- **`src/bytedata.rs` `make_shared` (P4):** `len < (md.alloc_len() >> 3)`. The comparison had the wrong operand, so the "much smaller than its backing buffer" check never triggered.
- **`src/shared_bytes_builder.rs` `MAX_CAP` (item 5):** `isize::MAX as usize - 511` on targets with 32-bit or smaller `isize`. Rounding up to the largest alignment (512) can no longer produce an invalid `Layout`, so the `LayoutError` unwrap panic is gone.
- **`src/std.rs` `write_vectored` (item 14):** `self.reserve(len.min(self.max_available()))`. Without the clamp, a vectored write of more than the remaining capacity panicked in `reserve` instead of doing a short write.
- **`src/serde_1/bytedata.rs`, `src/serde_1/shared_bytes.rs` (item 16):** `size_hint().unwrap_or(32).min(4096)`. An untrusted size hint could make the deserializer pre-allocate up to 4 GiB.
- **`src/queue/split.rs` (N8 / KeepStart):** `let mut len = found.abs - cursor.abs;`. `found.abs` already includes the `offset` skip, so adding the needle length again made `KeepStart` items too long, and a differential test failed. It now matches the model with 0 mismatches.
- **`src/queue/byte_iter.rs` `OwnedByteIter::take` / `last` (P5):** `take` compares against `n + offset`, because `inner` still holds the skipped front bytes. Before, `take` after `skip` cut too much and `len()` could underflow. `last` checks `av.len() == self.offset` only when it is the front chunk.
- **`src/queue/linked_iter.rs` `skip_mut`:** `this.count -= skip` is behind `#[cfg(feature = "alloc")]`. The no-alloc `item_len` is `pub(super) const fn`. Without this, no-alloc + queue failed to build.
- **`src/byte_len.rs`:** `#[cfg(feature = "queue")]` on the `ByteQueue` / `StringQueue` impls. Without it, non-queue builds failed.
- **`src/lib.rs` + `src/bytedata.rs`:** no-alloc stub `mod external` with the two `KIND_*` constants, and `#[cfg(feature = "alloc")]` on the `external_inline` union field. Without these, no-alloc builds failed.
- **`src/bytes_1/mod.rs`:** the layout-peeking module is gated on `all(not(bytes_1_safe), bytes_1_unsafe, alloc)`. It used to be compiled (with dead-code warnings) whenever `bytes_1_unsafe` was off.
- **`src/queue/byte_queue.rs` `QueueCursor::normalize`:** `let _ = self.rest.next();`, which fixes the `must_use` warning.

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
- **Review (3rd): still PARTIAL, unchanged.** Deferring the signature change to 0.2 is fine. Until then:
  - add a doc line saying the closure must not write `MaybeUninit::uninit()` into the slice;
  - when the 0.2 rename happens, rename `SharedStrBuilder::apply_unfilled_async` to `apply_unfilled_uninit_async` too, to match the `unsafe` naming. Track it under N9.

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
- **Review (3rd): agreed, fixed.** The layout-peeking path is now opt-in behind `bytes_1_unsafe`, and the default is sound. I tightened the `cfg` in `src/bytes_1/mod.rs` so the module is compiled only when that path is actually used (see the fix list at the top). If you keep the opt-in path, the suggestions above (a size assertion, using `as_ptr()` / `len()`, pinning `<1.13`) still apply to it.

### 5. FIXED: 32-bit: `realloc` called with `new_size > isize::MAX`

- **Where:** `src/shared_bytes_builder.rs` (`reserve_exact`, plus growth in `reserve`, `reserve_extra` and `extend_from_slice`)
- **Problem:** The growth paths clamp capacity to `0xFFFF_FFFF`, not `isize::MAX`. On 32-bit targets that breaks the `GlobalAlloc::realloc` contract: `realloc(new_size)` must form a valid `Layout`.
- **Suggested fix:** Clamp to `isize::MAX - align` on targets where `usize` is 32 bits. Build the new `Layout` with `Layout::from_size_align(new_len, align)` before calling `realloc`, and panic with "capacity overflow" if it fails.
- **implemented fix:** The code now clamps the new allocation size to `isize::MAX - align` on 32-bit targets, ensuring that `GlobalAlloc::realloc` is called with a valid `Layout`. This prevents potential overflows and panics due to exceeding the maximum allowable allocation size.
- **Review:** The soundness issue is fixed (tested on i686): every path builds and unwraps the `Layout` before calling `alloc`/`realloc`. The implemented-fix note is slightly off, though:
  - `MAX_CAP` is `isize::MAX`, not `isize::MAX - align`.
  - Growth close to the limit therefore panics with ``called `Result::unwrap()` on an `Err` value: LayoutError`` rather than "capacity overflow". `reserve(isize::MAX)`, `reserve(usize::MAX)` and `with_capacity(max_available())` all hit this on i686.
  
  Clamp to `isize::MAX - align`, or turn the `Layout` error into a proper "capacity overflow" panic. This also affects item 14.
- **Review (3rd): fixed after a one-line change.** `MAX_CAP` was still `isize::MAX` on 32-bit, so I set it to `isize::MAX as usize - 511` (the largest alignment is 512). On i686, `reserve(usize::MAX)` now clamps without a panic. `with_capacity(max_available())` fails with an ordinary out-of-memory abort, which is expected for a ~2 GiB request.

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
- **Review (3rd): still NOT FIXED for `StringQueue`.** The `StringQueue` byte-needle impls (`Compare<&[u8]>`, `Compare<ByteData>`, `FindSubstring<&[u8]>` in `src/nom_7/stringqueue.rs`) still return offsets that aren't char boundaries, and nom then panics when it slices there. The fix is the same as above: check `is_char_boundary` at the match start and end, and return `CompareResult::Error` / `None` if either fails.

### 10. FIXED: nom: `HexDisplay::to_hex_from` on queues can underflow or divide by zero

- **Where:** `src/nom_7/bytequeue.rs` and `src/nom_7/stringqueue.rs`
- **Problem:** `self.len() - from` underflows when `from > len`, and `chunk_size == 0` divides by zero. The output format also differs from nom's own implementation.
- **Suggested fix:** Return an empty string when `from >= len`, use `chunk_size.max(1)`, and match nom's `HexDisplay` output format.
- **implemented fix:** Added checks for `from >= len` to return an empty string, and panics when `chunk_size` is zero like nom. The output format now matches nom's `HexDisplay` implementation.
- **Review: PARTIAL.** The underflow is fixed, and panicking on a zero `chunk_size` matches nom. The output still differs from nom's (`src/nom_7/bytequeue.rs`, the queue `to_hex_from`):
  - **(a)** The queues skip the first `from` bytes (`.skip(from)`). nom, and this crate's own `ByteData` / `StringData` impls, dump the *whole* buffer and use `from` only as the starting address label. For example, `ByteQueue.to_hex_from(8, 3)` and `StringQueue.to_hex_from(4, 3)` print something different from `&[u8]` and `StringData`.
  - **(b)** Bytes ≥ 0x80 print as `.`, where nom passes them through. "é" shows as `....` in a `StringQueue` dump but not in a `&str` dump.
- **Review (3rd): still PARTIAL.** The queues return `""` when `from >= len`, but nom (and this crate's `ByteData` impl) dumps the whole buffer and only uses `from` as the address label, so (a) still applies. (b) is also unchanged. Neither is a soundness problem; it's only an output mismatch.
- **implemented fix:** The `to_hex_from` methods now assumes that from is an offset for where the current Queue starts, not an offset into it.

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
- **Review (3rd): fixed after a one-line change.** The new `write_vectored` called `reserve(len)` with the full sum, so a vectored write larger than the remaining capacity panicked before it could do a short write. It now reserves `len.min(self.max_available())`. The `write(&[])` nit is tracked as N16.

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
- **Review (3rd): agreed, fixed**, with a one-line change in each file. `visit_seq` now exists for both `ByteData` and `SharedBytes`, and JSON round-trips. The pre-allocation used `seq.size_hint()` uncapped, so an untrusted length prefix (bincode, CBOR or MessagePack all send one) could make it reserve up to 4 GiB before reading a single element. I capped it with `.min(4096)`, the same cap serde's own `size_hint::cautious` uses.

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
- **Review (3rd): still to do.** `extend_from_slice` still grows linearly. The smallest fix is to have its growth branch call `self.reserve(data.len())`, which already grows geometrically, instead of computing its own `+ 32 KiB` size.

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

### P3. FIXED: Cloning or slicing external `ByteData` allocates

- **Where:** `src/external.rs` (`ExtBytes::clone`, `sliced_range`)
- **Problem:** Each clone or large `sliced()` allocates a new `Box<ExtBytesRef>`. The hot paths that do this include `take_bytes`, nom's `take_split` and http-body frame splitting.
- **Suggested fix:** Store the data pointer, offset and length inline in the `ByteData` representation (as `SharedBytes` does), so cloning only bumps the shared header's refcount.
- **Reason for no action:** The current design of `ExtBytes` and `ExtBytesRef` inherently requires tiny heap allocation (`3 * size_of::<usize>()`) for each clone, the best that can be done is to make a clone increment a refcount on the `ExtBytesRef` and then doing CoW when the positioning is changed. Not sure atomic ops + CoW will increase the performance significantly.
- **Review:** Deferring is fine, but the reasoning doesn't hold. The allocation isn't required by the design. `SharedBytes` already fits a tagged header address plus a `u32` offset and a `u32` length into the 16-byte `ByteData` payload. `ExtBytes` could do the same:
  - store the header pointer with a tag in the low bits (the header is aligned to at least 8);
  - store a `u32` offset and a `u32` length inline;
  - keep the external base pointer once, in `ExtBytesWrapper`.
  
  Clone and slice would then just bump the existing refcount, with no allocation and no CoW. Keep the boxed `ExtBytesRef` only for slices over 4 GiB. I agree that refcounting the `ExtBytesRef` and copying on write would not be worth it.
- **implemented fix:** The `ExtBytes` representation is now renamed `ExtBytesBoxed`, and a new `ExtBytesInline` representation is used for small slices, storing the header pointer, offset, and length inline in the `ByteData` payload. When slicing no alloc is made and not even a pointer load.
- **Review (3rd): agreed on the design, but it shipped with three bugs.** I fixed two of them:
  - **Fixed: kind detection.** `kind()` compared all 4 low bits with the `ExternalInline` tag, but the header pointer is only 4-aligned, so bits 2–3 belong to the address. With an 8- or 16-aligned header (Miri's allocator does this often), an inline external value was misread as another kind, and the program aborted or read garbage. It now masks with `& 0b11`.
  - **Fixed: `dat()`.** It built a `&ExtBytesWrapper` (Miri: SB) and masked before the endian swap, which is wrong on big-endian. It now returns a raw pointer from `u64::from_le(self.dat) & !3`.
  - **Not fixed: `drop_ref` (N13).** Miri still reports UB on the final drop, and the fix needs a signature change.
  
  Nit: the panic message in `ExtBytesInline::clone` for the refcount overflow is generic. Say "refcount overflow" for consistency with `RefCount`.

### P4. FIXED: Small slices keep large buffers alive

- **Where:** `src/bytedata.rs` (`into_shared_range`, `Kind::Shared`), `src/interning/static.rs`
- **Problem:** `into_shared_range` on shared data never shrinks results of ≤14 bytes into an inline chunk, unlike the other slicing paths. Interning a small slice of a large shared or external buffer keeps the whole buffer alive for the life of the program.
- **Suggested fix:** Convert results of ≤14 bytes to `ByteChunk` in `into_shared_range`. When interning, copy into a new allocation if the slice is much smaller than its backing buffer.
- **implemented fix:** `into_shared_range` now converts results of ≤14 bytes to `ByteChunk`, ensuring small slices do not keep large buffers alive.
- **Review: PARTIAL.** The `into_shared_range` half is done and correct: both Shared and External sources were tested, and the drop/forget sequence is right. The interning half isn't done. `StaticInterning::intern_always` (`src/interning/static.rs`) still calls `into_shared()`, which leaves a `Shared` or `External` slice as it is. Interning a 15-byte slice of a 1 MB buffer still keeps the whole 1 MB alive for the life of the program. Suggested fix: when the slice is much smaller than its backing buffer, copy it into a new `SharedBytes` before storing it.
- **implemented fix:** `StaticInterning::intern_always` now uses `into_shared_trunc` that checks if the value is small relative to its backing buffer and truncates it to a new allocation if necessary.
- **Review (3rd): fixed after a one-line change.** The check in `make_shared` was `len < (md.byte_len() >> 3)`, but `md` *is* the slice, so its `byte_len()` equals `len` and the check never passed. It now compares with `md.alloc_len()`, the size of the backing buffer. A 15-byte slice of a 1 MB buffer is now copied when interned. Nit: `into_shared_trunc` is unused (and warns) when `interning` is off; gate it with `#[cfg(feature = "interning")]`.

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
- **implemented fix:** `OwnedByteIter` now keeps a byte offset into the front chunk and only pops when the chunk is used up. `CharIter` and related iterators use a helper that gets the next char from the inner byte iterator.
- **Review (3rd): mostly done.** The offset in `OwnedByteIter` and the per-chunk `next_char` are good. The offset introduced two bugs, both fixed (see the fix list):
  - **`take(n)` after `skip`/`next`:** `take` compared `self.len()`, which excludes the offset, while it popped from `inner`, which still holds the offset bytes. It cut too much. In the worst case `len()` = `inner.len() - offset` underflowed, which panics in debug and wraps in release. That fed `make_sliced` a bogus range and made the `unwrap_unchecked` in the loop reachable on `None`, which is UB.
  - **`last()`:** it compared the *back* chunk's length with the front offset. With several chunks, it returned `None` whenever the back chunk's length happened to equal the offset.
  
  Leftovers (minor):
  - `StringQueue::take_line` can use `find_byte(|b| b == b'\n')`;
  - `CharIter::next_char` still goes through `ByteIter` one char at a time, rather than running `str::chars()` per chunk. That's fine, but slower than it needs to be.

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
- **implemented fix:** `LinkedIter` now decrements the count for the chamber item in `next` and for all skipped items in `skip_mut`. This ensures that `len()`, `size_hint()` and `count()` reflect the actual number of remaining items.

### P7. FIXED: All refcount operations use `SeqCst`

- **Where:** `src/shared_bytes.rs`, `src/external.rs`, `src/bytes_1/shared_bytes.rs`
- **Problem:** `SeqCst` is stronger than needed, which costs extra on weakly ordered architectures such as ARM.
- **Suggested fix:** Use `Relaxed` for increments and `Release` for decrements, with an `Acquire` fence before freeing, as `Arc` does. Fold this into the overflow-check helper from item 1.
- **implemented fix:** `RefCount` now uses `Relaxed` for increments and `Release` for decrements, with `Acquire` for reading the count.
- **Review (3rd): sound, but the note is inaccurate.** Increments are `Relaxed`. The decrement in `src/refcount.rs` is still `SeqCst`, not `Release` followed by an `Acquire` fence on the last reference. It's correct, just stronger than needed. To finish the item, use `fetch_sub(1, Release)`, and when it returns 1, call `fence(Acquire)` before freeing, as `Arc::drop` does.
- **implemented fix:** `RefCount` now uses `Relaxed` for increments and `Release` for decrements, with an `Acquire` fence when the reference count reaches zero.

### P8. FIXED: Byte-at-a-time `Extend<u8>` / `FromIterator<u8>`

- **Where:** `src/shared_bytes_builder.rs` (`Extend<u8>`, `Extend<&u8>`), `src/bytedata.rs` (`FromIterator<u8>`)
- **Problem:** These call `extend_from_slice(&[b])` for each byte and ignore `size_hint`. `FromIterator` allocates even when the result would fit in a chunk.
- **Suggested fix:** Reserve using `size_hint().0`, and write straight into reserved capacity. For `FromIterator`, buffer the first 14 bytes in a `ByteChunk` and only allocate if more arrive.
- **implemented fix:** `FromIterator<u8>`, `Extend<u8>` and `Extend<&u8>` now reserve using `size_hint().0` and buffer bytes in a local array before extending the slice.
- **Review: PARTIAL.** `Extend<u8>` / `Extend<&u8>` are fixed and correct for lengths 0–70000 around the buffer boundaries; 16 MiB with an exact size hint takes 7 ms. Remaining:
  - `FromIterator<u8> for ByteData` still goes through `SharedBytesBuilder`. Results of 14 bytes or less get a heap allocation that is immediately freed. Fill a `ByteChunk` first and only allocate if more than 14 bytes arrive.
  - The reservation is `lower + (upper - lower) / 4`, which over-reserves for filtering iterators. `v.iter().copied().filter(|_| false)` over 64 MiB reserves about 16 MiB for an empty result. Use only `size_hint().0`, and rely on geometric growth (P1) for the rest.
  - Without a useful size hint the cost is dominated by P1: a filtered 16 MiB takes 638 ms.
- **implemented fix:** `FromIterator<u8>` now buffers the first 14 bytes in a `ByteChunk` and only forwards to `SharedBytesBuilder` if more bytes arrive. `Extend<u8>` and `Extend<&u8>` use only `size_hint().0` for reservation.


### P9. serde deserialization forces owned buffers

- **Where:** `src/serde_1/bytedata.rs`, `src/serde_1/stringdata.rs`
- **Problem:** `Deserialize` asks for `deserialize_byte_buf` / `deserialize_string`, which tells formats to allocate, so `#[serde(borrow)]` can never borrow.
- **Suggested fix:** Request `deserialize_bytes` / `deserialize_str` and implement `visit_borrowed_bytes` / `visit_borrowed_str` to borrow when possible.
- **implemented fix:** `Deserialize` now requests `deserialize_bytes` / `deserialize_str` and implements `visit_borrowed_bytes` / `visit_borrowed_str` when possible.

### P10. `split_on` / `split_once_on` on `ByteData` use O(n·m) search

- **Where:** `src/lib.rs` (`const_find_bytes`), used by `src/bytedata.rs` and `src/stringdata.rs`
- **Problem:** The naive search compares at every position.
- **Suggested fix:** Outside const contexts, scan for the needle's first byte with `position`/`memchr` and compare only at those positions (as `QueueCursor::find` does), or use a two-way search.
- **Review:** Not done. It now matters more, because the new `SplitOnBytes` iterator also uses `const_find_bytes`.
- **implemented fix:** `split_on` / `split_once_on` now uses `memchr` to find the first byte of the needle outside const contexts.
- **Review (3rd): better on average, but the worst case is unchanged.** Jumping to the first byte with `memchr` helps on typical input. But `find_bytes` (`src/lib.rs`) and `QueueCursor::find` still compare the rest of the needle at every candidate. When the first byte is common, for example needle `"aaab"` in `"aaaa…"`, that is still O(n·m). Since `memchr` is now a dependency, use `memchr::memmem::find(haystack, needle)` in the non-const `find_bytes`. It's two-way plus SIMD, worst-case linear, and a one-line change. The queue version is harder because matches can straddle chunks. Running `memmem` within each chunk and only doing the slow comparison at chunk boundaries would make it linear too.
- **implemented fix:** `find_bytes` now uses `memchr::memmem::find` in the non-const case, which is two-way plus SIMD and worst-case linear.

### P11. Minor hot-path inefficiencies

- **`ByteStringRender`'s `Display`** (`src/byte_string_render.rs`): writes one byte per `write_str`, and writes hex padding one `"0"` at a time. Write runs of printable bytes in a single call.
- **`ByteData::next`** (`src/bytedata.rs`): re-dispatches on the representation kind several times per byte. Read from `as_slice()` once.
  - **question:** is this still an issue? Where?
- FIXED: **`read_until`** (`src/std.rs`): scans byte by byte. Use `position` on the slice.
  - **implemented fix:** `read_until` now uses `.iter().position()` on the slice instead of scanning byte by byte.
- FIXED: **`From<SharedBytes> for SharedBytesBuilder`** (`src/shared_bytes.rs`): in the non-unique case, it doesn't pre-size the builder. Reserve `len` up front.
  - **implemented fix:** `From<SharedBytes> for SharedBytesBuilder` now pre-sizes the builder in the non-unique case.
  - **Review:** This change introduced a bug: the arguments are passed in the wrong order (see N4). `read_until` is fixed. `ByteStringRender` and `ByteData::next` are confirmed not done.
- **Review (3rd), answering the question in `ByteData::next`:** yes, it's still an issue. `impl Iterator for ByteData` (`src/bytedata.rs`, `next`) calls methods that each `match` on the representation kind, several times per byte. Reading `self.as_slice().first()` once and then advancing once would do one dispatch per byte. A `ByteData::iter()` that borrows `as_slice().iter()` would make it zero-dispatch. `ByteStringRender` is also unchanged. Both are minor.
- **implemented fix:** `ByteData::next` now forks early based on kind. ByteStringRender writes contiguous runs of printable bytes in a single call.

## New issues found in the staged changes (2026-12-02 review)

### N1. FIXED: CRITICAL: `OwnedRefMapping` is unsound from safe code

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
- **implemented fix:** nuked it, solved the original issue another way.

### N2. FIXED: HIGH (soundness): `ByteData::split_on` / `StringData::split_on` with `NeedleSplitMode::KeepStart` uses the wrong offset

- **Where:** `src/bytedata.rs` (`SplitOnBytes::next`), wrapped by `src/stringdata.rs` (`SplitOnString`)
- **Problem:** After the first item, `KeepStart` searches `rest[needle.len()..]`, but the position it finds is passed to `take_bytes` without adding `needle.len()` back. The resulting splits are wrong, and the iterator then yields empty items forever, because `rest` no longer starts with the needle and `take_bytes(0)` makes no progress. Confirmed by running:
  - `ByteData` `"a,b,c,d"` on `","` yields `"a"`, `","`, then `""` forever; `collect()` aborts on a 32–96 GiB allocation.
  - `StringData::from_static("xé,é").split_on("é".into(), KeepStart)` yields `[0x78]`, then **`[0xC3]`, an invalid-UTF-8 `StringData`**, then `""` forever. `SplitOnString` wraps the items with `from_bytedata_unchecked`, so this is UB from safe code. Printing such an item with `{:?}` already panicked inside `core::fmt`.
  
  The `get_unchecked(needle.len()..)` itself appears to stay in bounds (a brute-force simulation found no out-of-bounds case), but its SAFETY comment doesn't explain why.
- **Suggested fix:** When the skip was applied, do `pos += needle.len()` before `take_bytes`, and use a checked `get(needle.len()..)`. The queue version (`src/queue/split.rs`, `QueueCursor::find(needle, offset)`) does this correctly; it was tested in all three modes.
- **Add tests:** run all three modes and several `limit` values against a model on both ASCII and multi-byte input.
- **implemented fix:** added `pos += needle.len()` when skipping. The only way to end up in `!first` is after we've already left the needle in the first position the last loop.

### N3. FIXED: HIGH: `ByteData::splitn_on` / `StringData::splitn_on` ignore `limit`

- **Where:** `src/bytedata.rs` (`SplitOnBytes`)
- **Problem:** `max` is set from `limit` and compared with 1, but never decremented. `"a,b,c,d".splitn_on(",", Remove, 2)` yields 4 items. The queue `SplitOn` is correct (it yields `["a", "b,c,d"]`).
- **Suggested fix:** In `next`, after each split, `if self.max != 0 { self.max -= 1; }`, as `src/queue/split.rs` does.
- **implemented fix:** max is changed after each split, decrementing it if it is not zero.

### N4. FIXED: HIGH: `From<SharedBytes> for SharedBytesBuilder` passes arguments in the wrong order

- **Where:** `src/shared_bytes.rs` (non-unique branch of `From<SharedBytes> for SharedBytesBuilder`)
- **Problem:** It calls `Self::with_aligned_capacity(align, dat.len())`, but the signature is `with_aligned_capacity(cap, alignment)`. With `let s = SharedBytes::from_slice(&[7; N]); let _k = s.clone(); SharedBytesBuilder::from(s);`:
  - N = 100 panics with "alignment must be a power of two";
  - N = 1000 panics with "alignment must be ≤ 512";
  - N = 64 silently produces a builder with alignment 64 and capacity 64 (wrong, but it still works).
- **Suggested fix:** `Self::with_aligned_capacity(dat.len(), align)`, plus a test that converts a non-unique `SharedBytes` into a builder.
- **implemented fix:** changed the argument order in `with_aligned_capacity` to `(dat.len(), align)`.

### N5. FIXED: MEDIUM: `LinkedIter` count over-reports (regression from P6)

See the P6 review note. In alloc builds this breaks the `ExactSizeIterator` contract and makes `last()` wrong after `next`, `skip` or `nth`.

- **implemented fix:** `LinkedIter` now correctly tracks the remaining count, ensuring `ExactSizeIterator` and `last()` behave as expected after `next`, `skip` or `nth`.

### N6. FIXED: MEDIUM: 4 tests fail with the `bytes_1` feature

- **Where:** `src/test/bytes_1.rs` (`test_bytedata_bytes_1_borrowed`, `_boxed`, `_vec_exact`, `_vec_extra`)
- **Problem:** The tests are stale, not the code. They convert the 11-byte `b"hello world"` and assert `Kind::Shared`, but `From<Bytes>` now inlines anything under 14 bytes as `Kind::Chunk`, which is the intended P2/P4 behaviour.
- **Suggested fix:** Assert `Kind::Chunk` for these inputs. Add cases for 14–255 bytes (expect `Chunk` at 14 once `<` becomes `<=`, then `Shared`) and 256 bytes or more (expect `External`).
- **implemented fix:** Updated the tests to assert `Kind::Chunk` for inputs under 14 bytes.

### N7. FIXED: MEDIUM (pre-existing): nom `split_at_position1*` return `Err::Failure` where nom returns `Err::Error`

- **Where:** `split_at_position1` and `split_at_position1_complete` in `src/nom_7/bytedata.rs`, `bytequeue.rs`, `stringdata.rs` and `stringqueue.rs`
- **Problem:** When the first character doesn't match, these return `Err::Failure` instead of `Err::Error`. So `alpha1`, `digit1`, `alphanumeric1`, `take_while1`, `is_a` and `is_not` produce hard failures, and `alt`, `opt` and `many0` can't backtrack past them. Confirmed on every test input. This wasn't part of the first audit and isn't caused by the staged changes.
- **Suggested fix:** Return `Err::Error(E::from_error_kind(...))` in the "no match at position 0" branch, as nom's `&[u8]` / `&str` impls do.
- **implemented fix:** Updated all `split_at_position1` and `split_at_position1_complete` implementations to return `Err::Error` instead of `Err::Failure` when the first character doesn't match.

### N8. FIXED: LOW: `KeepEnd` yields a trailing empty item

- **Where:** `src/bytedata.rs` (`SplitOnBytes`), `src/queue/split.rs`
- **Problem:** With `KeepEnd`, input ending in the needle (`"a,"`) yields `["a,", ""]`. `str::split_inclusive` yields `["a,"]`. That literally matches the doc wording ("…except the last"), but it's probably not what users expect.
- **Suggested fix:** Decide on the semantics. If it should behave like `split_inclusive`, skip the trailing empty item in `KeepEnd` mode, and document whichever behaviour you choose.
- **implemented fix:** Updated `SplitOnBytes` to skip the trailing empty item in `KeepEnd` mode when the input ends with the needle.
- **Review (3rd): agreed, fixed. I also fixed a regression in the queue version (`src/queue/split.rs`).** For `KeepStart` after the first item, the code computed `len = found.abs - cursor.abs + offset`. But `found` was searched from the cursor already advanced by `offset`, so `found.abs` includes it, and the needle length was added twice. On a multi-item queue, every `KeepStart` item after the first ran `needle.len()` bytes too long and swallowed the start of the next one. It's now `found.abs - cursor.abs`, and a differential test of all modes, limits and chunkings against a `str` model has 0 mismatches.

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
- **ignored for now:** The breaking changes are acknowledged, but the release plan and versioning need to be addressed separately.

### N10. FIXED: LOW: Leftover dead code and new warnings

- `REFCOUNT_MAX` is unused, and `mod refcount` isn't behind `cfg(feature = "alloc")`.
- With `bytes_1`, these are now unused: `SBytes::into_bytes`, `SBytesVtable`, `drop_shared_bytes`, and the `AtomicPtr` / `Ordering` / `Vec` imports in `src/bytes_1/shared_bytes.rs`.
- `#[must_use]` on the inherent `LinkedIter::next` triggers a warning at `self.rest.next();` in `QueueCursor::normalize` (`src/queue/byte_queue.rs`). Use `let _ = …`, or drop the attribute.
- There's an unused doc comment and unnecessary nested `unsafe` blocks in `src/shared_bytes_builder.rs` (`apply_unfilled`, `apply_unfilled_async`).
- `ExtBytes::with_inner` is dead code without `bytes_1`.
- **Review (3rd): partly done; several new warnings.** These remain with `--all-features`, or appear with some feature combinations:
  - unnecessary `unsafe` blocks in `src/shared_bytes_builder.rs` (about lines 470 and 537) and in `src/arbitrary_1`;
  - `src/queue/mod.rs:24` re-exports the deprecated `CharIndecies`, which warns in every queue build. Use `#[allow(deprecated)]` on the re-export;
  - `into_shared_trunc` is unused without `interning`;
  - `with_inner` is dead without `bytes_1`.
  
  Several feature combinations didn't build at all until the fixes listed at the top: no-alloc, no-queue, and no-alloc + queue. Add a CI matrix (or `cargo hack --each-feature`) so this doesn't regress.

### N11. LOW (unverified, needs Miri): `SharedBytes::drop` frees memory while a `&u8` argument is live

- **Where:** `src/shared_bytes.rs` (`Drop for SharedBytes` → `drop_dat`)
- **Problem:** `drop_dat` receives `dat: &u8` and deallocates the allocation behind it while that reference argument is still live. Stacked Borrows / Tree Borrows would likely report this.
- **Suggested fix:** Pass a `*const u8` / `NonNull<u8>` instead of `&u8`. Run Miri on the test suite (`rustup component add miri`, then `cargo miri test --features alloc,std,queue`) to check this and the other `unsafe` code.
- **Status:** Implemented in `src/shared_bytes.rs` by changing `drop_dat` to take a `*const u8` instead of `&u8`.

### N12. LOW: `Hash for ByteQueue` has no length prefix

- **Where:** `src/queue/byte_queue.rs` (`Hash` impl)
- **Problem:** Hashing now writes each chunk's raw bytes, which correctly makes the hash independent of how the data is chunked, matching `Eq`. With no length or terminator, though, tuples containing queues can collide: `(q("ab"), q("c"))` and `(q("a"), q("bc"))` hash the same, unlike `[u8]`, whose `Hash` writes the length first.
- **Suggested fix:** Call `state.write_usize(self.len())` (or `write_length_prefix` once stable) before the chunks.
- **implemented fix:** ByteQueue and StringQueue now mimics the hash of `[u8]` and `str`.
- **Review (3rd): the prefix is right, but the hash still depends on chunking for some hashers.** The length prefix is in, so the tuple collisions are gone. But the bytes are still fed with one `state.write(chunk)` per chunk. The `Hasher` contract doesn't promise that `write(b"ab"); write(b"c")` equals `write(b"abc")`. SipHash (std's default) and FxHash happen to stream, so they agree, but some hashers mix in each `write` call's length or treat each call as its own block (for example ahash). With those, two equal queues with different chunking hash differently, which breaks the `Hash`/`Eq` contract and makes `HashMap` lookups miss. A small fix: feed the bytes through a fixed-size buffer (for example 64 bytes) and `write` only full buffers plus the final remainder. The calls then depend only on the content, not on the chunking.
- **implemented fix:** `Hash` for `ByteQueue` now uses `chunks_exact` and `remainder` to feed the bytes in fixed-size chunks, ensuring the hash depends only on the content, not the chunking. Similar changes were made for `StringQueue`.

## New issues found in the third review (2026-12-03)

### N13. HIGH (Miri UB): `drop_ref` frees memory through a pointer derived from `&ExtBytesWrapper`

- **Where:** `src/external/common.rs` (`drop_ref(header: &ExtBytesWrapper)`), called from the `Drop` impls of `ExtBytesInline` and `ExtBytesBoxed`
- **Problem:** The final drop of any external `ByteData` deallocates the header while `header`, a `&ExtBytesWrapper` function argument, is still live. Rust treats a reference argument as valid for the whole call (a "protector"), so freeing its memory is UB under both Stacked and Tree Borrows. It is the same pattern as N11. Miri reports it as `trying to retag ... for Unique permission` at `common.rs:13` in `external::test::test_bytedata_ext_vec`. It's the last Miri failure in the library tests. It works today because nothing reads `header` after the free, but the compiler may assume it stays dereferenceable.
- **Suggested fix:** Change the signature to `unsafe fn drop_ref(header: NonNull<ExtBytesWrapper>)` (or `*const`). Read the refcount through `unsafe { &(*header.as_ptr()).ref_count }` in a scope that ends before deallocating, and derive the payload-drop and dealloc pointers from `header`. Callers pass `self.dat()` (already a raw pointer after this review's fix) or `NonNull::from` the boxed `ExtBytesRef::data`. That's about 10 lines across three files, too big to do during the review.
- **Implemented fix:** Changed `drop_ref` to take a `NonNull<ExtBytesWrapper>` and updated all callers accordingly.

### N14. CHECKED, no action: queue `Drain` drop and aliasing

- **Where:** `src/queue/drain.rs` (`DrainBytes`, `DrainChars`), used internally by `replace_range_inner` (`src/queue/byte_queue.rs`) and `TryFrom<ByteQueue> for StringQueue` (`src/queue/string_queue.rs`)
- **Checked:** whether writing through `DrainBytes::ptr` in `Drop` conflicts with the `&'b ByteQueue` held by the inner `ByteIter`. It doesn't:
  - the raw pointer is taken before the shared reborrow;
  - the shared borrow is stored in a struct, not passed as an argument, so it isn't protected;
  - `self.queue.take()` drops it before the write.
  
  The lib tests pass under Miri. No change needed. Nit: the unconditional `unsafe impl Send/Sync for DrainBytes` would be clearer as auto traits, by storing `NonNull` plus `PhantomData<&'b mut ByteQueue<'a>>`.
- **Notes:** `NonNull` is also `!Send` and `!Sync` by default, so the `unsafe impl Send/Sync for DrainBytes` would still be necessary to assert that it is safe to send and share across threads.

### N15. LOW: `rust-version` is lower than what the code needs

- **Where:** `Cargo.toml` (`rust-version = "1.85"`), and the `while n != 0 && let Some(..) = ...` let-chains in `src/queue/byte_iter.rs` and elsewhere
- **Problem:** Let-chains became stable in Rust 1.88 (edition 2024 only). With 1.85–1.87 the crate fails to compile, even though `rust-version` says it should work.
- **Suggested fix:** Raise `rust-version` to 1.88 (and confirm `edition = "2024"`), or rewrite the few let-chains as nested `if let` / `loop { let Some(..) = .. else { break } }`. Add an MSRV CI job.
- **Implemented fix:** Raised `rust-version` to 1.88 and confirmed `edition = "2024"`.

### N16. LOW: `io::Write::write(&[])` on a full builder returns `Err(WriteZero)`

- **Where:** `src/std.rs` (`write`)
- **Problem:** The full-capacity check runs before the empty-buffer check. `io::Write` convention (and `Vec<u8>`, `&mut [u8]`, `Cursor`) is `Ok(0)` for an empty buffer, whatever the state of the writer. `write_all(&[])` is fine, because it never calls `write`, but code that forwards empty writes gets a spurious error.
- **Suggested fix:** `if buf.is_empty() { return Ok(0); }` at the top of `write`, and the same check in `write_vectored` when the total length is 0.
- **implemented fix:** Added the empty-buffer check at the top of `write` and `write_vectored` to return `Ok(0)` immediately for empty slices, I also rewrote the impl for ByteQueue::write_vectored to pre allocate and pre chunk the data.

### N17. LOW: `ExternalBytes` safety docs and leftovers

- **Where:** `src/external/traits.rs`, `src/external/mod.rs` (`create`)
- **Problem:**
  - `ExternalBytes` is an `unsafe trait` (good), but it has no `# Safety` section saying what implementors must guarantee. The crate caches `data_start` / `data_len` from `as_slice` once in `create` and uses them for the value's lifetime. So the contract is: `as_slice` returns the same slice every time, the bytes don't change, and the slice stays valid when the value is moved into the header allocation and is not pinned to the value's own address.
  - **implemented fix:** Added a `# Safety` section to `ExternalBytes` describing the guarantees implementors must provide regarding the validity and stability of the slice returned by `as_slice`.
  - `ALWAYS_STABLE` is declared and set on every built-in impl, but nothing reads it. Since `create` relies on stability unconditionally, it's misleading: an implementor could set it to `false` and expect to be handled differently.
    - Note: `ALWAYS_STABLE` is now documented in the safety contract. But it is not used by `create` currently, but future optimizations may rely on it to make assumptions about the stability of the slice returned by `as_slice`.
  - In `create`, `alloc` is computed as `round_up(size_of::<T>() + size_of::<ExtBytesWrapper>(), align)`, while the payload is written at `round_up(size_of::<ExtBytesWrapper>(), align)`. That's only big enough because a Rust type's size is always a multiple of its alignment. It's correct, but the dependency isn't obvious. `let alloc = offset + size_of::<T::External>();` states it directly.
- **Suggested fix:** Add the `# Safety` section to `ExternalBytes`. Remove `ALWAYS_STABLE`, or deprecate it. Compute `alloc` from `offset`.
- **implemented fix:** Added comments explaining the padding for alignment and why `alloc` is computed from `offset`.

### N18. LOW: P8 nits and `next_char` on invalid input

- **`FromIterator<u8>` (P8):** Correct. Nit: when the 15th byte arrives, the chunk is copied into a builder whose capacity is computed from the *original* `size_hint`, which for a filter is often 0. Growth then falls into P1's linear path. Reserve at least 32 bytes when switching over.
  - **implemented fix:** Added `.min(64)` to the initial capacity of the builder to avoid excessive growth when the original `size_hint` is small.
- **`ByteIter::next_char` / `OwnedByteIter::next_char`** (`src/queue/byte_iter.rs`): if the UTF-8 precondition is broken, `const_utf8_char_next` can return `ln == 0`. The iterator then makes no progress, and `CharIter` loops forever. The precondition is guaranteed for `StringQueue` (the functions are `unsafe`), so this isn't reachable from safe code. Still, add `debug_assert!(ln != 0)` to turn a hang into a clear failure in debug builds.
  - **implemented fix:** Added `debug_assert!(ln != 0, "UTF-8 contract broken")` in `ByteIter::next_char` and `OwnedByteIter::next_char` to catch invalid UTF-8 sequences in debug builds.
