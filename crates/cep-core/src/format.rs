use std::fmt::Write as _;

use crate::codec::text;
use crate::lookup::{find_row, lookup_name, City, Row};
use crate::{lookup_details, Details};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputFormat {
    Json,
    Pretty,
    Tsv,
    Csv,
}

#[must_use]
pub fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '\"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c < ' ' => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[must_use]
pub fn csv_field(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_owned()
    }
}

#[must_use]
pub fn format_null(cep: &str) -> String {
    format_null_with(cep, OutputFormat::Json)
}

#[must_use]
pub fn format_null_with(cep: &str, fmt: OutputFormat) -> String {
    render(cep, None, None, None, &Details::default(), fmt)
}

fn render(
    digits: &str,
    city: Option<(&str, &str, &City)>,
    street: Option<&str>,
    hood: Option<&str>,
    details: &Details,
    fmt: OutputFormat,
) -> String {
    let ibge = city.map(|(_, _, c)| c.ibge.to_string());
    let ddd = city.map(|(_, _, c)| c.ddd.to_string());
    let siafi = city
        .and_then(|(_, _, c)| c.siafi)
        .map(|code| code.to_string());
    let fields = [
        ("cep", Some(digits)),
        ("municipio", city.map(|(name, _, _)| name)),
        ("uf", city.map(|(_, uf, _)| uf)),
        ("codigoIbge", ibge.as_deref()),
        ("ddd", ddd.as_deref()),
        ("logradouro", street),
        ("bairro", hood),
        ("localidade", details.localidade.as_deref()),
        ("tipoLogradouro", details.tipo_logradouro),
        ("complemento", details.complemento.as_deref()),
        ("categoria", details.categoria),
        ("unidade", details.unidade.as_deref()),
        ("siafi", siafi.as_deref()),
    ];
    let mut out = String::with_capacity(256);
    let json = matches!(fmt, OutputFormat::Json | OutputFormat::Pretty);
    let pretty = fmt == OutputFormat::Pretty;
    if json {
        out.push('{');
    }
    for (i, (key, value)) in fields.into_iter().enumerate() {
        if i != 0 {
            out.push(if fmt == OutputFormat::Tsv { '\t' } else { ',' });
        }
        if json {
            if pretty {
                out.push_str("\n  ");
            }
            let _ = write!(out, "\"{key}\":");
            if pretty {
                out.push(' ');
            }
            match value {
                None => out.push_str("null"),
                Some(v) if matches!(key, "codigoIbge" | "ddd" | "siafi") => out.push_str(v),
                Some(v) => out.push_str(&quote(v)),
            }
        } else if fmt == OutputFormat::Csv {
            out.push_str(&csv_field(value.unwrap_or_default()));
        } else {
            out.push_str(value.unwrap_or_default());
        }
    }
    if pretty {
        out.push('\n');
    }
    if json {
        out.push('}');
    }
    out
}

/// Format a previously decoded row, using its bucket position for sparse fields.
///
/// # Panics
/// Panics for invalid dictionary IDs or corrupt data.
#[must_use]
pub fn format_row(
    dict: &[u8],
    cities: &[City],
    digits: &str,
    row: Row,
    fmt: OutputFormat,
) -> String {
    BatchNames::default().format(dict, cities, digits, row, fmt)
}

/// Retain only the previous street and neighborhood within a list of results.
#[derive(Default)]
pub struct BatchNames {
    street: (usize, Option<String>),
    hood: (usize, Option<String>),
}
impl BatchNames {
    /// Format a row, reusing names repeated by adjacent rows.
    ///
    /// # Panics
    /// Panics for invalid dictionary IDs or corrupt data.
    pub fn format(
        &mut self,
        dict: &[u8],
        cities: &[City],
        digits: &str,
        row: Row,
        fmt: OutputFormat,
    ) -> String {
        let c = &cities[row.city - 1];
        if self.street.0 != row.street {
            self.street = (row.street, lookup_name(row.street, false));
        }
        if self.hood.0 != row.hood {
            self.hood = (row.hood, lookup_name(row.hood, true));
        }
        let street = &self.street.1;
        let hood = &self.hood.1;
        let details = lookup_details(row.cep, row.ordinal, street.as_deref());
        render(
            digits,
            Some((text(dict, c.municipio), text(dict, c.uf), c)),
            street.as_deref(),
            hood.as_deref(),
            &details,
            fmt,
        )
    }
}

/// Compatibility entry point for callers that have only the three original IDs.
#[must_use]
pub fn format_row_fields(
    dict: &[u8],
    cities: &[City],
    digits: &str,
    ci: usize,
    si: usize,
    hi: usize,
    fmt: OutputFormat,
) -> String {
    let Some(row) = digits.parse().ok().and_then(|n| find_row(n, &mut None)) else {
        return format_null_with(digits, fmt);
    };
    format_row(
        dict,
        cities,
        digits,
        Row {
            city: ci,
            street: si,
            hood: hi,
            ..row
        },
        fmt,
    )
}
pub fn format_lookup_json(
    dict: &[u8],
    cities: &[City],
    bucket_cache: &mut Option<(usize, Vec<u8>)>,
    cep: usize,
    digits: &str,
) -> String {
    format_lookup_with(dict, cities, bucket_cache, cep, digits, OutputFormat::Json)
}

/// Format a lookup result for an existing CEP using the requested output format.
///
/// # Panics
/// Panics if `cep` is not present in the embedded row data.
pub fn format_lookup_with(
    dict: &[u8],
    cities: &[City],
    bucket_cache: &mut Option<(usize, Vec<u8>)>,
    cep: usize,
    digits: &str,
    fmt: OutputFormat,
) -> String {
    let row = find_row(cep, bucket_cache).expect("existing CEP must have a row");
    format_row(dict, cities, digits, row, fmt)
}
