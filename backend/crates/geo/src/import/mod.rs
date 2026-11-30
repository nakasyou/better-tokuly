//! Reading location history exported elsewhere (#952): Google Takeout
//! (`Records.json`, Semantic Location History), Google Maps Timeline
//! exports (`Timeline.json` from Android, `location-history.json` from iOS)
//! and GPX, alone or in a ZIP archive.
//!
//! Pure: a file in, [`Item`]s out, handed over one at a time, so an export
//! of any size is read in bounded memory. What becomes of them (footprints,
//! place suggestions) is the import's business.
//!
//! The format is told from the content, never from the file name: Takeout
//! names its folders in the account's language.
//!
//! - **Records.json**: `{"locations": [...]}` of `latitudeE7`/`longitudeE7`,
//!   `timestamp` (ISO, since about 2022) or `timestampMs` (older), `accuracy`.
//! - **Semantic Location History**: `{"timelineObjects": [...]}`, one month
//!   per file, of `placeVisit` (a `location` with `name`, `address`,
//!   `placeId`, `semanticType`) and `activitySegment` (`simplifiedRawPath`,
//!   `waypointPath`), with E7 coordinates and ISO times.
//! - **Timeline on Android**: `{"semanticSegments", "rawSignals",
//!   "userLocationProfile"}`, coordinates written `"35.68°, 139.76°"`; visits
//!   have a `placeId` and a `semanticType` but no name.
//! - **Timeline on iOS**: a list of the same segments, coordinates written
//!   `"geo:35.68,139.76"`, numbers as strings, path points timed in minutes
//!   from the segment's start.
//! - **GPX** 1.0 and 1.1: track points with a time, and named waypoints.
use std::io::{Read, Seek, SeekFrom};

use chrono::{DateTime, Utc};

mod archive;
mod google;
mod gpx;
mod json;

/// What a file turned out to hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Format {
    TakeoutRecords,
    TakeoutSemantic,
    TimelineAndroid,
    TimelineIos,
    Gpx,
}

/// One thing an export says about where its owner was.
#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    Fix(Fix),
    Stay(Stay),
    Spot(Spot),
}

/// A position at a moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fix {
    pub lat: f64,
    pub lng: f64,
    pub at: DateTime<Utc>,
    /// Metres, where the export gives one.
    pub accuracy: Option<f64>,
}

/// Time spent at one spot (a visit).
#[derive(Debug, Clone, PartialEq)]
pub struct Stay {
    pub lat: f64,
    pub lng: f64,
    pub arrived: DateTime<Utc>,
    pub departed: DateTime<Utc>,
    pub place: PlaceHint,
}

/// A spot that is named or labelled without a stay: a frequent place of the
/// Timeline, a GPX waypoint.
#[derive(Debug, Clone, PartialEq)]
pub struct Spot {
    pub lat: f64,
    pub lng: f64,
    pub place: PlaceHint,
}

/// What the export knows about a place.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PlaceHint {
    pub name: Option<String>,
    pub address: Option<String>,
    /// Google's place ID: the same place across files and imports.
    pub place_id: Option<String>,
    pub label: Option<Label>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Label {
    Home,
    Work,
}

/// The receiver of the items; [`Stop`] ends the reading (a limit of the
/// import was reached).
pub type Sink<'a> = dyn FnMut(Item) -> Result<(), Stop> + 'a;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stop;

#[derive(Debug)]
pub enum Error {
    /// Nothing in the file is location history read here.
    Unsupported,
    /// A file of a known format that cannot be read (cut short, malformed).
    Invalid(String),
    /// An archive that holds, or unpacks to, too much.
    ArchiveTooLarge,
    /// A string, a list or a GPX file larger than any real export has.
    TooLarge,
    /// The sink stopped the reading.
    Stopped,
    Io(std::io::Error),
}

impl Error {
    /// The reason an import fails with (`tokuly.geo.v1.Import.error`).
    pub fn reason(&self) -> &'static str {
        match self {
            Self::Unsupported | Self::Invalid(_) => "UNSUPPORTED_IMPORT_FORMAT",
            Self::ArchiveTooLarge => "ARCHIVE_TOO_LARGE",
            Self::TooLarge | Self::Stopped => "IMPORT_TOO_LARGE",
            Self::Io(_) => "INTERNAL",
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unsupported => f.write_str("no location history in the file"),
            Self::Invalid(why) => write!(f, "the file cannot be read: {why}"),
            Self::ArchiveTooLarge => f.write_str("the archive unpacks to too much"),
            Self::TooLarge => f.write_str("a part of the file is larger than an export can be"),
            Self::Stopped => f.write_str("the import stopped reading"),
            Self::Io(error) => write!(f, "reading the file: {error}"),
        }
    }
}

impl std::error::Error for Error {}

