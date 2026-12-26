//! Decode the shared row format for point lookups, prefix scans, search and statistics.

use crate::codec::{u32at, varint};
use crate::data::{ROWS, ROW_INDEX};
use crate::lookup::BUCKET_SIZE;

pub(crate) fn bucket_count() -> usize {
    100_000_000 / BUCKET_SIZE
}

pub(crate) fn decode_bucket(bucket: usize) -> Option<Vec<u8>> {
    let start = u32at(ROW_INDEX, bucket * 4);
    let end = u32at(ROW_INDEX, (bucket + 1) * 4);
    (start != end)
        .then(|| zstd::stream::decode_all(&ROWS[start..end]).expect("valid zstd row bucket"))
}

fn count(mask: &[u8], i: usize) -> usize {
    crate::bitmap::pop(&mask[..i / 8]) + (mask[i / 8] & (255 >> (7 - i % 8))).count_ones() as usize
}
fn get(col: &[u8], n: usize, id: usize, street: bool) -> usize {
    if id == 0 {
        return 0;
    }
    let j = id - 1;
    col[j] as usize
        + 256 * col[j + n] as usize
        + if street {
            65536 * col[j + n * 2] as usize
        } else {
            0
        }
}
struct Columns<'a> {
    street_mask: &'a [u8],
    hood_mask: &'a [u8],
    street_bytes: &'a [u8],
    hood_bytes: &'a [u8],
    street_count: usize,
    hood_count: usize,
}
impl<'a> Columns<'a> {
    fn new(a: &'a [u8], mut p: usize) -> Self {
        let n = varint(a, &mut p);
        let street_count = varint(a, &mut p);
        let hood_count = varint(a, &mut p);
        let (street_mask, tail) = a[p..].split_at(n.div_ceil(8));
        let (hood_mask, tail) = tail.split_at(street_mask.len());
        let (street_bytes, hood_bytes) = tail.split_at(street_count * 3);
        assert_eq!(hood_bytes.len(), hood_count * 2);
        Self {
            street_mask,
            hood_mask,
            street_bytes,
            hood_bytes,
            street_count,
            hood_count,
        }
    }
    fn ids(&self, i: usize) -> (usize, usize) {
        (
            get(
                self.street_bytes,
                self.street_count,
                count(self.street_mask, i),
                true,
            ),
            get(
                self.hood_bytes,
                self.hood_count,
                count(self.hood_mask, i),
                false,
            ),
        )
    }
}

pub(crate) fn at(bytes: &[u8], ordinal: usize) -> (usize, usize, usize) {
    let mut p = 0;
    let mut city = 0;
    let mut end = 0;
    for _ in 0..varint(bytes, &mut p) {
        let id = varint(bytes, &mut p);
        end += varint(bytes, &mut p);
        if city == 0 && ordinal < end {
            city = id;
        }
    }
    let (street, hood) = Columns::new(bytes, p).ids(ordinal);
    (city, street, hood)
}

pub(crate) struct RowDecoder<'a> {
    bytes: &'a [u8],
    offset: usize,
    numbers: Box<dyn Iterator<Item = usize>>,
    columns: Columns<'a>,
    index: usize,
    street_changes: usize,
    hood_changes: usize,
    runs_left: usize,
}

impl<'a> RowDecoder<'a> {
    pub(crate) fn new(bucket: usize, bytes: &'a [u8]) -> Self {
        let mut offset = 0;
        let runs_left = varint(bytes, &mut offset);
        let mut p = offset;
        for _ in 0..runs_left {
            varint(bytes, &mut p);
            varint(bytes, &mut p);
        }
        Self {
            bytes,
            offset,
            numbers: Box::new(crate::bitmap::numbers(bucket * BUCKET_SIZE)),
            columns: Columns::new(bytes, p),
            index: 0,
            street_changes: 0,
            hood_changes: 0,
            runs_left,
        }
    }

    // Change masks continue across city boundaries. Consume the whole run
    // before requesting the next one, even when a city filter rejects it.
    pub(crate) fn next_run(
        &mut self,
    ) -> Option<(
        usize,
        impl ExactSizeIterator<Item = (usize, usize, usize)> + use<'_, 'a>,
    )> {
        if self.runs_left == 0 {
            return None;
        }
        self.runs_left -= 1;
        let city = varint(self.bytes, &mut self.offset);
        let count = varint(self.bytes, &mut self.offset);
        let rows = (0..count).map(move |_| {
            let i = self.index;
            self.index += 1;
            let c = &self.columns;
            self.street_changes += usize::from((c.street_mask[i / 8] >> (i % 8)) & 1);
            self.hood_changes += usize::from((c.hood_mask[i / 8] >> (i % 8)) & 1);
            (
                self.numbers.next().expect("bitmap covers rows"),
                get(c.street_bytes, c.street_count, self.street_changes, true),
                get(c.hood_bytes, c.hood_count, self.hood_changes, false),
            )
        });
        Some((city, rows))
    }
}
