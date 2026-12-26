use cep_core::data::{CATALOGS, COMPLEMENTS, COMPLEMENT_INDEX, DETAILS, DETAIL_INDEX};
// Independent format checks for the versioned lookup data.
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
    check_names(NAMES_INDEX, NAMES, 2, 8_192);
    check_names(COMPLEMENT_INDEX, COMPLEMENTS, 1, 256);
}

fn check_names(index: &[u8], data: &[u8], tables: usize, size: usize) {
    let mut offset = 8 * tables;
    let mut start = 0;
    for table in 0..tables {
        let count = u32at(index, table * 4);
        let chunks = u32at(index, tables * 4 + table * 4);
        assert_eq!(chunks, count.div_ceil(size));
        assert_eq!(u32at(index, offset), start);
        offset += 4;
        for chunk in 0..chunks {
            let end = u32at(index, offset);
            offset += 4;
            let raw = decode_frame(&data[start..end]);
            start = end;
            let mut pos = 0;
            let entries = varint(&raw, &mut pos);
            assert_eq!(entries, (count - chunk * size).min(size));
            let prefixes: Vec<_> = (0..entries).map(|_| varint(&raw, &mut pos)).collect();
            let mut name = Vec::new();
            for common in prefixes {
                let len = raw[pos..]
                    .iter()
                    .position(|&byte| byte == 0)
                    .expect("NUL terminator");
                assert!(common <= name.len());
                name.truncate(common);
                name.extend_from_slice(&raw[pos..pos + len]);
                pos += len + 1;
                std::str::from_utf8(&name).expect("invalid UTF-8 in name");
            }
            assert_eq!(pos, raw.len());
        }
    }
    assert_eq!(offset, index.len());
    assert_eq!(start, data.len());
}

#[test]
fn rows_are_ordered_in_bounds_and_present_in_bitmap() {
    let cities = load_cities().1.len();
    let streets = u32at(NAMES_INDEX, 0);
    let neighborhoods = u32at(NAMES_INDEX, 4);
    let buckets = 100_000_000 / BUCKET_SIZE;
    assert_eq!(
        ROW_INDEX.len(),
        8004 + 4 * u32at(&cep_core::BITMAP, 16).div_ceil(128)
    );
    assert_eq!(u32at(ROW_INDEX, 0), 0);
    assert_eq!(u32at(ROW_INDEX, buckets * 4), ROWS.len());
    assert_eq!(DETAIL_INDEX.len(), (buckets + 1) * 4);
    assert_eq!(u32at(DETAIL_INDEX, 0), 0);
    assert_eq!(u32at(DETAIL_INDEX, buckets * 4), DETAILS.len());
    let mut p = 0;
    let mut catalogs = [0; 2];
    for n in &mut catalogs {
        *n = varint(CATALOGS, &mut p);
        let mut prev = None;
        for _ in 0..*n {
            let value = text(CATALOGS, cep_core::read_text(CATALOGS, &mut p));
            assert!(prev.is_none_or(|last| last < value));
            prev = Some(value);
        }
    }
    assert_eq!(p, CATALOGS.len());
    let mut total = 0;
    for bucket in 0..buckets {
        let start = u32at(ROW_INDEX, bucket * 4);
        let end = u32at(ROW_INDEX, (bucket + 1) * 4);
        assert_eq!(u32at(ROW_INDEX, 4004 + bucket * 4), total);
        let before = total;
        if start == end {
            check_details(bucket, 0, catalogs);
            continue;
        }
        let raw = decode_frame(&ROWS[start..end]);
        let mut pos = 0;
        let rows = cep_core::prefix_rows(&format!("{bucket:03}"), BUCKET_SIZE).unwrap();
        let mut cache = None;
        for _ in 0..varint(&raw, &mut pos) {
            let city = varint(&raw, &mut pos);
            assert!((1..=cities).contains(&city));
            let count = varint(&raw, &mut pos);
            assert!(count > 0);
            for _ in 0..count {
                let i = total - before;
                let row = rows[i];
                assert_eq!(row.city, city);
                assert_eq!(row.ordinal, i);
                assert_eq!(row.cep / BUCKET_SIZE, bucket);
                assert!(i == 0 || row.cep > rows[i - 1].cep);
                assert!(row.street <= streets && row.hood <= neighborhoods);
                assert!(cep_exists(row.cep));
                assert_eq!(cep_core::find_row(row.cep, &mut cache), Some(row));
                total += 1;
            }
        }
        assert_eq!(rows.len(), total - before);
        assert_eq!(varint(&raw, &mut pos), rows.len());
        let changes = [varint(&raw, &mut pos), varint(&raw, &mut pos)];
        for count in changes {
            let end = pos + rows.len().div_ceil(8);
            assert_eq!(
                raw[pos..end]
                    .iter()
                    .map(|x| x.count_ones() as usize)
                    .sum::<usize>(),
                count
            );
            pos = end;
        }
        assert_eq!(pos + 3 * changes[0] + 2 * changes[1], raw.len());
        check_details(bucket, total - before, catalogs);
    }
    assert_eq!(total, cep_core::data::CEP_COUNT);
    assert_eq!(total, bitmap_count());
}