/// What the leading bytes of a file say it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Zip,
    Json,
    Gpx,
}

/// Bytes read to tell a file's kind.
const SNIFF_BYTES: usize = 4096;

fn kind_of(prefix: &[u8]) -> Option<Kind> {
    if prefix.starts_with(b"PK\x03\x04") {
        return Some(Kind::Zip);
    }
    let text = String::from_utf8_lossy(prefix);
    let mut text = text.trim_start_matches('\u{feff}').trim_start();
    if text.starts_with(['{', '[']) {
        return Some(Kind::Json);
    }
    // Past the XML declaration, processing instructions and comments.
    loop {
        let rest = if let Some(rest) = text.strip_prefix("<?") {
            rest.split_once("?>")?.1
        } else if let Some(rest) = text.strip_prefix("<!--") {
            rest.split_once("-->")?.1
        } else {
            break;
        };
        text = rest.trim_start();
    }
    let root = text.strip_prefix("<gpx")?;
    root.starts_with(|c: char| c.is_whitespace() || c == '>').then_some(Kind::Gpx)
}

/// Reads an export (a ZIP archive, a JSON file or a GPX file), handing
/// every item to `sink`, and answers the formats it held. `size` is the
/// file's length, which bounds what an archive may unpack to.
pub fn read<R: Read + Seek>(mut file: R, size: u64, sink: &mut Sink<'_>) -> Result<Vec<Format>, Error> {
    let mut prefix = Vec::with_capacity(SNIFF_BYTES);
    (&mut file).take(SNIFF_BYTES as u64).read_to_end(&mut prefix).map_err(Error::Io)?;
    file.seek(SeekFrom::Start(0)).map_err(Error::Io)?;
    let formats = match kind_of(&prefix).ok_or(Error::Unsupported)? {
        Kind::Zip => archive::read(file, size, sink)?,
        Kind::Json => json::read(file, sink)?.into_iter().collect(),
        Kind::Gpx => {
            gpx::read(file, sink)?;
            vec![Format::Gpx]
        }
    };
    if formats.is_empty() { Err(Error::Unsupported) } else { Ok(formats) }
}

#[cfg(test)]
pub(crate) mod fixtures {
    //! The anonymised exports in `tests/fixtures/import`: public places in
    //! Tokyo, made-up times.
    pub fn bytes(name: &str) -> Vec<u8> {
        let path = format!("{}/tests/fixtures/import/{name}", env!("CARGO_MANIFEST_DIR"));
        std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
    }

    /// Every item of a fixture, and its formats.
    pub fn items(name: &str) -> (Vec<super::Format>, Vec<super::Item>) {
        let bytes = bytes(name);
        let mut items = Vec::new();
        let size = bytes.len() as u64;
        let formats = super::read(std::io::Cursor::new(bytes), size, &mut |item| {
            items.push(item);
            Ok(())
        })
        .unwrap_or_else(|e| panic!("{name}: {e}"));
        (formats, items)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kind_is_told_from_the_content() {
        assert_eq!(kind_of(b"PK\x03\x04\x14\0"), Some(Kind::Zip));
        assert_eq!(kind_of("\u{feff}\n {\"locations\": [".as_bytes()), Some(Kind::Json));
        assert_eq!(kind_of(b"[{\"startTime\""), Some(Kind::Json));
        assert_eq!(kind_of(b"<?xml version=\"1.0\"?>\n<!-- a walk -->\n<gpx version=\"1.1\">"), Some(Kind::Gpx));
        assert_eq!(kind_of(b"<?xml version=\"1.0\"?><kml>"), None);
        assert_eq!(kind_of(b"<gpxish/>"), None);
        assert_eq!(kind_of(b"\x89PNG"), None);
    }

    #[test]
    fn a_file_without_location_history_is_unsupported() {
        let read_one = |bytes: &[u8]| read(std::io::Cursor::new(bytes.to_vec()), bytes.len() as u64, &mut |_| Ok(()));
        assert!(matches!(read_one(b"hello"), Err(Error::Unsupported)));
        assert!(matches!(read_one(b"{\"Browser History\": []}"), Err(Error::Unsupported)));
        assert!(matches!(read_one(b"[1, 2, 3]"), Err(Error::Invalid(_))));
        assert!(matches!(read_one(b"{\"locations\": [{\"latitudeE7\": "), Err(Error::Invalid(_))));
    }

    #[test]
    fn reasons_are_those_the_api_documents() {
        assert_eq!(Error::Unsupported.reason(), "UNSUPPORTED_IMPORT_FORMAT");
        assert_eq!(Error::ArchiveTooLarge.reason(), "ARCHIVE_TOO_LARGE");
        assert_eq!(Error::Stopped.reason(), "IMPORT_TOO_LARGE");
    }
}
