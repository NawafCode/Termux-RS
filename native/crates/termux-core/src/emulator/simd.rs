//! Fast scanning for runs of printable ASCII bytes.

/// Returns the length of the leading prefix containing only bytes in
/// `0x20..=0x7e`.
#[cfg(target_arch = "aarch64")]
pub fn scan_printable_ascii(bytes: &[u8]) -> usize {
    scan_printable_ascii_neon(bytes)
}

/// Returns the length of the leading prefix containing only bytes in
/// `0x20..=0x7e`.
#[cfg(target_arch = "x86_64")]
pub fn scan_printable_ascii(bytes: &[u8]) -> usize {
    scan_printable_ascii_sse2(bytes)
}

/// Returns the length of the leading prefix containing only bytes in
/// `0x20..=0x7e`.
#[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
pub fn scan_printable_ascii(bytes: &[u8]) -> usize {
    scan_printable_ascii_swar(bytes)
}

#[cfg(target_arch = "aarch64")]
fn scan_printable_ascii_neon(bytes: &[u8]) -> usize {
    use core::arch::aarch64::{vandq_u8, vcgeq_u8, vcleq_u8, vdupq_n_u8, vld1q_u8, vminvq_u8};

    let mut offset = 0;
    while bytes.len() - offset >= 16 {
        // SAFETY: The loop condition guarantees that 16 bytes are available.
        let all_printable = unsafe {
            let chunk = vld1q_u8(bytes.as_ptr().add(offset));
            let lower = vcgeq_u8(chunk, vdupq_n_u8(0x20));
            let upper = vcleq_u8(chunk, vdupq_n_u8(0x7e));
            vminvq_u8(vandq_u8(lower, upper)) == u8::MAX
        };
        if !all_printable {
            break;
        }
        offset += 16;
    }
    offset + scan_printable_ascii_scalar(&bytes[offset..])
}

#[cfg(target_arch = "x86_64")]
fn scan_printable_ascii_sse2(bytes: &[u8]) -> usize {
    use core::arch::x86_64::{
        __m128i, _mm_and_si128, _mm_cmpgt_epi8, _mm_cmplt_epi8, _mm_loadu_si128, _mm_movemask_epi8,
        _mm_set1_epi8,
    };

    let mut offset = 0;
    while bytes.len() - offset >= 16 {
        // SAFETY: SSE2 is guaranteed on x86_64, and the loop condition guarantees
        // that the unaligned load has 16 readable bytes.
        let mask = unsafe {
            let chunk = _mm_loadu_si128(bytes.as_ptr().add(offset).cast::<__m128i>());
            let lower = _mm_cmpgt_epi8(chunk, _mm_set1_epi8(0x1f));
            let upper = _mm_cmplt_epi8(chunk, _mm_set1_epi8(0x7f));
            _mm_movemask_epi8(_mm_and_si128(lower, upper))
        };
        if mask != 0xffff {
            break;
        }
        offset += 16;
    }
    offset + scan_printable_ascii_scalar(&bytes[offset..])
}

/// Portable word-at-a-time implementation used on targets without a selected
/// 128-bit SIMD implementation.
pub fn scan_printable_ascii_swar(bytes: &[u8]) -> usize {
    const ONES: usize = usize::MAX / 0xff;
    const HIGHS: usize = ONES * 0x80;
    const LOWEST_PRINTABLE: usize = ONES * 0x20;
    const DEL: usize = ONES * 0x7f;

    let mut offset = 0;
    while bytes.len() - offset >= size_of::<usize>() {
        // SAFETY: The loop condition guarantees a full word is readable, and
        // `read_unaligned` imposes no alignment requirement.
        let word = unsafe { bytes.as_ptr().add(offset).cast::<usize>().read_unaligned() };
        let below_space = word.wrapping_sub(LOWEST_PRINTABLE) & !word & HIGHS;
        let del_candidates = word ^ DEL;
        let is_del = del_candidates.wrapping_sub(ONES) & !del_candidates & HIGHS;
        if word & HIGHS != 0 || below_space != 0 || is_del != 0 {
            break;
        }
        offset += size_of::<usize>();
    }
    offset + scan_printable_ascii_scalar(&bytes[offset..])
}

fn scan_printable_ascii_scalar(bytes: &[u8]) -> usize {
    bytes
        .iter()
        .position(|byte| !(0x20..=0x7e).contains(byte))
        .unwrap_or(bytes.len())
}

#[cfg(test)]
mod tests {
    use super::{scan_printable_ascii, scan_printable_ascii_scalar, scan_printable_ascii_swar};

    const BOUNDARY_BYTES: [u8; 9] = [0x00, 0x0a, 0x1b, 0x1f, 0x20, 0x7e, 0x7f, 0x80, 0xff];

    fn assert_scanners_agree(bytes: &[u8]) {
        let expected = scan_printable_ascii_scalar(bytes);
        assert_eq!(expected, scan_printable_ascii_swar(bytes));
        assert_eq!(expected, scan_printable_ascii(bytes));
    }

    #[test]
    fn all_lengths_alignments_and_boundaries_match_scalar() {
        for len in 0..=256 {
            for alignment in 0..=16 {
                let mut storage = vec![b'A'; alignment + len + 16];
                assert_scanners_agree(&storage[alignment..alignment + len]);

                for position in 0..len {
                    for boundary in BOUNDARY_BYTES {
                        storage[alignment + position] = boundary;
                        assert_scanners_agree(&storage[alignment..alignment + len]);
                        storage[alignment + position] = b'A';
                    }
                }
            }
        }
    }
}
