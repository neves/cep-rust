use std::fs;

fn days_to_ymd(mut days: i64) -> (i64, u32, u32) {
    // Civil date algorithm (Howard Hinnant)
    days += 719_468;
    let era = if days >= 0 { days } else { days - 146_096 } / 146_097;
    let doe = (days - era * 146_097).cast_unsigned();
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe.cast_signed() + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = y + i64::from(m <= 2);
    (
        y,
        u32::try_from(m).expect("month in 1..=12"),
        u32::try_from(d).expect("day in 1..=31"),
    )
}

fn format_iso_utc(secs: u64) -> String {
    let days = (secs / 86_400).cast_signed();
    let rem = secs % 86_400;
    let hour = rem / 3_600;
    let min = (rem % 3_600) / 60;
    let sec = rem % 60;
    let (y, m, d) = days_to_ymd(days);
    format!("{y:04}-{m:02}-{d:02}T{hour:02}:{min:02}:{sec:02}Z")
}

fn main() {
    const FILE: &str = "../../data/cep.bin";
    println!("cargo:rerun-if-changed={FILE}");
    let mut bytes = fs::read(FILE).expect("read cep.bin");
    assert!(
        bytes.len() >= 68 && &bytes[..4] == b"CEPB",
        "invalid CEPB header"
    );
    let checksum = u32::from_le_bytes(bytes[64..68].try_into().unwrap());
    bytes[64..68].fill(0);
    assert_eq!(crc32fast::hash(&bytes), checksum, "invalid CEPB checksum");
    let field = |i: usize| u32::from_le_bytes(bytes[i..i + 4].try_into().unwrap());
    assert_eq!(field(4), 2, "unsupported CEPB version");
    assert!(field(8) > 0, "empty CEPB archive");
    assert_eq!(field(16), 68, "invalid CEPB header size");
    for pos in (16..60).step_by(4) {
        assert!(field(pos) <= field(pos + 4), "invalid CEPB section order");
    }
    assert_eq!(field(60) as usize, bytes.len(), "invalid CEPB size");
    let ts = format_iso_utc(u64::from(field(12)));
    println!("cargo:rustc-env=DB_UPDATED_AT={ts}");
}
