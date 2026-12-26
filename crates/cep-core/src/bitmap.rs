use crate::codec::{u32at, u64at};
use crate::data::BITMAP;

fn rank_u64(data: &[u8], cp_base: usize, words_base: usize, word_idx: usize, bit: u32) -> usize {
    let cp = word_idx >> 4;
    let mut acc = u32at(data, cp_base + cp * 4);
    let start = cp << 4;
    for j in start..word_idx {
        acc += u64at(data, words_base + j * 8).count_ones() as usize;
    }
    let mask = (1u64 << bit) - 1;
    acc + (u64at(data, words_base + word_idx * 8) & mask).count_ones() as usize
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "masked to 0..=7 and 0..=63"
)]
fn leaf(cep: usize) -> Option<(usize, usize, u8)> {
    let bitmap: &[u8] = &BITMAP;
    let l0_count = u32at(bitmap, 0);
    let l1_count = u32at(bitmap, 4);
    let r0_count = u32at(bitmap, 8);
    let r1_count = u32at(bitmap, 12);

    let r0_base = 20;
    let r1_base = r0_base + r0_count * 4;
    let l0_base = r1_base + r1_count * 4;
    let l1_base = l0_base + l0_count * 8;
    let l2_base = l1_base + l1_count * 8;

    let b2 = (cep & 7) as u8;
    let g1 = cep >> 3;
    let b1 = (g1 & 63) as u32;
    let g0 = g1 >> 6;
    let b0 = (g0 & 63) as u32;
    let w0 = g0 >> 6;

    if w0 >= l0_count || (u64at(bitmap, l0_base + w0 * 8) & (1u64 << b0)) == 0 {
        return None;
    }
    let l1_idx = rank_u64(bitmap, r0_base, l0_base, w0, b0);
    if (u64at(bitmap, l1_base + l1_idx * 8) & (1u64 << b1)) == 0 {
        return None;
    }
    let l2_idx = rank_u64(bitmap, r1_base, l1_base, l1_idx, b1);

    let bits = bitmap[l2_base + l2_idx];
    (bits & (1 << b2) != 0).then_some((l2_base, l2_idx, bits))
}

#[must_use]
pub fn cep_exists(cep: usize) -> bool {
    leaf(cep).is_some()
}

pub(crate) fn ordinal(cep: usize) -> Option<usize> {
    let bitmap: &[u8] = &BITMAP;
    let (base, index, bits) = leaf(cep)?;
    let block = index / 128;
    let rank = u32at(crate::data::ROW_INDEX, 8004 + 4 * block)
        + pop(&bitmap[base + 128 * block..base + index])
        + (bits & ((1 << (cep & 7)) - 1)).count_ones() as usize;
    Some(
        rank - u32at(
            crate::data::ROW_INDEX,
            4004 + 4 * (cep / crate::lookup::BUCKET_SIZE),
        ),
    )
}

pub(crate) fn pop(s: &[u8]) -> usize {
    let (words, tail) = s.as_chunks::<8>();
    words
        .iter()
        .map(|w| u64::from_le_bytes(*w).count_ones() as usize)
        .sum::<usize>()
        + tail.iter().map(|b| b.count_ones() as usize).sum::<usize>()
}

fn active(mut word: u64) -> impl Iterator<Item = usize> {
    std::iter::from_fn(move || {
        if word == 0 {
            return None;
        }
        let index = word.trailing_zeros() as usize;
        word &= word - 1;
        Some(index)
    })
}

// Start at the 512-number group containing the bucket boundary. The first
// group can overlap the previous bucket. Only nonempty buckets call this.
pub(crate) fn numbers(start: usize) -> impl Iterator<Item = usize> {
    let bitmap: &[u8] = &BITMAP;
    let top = 20 + 4 * (u32at(bitmap, 8) + u32at(bitmap, 12));
    let middle = top + 8 * u32at(bitmap, 0);
    let leaves = middle + 8 * u32at(bitmap, 4);
    let word = start >> 15;
    let bit = (start >> 9) & 63;
    let first = rank_u64(bitmap, 20, top, word, u32::try_from(bit).unwrap());
    let first_leaf = rank_u64(bitmap, 20 + 4 * u32at(bitmap, 8), middle, first, 0);
    (word..u32at(bitmap, 0))
        .flat_map(move |w| {
            let mask = if w == word { u64::MAX << bit } else { u64::MAX };
            active(u64at(bitmap, top + w * 8) & mask).map(move |i| (w * 64 + i) * 512)
        })
        .enumerate()
        .flat_map(move |(i, base)| {
            active(u64at(bitmap, middle + 8 * (first + i))).map(move |j| base + j * 8)
        })
        .enumerate()
        .flat_map(move |(i, base)| {
            active(u64::from(bitmap[leaves + first_leaf + i])).map(move |j| base + j)
        })
        .skip_while(move |n| *n < start)
}
