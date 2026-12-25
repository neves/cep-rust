//! Sparse exceptions are keyed by zero-based row position within a bucket.
use crate::codec::{read_text, text, u32at, varint};
use crate::data::{CATALOGS, COMPLEMENTS, COMPLEMENT_INDEX, DETAILS, DETAIL_INDEX};
use crate::lookup::{decode_name, BUCKET_SIZE};
use std::sync::LazyLock;

struct Catalogs {
    types: Vec<&'static str>,
    categories: Vec<&'static str>,
}

static CATALOG: LazyLock<Catalogs> = LazyLock::new(|| {
    let mut p = 0;
    let mut read = || {
        (0..varint(CATALOGS, &mut p))
            .map(|_| text(CATALOGS, read_text(CATALOGS, &mut p)))
            .collect()
    };
    let result = Catalogs {
        types: read(),
        categories: read(),
    };
    assert_eq!(p, CATALOGS.len());
    result
});

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Details {
    pub localidade: Option<String>,
    pub tipo_logradouro: Option<&'static str>,
    pub complemento: Option<String>,
    pub categoria: Option<&'static str>,
    pub unidade: Option<String>,
}

fn override_value(raw: &[u8], p: &mut usize, values: &[&'static str]) -> Option<&'static str> {
    varint(raw, p).checked_sub(1).map(|i| values[i])
}

/// Resolve the five extra fields using the row ordinal and decoded street.
///
/// # Panics
/// Panics if the embedded archive is corrupt.
#[must_use]
pub fn lookup_details(cep: usize, ordinal: usize, street: Option<&str>) -> Details {
    let mut result = Details {
        tipo_logradouro: street.and_then(|s| {
            let word = s.split_once(' ').map_or(s, |(first, _)| first);
            CATALOG
                .types
                .binary_search(&word)
                .ok()
                .map(|i| CATALOG.types[i])
        }),
        categoria: street.map(|_| "logradouro"),
        ..Details::default()
    };
    let pos = cep / BUCKET_SIZE * 4;
    let start = u32at(DETAIL_INDEX, pos);
    let end = u32at(DETAIL_INDEX, pos + 4);
    if start == end {
        return result;
    }
    let raw = zstd::stream::decode_all(&DETAILS[start..end]).expect("valid details");
    let mut p = 0;
    let mut index = 0;
    while p < raw.len() {
        index += varint(&raw, &mut p);
        if index > ordinal {
            break;
        }
        let mask = raw[p];
        p += 1;
        if index < ordinal {
            for bit in [1, 2, 4, 8, 16] {
                if mask & bit != 0 {
                    let value = varint(&raw, &mut p);
                    if bit == 4 || bit == 8 {
                        p += value;
                    }
                }
            }
            continue;
        }
        if mask & 1 != 0 {
            result.tipo_logradouro = override_value(&raw, &mut p, &CATALOG.types);
        }
        if mask & 2 != 0 {
            result.categoria = override_value(&raw, &mut p, &CATALOG.categories);
        }
        if mask & 4 != 0 {
            result.localidade = Some(text(&raw, read_text(&raw, &mut p)).to_owned());
        }
        if mask & 8 != 0 {
            result.unidade = Some(text(&raw, read_text(&raw, &mut p)).to_owned());
        }
        if mask & 16 != 0 {
            let id = varint(&raw, &mut p);
            result.complemento = Some(decode_name(COMPLEMENT_INDEX, COMPLEMENTS, 8, id, 256));
        }
        break;
    }
    result
}
