//! GPX files (1.0 and 1.1), read with the `gpx` crate.
//!
//! Track points with a time are fixes; a track point without one may be a
//! route drawn on a map rather than walked, so it is left out. A waypoint
//! with a name is a spot. Routes are plans, not places someone was.
use std::io::Read;

use chrono::{DateTime, Utc};

use super::{Error, Fix, Item, PlaceHint, Sink, Spot};
use crate::math;

/// The largest GPX file read. The crate parses a file whole, into about 17
/// times its size of memory (a file of minimal points: 64 MB took 1.1 GB),
/// so this keeps one import under 300 MB; a day of one point a second is
/// about 10 to 15 MB.
pub(super) const MAX_GPX_BYTES: u64 = 16 * 1024 * 1024;
/// What starts a document type declaration, the only place entities are declared.
const DOCTYPE: &[u8] = b"<!DOCTYPE";

pub(super) fn read<R: Read>(file: R, sink: &mut Sink<'_>) -> Result<(), Error> {
    let mut bytes = Vec::new();
    file.take(MAX_GPX_BYTES + 1).read_to_end(&mut bytes).map_err(Error::Io)?;
    if bytes.len() as u64 > MAX_GPX_BYTES {
        return Err(Error::TooLarge);
    }
    // xml-rs expands the entities a DOCTYPE declares, each up to a megabyte,
    // into text the crate keeps: a few kilobytes of references would become
    // gigabytes. GPX has no DTD, so a file that declares one is no GPX.
    if bytes.windows(DOCTYPE.len()).any(|window| window.eq_ignore_ascii_case(DOCTYPE)) {
        return Err(Error::Invalid("a GPX file declares no DTD".into()));
    }
    let gpx = ::gpx::read(bytes.as_slice()).map_err(|error| Error::Invalid(error.to_string()))?;
    for point in gpx.tracks.iter().flat_map(|track| &track.segments).flat_map(|segment| &segment.points) {
        let (lng, lat) = point.point().x_y();
        let Some(at) = point.time.and_then(utc) else { continue };
        if math::valid_coordinates(lat, lng) {
            sink(Item::Fix(Fix { lat, lng, at, accuracy: None })).map_err(|_| Error::Stopped)?;
        }
    }
    for waypoint in gpx.waypoints {
        let (lng, lat) = waypoint.point().x_y();
        let name = waypoint.name.map(|name| name.trim().to_owned()).filter(|name| !name.is_empty());
        if name.is_some() && math::valid_coordinates(lat, lng) {
            let place = PlaceHint {
                name,
                address: waypoint.description.filter(|d| !d.trim().is_empty()),
                ..PlaceHint::default()
            };
            sink(Item::Spot(Spot { lat, lng, place })).map_err(|_| Error::Stopped)?;
        }
    }
    Ok(())
}

fn utc(time: ::gpx::Time) -> Option<DateTime<Utc>> {
    let nanos = time::OffsetDateTime::from(time).unix_timestamp_nanos();
    Some(DateTime::from_timestamp_nanos(i64::try_from(nanos).ok()?))
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::{
        super::{Format, Item, fixtures},
        *,
    };

    #[test]
    fn timed_track_points_are_fixes_and_named_waypoints_spots() {
        for name in ["walk-1.1.gpx", "walk-1.0.gpx"] {
            let (formats, items) = fixtures::items(name);
            assert_eq!(formats, [Format::Gpx], "{name}");
            let fixes: Vec<_> =
                items.iter().filter_map(|i| if let Item::Fix(f) = i { Some(*f) } else { None }).collect();
            // Four track points, one without a time; the route is left out.
            assert_eq!(fixes.len(), 3, "{name}");
            assert_eq!(fixes[0].at, Utc.with_ymd_and_hms(2020, 10, 3, 0, 0, 0).unwrap(), "{name}: +09:00 read as such");
            assert_eq!((fixes[0].lat, fixes[0].lng), (35.6852, 139.7528), "{name}");
            let spots: Vec<_> =
                items.iter().filter_map(|i| if let Item::Spot(s) = i { Some(s) } else { None }).collect();
            assert_eq!(spots.len(), 1, "{name}: the unnamed waypoint is left out");
            assert_eq!(spots[0].place.name.as_deref(), Some("皇居東御苑"), "{name}");
        }
    }

    #[test]
    fn a_broken_gpx_file_is_invalid() {
        let broken = b"<?xml version=\"1.0\"?><gpx version=\"1.1\"><trk><trkseg><trkpt lat=\"35\"";
        let result = read(&broken[..], &mut |_| Ok(()));
        assert!(matches!(result, Err(Error::Invalid(_))));
    }

    #[test]
    fn a_gpx_file_that_declares_entities_is_refused_unread() {
        let laughs = br#"<?xml version="1.0"?>
<!doctype gpx [<!ENTITY a "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa">]>
<gpx version="1.1" creator="x"><wpt lat="35" lon="139"><name>&a;&a;&a;&a;</name></wpt></gpx>"#;
        let mut seen = 0;
        let result = read(&laughs[..], &mut |_| {
            seen += 1;
            Ok(())
        });
        assert!(matches!(result, Err(Error::Invalid(_))));
        assert_eq!(seen, 0);
    }
}
