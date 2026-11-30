//! The elements of the Google exports (field names as Google writes them,
//! see [`super`]) and the items each one gives.
//!
//! - A raw position (Records, `rawSignals`, path points) is a [`Fix`].
//! - A visit is a [`Stay`], with what the export knows about the place, and
//!   a fix where it was: being there is a footprint.
//! - A route gives fixes for its points and its ends. A flight gives none:
//!   only the ground someone was on is explored.
//! - A frequent place of the Android Timeline (`HOME`, `WORK`) is a
//!   [`Spot`].
use chrono::{DateTime, Duration, Utc};
use std::fmt;

use serde::{
    Deserialize, Deserializer,
    de::{self, IgnoredAny, MapAccess, Visitor},
};

use super::{
    Fix, Format, Item, Label, PlaceHint, Spot, Stay, Stop,
    json::{Element, Out, bounded},
};
use crate::math;

/// A number that some exports write as a string (`"0.785"`, `"49"`).
///
/// Read by a visitor rather than `#[serde(untagged)]`, which buffers the
/// whole value before it tries a variant: a list or an object here would
/// sit in memory however long it is. Anything but a number or a string is
/// refused on sight.
#[derive(Debug, Clone)]
pub(super) enum Loose {
    Number(f64),
    Text(String),
}

impl<'de> Deserialize<'de> for Loose {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct LooseVisitor;

        impl<'de> Visitor<'de> for LooseVisitor {
            type Value = Loose;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a number, or a number written as a string")
            }

            fn visit_f64<E: de::Error>(self, value: f64) -> Result<Loose, E> {
                Ok(Loose::Number(value))
            }

            fn visit_i64<E: de::Error>(self, value: i64) -> Result<Loose, E> {
                Ok(Loose::Number(value as f64))
            }

            fn visit_u64<E: de::Error>(self, value: u64) -> Result<Loose, E> {
                Ok(Loose::Number(value as f64))
            }

            fn visit_str<E: de::Error>(self, value: &str) -> Result<Loose, E> {
                Ok(Loose::Text(value.to_owned()))
            }
        }

        deserializer.deserialize_any(LooseVisitor)
    }
}

impl Loose {
    fn value(&self) -> Option<f64> {
        match self {
            Self::Number(n) => Some(*n),
            Self::Text(text) => text.trim().parse().ok(),
        }
        .filter(|n: &f64| n.is_finite())
    }
}

/// A position from E7 integers (degrees × 10⁷).
fn from_e7(lat: Option<i64>, lng: Option<i64>) -> Option<(f64, f64)> {
    position(lat? as f64 / 1e7, lng? as f64 / 1e7)
}

/// A position from text: `"35.68°, 139.76°"`, `"35.68, 139.76"` or
/// `"geo:35.68,139.76"`.
fn from_text(text: &str) -> Option<(f64, f64)> {
    let text = text.trim();
    let text = text.strip_prefix("geo:").unwrap_or(text);
    let (lat, lng) = text.split_once(',')?;
    let degrees = |part: &str| part.trim().trim_end_matches('°').trim().parse::<f64>().ok();
    position(degrees(lat)?, degrees(lng)?)
}

/// A real position: on the globe and not the (0, 0) of a missing fix.
fn position(lat: f64, lng: f64) -> Option<(f64, f64)> {
    (math::valid_coordinates(lat, lng) && (lat, lng) != (0.0, 0.0)).then_some((lat, lng))
}

/// An ISO 8601 time with its offset (`2024-06-15T09:00:00.000+02:00`).
fn time(text: Option<&str>) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(text?.trim()).ok().map(|t| t.with_timezone(&Utc))
}

/// A time in milliseconds since 1970 (`timestampMs`, written as a string).
fn millis(value: Option<&Loose>) -> Option<DateTime<Utc>> {
    DateTime::from_timestamp_millis(value?.value()? as i64)
}

