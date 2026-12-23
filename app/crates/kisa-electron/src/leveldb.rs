//! Reads all of a LevelDB database that nobody has open, without changing it.
//!
//! Of a record written more than once the last one counts, which its sequence number tells. The
//! list of files that are in use is not looked at: LevelDB removes the others itself, and all that
//! one left behind could do is bring back something deleted.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;

const LOG_BLOCK: usize = 32 * 1024;
const LOG_HEADER: usize = 7;
const FOOTER: usize = 48;
const MAGIC: [u8; 8] = 0xdb47_7524_8b80_fb57_u64.to_le_bytes();

type Records = BTreeMap<Vec<u8>, Vec<u8>>;

/// By key, the number of the last change and what it left there.
#[derive(Default)]
struct Changes(BTreeMap<Vec<u8>, (u64, Option<Vec<u8>>)>);

impl Changes {
    fn add(&mut self, key: &[u8], number: u64, value: Option<&[u8]>) {
        let is_newer = self.0.get(key).is_none_or(|(known, _)| number >= *known);

        if is_newer {
            self.0
                .insert(key.to_vec(), (number, value.map(<[u8]>::to_vec)));
        }
    }
}

/// `Ok(None)` when a table is damaged. The end of a log may be missing after a crash, which is no
/// damage.
pub fn read(folder: &Path) -> io::Result<Option<Records>> {
    let mut changes = Changes::default();

    for entry in fs::read_dir(folder)? {
        let path = entry?.path();

        let extension = path.extension().and_then(|extension| extension.to_str());

        if extension == Some("log") {
            read_log(&fs::read(&path)?, &mut changes);
        } else if matches!(extension, Some("ldb" | "sst"))
            && read_table(&fs::read(&path)?, &mut changes).is_none()
        {
            return Ok(None);
        }
    }

    Ok(Some(
        changes
            .0
            .into_iter()
            .filter_map(|(key, (_, value))| Some((key, value?)))
            .collect(),
    ))
}

fn read_log(log: &[u8], changes: &mut Changes) {
    let mut batch = Vec::new();

    for mut block in log.chunks(LOG_BLOCK) {
        while let Some((header, rest)) = block.split_first_chunk::<LOG_HEADER>() {
            let [_, _, _, _, low, high, kind] = *header;
            let length = usize::from(u16::from_le_bytes([low, high]));
            let Some((part, rest)) = rest.split_at_checked(length) else {
                return;
            };
            block = rest;

            // Whole, first, middle and last. Anything else is space nothing was written to.
            match kind {
                1 | 2 => batch = part.to_vec(),
                3 | 4 => batch.extend_from_slice(part),
                _ => break,
            }

            if matches!(kind, 1 | 4) && read_batch(&batch, changes).is_none() {
                return;
            }
        }
    }
}

fn read_batch(batch: &[u8], changes: &mut Changes) -> Option<()> {
    let (first, rest) = batch.split_first_chunk()?;
    let (count, mut rest) = rest.split_first_chunk()?;
    let first = u64::from_le_bytes(*first);

    for index in 0..u32::from_le_bytes(*count) {
        let kind = *rest.split_off_first()?;
        let key = sized(&mut rest)?;
        let value = match kind {
            0 => None,
            1 => Some(sized(&mut rest)?),
            _ => return None,
        };
        changes.add(key, first.checked_add(u64::from(index))?, value);
    }

    Some(())
}

fn read_table(table: &[u8], changes: &mut Changes) -> Option<()> {
    let mut footer = table.last_chunk::<FOOTER>()?.strip_suffix(&MAGIC)?;
    // An index of filters, which are not needed to read everything.
    handle(&mut footer)?;
    let index = block(table, handle(&mut footer)?)?;

    for_each(&index, |_, mut place| {
        let records = block(table, handle(&mut place)?)?;

        for_each(&records, |key, value| {
            let (key, last) = key.split_last_chunk()?;
            let last = u64::from_le_bytes(*last);
            changes.add(key, last >> 8, (last & 0xff == 1).then_some(value));

            Some(())
        })
    })
}

/// The part of a table at an offset and of a length.
fn block(table: &[u8], (offset, length): (usize, usize)) -> Option<Vec<u8>> {
    let end = offset.checked_add(length)?;
    let contents = table.get(offset..end)?;

    match table.get(end)? {
        0 => Some(contents.to_vec()),
        1 => snap::raw::Decoder::new().decompress_vec(contents).ok(),
        _ => None,
    }
}

/// Every key begins with a part of the one before it.
fn for_each(block: &[u8], mut act: impl FnMut(&[u8], &[u8]) -> Option<()>) -> Option<()> {
    let (records, restarts) = block.split_last_chunk()?;
    let restarts = usize::try_from(u32::from_le_bytes(*restarts)).ok()?;
    let end = records.len().checked_sub(restarts.checked_mul(4)?)?;
    let mut records = &records[..end];
    let mut key = Vec::new();

    while !records.is_empty() {
        let shared = number(&mut records)?;
        let own = number(&mut records)?;
        let length = number(&mut records)?;

        if shared > key.len() {
            return None;
        }

        key.truncate(shared);
        key.extend_from_slice(records.split_off(..own)?);
        act(&key, records.split_off(..length)?)?;
    }

    Some(())
}

fn handle(bytes: &mut &[u8]) -> Option<(usize, usize)> {
    Some((number(bytes)?, number(bytes)?))
}

fn sized<'a>(bytes: &mut &'a [u8]) -> Option<&'a [u8]> {
    let length = number(bytes)?;
    bytes.split_off(..length)
}

/// Seven bits a byte, the lowest first. The top bit says that more follow.
fn number(bytes: &mut &[u8]) -> Option<usize> {
    let mut number = 0_u64;

    for shift in (0..64).step_by(7) {
        let byte = *bytes.split_off_first()?;
        number |= u64::from(byte & 0x7f) << shift;

        if byte & 0x80 == 0 {
            return usize::try_from(number).ok();
        }
    }

    None
}
