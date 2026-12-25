//! Decode the shared row format for point lookups, prefix scans, search and statistics.

use crate::codec::{u32at, varint};
use crate::data::{ROWS, ROW_INDEX};
use crate::lookup::BUCKET_SIZE;

pub(crate) fn bucket_count() -> usize {
    ROW_INDEX.len() / 4 - 1
}

pub(crate) fn decode_bucket(bucket: usize) -> Option<Vec<u8>> {
    let start = u32at(ROW_INDEX, bucket * 4);
    let end = u32at(ROW_INDEX, (bucket + 1) * 4);
    (start != end)
        .then(|| zstd::stream::decode_all(&ROWS[start..end]).expect("valid zstd row bucket"))
}

pub(crate) struct RowDecoder<'a> {
    bytes: &'a [u8],
    offset: usize,
    number: usize,
    runs_left: usize,
}

impl<'a> RowDecoder<'a> {
    pub(crate) fn new(bucket: usize, bytes: &'a [u8]) -> Self {
        let mut offset = 0;
        let runs_left = varint(bytes, &mut offset);
        Self {
            bytes,
            offset,
            number: bucket * BUCKET_SIZE,
            runs_left,
        }
    }

    // CEP deltas continue across city boundaries. Consume the whole run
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
            self.number += varint(self.bytes, &mut self.offset);
            let street = varint(self.bytes, &mut self.offset);
            let hood = varint(self.bytes, &mut self.offset);
            (self.number, street, hood)
        });
        Some((city, rows))
    }
}
