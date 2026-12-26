use crate::codec::{read_text, u32at, varint, Text};
use crate::data::{CITIES, NAMES, NAMES_INDEX};
use crate::rows::{bucket_count, decode_bucket, RowDecoder};

pub const BUCKET_SIZE: usize = 100_000;
const NAME_CHUNK_SIZE: usize = 8_192;

#[derive(Debug)]
pub struct City {
    pub municipio: Text,
    pub uf: Text,
    pub ibge: u32,
    pub ddd: u8,
    pub siafi: Option<u16>,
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
    Some(decode_name(NAMES_INDEX, NAMES, base, id, NAME_CHUNK_SIZE))
}

pub(crate) fn decode_name(
    index: &[u8],
    data: &[u8],
    base: usize,
    id: usize,
    size: usize,
) -> String {
    let chunk = (id - 1) / size;
    let local = (id - 1) % size;
    let start = u32at(index, base + chunk * 4);
    let end = u32at(index, base + (chunk + 1) * 4);
    let raw = zstd::stream::decode_all(&data[start..end]).expect("valid zstd name chunk");
    let mut prev = Vec::new();
    for (common, suffix) in entries(&raw).take(local + 1) {
        prev.truncate(common);
        prev.extend_from_slice(suffix);
    }
    String::from_utf8(prev).expect("valid UTF-8 name")
}

// Prefix lengths are ULEB128 values. Suffixes may start inside a UTF-8 character.
pub(crate) fn entries(raw: &[u8]) -> impl Iterator<Item = (usize, &[u8])> {
    let mut p = 0;
    let count = varint(raw, &mut p);
    let mut start = p;
    for _ in 0..count {
        varint(raw, &mut start);
    }
    let mut suffixes = raw[start..].split(|&byte| byte == 0);
    (0..count).map(move |_| {
        (
            varint(raw, &mut p),
            suffixes.next().expect("missing suffix"),
        )
    })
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
        let encoded = varint(&dict, &mut p);
        assert!(encoded <= 10_000, "invalid SIAFI code");
        let siafi = u16::try_from(encoded).unwrap().checked_sub(1);
        cities.push(City {
            municipio,
            uf,
            ibge,
            ddd,
            siafi,
        });
    }
    assert_eq!(p, dict.len());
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
    find_row(cep, bucket_cache).map(|row| (row.city, row.street, row.hood))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub cep: usize,
    pub city: usize,
    pub street: usize,
    pub hood: usize,
    pub ordinal: usize,
}

/// Find a CEP and its position within the bucket, including rows in earlier city runs.
///
/// # Panics
/// Panics if the embedded bitmap and row data disagree.
pub fn find_row(cep: usize, bucket_cache: &mut Option<(usize, Vec<u8>)>) -> Option<Row> {
    let bucket = cep / BUCKET_SIZE;
    let ordinal = crate::bitmap::ordinal(cep)?;
    let rows = match bucket_cache {
        Some((cached, data)) if *cached == bucket => data.as_slice(),
        _ => bucket_cache
            .insert((
                bucket,
                decode_bucket(bucket).expect("bitmap entry requires a nonempty bucket"),
            ))
            .1
            .as_slice(),
    };
    let (city, street, hood) = crate::rows::at(rows, ordinal);
    Some(Row {
        cep,
        city,
        street,
        hood,
        ordinal,
    })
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
    Some(
        prefix_rows(prefix, limit)?
            .into_iter()
            .map(|r| (r.cep, r.city, r.street, r.hood))
            .collect(),
    )
}

/// Return matching rows with their positions for detail lookups.
#[must_use]
pub fn prefix_rows(prefix: &str, limit: usize) -> Option<Vec<Row>> {
    let (lo, hi) = parse_cep_prefix(prefix)?;
    if limit == 0 {
        return Some(Vec::new());
    }
    let max_bucket = bucket_count() - 1;
    let b_start = (lo / BUCKET_SIZE).min(max_bucket);
    let b_end = (hi / BUCKET_SIZE).min(max_bucket);
    let mut out = Vec::new();

    for bucket in b_start..=b_end {
        let Some(rows) = decode_bucket(bucket) else {
            continue;
        };
        let mut ordinal = 0;
        let mut decoder = RowDecoder::new(bucket, &rows);
        while let Some((city, run)) = decoder.next_run() {
            for (number, street, hood) in run {
                if number > hi {
                    return Some(out);
                }
                if number >= lo {
                    out.push(Row {
                        cep: number,
                        city,
                        street,
                        hood,
                        ordinal,
                    });
                    if out.len() >= limit {
                        return Some(out);
                    }
                }
                ordinal += 1;
            }
        }
    }
    Some(out)
}
