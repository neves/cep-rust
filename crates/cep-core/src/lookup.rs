use crate::codec::{read_text, u32at, varint, Text};
use crate::data::{CITIES, NAMES, NAMES_INDEX, ROWS, ROW_INDEX};

pub const BUCKET_SIZE: usize = 100_000;
const NAME_CHUNK_SIZE: usize = 16_384;

#[derive(Debug)]
pub struct City {
    pub municipio: Text,
    pub uf: Text,
    pub ibge: u32,
    pub ddd: u8,
}

/// Look up a street (`hood = false`) or neighborhood (`hood = true`) name by 1-based ID.
///
/// # Panics
/// Panics if the embedded zstd name chunk is corrupted or not valid UTF-8.
#[must_use]
pub fn lookup_name(id: usize, hood: bool) -> Option<String> {
    if id == 0 {
        return None;
    }
    let street_count = u32at(NAMES_INDEX, 0);
    let hood_count = u32at(NAMES_INDEX, 4);
    let street_chunks = u32at(NAMES_INDEX, 8);
    let (count, base) = if hood {
        (hood_count, 16 + (street_chunks + 1) * 4)
    } else {
        (street_count, 16)
    };
    if id > count {
        return None;
    }
    let chunk = (id - 1) / NAME_CHUNK_SIZE;
    let local = (id - 1) % NAME_CHUNK_SIZE;
    let start = u32at(NAMES_INDEX, base + chunk * 4);
    let end = u32at(NAMES_INDEX, base + (chunk + 1) * 4);
    let raw = zstd::stream::decode_all(&NAMES[start..end]).expect("valid zstd name chunk");
    let mut p = 0;
    let _n = varint(&raw, &mut p);
    let mut prev = Vec::new();
    for _ in 0..=local {
        let common = varint(&raw, &mut p);
        let len = varint(&raw, &mut p);
        prev.truncate(common);
        prev.extend_from_slice(&raw[p..p + len]);
        p += len;
    }
    Some(String::from_utf8(prev).expect("valid UTF-8 name"))
}

/// Decode the embedded city dictionary.
///
/// # Panics
/// Panics if the embedded zstd cities dictionary is corrupted.
#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    reason = "IBGE municipality codes fit in 7 decimal digits (< u32::MAX)"
)]
pub fn load_cities() -> (Vec<u8>, Vec<City>) {
    let dict = zstd::stream::decode_all(CITIES).expect("valid zstd cities dictionary");
    let mut p = 0;
    let count = varint(&dict, &mut p);
    let mut cities = Vec::with_capacity(count);
    for _ in 0..count {
        let municipio = read_text(&dict, &mut p);
        let uf = read_text(&dict, &mut p);
        let ibge = varint(&dict, &mut p) as u32;
        let ddd = dict[p];
        p += 1;
        cities.push(City {
            municipio,
            uf,
            ibge,
            ddd,
        });
    }
    (dict, cities)
}

/// Look up `(city_id, street_id, hood_id)` for a numeric CEP, caching the decoded bucket.
///
/// # Panics
/// Panics if the embedded zstd row bucket is corrupted.
pub fn lookup_row(
    cep: usize,
    bucket_cache: &mut Option<(usize, Vec<u8>)>,
) -> Option<(usize, usize, usize)> {
    let bucket = cep / BUCKET_SIZE;
    let start = u32at(ROW_INDEX, bucket * 4);
    let end = u32at(ROW_INDEX, (bucket + 1) * 4);
    if start == end {
        return None;
    }
    let rows: &[u8] = match bucket_cache {
        Some((b, data)) if *b == bucket => data.as_slice(),
        _ => {
            let decoded = zstd::stream::decode_all(&ROWS[start..end]).expect("valid zstd row bucket");
            bucket_cache.insert((bucket, decoded)).1.as_slice()
        }
    };

    let mut q = 0;
    let mut number = bucket * BUCKET_SIZE;
    let runs = varint(rows, &mut q);
    for _ in 0..runs {
        let city = varint(rows, &mut q);
        let count = varint(rows, &mut q);
        for _ in 0..count {
            number += varint(rows, &mut q);
            let street = varint(rows, &mut q);
            let hood = varint(rows, &mut q);
            if number == cep {
                return Some((city, street, hood));
            }
            if number > cep {
                return None;
            }
        }
    }
    None
}

/// Parse a 1..=8 digit CEP prefix (hyphens ignored) into an inclusive `(lo, hi)` range.
#[must_use]
#[expect(clippy::cast_possible_truncation, reason = "len is in 1..=8")]
pub fn parse_cep_prefix(prefix: &str) -> Option<(usize, usize)> {
    let mut val = 0usize;
    let mut len = 0usize;
    for &b in prefix.as_bytes() {
        if b == b'-' {
            continue;
        }
        if len >= 8 || !b.is_ascii_digit() {
            return None;
        }
        val = val * 10 + usize::from(b - b'0');
        len += 1;
    }
    if len == 0 {
        return None;
    }
    let scale = 10usize.pow((8 - len) as u32);
    let lo = val * scale;
    let hi = lo + scale - 1;
    Some((lo, hi))
}

/// Return up to `limit` rows `(cep, city_id, street_id, hood_id)` matching the given CEP prefix.
///
/// # Panics
/// Panics if the embedded zstd row data is corrupted.
#[must_use]
pub fn lookup_prefix(prefix: &str, limit: usize) -> Option<Vec<(usize, usize, usize, usize)>> {
    let (lo, hi) = parse_cep_prefix(prefix)?;
    if limit == 0 {
        return Some(Vec::new());
    }
    let max_bucket = (ROW_INDEX.len() / 4) - 2;
    let b_start = (lo / BUCKET_SIZE).min(max_bucket);
    let b_end = (hi / BUCKET_SIZE).min(max_bucket);
    let mut out = Vec::new();

    for bucket in b_start..=b_end {
        let start = u32at(ROW_INDEX, bucket * 4);
        let end = u32at(ROW_INDEX, (bucket + 1) * 4);
        if start == end {
            continue;
        }
        let rows = zstd::stream::decode_all(&ROWS[start..end]).expect("valid zstd row bucket");
        let mut q = 0;
        let mut number = bucket * BUCKET_SIZE;
        let runs = varint(&rows, &mut q);
        for _ in 0..runs {
            let city = varint(&rows, &mut q);
            let count = varint(&rows, &mut q);
            for _ in 0..count {
                number += varint(&rows, &mut q);
                let street = varint(&rows, &mut q);
                let hood = varint(&rows, &mut q);
                if number > hi {
                    return Some(out);
                }
                if number >= lo {
                    out.push((number, city, street, hood));
                    if out.len() >= limit {
                        return Some(out);
                    }
                }
            }
        }
    }
    Some(out)
}
