//! The Google exports, which are JSON: one pass over the document, each
//! element of its big lists decoded and handed over on its own.
//!
//! serde_json buffers a string whole before it is decoded, and a list
//! inside an element is decoded whole: [`Guard`] refuses any string longer
//! than [`MAX_STRING_BYTES`] as it streams by, and [`bounded`] any inner
//! list longer than [`MAX_LIST`], so a crafted file cannot make one value
//! take the memory of the whole file.
use std::{
    collections::BTreeSet,
    fmt,
    io::{self, BufReader, Read},
    marker::PhantomData,
};

use serde::{
    Deserialize, Deserializer,
    de::{self, DeserializeOwned, DeserializeSeed, IgnoredAny, MapAccess, SeqAccess, Visitor},
};

use super::{Error, Format, Item, Sink, Stop, google};

/// The longest string an export has: names, addresses, IDs and times are
/// far shorter.
pub(super) const MAX_STRING_BYTES: usize = 64 * 1024;
/// The longest list inside one element (the points of one path segment).
pub(super) const MAX_LIST: usize = 100_000;

/// What the readers below hand their elements to.
pub(super) struct Out<'s, 'a> {
    sink: &'s mut Sink<'a>,
    formats: BTreeSet<Format>,
    stopped: bool,
}

impl Out<'_, '_> {
    pub(super) fn found(&mut self, format: Format) {
        self.formats.insert(format);
    }

    pub(super) fn emit(&mut self, item: Item) -> Result<(), Stop> {
        let result = (self.sink)(item);
        self.stopped |= result.is_err();
        result
    }
}

/// An element of one of the big lists of an export.
pub(super) trait Element: DeserializeOwned {
    /// The format a list of these is, or `None` where only the elements
    /// tell (a list of iOS segments is any JSON list until one is a segment).
    const FORMAT: Option<Format>;
    fn emit(self, out: &mut Out<'_, '_>) -> Result<(), Stop>;
}

/// Reads a Google export and answers the formats it held (none: it is
/// some other JSON).
pub(super) fn read<R: Read>(file: R, sink: &mut Sink<'_>) -> Result<BTreeSet<Format>, Error> {
    let mut out = Out { sink, formats: BTreeSet::new(), stopped: false };
    let mut de = serde_json::Deserializer::from_reader(Guard::new(BufReader::new(file)));
    let result = Document(&mut out).deserialize(&mut de).and_then(|()| de.end());
    match result {
        Ok(()) => Ok(out.formats),
        Err(_) if out.stopped => Err(Error::Stopped),
        Err(error) => Err(error_of(error)),
    }
}

/// The error for a failed read: a limit of a reader below, the file
/// itself, or the JSON in it.
pub(super) fn error_of(error: serde_json::Error) -> Error {
    if error.is_io() {
        let io = io::Error::from(error);
        return match io.get_ref().and_then(|inner| inner.downcast_ref::<Limit>()) {
            Some(Limit::String) => Error::TooLarge,
            Some(Limit::Archive) => Error::ArchiveTooLarge,
            None => Error::Io(io),
        };
    }
    Error::Invalid(error.to_string())
}

/// A limit a reader ran into, carried through serde as an I/O error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Limit {
    String,
    Archive,
}

impl fmt::Display for Limit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::String => "a string is longer than an export has",
            Self::Archive => "the archive unpacks to more than it may",
        })
    }
}

impl std::error::Error for Limit {}

/// The top of a document: an object whose keys say the format, or the list
/// of segments of the iOS Timeline.
struct Document<'o, 's, 'a>(&'o mut Out<'s, 'a>);

