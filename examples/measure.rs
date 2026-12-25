//! Convert the legacy CEP3 archive to the embedded lookup tables.

#[cfg(test)]
#[path = "measure/data_integrity.rs"]
mod data_integrity;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read;

use cep_core::{lookup::BUCKET_SIZE, u32at};
use flate2::read::GzDecoder;

type CityKey<'a> = (&'a str, &'a str, u32, u8);

struct Record {
    city: String,
    state: String,
    street: String,
    hood: String,
    ibge: u32,
    ddd: u8,
}

impl Record {
    fn city_key(&self) -> CityKey<'_> {
        (&self.city, &self.state, self.ibge, self.ddd)
    }
}

fn unzip(bytes: &[u8]) -> Vec<u8> {
    let mut raw = Vec::new();
    GzDecoder::new(bytes)
        .read_to_end(&mut raw)
        .expect("valid gzip frame");
    raw
}

fn read_records(bytes: &[u8]) -> BTreeMap<usize, Record> {
    let mut records = BTreeMap::new();
    for prefix in 0..10_000 {
        let start = u32at(bytes, prefix * 8 + 4);
        let end = u32at(bytes, (prefix + 1) * 8 + 4);
        if start == end {
            continue;
        }
        let groups: Vec<serde_json::Value> =
            serde_json::from_slice(&unzip(&bytes[start..end])).expect("CEP3 groups");
        for group in groups {
            let number = |index: usize| group[index].as_u64().expect("numeric group field");
            let offset = usize::try_from(number(2)).expect("row offset");
            let size = usize::try_from(number(3)).expect("row frame length");
            let mut row_index = usize::try_from(number(4)).expect("first row");
            let rows: Vec<Vec<Option<String>>> =
                serde_json::from_slice(&unzip(&bytes[offset..offset + size])).expect("CEP3 rows");
            // CEP3 counts the first delta from one before the prefix range.
            // Accumulate one-based offsets to avoid underflow for prefix zero.
            let mut position = 0;
            let mut delta = 0;
            // CEP3 encodes deltas as hexadecimal digits with a continuation bit.
            for byte in group[5].as_str().expect("encoded deltas").bytes() {
                let digit = usize::from(byte - 35);
                delta = delta * 16 + (digit & 15);
                if digit < 16 {
                    position += delta;
                    assert!((1..=10_000).contains(&position), "CEP outside prefix");
                    let cep = prefix * 10_000 + (position - 1);
                    delta = 0;
                    let row = &rows[row_index];
                    row_index += 1;
                    records.entry(cep).or_insert_with(|| Record {
                        city: group[0].as_str().expect("city").to_owned(),
                        state: group[1].as_str().expect("state").to_owned(),
                        street: row[0].clone().unwrap_or_default(),
                        hood: row[1].clone().unwrap_or_default(),
                        ibge: u32::try_from(number(6)).expect("IBGE code"),
                        ddd: u8::try_from(number(7)).expect("DDD code"),
                    });
                }
            }
        }
    }
    records
}

fn put(mut value: usize, output: &mut Vec<u8>) {
    while value >= 128 {
        output.push(value.to_le_bytes()[0] | 128);
        value >>= 7;
    }
    output.push(value.to_le_bytes()[0]);
}

fn index_value(value: usize) -> u32 {
    u32::try_from(value).expect("index must fit the 32-bit file format")
}

fn compress(raw: &[u8]) -> Vec<u8> {
    zstd::stream::encode_all(raw, 19).expect("compress lookup data")
}

fn ids<T: Ord + Copy>(items: BTreeSet<T>) -> BTreeMap<T, usize> {
    items
        .into_iter()
        .enumerate()
        .map(|(i, key)| (key, i + 1))
        .collect()
}

