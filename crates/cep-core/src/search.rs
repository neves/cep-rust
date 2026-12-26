use std::collections::HashSet;

use crate::codec::{text, u32at, varint};
use crate::data::{NAMES, NAMES_INDEX};
use crate::format::{BatchNames, OutputFormat};
use crate::lookup::City;
use crate::rows::{bucket_count, decode_bucket, RowDecoder};
use crate::stats::{city_matches, fold_ascii};

#[derive(Debug, Default, Clone, Copy)]
pub struct SearchFilter<'a> {
    pub query: Option<&'a str>,
    pub uf: Option<&'a str>,
    pub ddd: Option<u8>,
    pub cidade: Option<&'a str>,
    pub ibge: Option<u32>,
}

impl SearchFilter<'_> {
    #[must_use]
    pub fn has_city_filter(&self) -> bool {
        self.uf.is_some() || self.ddd.is_some() || self.cidade.is_some() || self.ibge.is_some()
    }
}

fn find_matching_name_ids(query_folded: &str, hood: bool) -> HashSet<usize> {
    let street_chunks = u32at(NAMES_INDEX, 8);
    let hood_chunks = u32at(NAMES_INDEX, 12);
    let (chunks, base) = if hood {
        (hood_chunks, 16 + (street_chunks + 1) * 4)
    } else {
        (street_chunks, 16)
    };

    let mut matched = HashSet::new();
    let mut id = 1usize;
    for ch in 0..chunks {
        let start = u32at(NAMES_INDEX, base + ch * 4);
        let end = u32at(NAMES_INDEX, base + (ch + 1) * 4);
        let raw = zstd::stream::decode_all(&NAMES[start..end]).expect("valid zstd name chunk");
        let mut p = 0;
        let n = varint(&raw, &mut p);
        let mut prev = Vec::new();
        for _ in 0..n {
            let common = varint(&raw, &mut p);
            let len = varint(&raw, &mut p);
            prev.truncate(common);
            prev.extend_from_slice(&raw[p..p + len]);
            p += len;
            let name = std::str::from_utf8(&prev).expect("valid UTF-8 name");
            if fold_ascii(name).contains(query_folded) {
                matched.insert(id);
            }
            id += 1;
        }
    }
    matched
}

/// Stream-scan streets, neighborhoods, and city names with optional UF/DDD/city/IBGE filters.
///
/// # Panics
/// Panics if the embedded zstd row or name data is corrupted.
#[must_use]
pub fn search_ceps(
    filter: &SearchFilter<'_>,
    dict: &[u8],
    cities: &[City],
    limit: usize,
    fmt: OutputFormat,
) -> Vec<String> {
    if limit == 0 {
        return Vec::new();
    }

    let q_folded = filter
        .query
        .map(|q| fold_ascii(q.trim()))
        .filter(|q| !q.is_empty());
    let has_city_filter = filter.has_city_filter();

    if q_folded.is_none() && !has_city_filter {
        return Vec::new();
    }

    let uf_upper = filter.uf.map(str::to_ascii_uppercase);
    let cidade_folded = filter.cidade.map(|c| fold_ascii(c.trim()));

    let allowed_cities: Option<HashSet<usize>> = if has_city_filter {
        let set: HashSet<usize> = cities
            .iter()
            .enumerate()
            .filter(|(_, c)| {
                city_matches(
                    dict,
                    c,
                    filter.ibge,
                    filter.ddd,
                    uf_upper.as_deref(),
                    cidade_folded.as_deref(),
                )
            })
            .map(|(i, _)| i + 1)
            .collect();
        if set.is_empty() {
            return Vec::new();
        }
        Some(set)
    } else {
        None
    };

    let (street_ids, hood_ids, query_city_ids) = if let Some(ref qf) = q_folded {
        let s_ids = find_matching_name_ids(qf, false);
        let h_ids = find_matching_name_ids(qf, true);
        let c_ids: HashSet<usize> = cities
            .iter()
            .enumerate()
            .filter(|(i, c)| {
                allowed_cities
                    .as_ref()
                    .is_none_or(|allowed| allowed.contains(&(i + 1)))
                    && fold_ascii(text(dict, c.municipio)).contains(qf.as_str())
            })
            .map(|(i, _)| i + 1)
            .collect();
        if s_ids.is_empty() && h_ids.is_empty() && c_ids.is_empty() {
            return Vec::new();
        }
        (s_ids, h_ids, c_ids)
    } else {
        (HashSet::new(), HashSet::new(), HashSet::new())
    };

    let mut names = BatchNames::default();
    let mut out = Vec::new();
    for bucket in 0..bucket_count() {
        let Some(rows) = decode_bucket(bucket) else {
            continue;
        };
        let mut ordinal = 0;
        let mut decoder = RowDecoder::new(bucket, &rows);
        while let Some((city_id, run)) = decoder.next_run() {
            let city_allowed = allowed_cities
                .as_ref()
                .is_none_or(|allowed| allowed.contains(&city_id));
            let match_all_in_city = q_folded.is_none() || query_city_ids.contains(&city_id);
            for (number, street_id, hood_id) in run {
                if city_allowed
                    && (match_all_in_city
                        || street_ids.contains(&street_id)
                        || hood_ids.contains(&hood_id))
                {
                    let digits = format!("{number:08}");
                    out.push(names.format(
                        dict,
                        cities,
                        &digits,
                        crate::lookup::Row {
                            cep: number,
                            city: city_id,
                            street: street_id,
                            hood: hood_id,
                            ordinal,
                        },
                        fmt,
                    ));
                    if out.len() >= limit {
                        return out;
                    }
                }
                ordinal += 1;
            }
        }
    }
    out
}
