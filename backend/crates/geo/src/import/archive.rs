//! ZIP archives: a Takeout export, whole or of location history only, or
//! any ZIP of the files [`super`] reads.
//!
//! Only `.json` and `.gpx` entries whose start looks like location history
//! are read, so an archive of a whole Google account costs little more
//! than its location history. Limits follow the stamp archives' (#821):
//! the entry count and the sizes the central directory declares are
//! checked first, then every entry is read through a reader capped at what
//! is left of the budget, since the declared sizes are the uploader's word.
use std::io::{self, Read, Seek};

use zip::{ZipArchive, read::Config, unstable::read::ZipIterable};

use super::{
    Error, Format, Kind, Sink, gpx,
    json::{self, Limit},
    kind_of,
};

/// Most entries an archive may hold (a Takeout of a whole account has
/// thousands of files).
pub(super) const MAX_ENTRIES: usize = 20_000;
/// Most bytes the entries read may unpack to together.
pub(super) const MAX_UNPACKED_BYTES: u64 = 4 * 1024 * 1024 * 1024;
/// Most times larger they may be than the archive: JSON packs well, by
/// ten to thirty times; bombs pack by thousands.
pub(super) const MAX_RATIO: u64 = 100;
/// Bytes of an entry looked at before it is read.
const SNIFF_BYTES: u64 = 4096;

/// The keys that start a Google export, one of which is in its first bytes.
const GOOGLE_KEYS: &[&str] = &[
    "\"locations\"",
    "\"timelineObjects\"",
    "\"semanticSegments\"",
    "\"rawSignals\"",
    "\"userLocationProfile\"",
    "\"startTime\"",
];

pub(super) fn read<R: Read + Seek>(mut file: R, size: u64, sink: &mut Sink<'_>) -> Result<Vec<Format>, Error> {
    // `ZipArchive` reads the whole central directory into memory before its
    // length can be asked, and a 512 MB upload can declare millions of
    // entries: the count comes from the end record first, which this reads
    // without the entries.
    let entries =
        ZipIterable::try_new(&mut file, Config::default()).map_err(|error| Error::Invalid(error.to_string()))?.len();
    if entries > MAX_ENTRIES {
        return Err(Error::ArchiveTooLarge);
    }
    let mut archive = ZipArchive::new(file).map_err(|error| Error::Invalid(error.to_string()))?;
    if archive.len() > MAX_ENTRIES {
        return Err(Error::ArchiveTooLarge);
    }
    let mut budget = MAX_UNPACKED_BYTES.min(size.saturating_mul(MAX_RATIO));

    // The entries worth a look, in name order (a Takeout's months in order).
    let mut candidates = Vec::new();
    let mut declared = 0u64;
    for index in 0..archive.len() {
        let entry = archive.by_index(index).map_err(|error| Error::Invalid(error.to_string()))?;
        let name = entry.name().map_err(|error| Error::Invalid(error.to_string()))?.to_lowercase();
        if entry.is_file() && (name.ends_with(".json") || name.ends_with(".gpx")) {
            declared = declared.saturating_add(entry.size());
            candidates.push((name, index));
        }
    }
    if declared > budget {
        return Err(Error::ArchiveTooLarge);
    }
    candidates.sort();

    let mut formats = Vec::new();
    for (_, index) in candidates {
        let mut prefix = Vec::new();
        let entry = archive.by_index(index).map_err(|error| Error::Invalid(error.to_string()))?;
        entry.take(SNIFF_BYTES).read_to_end(&mut prefix).map_err(|error| Error::Invalid(error.to_string()))?;
        let kind = match kind_of(&prefix) {
            Some(Kind::Json) if looks_like_google(&prefix) => Kind::Json,
            Some(Kind::Gpx) => Kind::Gpx,
            _ => continue,
        };
        let entry = archive.by_index(index).map_err(|error| Error::Invalid(error.to_string()))?;
        let mut capped = Capped { inner: entry, left: budget };
        match kind {
            Kind::Json => formats.extend(json::read(&mut capped, sink)?),
            Kind::Gpx => {
                gpx::read(&mut capped, sink).map_err(|error| match error {
                    Error::Io(io) if is_over_budget(&io) => Error::ArchiveTooLarge,
                    other => other,
                })?;
                formats.push(Format::Gpx);
            }
            Kind::Zip => unreachable!("not a candidate"),
        }
        budget = capped.left;
    }
    formats.sort();
    formats.dedup();
    Ok(formats)
}

/// Whether the first bytes of a JSON entry are those of a Google export
/// (a Takeout has many other JSON files: settings, other products).
fn looks_like_google(prefix: &[u8]) -> bool {
    let text = String::from_utf8_lossy(prefix);
    GOOGLE_KEYS.iter().any(|key| text.contains(key))
}

fn is_over_budget(error: &io::Error) -> bool {
    error.get_ref().and_then(|inner| inner.downcast_ref::<Limit>()) == Some(&Limit::Archive)
}