// Every row has been found in the bitmap. Check its ranks and cardinality
// independently so that stray bits cannot introduce additional CEPs.
fn bitmap_count() -> usize {
    use cep_core::{u64at, BITMAP};
    let top = u32at(&BITMAP, 0);
    let middle = u32at(&BITMAP, 4);
    let leaves = u32at(&BITMAP, 16);
    assert_eq!(top, 100_000_000_usize.div_ceil(32_768));
    let mut rank = 20;
    let mut words = rank + (u32at(&BITMAP, 8) + u32at(&BITMAP, 12)) * 4;
    for (len, checkpoints, expected) in [
        (top, u32at(&BITMAP, 8), middle),
        (middle, u32at(&BITMAP, 12), leaves),
    ] {
        assert_eq!(checkpoints, len.div_ceil(16));
        let mut bits = 0;
        for i in 0..len {
            if i % 16 == 0 {
                assert_eq!(u32at(&BITMAP, rank), bits);
                rank += 4;
            }
            bits += u64at(&BITMAP, words).count_ones() as usize;
            words += 8;
        }
        assert_eq!(bits, expected);
    }
    assert_eq!(words + leaves, BITMAP.len());
    let mut total = 0;
    for (i, leaf) in BITMAP[words..].iter().enumerate() {
        if i % 128 == 0 {
            assert_eq!(u32at(ROW_INDEX, 8004 + 4 * (i / 128)), total);
        }
        total += leaf.count_ones() as usize;
    }
    total
}

fn check_details(bucket: usize, count: usize, catalogs: [usize; 2]) {
    let start = u32at(DETAIL_INDEX, bucket * 4);
    let end = u32at(DETAIL_INDEX, bucket * 4 + 4);
    if start == end {
        return;
    }
    let raw = decode_frame(&DETAILS[start..end]);
    let mut p = 0;
    let mut index = 0;
    while p < raw.len() {
        let first = p == 0;
        let delta = varint(&raw, &mut p);
        assert!(first || delta > 0);
        index += delta;
        assert!(index < count);
        let mask = raw[p];
        p += 1;
        assert!((1..32).contains(&mask));
        for (bit, max) in [1, 2].into_iter().zip(catalogs) {
            if mask & bit != 0 {
                assert!(varint(&raw, &mut p) <= max);
            }
        }
        for bit in [4, 8] {
            if mask & bit != 0 {
                let _ = text(&raw, cep_core::read_text(&raw, &mut p));
            }
        }
        if mask & 16 != 0 {
            assert!((1..=u32at(COMPLEMENT_INDEX, 0)).contains(&varint(&raw, &mut p)));
        }
    }
    assert_eq!(p, raw.len());
}
