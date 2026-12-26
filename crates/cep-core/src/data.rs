// build.rs validates the header, section boundaries and CRC before compilation.
const PACKAGE: &[u8] = include_bytes!("../../../data/cep.bin");

const fn field(i: usize) -> usize {
    u32::from_le_bytes([PACKAGE[i], PACKAGE[i + 1], PACKAGE[i + 2], PACKAGE[i + 3]]) as usize
}

const fn section(index: usize) -> &'static [u8] {
    let offset = 16 + index * 4;
    let start = field(offset);
    let end = field(offset + 4);
    PACKAGE.split_at(start).1.split_at(end - start).0
}

pub const CEP_COUNT: usize = field(8);
/// One shared allocation, initialized on the first operation that needs CEP numbers.
pub static BITMAP: std::sync::LazyLock<Box<[u8]>> = std::sync::LazyLock::new(|| {
    let frame = section(0);
    let size = zstd::zstd_safe::get_frame_content_size(frame)
        .expect("valid bitmap header")
        .expect("bitmap frame declares its size");
    zstd::bulk::decompress(frame, usize::try_from(size).expect("bitmap fits memory"))
        .expect("valid zstd bitmap")
        .into_boxed_slice()
});
pub static CITIES: &[u8] = section(1);
pub static NAMES_INDEX: &[u8] = section(2);
pub static NAMES: &[u8] = section(3);
pub static ROW_INDEX: &[u8] = section(4);
pub static ROWS: &[u8] = section(5);

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const DB_UPDATED_AT: &str = env!("DB_UPDATED_AT");

pub static CATALOGS: &[u8] = section(6);
pub static COMPLEMENT_INDEX: &[u8] = section(7);
pub static COMPLEMENTS: &[u8] = section(8);
pub static DETAIL_INDEX: &[u8] = section(9);
pub static DETAILS: &[u8] = section(10);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sections_cover_the_payload() {
        let mut offset = 68;
        for i in 0..11 {
            assert_eq!(field(16 + i * 4), offset);
            offset += section(i).len();
        }
        assert_eq!(offset, PACKAGE.len());
    }
}