impl<'de> DeserializeSeed<'de> for Document<'_, '_, '_> {
    type Value = ();

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Document<'_, '_, '_> {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a location history export")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        while let Some(key) = map.next_key::<String>()? {
            match key.as_str() {
                "locations" => map.next_value_seed(Each::<google::RecordsPoint>::new(self.0))?,
                "timelineObjects" => map.next_value_seed(Each::<google::TimelineObject>::new(self.0))?,
                "semanticSegments" => map.next_value_seed(Each::<google::AndroidSegment>::new(self.0))?,
                "rawSignals" => map.next_value_seed(Each::<google::RawSignal>::new(self.0))?,
                "userLocationProfile" => {
                    let profile: google::Profile = map.next_value()?;
                    self.0.found(Format::TimelineAndroid);
                    profile.emit(self.0).map_err(stopped)?;
                }
                _ => {
                    map.next_value::<IgnoredAny>()?;
                }
            }
        }
        Ok(())
    }

    fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<(), A::Error> {
        Each::<google::IosSegment>::new(self.0).visit_seq(seq)
    }
}

/// Every element of a list, decoded and handed over one by one.
struct Each<'o, 's, 'a, T> {
    out: &'o mut Out<'s, 'a>,
    element: PhantomData<T>,
}

impl<'o, 's, 'a, T> Each<'o, 's, 'a, T> {
    fn new(out: &'o mut Out<'s, 'a>) -> Self {
        Self { out, element: PhantomData }
    }
}

impl<'de, T: Element> DeserializeSeed<'de> for Each<'_, '_, '_, T> {
    type Value = ();

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_seq(self)
    }
}

impl<'de, T: Element> Visitor<'de> for Each<'_, '_, '_, T> {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a list")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        if let Some(format) = T::FORMAT {
            self.out.found(format);
        }
        while let Some(element) = seq.next_element::<T>()? {
            element.emit(self.out).map_err(stopped)?;
        }
        Ok(())
    }
}

fn stopped<E: de::Error>(_: Stop) -> E {
    E::custom("stopped")
}

/// A list inside an element, refused past [`MAX_LIST`] entries
/// (`#[serde(default, deserialize_with = "bounded")]`).
pub(super) fn bounded<'de, D: Deserializer<'de>, T: Deserialize<'de>>(deserializer: D) -> Result<Vec<T>, D::Error> {
    struct Bounded<T>(PhantomData<T>);

    impl<'de, T: Deserialize<'de>> Visitor<'de> for Bounded<T> {
        type Value = Vec<T>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(f, "a list of at most {MAX_LIST}")
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Vec<T>, A::Error> {
            let mut items = Vec::new();
            while let Some(item) = seq.next_element()? {
                if items.len() == MAX_LIST {
                    return Err(de::Error::invalid_length(MAX_LIST + 1, &self));
                }
                items.push(item);
            }
            Ok(items)
        }
    }

    deserializer.deserialize_seq(Bounded(PhantomData))
}

/// Passes JSON through, failing as soon as a string grows past
/// [`MAX_STRING_BYTES`]: before serde_json has buffered it.
pub(super) struct Guard<R> {
    inner: R,
    in_string: bool,
    escaped: bool,
    length: usize,
}

impl<R> Guard<R> {
    pub(super) fn new(inner: R) -> Self {
        Self { inner, in_string: false, escaped: false, length: 0 }
    }
}