/// Reads at most `left` bytes, then fails: whatever an entry's header says.
struct Capped<R> {
    inner: R,
    left: u64,
}

impl<R: Read> Read for Capped<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let wanted = buf.len().min(usize::try_from(self.left.saturating_add(1)).unwrap_or(usize::MAX));
        let read = self.inner.read(&mut buf[..wanted])?;
        if read as u64 > self.left {
            return Err(io::Error::other(Limit::Archive));
        }
        self.left -= read as u64;
        Ok(read)
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Write};

    use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

    use super::{
        super::{Item, fixtures},
        *,
    };

    fn zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        for (name, bytes) in entries {
            writer.start_file(*name, options).unwrap();
            writer.write_all(bytes).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    fn read_zip(bytes: Vec<u8>) -> Result<(Vec<Format>, usize), Error> {
        let mut count = 0;
        let size = bytes.len() as u64;
        let formats = super::super::read(Cursor::new(bytes), size, &mut |_| {
            count += 1;
            Ok(())
        })?;
        Ok((formats, count))
    }

    #[test]
    fn a_takeout_is_read_whatever_its_folders_are_called() {
        let records = fixtures::bytes("Records.json");
        let month = fixtures::bytes("2021_MARCH.json");
        let archive = zip(&[
            ("Takeout/ロケーション履歴（タイムライン）/Records.json", &records),
            ("Takeout/ロケーション履歴（タイムライン）/Semantic Location History/2021/2021_MARCH.json", &month),
            ("Takeout/ロケーション履歴（タイムライン）/Settings.json", br#"{"deviceSettings": []}"#),
            ("Takeout/Chrome/BrowserHistory.json", br#"{"Browser History": []}"#),
            ("Takeout/archive_browser.html", b"<html></html>"),
        ]);
        let (formats, count) = read_zip(archive).unwrap();
        assert_eq!(formats, [Format::TakeoutRecords, Format::TakeoutSemantic]);
        let (_, records_items) = fixtures::items("Records.json");
        let (_, month_items) = fixtures::items("2021_MARCH.json");
        assert_eq!(count, records_items.len() + month_items.len());
    }

    #[test]
    fn gpx_files_in_an_archive_are_read() {
        let archive = zip(&[("walks/a.GPX", &fixtures::bytes("walk-1.1.gpx")), ("notes.txt", b"hi")]);
        let (formats, count) = read_zip(archive).unwrap();
        assert_eq!(formats, [Format::Gpx]);
        assert!(count > 0);
    }

    #[test]
    fn an_archive_without_location_history_is_unsupported() {
        let archive = zip(&[("Takeout/Chrome/BrowserHistory.json", br#"{"Browser History": []}"#)]);
        assert!(matches!(read_zip(archive), Err(Error::Unsupported)));
    }

    #[test]
    fn an_archive_that_unpacks_to_too_much_is_refused() {
        // A few kilobytes that unpack to twenty megabytes: far past 100× the archive.
        let mut bomb = br#"{"locations": [], "padding": ""#.to_vec();
        bomb.extend(std::iter::repeat_n(b' ', 20 * 1024 * 1024));
        bomb.extend(br#""}"#);
        let archive = zip(&[("Records.json", &bomb)]);
        assert!(archive.len() < 1024 * 1024);
        assert!(matches!(read_zip(archive), Err(Error::ArchiveTooLarge)));
    }

    #[test]
    fn an_archive_of_too_many_entries_is_refused_before_they_are_listed() {
        let names: Vec<String> = (0..=MAX_ENTRIES).map(|i| format!("f{i}")).collect();
        let entries: Vec<(&str, &[u8])> = names.iter().map(|name| (name.as_str(), &b""[..])).collect();
        assert!(matches!(read_zip(zip(&entries)), Err(Error::ArchiveTooLarge)));
    }

    #[test]
    fn a_header_that_understates_its_size_is_caught_while_reading() {
        let mut inner = Capped { inner: Cursor::new(vec![b'x'; 100]), left: 10 };
        let mut sink = Vec::new();
        let error = inner.read_to_end(&mut sink).unwrap_err();
        assert!(is_over_budget(&error));
        let mut exact = Capped { inner: Cursor::new(vec![b'x'; 10]), left: 10 };
        assert_eq!(exact.read_to_end(&mut Vec::new()).unwrap(), 10);
    }

    #[test]
    fn items_come_out_as_they_would_from_the_files() {
        let archive = zip(&[("Records.json", &fixtures::bytes("Records.json"))]);
        let mut items = Vec::new();
        let size = archive.len() as u64;
        super::super::read(Cursor::new(archive), size, &mut |item| {
            items.push(item);
            Ok(())
        })
        .unwrap();
        let (_, expected) = fixtures::items("Records.json");
        assert_eq!(items, expected);
        assert!(items.iter().all(|item| matches!(item, Item::Fix(_))));
    }
}
