//! Independent format checks for the versioned lookup data.
use cep_core::{
    cep_exists, load_cities, lookup::BUCKET_SIZE, text, u32at, varint, CITIES, NAMES, NAMES_INDEX,
    ROWS, ROW_INDEX,
};

fn decode_frame(frame: &[u8]) -> Vec<u8> {
    zstd::stream::decode_all(frame).expect("invalid zstd frame")
}

#[test]
fn city_dictionary_is_complete() {
    let (dict, cities) = load_cities();
    assert!(!cities.is_empty());
    assert_eq!(decode_frame(CITIES), dict);
    for city in &cities {
        assert_ne!(text(&dict, city.municipio), "");
        assert_eq!(text(&dict, city.uf).len(), 2);
    }
}

#[test]
fn name_indexes_cover_valid_front_coded_strings() {
    let mut offset = 16;
    let mut start = 0;
    for table in 0..2 {
        let count = u32at(NAMES_INDEX, table * 4);
        let chunks = u32at(NAMES_INDEX, 8 + table * 4);
        assert_eq!(chunks, count.div_ceil(16_384));
        assert_eq!(u32at(NAMES_INDEX, offset), start);
        offset += 4;
        for chunk in 0..chunks {
            let end = u32at(NAMES_INDEX, offset);
            offset += 4;
            let raw = decode_frame(&NAMES[start..end]);
            start = end;
            let mut pos = 0;
            let entries = varint(&raw, &mut pos);
            assert_eq!(entries, (count - chunk * 16_384).min(16_384));
            let mut name = Vec::new();
            for _ in 0..entries {
                let common = varint(&raw, &mut pos);
                let len = varint(&raw, &mut pos);
                assert!(common <= name.len());
                name.truncate(common);
                name.extend_from_slice(&raw[pos..pos + len]);
                pos += len;
                std::str::from_utf8(&name).expect("invalid UTF-8 in name");
            }
            assert_eq!(pos, raw.len());
        }
    }
    assert_eq!(offset, NAMES_INDEX.len());
    assert_eq!(start, NAMES.len());
}

#[test]
fn rows_are_ordered_in_bounds_and_present_in_bitmap() {
    let cities = load_cities().1.len();
    let streets = u32at(NAMES_INDEX, 0);
    let neighborhoods = u32at(NAMES_INDEX, 4);
    let buckets = 100_000_000 / BUCKET_SIZE;
    assert_eq!(ROW_INDEX.len(), (buckets + 1) * 4);
    assert_eq!(u32at(ROW_INDEX, 0), 0);
    assert_eq!(u32at(ROW_INDEX, buckets * 4), ROWS.len());
    let mut total = 0;
    for bucket in 0..buckets {
        let start = u32at(ROW_INDEX, bucket * 4);
        let end = u32at(ROW_INDEX, (bucket + 1) * 4);
        if start == end {
            continue;
        }
        let raw = decode_frame(&ROWS[start..end]);
        let mut pos = 0;
        let mut cep = bucket * BUCKET_SIZE;
        let mut first = true;
        for _ in 0..varint(&raw, &mut pos) {
            assert!((1..=cities).contains(&varint(&raw, &mut pos)));
            for _ in 0..varint(&raw, &mut pos) {
                let delta = varint(&raw, &mut pos);
                assert!(first || delta > 0, "duplicate CEP {cep:08}");
                first = false;
                cep += delta;
                assert_eq!(cep / BUCKET_SIZE, bucket);
                assert!(varint(&raw, &mut pos) <= streets);
                assert!(varint(&raw, &mut pos) <= neighborhoods);
                assert!(cep_exists(cep), "missing CEP {cep:08}");
                total += 1;
            }
        }
        assert_eq!(pos, raw.len());
    }
    assert_eq!(total, cep_core::data::CEP_COUNT);
    assert_eq!(total, bitmap_count());
}

// Every row has been found in the bitmap. Check its ranks and cardinality
// independently so that stray bits cannot introduce additional CEPs.
fn bitmap_count() -> usize {
    use cep_core::{u64at, BITMAP};
    let top = u32at(BITMAP, 0);
    let middle = u32at(BITMAP, 4);
    let leaves = u32at(BITMAP, 16);
    assert_eq!(top, 100_000_000_usize.div_ceil(32_768));
    let mut rank = 20;
    let mut words = rank + (u32at(BITMAP, 8) + u32at(BITMAP, 12)) * 4;
    for (len, checkpoints, expected) in [
        (top, u32at(BITMAP, 8), middle),
        (middle, u32at(BITMAP, 12), leaves),
    ] {
        assert_eq!(checkpoints, len.div_ceil(16));
        let mut bits = 0;
        for i in 0..len {
            if i % 16 == 0 {
                assert_eq!(u32at(BITMAP, rank), bits);
                rank += 4;
            }
            bits += u64at(BITMAP, words).count_ones() as usize;
            words += 8;
        }
        assert_eq!(bits, expected);
    }
    assert_eq!(words + leaves, BITMAP.len());
    BITMAP[words..]
        .iter()
        .map(|b| b.count_ones() as usize)
        .sum()
}