impl<R: Read> Read for Guard<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let read = self.inner.read(buf)?;
        for &byte in &buf[..read] {
            if !self.in_string {
                if byte == b'"' {
                    self.in_string = true;
                    self.length = 0;
                }
                continue;
            }
            self.length += 1;
            if self.length > MAX_STRING_BYTES {
                return Err(io::Error::other(Limit::String));
            }
            if self.escaped {
                self.escaped = false;
            } else if byte == b'\\' {
                self.escaped = true;
            } else if byte == b'"' {
                self.in_string = false;
            }
        }
        Ok(read)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_all(json: &str) -> Result<(BTreeSet<Format>, usize), Error> {
        let mut count = 0;
        let formats = read(json.as_bytes(), &mut |_| {
            count += 1;
            Ok(())
        })?;
        Ok((formats, count))
    }

    #[test]
    fn a_string_longer_than_an_export_has_is_refused_as_it_streams() {
        let long =
            format!(r#"{{"locations": [{{"latitudeE7": 1, "placeId": "{}"}}]}}"#, "x".repeat(MAX_STRING_BYTES + 1));
        assert!(matches!(read_all(&long), Err(Error::TooLarge)));
        // Escaped quotes do not end a string early; a long one under the limit is fine.
        let escaped = format!(r#"{{"other": "{}\"{}"}}"#, "a".repeat(10), "b".repeat(MAX_STRING_BYTES - 20));
        assert!(read_all(&escaped).is_ok());
        // Even in a part nobody reads.
        let ignored = format!(r#"{{"other": "{}"}}"#, "x".repeat(MAX_STRING_BYTES + 1));
        assert!(matches!(read_all(&ignored), Err(Error::TooLarge)));
    }

    #[test]
    fn a_path_longer_than_one_segment_has_is_refused() {
        let points = vec![r#"{"latE7": 356812360, "lngE7": 1397671250}"#; MAX_LIST + 1].join(",");
        let json = format!(
            r#"{{"timelineObjects": [{{"activitySegment": {{"simplifiedRawPath": {{"points": [{points}]}}}}}}]}}"#
        );
        assert!(matches!(read_all(&json), Err(Error::Invalid(_))));
    }

    #[test]
    fn the_sink_can_stop_the_reading() {
        let json = r#"{"locations": [
            {"latitudeE7": 356812360, "longitudeE7": 1397671250, "timestamp": "2019-04-01T09:00:00Z"},
            {"latitudeE7": 356812360, "longitudeE7": 1397671250, "timestamp": "2019-04-01T09:01:00Z"}
        ]}"#;
        let mut seen = 0;
        let result = read(json.as_bytes(), &mut |_| {
            seen += 1;
            Err(Stop)
        });
        assert!(matches!(result, Err(Error::Stopped)));
        assert_eq!(seen, 1);
    }

    #[test]
    fn numbers_and_positions_take_only_their_shapes() {
        // A list or an object where a number or a position goes is refused as it is met, not
        // buffered whole first (as `#[serde(untagged)]` would).
        let list = format!(r#"{{"locations": [{{"accuracy": [{}]}}]}}"#, vec!["0"; 10_000].join(","));
        assert!(matches!(read_all(&list), Err(Error::Invalid(_))));
        let place = r#"{"semanticSegments": [{"visit": {"topCandidate": {"placeLocation": [1, 2]}}}]}"#;
        assert!(matches!(read_all(place), Err(Error::Invalid(_))));
        // Both shapes of a position, and keys besides `latLng`, still read.
        let segments = r#"{"semanticSegments": [
            {"startTime": "2024-06-15T09:00:00+09:00", "endTime": "2024-06-15T10:00:00+09:00",
             "visit": {"topCandidate": {"placeLocation": {"latLng": "35.7°, 139.7°", "other": [1, {"x": 2}]}}}},
            {"startTime": "2024-06-15T10:00:00+09:00", "endTime": "2024-06-15T11:00:00+09:00",
             "activity": {"start": "35.7, 139.7", "end": {"latLng": "35.71°, 139.71°"}}}
        ]}"#;
        assert!(read_all(segments).unwrap().1 > 0);
        let numbers = r#"{"locations": [
            {"latitudeE7": 356812360, "longitudeE7": 1397671250, "accuracy": "15", "timestampMs": 1554076800000},
            {"latitudeE7": 356812360, "longitudeE7": 1397671250, "accuracy": 15.5, "timestampMs": "1554076860000"}
        ]}"#;
        assert_eq!(read_all(numbers).unwrap().1, 2);
    }

    #[test]
    fn other_json_holds_no_format() {
        assert_eq!(read_all(r#"{"Browser History": [{"title": "x"}], "n": 1}"#).unwrap(), (BTreeSet::new(), 0));
    }
}