/// The label of a semantic type (`TYPE_HOME`, `INFERRED_WORK`, `Home`).
fn label(semantic_type: Option<&str>) -> Option<Label> {
    let kind = semantic_type?.trim().to_ascii_uppercase();
    let kind = kind.strip_prefix("TYPE_").or_else(|| kind.strip_prefix("INFERRED_")).unwrap_or(&kind);
    match kind {
        "HOME" => Some(Label::Home),
        "WORK" => Some(Label::Work),
        _ => None,
    }
}

/// Text the export left empty counts as none.
fn text(value: Option<String>) -> Option<String> {
    value.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty())
}

fn is_flight(activity: Option<&str>) -> bool {
    activity.is_some_and(|kind| kind.eq_ignore_ascii_case("FLYING"))
}

fn fix(
    out: &mut Out<'_, '_>,
    at: Option<(f64, f64)>,
    time: Option<DateTime<Utc>>,
    accuracy: Option<f64>,
) -> Result<(), Stop> {
    match (at, time) {
        (Some((lat, lng)), Some(at)) => out.emit(Item::Fix(Fix { lat, lng, at, accuracy })),
        _ => Ok(()),
    }
}

/// A stay, and a fix where it was.
fn stay(
    out: &mut Out<'_, '_>,
    at: Option<(f64, f64)>,
    arrived: Option<DateTime<Utc>>,
    departed: Option<DateTime<Utc>>,
    accuracy: Option<f64>,
    place: PlaceHint,
) -> Result<(), Stop> {
    let (Some((lat, lng)), Some(arrived)) = (at, arrived) else { return Ok(()) };
    fix(out, at, Some(arrived), accuracy)?;
    match departed {
        Some(departed) if departed >= arrived => out.emit(Item::Stay(Stay { lat, lng, arrived, departed, place })),
        _ => Ok(()),
    }
}

// ───────────────────────────── Records.json ─────────────────────────────

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RecordsPoint {
    latitude_e7: Option<i64>,
    longitude_e7: Option<i64>,
    timestamp: Option<String>,
    timestamp_ms: Option<Loose>,
    accuracy: Option<Loose>,
}

impl Element for RecordsPoint {
    const FORMAT: Option<Format> = Some(Format::TakeoutRecords);

    fn emit(self, out: &mut Out<'_, '_>) -> Result<(), Stop> {
        let at = time(self.timestamp.as_deref()).or_else(|| millis(self.timestamp_ms.as_ref()));
        fix(out, from_e7(self.latitude_e7, self.longitude_e7), at, self.accuracy.and_then(|a| a.value()))
    }
}