fn encode_rows(
    records: &BTreeMap<usize, Record>,
    cities: &BTreeMap<CityKey<'_>, usize>,
    streets: &BTreeMap<&str, usize>,
    hoods: &BTreeMap<&str, usize>,
) -> (Vec<u8>, Vec<u8>) {
    let mut rows = Vec::new();
    let mut index = Vec::new();
    for bucket in 0..100_000_000 / BUCKET_SIZE {
        index.extend(index_value(rows.len()).to_le_bytes());
        let mut previous = bucket * BUCKET_SIZE;
        let entries: Vec<_> = records.range(previous..previous + BUCKET_SIZE).collect();
        if entries.is_empty() {
            continue;
        }
        let runs = entries.chunk_by(|(_, left), (_, right)| left.city_key() == right.city_key());
        let mut raw = Vec::new();
        put(runs.clone().count(), &mut raw);
        for run in runs {
            put(cities[&run[0].1.city_key()], &mut raw);
            put(run.len(), &mut raw);
            for &(cep, record) in run {
                put(*cep - previous, &mut raw);
                put(
                    streets.get(record.street.as_str()).copied().unwrap_or(0),
                    &mut raw,
                );
                put(
                    hoods.get(record.hood.as_str()).copied().unwrap_or(0),
                    &mut raw,
                );
                previous = *cep;
            }
        }
        rows.extend(compress(&raw));
    }
    index.extend(index_value(rows.len()).to_le_bytes());
    (rows, index)
}

fn encode_cities(cities: &BTreeMap<CityKey<'_>, usize>) -> Vec<u8> {
    let mut raw = Vec::new();
    put(cities.len(), &mut raw);
    for &(city, state, ibge, ddd) in cities.keys() {
        for text in [city, state] {
            put(text.len(), &mut raw);
            raw.extend(text.as_bytes());
        }
        put(ibge as usize, &mut raw);
        raw.push(ddd);
    }
    raw
}

fn encode_names(
    streets: &BTreeMap<&str, usize>,
    hoods: &BTreeMap<&str, usize>,
) -> (Vec<u8>, Vec<u8>) {
    const CHUNK: usize = 16_384;
    let mut names = Vec::new();
    let mut index = Vec::new();
    for count in [
        streets.len(),
        hoods.len(),
        streets.len().div_ceil(CHUNK),
        hoods.len().div_ceil(CHUNK),
    ] {
        index.extend(index_value(count).to_le_bytes());
    }
    for set in [streets, hoods] {
        index.extend(index_value(names.len()).to_le_bytes());
        let keys: Vec<_> = set.keys().copied().collect();
        for entries in keys.chunks(CHUNK) {
            let mut raw = Vec::new();
            put(entries.len(), &mut raw);
            let mut previous: &[u8] = &[];
            for name in entries {
                let bytes = name.as_bytes();
                let common = previous
                    .iter()
                    .zip(bytes)
                    .take_while(|(a, b)| a == b)
                    .count();
                let suffix = &bytes[common..];
                put(common, &mut raw);
                put(suffix.len(), &mut raw);
                raw.extend(suffix);
                previous = bytes;
            }
            names.extend(compress(&raw));
            index.extend(index_value(names.len()).to_le_bytes());
        }
    }
    (names, index)
}

fn main() -> std::io::Result<()> {
    let path = std::env::args()
        .nth(1)
        .expect("uso: measure <caminho-para-cep3.bin>");
    let records = read_records(&fs::read(path)?);
    let cities = ids(records.values().map(Record::city_key).collect());
    let streets = ids(records
        .values()
        .map(|r| r.street.as_str())
        .filter(|s| !s.is_empty())
        .collect());
    let hoods = ids(records
        .values()
        .map(|r| r.hood.as_str())
        .filter(|s| !s.is_empty())
        .collect());
    let string_bytes = streets
        .keys()
        .chain(hoods.keys())
        .map(|s| s.len() + 1)
        .sum::<usize>()
        + cities
            .keys()
            .map(|(city, state, _, _)| city.len() + state.len() + 1)
            .sum::<usize>();
    println!(
        "records={} cities={} streets={} hoods={} stringbytes={string_bytes}",
        records.len(),
        cities.len(),
        streets.len(),
        hoods.len()
    );

    let (rows, row_index) = encode_rows(&records, &cities, &streets, &hoods);
    let cities_raw = encode_cities(&cities);
    let (names, name_index) = encode_names(&streets, &hoods);
    fs::write("data/cities.zst", compress(&cities_raw))?;
    fs::write("data/names.zst", &names)?;
    fs::write("data/names.idx", &name_index)?;
    fs::write("data/rows.zst", &rows)?;
    fs::write("data/rows.idx", &row_index)?;
    println!(
        "cities_raw={} names_frames={} names_index={} row_frames={} row_index={}",
        cities_raw.len(),
        names.len(),
        name_index.len(),
        rows.len(),
        row_index.len()
    );
    Ok(())
}