// ─────────────────────── Semantic Location History ───────────────────────

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct TimelineObject {
    place_visit: Option<PlaceVisit>,
    activity_segment: Option<ActivitySegment>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlaceVisit {
    location: Option<Location>,
    center_lat_e7: Option<i64>,
    center_lng_e7: Option<i64>,
    duration: Option<Span>,
    simplified_raw_path: Option<RawPath>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Location {
    latitude_e7: Option<i64>,
    longitude_e7: Option<i64>,
    name: Option<String>,
    address: Option<String>,
    place_id: Option<String>,
    semantic_type: Option<String>,
    accuracy_metres: Option<Loose>,
}

impl Location {
    fn position(&self) -> Option<(f64, f64)> {
        from_e7(self.latitude_e7, self.longitude_e7)
    }

    fn accuracy(&self) -> Option<f64> {
        self.accuracy_metres.as_ref().and_then(Loose::value)
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Span {
    start_timestamp: Option<String>,
    end_timestamp: Option<String>,
    start_timestamp_ms: Option<Loose>,
    end_timestamp_ms: Option<Loose>,
}

impl Span {
    fn start(&self) -> Option<DateTime<Utc>> {
        time(self.start_timestamp.as_deref()).or_else(|| millis(self.start_timestamp_ms.as_ref()))
    }

    fn end(&self) -> Option<DateTime<Utc>> {
        time(self.end_timestamp.as_deref()).or_else(|| millis(self.end_timestamp_ms.as_ref()))
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ActivitySegment {
    start_location: Option<Location>,
    end_location: Option<Location>,
    duration: Option<Span>,
    activity_type: Option<String>,
    simplified_raw_path: Option<RawPath>,
    waypoint_path: Option<WaypointPath>,
}

#[derive(Debug, Deserialize)]
struct RawPath {
    #[serde(default, deserialize_with = "bounded")]
    points: Vec<RawPoint>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPoint {
    lat_e7: Option<i64>,
    lng_e7: Option<i64>,
    timestamp: Option<String>,
    timestamp_ms: Option<Loose>,
    accuracy_meters: Option<Loose>,
}

#[derive(Debug, Deserialize)]
struct WaypointPath {
    #[serde(default, deserialize_with = "bounded")]
    waypoints: Vec<Waypoint>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Waypoint {
    lat_e7: Option<i64>,
    lng_e7: Option<i64>,
}

impl RawPath {
    fn emit(self, out: &mut Out<'_, '_>) -> Result<(), Stop> {
        for point in self.points {
            let at = time(point.timestamp.as_deref()).or_else(|| millis(point.timestamp_ms.as_ref()));
            fix(out, from_e7(point.lat_e7, point.lng_e7), at, point.accuracy_meters.and_then(|a| a.value()))?;
        }
        Ok(())
    }
}

impl Element for TimelineObject {
    const FORMAT: Option<Format> = Some(Format::TakeoutSemantic);

    fn emit(self, out: &mut Out<'_, '_>) -> Result<(), Stop> {
        if let Some(visit) = self.place_visit {
            let span = visit.duration.unwrap_or_default();
            let location = visit.location;
            let at = location
                .as_ref()
                .and_then(Location::position)
                .or_else(|| from_e7(visit.center_lat_e7, visit.center_lng_e7));
            let accuracy = location.as_ref().and_then(Location::accuracy);
            let place = location.map_or_else(PlaceHint::default, |l| PlaceHint {
                label: label(l.semantic_type.as_deref()),
                name: text(l.name),
                address: text(l.address),
                place_id: text(l.place_id),
            });
            stay(out, at, span.start(), span.end(), accuracy, place)?;
            if let Some(path) = visit.simplified_raw_path {
                path.emit(out)?;
            }
        }
        if let Some(segment) = self.activity_segment {
            if is_flight(segment.activity_type.as_deref()) {
                return Ok(());
            }
            let span = segment.duration.unwrap_or_default();
            let (start, end) = (span.start(), span.end());
            for (location, at) in [(&segment.start_location, start), (&segment.end_location, end)] {
                if let Some(location) = location {
                    fix(out, location.position(), at, location.accuracy())?;
                }
            }
            if let Some(path) = segment.simplified_raw_path {
                path.emit(out)?;
            }
            // Waypoints have no times of their own: spread over the segment.
            if let (Some(path), Some(start), Some(end)) = (segment.waypoint_path, start, end) {
                let last = path.waypoints.len().saturating_sub(1).max(1) as i32;
                let step = (end - start).max(Duration::zero()) / last;
                for (i, point) in path.waypoints.into_iter().enumerate() {
                    fix(out, from_e7(point.lat_e7, point.lng_e7), Some(start + step * i as i32), None)?;
                }
            }
        }
        Ok(())
    }
}

// ──────────────────────── Timeline (Android, iOS) ────────────────────────

/// `{"latLng": "35.68°, 139.76°"}` on Android, a string on iOS and in
/// Android's frequent places. A visitor, not `#[serde(untagged)]`, for the
/// reason [`Loose`] gives: the other keys of the object are skipped unread.
#[derive(Debug)]
enum Place {
    Text(String),
    Object { lat_lng: String },
}

impl<'de> Deserialize<'de> for Place {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct PlaceVisitor;

        impl<'de> Visitor<'de> for PlaceVisitor {
            type Value = Place;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(r#"a position: "35.68°, 139.76°" or {"latLng": …}"#)
            }

            fn visit_str<E: de::Error>(self, value: &str) -> Result<Place, E> {
                Ok(Place::Text(value.to_owned()))
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Place, A::Error> {
                let mut lat_lng = None;
                while let Some(key) = map.next_key::<String>()? {
                    if key == "latLng" {
                        lat_lng = Some(map.next_value::<String>()?);
                    } else {
                        map.next_value::<IgnoredAny>()?;
                    }
                }
                lat_lng.map(|lat_lng| Place::Object { lat_lng }).ok_or_else(|| de::Error::missing_field("latLng"))
            }
        }

        deserializer.deserialize_any(PlaceVisitor)
    }
}

impl Place {
    fn position(&self) -> Option<(f64, f64)> {
        match self {
            Self::Text(text) | Self::Object { lat_lng: text } => from_text(text),
        }
    }
}

/// A segment of the Timeline: a visit, a move, or the path in between.
/// Android and iOS write the same segments with small differences.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Segment {
    start_time: Option<String>,
    end_time: Option<String>,
    visit: Option<Visit>,
    activity: Option<Activity>,
    #[serde(default, deserialize_with = "bounded")]
    timeline_path: Vec<PathPoint>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Visit {
    top_candidate: Option<Candidate>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Candidate {
    #[serde(alias = "placeID")]
    place_id: Option<String>,
    semantic_type: Option<String>,
    place_location: Option<Place>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Activity {
    start: Option<Place>,
    end: Option<Place>,
    top_candidate: Option<ActivityCandidate>,
}

#[derive(Debug, Deserialize)]
struct ActivityCandidate {
    #[serde(rename = "type")]
    kind: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PathPoint {
    point: Option<String>,
    /// Android.
    time: Option<String>,
    /// iOS.
    duration_minutes_offset_from_start_time: Option<Loose>,
}

impl Segment {
    fn emit(self, out: &mut Out<'_, '_>) -> Result<(), Stop> {
        let (start, end) = (time(self.start_time.as_deref()), time(self.end_time.as_deref()));
        if let Some(candidate) = self.visit.and_then(|visit| visit.top_candidate) {
            let at = candidate.place_location.as_ref().and_then(Place::position);
            let place = PlaceHint {
                label: label(candidate.semantic_type.as_deref()),
                place_id: text(candidate.place_id),
                ..PlaceHint::default()
            };
            stay(out, at, start, end, None, place)?;
        }
        if let Some(activity) = self.activity {
            let kind = activity.top_candidate.and_then(|candidate| candidate.kind);
            if !is_flight(kind.as_deref()) {
                fix(out, activity.start.as_ref().and_then(Place::position), start, None)?;
                fix(out, activity.end.as_ref().and_then(Place::position), end, None)?;
            }
        }
        for point in self.timeline_path {
            let at = time(point.time.as_deref()).or_else(|| {
                let minutes = point.duration_minutes_offset_from_start_time?.value()?;
                Some(start? + Duration::seconds((minutes * 60.0) as i64))
            });
            fix(out, point.point.as_deref().and_then(from_text), at, None)?;
        }
        Ok(())
    }
}

/// A segment of `semanticSegments` (Android).
#[derive(Debug, Deserialize)]
#[serde(transparent)]
pub(super) struct AndroidSegment(Segment);

impl Element for AndroidSegment {
    const FORMAT: Option<Format> = Some(Format::TimelineAndroid);

    fn emit(self, out: &mut Out<'_, '_>) -> Result<(), Stop> {
        self.0.emit(out)
    }
}

/// An element of the iOS export's list: a segment once it has a start.
#[derive(Debug, Deserialize)]
#[serde(transparent)]
pub(super) struct IosSegment(Segment);

impl Element for IosSegment {
    const FORMAT: Option<Format> = None;

    fn emit(self, out: &mut Out<'_, '_>) -> Result<(), Stop> {
        if self.0.start_time.is_some() {
            out.found(Format::TimelineIos);
        }
        self.0.emit(out)
    }
}

/// An element of `rawSignals`: positions, Wi-Fi scans and activity guesses;
/// only the positions are read.
#[derive(Debug, Deserialize)]
pub(super) struct RawSignal {
    position: Option<Position>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Position {
    #[serde(rename = "LatLng")]
    lat_lng: Option<String>,
    accuracy_meters: Option<Loose>,
    timestamp: Option<String>,
}

impl Element for RawSignal {
    const FORMAT: Option<Format> = Some(Format::TimelineAndroid);

    fn emit(self, out: &mut Out<'_, '_>) -> Result<(), Stop> {
        let Some(position) = self.position else { return Ok(()) };
        let accuracy = position.accuracy_meters.and_then(|a| a.value());
        fix(out, position.lat_lng.as_deref().and_then(from_text), time(position.timestamp.as_deref()), accuracy)
    }
}

/// `userLocationProfile`: the places the Timeline calls home and work.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Profile {
    #[serde(default, deserialize_with = "bounded")]
    frequent_places: Vec<FrequentPlace>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FrequentPlace {
    place_id: Option<String>,
    place_location: Option<Place>,
    label: Option<String>,
}

impl Profile {
    pub(super) fn emit(self, out: &mut Out<'_, '_>) -> Result<(), Stop> {
        for place in self.frequent_places {
            let Some((lat, lng)) = place.place_location.as_ref().and_then(Place::position) else { continue };
            let place = PlaceHint {
                label: label(place.label.as_deref()),
                place_id: text(place.place_id),
                ..PlaceHint::default()
            };
            out.emit(Item::Spot(Spot { lat, lng, place }))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::{super::fixtures, *};

    fn at(y: i32, mo: u32, d: u32, h: u32, mi: u32, s: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(y, mo, d, h, mi, s).unwrap()
    }

    fn fixes(items: &[Item]) -> Vec<Fix> {
        items.iter().filter_map(|item| if let Item::Fix(fix) = item { Some(*fix) } else { None }).collect()
    }

    fn stays(items: &[Item]) -> Vec<&Stay> {
        items.iter().filter_map(|item| if let Item::Stay(stay) = item { Some(stay) } else { None }).collect()
    }

    #[test]
    fn positions_are_read_in_every_notation() {
        assert_eq!(from_e7(Some(356812360), Some(1397671250)), Some((35.681236, 139.767125)));
        assert_eq!(from_text("35.681236°, 139.767125°"), Some((35.681236, 139.767125)));
        assert_eq!(from_text("35.681236, 139.767125"), Some((35.681236, 139.767125)));
        assert_eq!(from_text("geo:35.681236,139.767125"), Some((35.681236, 139.767125)));
        assert_eq!(from_text("geo:-33.8568,151.2153"), Some((-33.8568, 151.2153)));
        for bad in ["", "35.68", "geo:", "95.0, 10.0", "0, 0", "a, b"] {
            assert_eq!(from_text(bad), None, "{bad}");
        }
        assert_eq!(from_e7(Some(0), Some(0)), None);
        assert_eq!(from_e7(Some(1_000_000_000), Some(0)), None);
    }

    #[test]
    fn semantic_types_give_home_and_work() {
        assert_eq!(label(Some("TYPE_HOME")), Some(Label::Home));
        assert_eq!(label(Some("INFERRED_WORK")), Some(Label::Work));
        assert_eq!(label(Some("Home")), Some(Label::Home));
        assert_eq!(label(Some("UNKNOWN")), None);
        assert_eq!(label(None), None);
    }

    #[test]
    fn records_take_both_kinds_of_timestamp() {
        let (formats, items) = fixtures::items("Records.json");
        assert_eq!(formats, [Format::TakeoutRecords]);
        let fixes = fixes(&items);
        // Five points, one of them without a position.
        assert_eq!(fixes.len(), 4);
        assert_eq!(fixes[0].at, at(2019, 4, 1, 0, 0, 0), "timestampMs");
        assert_eq!(fixes[0].accuracy, Some(15.0));
        assert_eq!(fixes[2].at, at(2022, 3, 5, 1, 2, 3), "timestamp");
        assert_eq!((fixes[3].lat, fixes[3].lng), (35.714765, 139.796655));
    }

    #[test]
    fn a_semantic_month_gives_visits_routes_and_no_flights() {
        let (formats, items) = fixtures::items("2021_MARCH.json");
        assert_eq!(formats, [Format::TakeoutSemantic]);
        let stays = stays(&items);
        assert_eq!(stays.len(), 2);
        assert_eq!(stays[0].place.name.as_deref(), Some("東京駅"));
        assert_eq!(stays[0].place.address.as_deref(), Some("東京都千代田区丸の内1丁目"));
        assert_eq!(stays[0].place.place_id.as_deref(), Some("ChIJ-fixture-tokyo-station"));
        assert_eq!(stays[0].arrived, at(2021, 3, 6, 0, 0, 0));
        assert_eq!(stays[0].departed, at(2021, 3, 6, 1, 30, 0));
        assert_eq!(stays[1].place.label, Some(Label::Home));
        let fixes = fixes(&items);
        // Two visits, a walk (two ends, two raw points, three waypoints) and a flight (nothing).
        assert_eq!(fixes.len(), 2 + 2 + 2 + 3);
        assert!(fixes.iter().all(|fix| fix.lat > 35.0 && fix.lat < 36.0), "nothing from the flight to Sapporo");
        // Waypoints are spread over the walk.
        let walk_end = at(2021, 3, 6, 2, 0, 0);
        assert!(fixes.iter().any(|fix| fix.at == walk_end && fix.accuracy.is_none()));
    }

    #[test]
    fn the_android_timeline_gives_paths_visits_signals_and_frequent_places() {
        let (formats, items) = fixtures::items("Timeline.json");
        assert_eq!(formats, [Format::TimelineAndroid]);
        let stays = stays(&items);
        assert_eq!(stays.len(), 1);
        assert_eq!(stays[0].place.place_id.as_deref(), Some("ChIJ-fixture-ueno-park"));
        assert_eq!(stays[0].place.name, None, "the Timeline names no place");
        assert_eq!(stays[0].arrived, at(2024, 6, 15, 0, 0, 0), "+09:00 read as such");
        let fixes = fixes(&items);
        assert!(fixes.iter().any(|fix| fix.at == at(2024, 6, 15, 1, 40, 0)), "a path point");
        assert!(fixes.iter().any(|fix| fix.accuracy == Some(12.0)), "a raw signal");
        let spots: Vec<_> = items.iter().filter_map(|i| if let Item::Spot(s) = i { Some(s) } else { None }).collect();
        assert_eq!(spots.len(), 2);
        assert_eq!(spots[0].place.label, Some(Label::Home));
    }

    #[test]
    fn the_ios_timeline_reads_strings_and_minutes() {
        let (formats, items) = fixtures::items("location-history.json");
        assert_eq!(formats, [Format::TimelineIos]);
        let stays = stays(&items);
        assert_eq!(stays.len(), 1);
        assert_eq!(stays[0].place.place_id.as_deref(), Some("ChIJ-fixture-sensoji"));
        assert_eq!(stays[0].place.label, None);
        let fixes = fixes(&items);
        // The visit, the walk's two ends and three path points; the flight gives nothing.
        assert_eq!(fixes.len(), 1 + 2 + 3);
        assert!(fixes.iter().any(|fix| fix.at == at(2023, 8, 27, 3, 49, 0)), "49 minutes after the start");
    }
}
