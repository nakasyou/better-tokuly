//! HLS playlists (RFC 8216): reading the media playlists ffmpeg wrote and
//! writing the master playlist that ties the renditions together, both with
//! `m3u8-rs`.
//!
//! ffmpeg can write a master playlist itself, but only for the streams of
//! one invocation and without frame rates or AV1 codec strings. We measure
//! the segments ourselves and write one master for everything.
use m3u8_rs::{AlternativeMedia, AlternativeMediaType, MasterPlaylist, Resolution, VariantStream};

/// What a media playlist (one rendition) contains.
#[derive(Debug, Clone, PartialEq)]
pub struct MediaPlaylist {
    /// The `EXT-X-MAP` initialization segment.
    pub init: Option<String>,
    /// `(uri, seconds)` of every media segment, in order.
    pub segments: Vec<(String, f64)>,
}

impl MediaPlaylist {
    /// Reads a media playlist; one that is not one has no segments.
    pub fn parse(text: &str) -> Self {
        let Ok((_, playlist)) = m3u8_rs::parse_media_playlist(text.as_bytes()) else {
            return Self { init: None, segments: Vec::new() };
        };
        let init = playlist.segments.iter().find_map(|segment| segment.map.as_ref()).map(|map| map.uri.clone());
        // `EXTINF` durations are millisecond decimals; m3u8-rs keeps them as `f32`.
        let seconds = |duration: f32| (f64::from(duration) * 1000.0).round() / 1000.0;
        let segments = playlist.segments.into_iter().map(|segment| (segment.uri, seconds(segment.duration))).collect();
        Self { init, segments }
    }

    pub fn duration(&self) -> f64 {
        self.segments.iter().map(|(_, seconds)| seconds).sum()
    }

    /// Peak and average bitrate in bits per second, given each segment's size
    /// in bytes. HLS defines `BANDWIDTH` as the peak *segment* bitrate.
    pub fn bitrates(&self, size_of: impl Fn(&str) -> u64) -> Bitrates {
        let mut peak = 0f64;
        let mut total_bits = 0f64;
        for (uri, seconds) in &self.segments {
            let bits = size_of(uri) as f64 * 8.0;
            total_bits += bits;
            if *seconds > 0.0 {
                // Very short tail segments would exaggerate the peak.
                peak = peak.max(bits / seconds.max(1.0));
            }
        }
        let duration = self.duration();
        let average = if duration > 0.0 { total_bits / duration } else { 0.0 };
        Bitrates { peak: peak.max(average).round() as u64, average: average.round() as u64 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Bitrates {
    pub peak: u64,
    pub average: u64,
}

/// A video rendition as listed in the master playlist.
#[derive(Debug, Clone, PartialEq)]
pub struct Variant {
    /// Media playlist, relative to the master.
    pub uri: String,
    pub width: u32,
    pub height: u32,
    pub frame_rate: f64,
    /// RFC 6381 codec string of the video (`avc1.640028`).
    pub codecs: String,
    pub bitrates: Bitrates,
}

/// The shared audio rendition.
#[derive(Debug, Clone, PartialEq)]
pub struct Audio {
    pub uri: String,
    pub codecs: String,
    pub channels: u32,
    pub bitrates: Bitrates,
}

pub const AAC_LC: &str = "mp4a.40.2";
const AUDIO_GROUP: &str = "audio";

/// RFC 6381 string for H.264: profile, constraint flags, level (`avc1.640028`
/// is High profile, level 4.0).
pub fn h264_codec_string(profile: &str, level: i32) -> String {
    let profile_and_flags = match profile {
        "Constrained Baseline" => "42e0",
        "Baseline" => "4200",
        "Main" => "4d40",
        _ => "6400", // High: what the ladder is encoded with
    };
    format!("avc1.{profile_and_flags}{:02x}", level.clamp(10, 62))
}

/// RFC 6381 string for 8-bit Main-profile AV1 (`av01.0.08M.08`); `level` is
/// the sequence level index ffprobe reports.
pub fn av1_codec_string(level: i32) -> String {
    format!("av01.0.{:02}M.08", level.clamp(0, 31))
}

/// The master playlist. `variants` are written in the given order; players
/// start with the first one.
pub fn master_playlist(variants: &[Variant], audio: Option<&Audio>) -> String {
    let alternatives = audio
        .map(|audio| AlternativeMedia {
            media_type: AlternativeMediaType::Audio,
            uri: Some(audio.uri.clone()),
            group_id: AUDIO_GROUP.to_owned(),
            name: "Audio".to_owned(),
            default: true,
            autoselect: true,
            channels: Some(audio.channels.max(1).to_string()),
            ..Default::default()
        })
        .into_iter()
        .collect();
    let variants = variants
        .iter()
        .map(|variant| {
            // A variant's bandwidth covers everything played with it.
            let (peak, average, codecs) = match audio {
                Some(audio) => (
                    variant.bitrates.peak + audio.bitrates.peak,
                    variant.bitrates.average + audio.bitrates.average,
                    format!("{},{}", variant.codecs, audio.codecs),
                ),
                None => (variant.bitrates.peak, variant.bitrates.average, variant.codecs.clone()),
            };
            VariantStream {
                uri: variant.uri.clone(),
                bandwidth: peak,
                average_bandwidth: Some(average),
                codecs: Some(codecs),
                resolution: Some(Resolution { width: variant.width.into(), height: variant.height.into() }),
                // Three decimals, as players compare them.
                frame_rate: Some((variant.frame_rate * 1000.0).round() / 1000.0),
                audio: audio.map(|_| AUDIO_GROUP.to_owned()),
                ..Default::default()
            }
        })
        .collect();
    let master =
        MasterPlaylist { version: Some(7), independent_segments: true, alternatives, variants, ..Default::default() };
    let mut out = Vec::new();
    // Writing into a Vec cannot fail; the playlist is ASCII but for what our URIs hold.
    let _ = master.write_to(&mut out);
    String::from_utf8(out).unwrap_or_default()
}

/// Orders rungs for the master playlist: players begin with the first
/// entry, so that is the best rung of at most `start_short_side` (a safe
/// start on mobile data); the others follow from best to worst.
pub fn start_order<T>(mut rungs: Vec<T>, short_side: impl Fn(&T) -> u32, start_short_side: u32) -> Vec<T> {
    rungs.sort_by_key(|rung| std::cmp::Reverse(short_side(rung)));
    if let Some(index) = rungs.iter().position(|rung| short_side(rung) <= start_short_side) {
        let start = rungs.remove(index);
        rungs.insert(0, start);
    }
    rungs
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAYLIST: &str = "#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-TARGETDURATION:4\n#EXT-X-MEDIA-SEQUENCE:0\n#EXT-X-PLAYLIST-TYPE:VOD\n\
        #EXT-X-INDEPENDENT-SEGMENTS\n#EXT-X-MAP:URI=\"init_0.mp4\"\n#EXTINF:4.000000,\nseg_00000.m4s\n#EXTINF:4.000000,\nseg_00001.m4s\n\
        #EXTINF:1.000000,\nseg_00002.m4s\n#EXT-X-ENDLIST\n";

    #[test]
    fn media_playlists_are_parsed() {
        let playlist = MediaPlaylist::parse(PLAYLIST);
        assert_eq!(playlist.init.as_deref(), Some("init_0.mp4"));
        assert_eq!(
            playlist.segments,
            vec![
                ("seg_00000.m4s".to_owned(), 4.0),
                ("seg_00001.m4s".to_owned(), 4.0),
                ("seg_00002.m4s".to_owned(), 1.0)
            ]
        );
        assert_eq!(playlist.duration(), 9.0);
        assert_eq!(MediaPlaylist::parse("garbage\n#EXTINF:nope,\n"), MediaPlaylist { init: None, segments: vec![] });
    }

    #[test]
    fn bandwidth_is_the_peak_segment_bitrate() {
        let playlist = MediaPlaylist::parse(PLAYLIST);
        let bitrates = playlist.bitrates(|uri| match uri {
            "seg_00000.m4s" => 1_000_000, // 2 Mbit/s
            "seg_00001.m4s" => 500_000,   // 1 Mbit/s
            _ => 125_000,                 // 1 Mbit/s
        });
        assert_eq!(bitrates, Bitrates { peak: 2_000_000, average: 1_444_444 });
    }

    #[test]
    fn codec_strings_follow_rfc_6381() {
        assert_eq!(h264_codec_string("High", 40), "avc1.640028");
        assert_eq!(h264_codec_string("High", 31), "avc1.64001f");
        assert_eq!(h264_codec_string("Main", 30), "avc1.4d401e");
        assert_eq!(av1_codec_string(8), "av01.0.08M.08");
    }

    #[test]
    fn master_playlist_lists_variants_with_shared_audio() {
        let variant = |uri: &str, width, height, peak| Variant {
            uri: uri.to_owned(),
            width,
            height,
            frame_rate: 30.0,
            codecs: "avc1.64001f".to_owned(),
            bitrates: Bitrates { peak, average: peak / 2 },
        };
        let audio = Audio {
            uri: "audio/index.m3u8".into(),
            codecs: AAC_LC.into(),
            channels: 2,
            bitrates: Bitrates { peak: 130_000, average: 128_000 },
        };
        let master = master_playlist(
            &[variant("720p/index.m3u8", 1280, 720, 2_000_000), variant("360p/index.m3u8", 640, 360, 800_000)],
            Some(&audio),
        );
        // What the hand-written writer produced: players read the same playlist from both.
        let legacy = "#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-INDEPENDENT-SEGMENTS\n\
             #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"audio\",NAME=\"Audio\",DEFAULT=YES,AUTOSELECT=YES,CHANNELS=\"2\",URI=\"audio/index.m3u8\"\n\
             #EXT-X-STREAM-INF:BANDWIDTH=2130000,AVERAGE-BANDWIDTH=1128000,RESOLUTION=1280x720,FRAME-RATE=30.000,CODECS=\"avc1.64001f,mp4a.40.2\",AUDIO=\"audio\"\n\
             720p/index.m3u8\n\
             #EXT-X-STREAM-INF:BANDWIDTH=930000,AVERAGE-BANDWIDTH=528000,RESOLUTION=640x360,FRAME-RATE=30.000,CODECS=\"avc1.64001f,mp4a.40.2\",AUDIO=\"audio\"\n\
             360p/index.m3u8\n";
        let read = |text: &str| m3u8_rs::parse_master_playlist_res(text.as_bytes()).unwrap();
        assert_eq!(read(&master), read(legacy));
        // And what m3u8-rs writes, pinned: attributes in its order, `FRAME-RATE=30`.
        assert_eq!(
            master,
            concat!(
                "#EXTM3U\n",
                "#EXT-X-VERSION:7\n",
                "#EXT-X-INDEPENDENT-SEGMENTS\n",
                "#EXT-X-MEDIA:TYPE=AUDIO,URI=\"audio/index.m3u8\",GROUP-ID=\"audio\",NAME=\"Audio\",DEFAULT=YES,AUTOSELECT=YES,CHANNELS=\"2\"\n",
                "#EXT-X-STREAM-INF:BANDWIDTH=2130000,AVERAGE-BANDWIDTH=1128000,CODECS=\"avc1.64001f,mp4a.40.2\",RESOLUTION=1280x720,FRAME-RATE=30,AUDIO=\"audio\"\n",
                "720p/index.m3u8\n",
                "#EXT-X-STREAM-INF:BANDWIDTH=930000,AVERAGE-BANDWIDTH=528000,CODECS=\"avc1.64001f,mp4a.40.2\",RESOLUTION=640x360,FRAME-RATE=30,AUDIO=\"audio\"\n",
                "360p/index.m3u8\n",
            )
        );

        let silent = master_playlist(&[variant("240p/index.m3u8", 426, 240, 400_000)], None);
        assert!(silent.contains("CODECS=\"avc1.64001f\",") && !silent.contains("AUDIO="));
        assert!(silent.ends_with("\n240p/index.m3u8\n"));
        assert!(!silent.contains("EXT-X-MEDIA"));
    }

    /// RFC 8216's examples (section 8), in `tests/fixtures/hls`.
    fn rfc_example(name: &str) -> String {
        let path = format!("{}/tests/fixtures/hls/rfc8216-{name}.m3u8", env!("CARGO_MANIFEST_DIR"));
        std::fs::read_to_string(path).unwrap()
    }

    #[test]
    fn the_rfc_media_playlists_are_read() {
        let simple = MediaPlaylist::parse(&rfc_example("8.1-simple-media"));
        assert_eq!(
            simple.segments,
            [
                ("http://media.example.com/first.ts".to_owned(), 9.009),
                ("http://media.example.com/second.ts".to_owned(), 9.009),
                ("http://media.example.com/third.ts".to_owned(), 3.003)
            ]
        );
        assert!((simple.duration() - 21.021).abs() < 1e-9);
        let live = MediaPlaylist::parse(&rfc_example("8.2-live-media"));
        assert_eq!(live.segments.iter().map(|(_, seconds)| *seconds).collect::<Vec<_>>(), [7.975, 7.941, 7.975]);
        let encrypted = MediaPlaylist::parse(&rfc_example("8.3-encrypted-media"));
        assert_eq!(encrypted.segments.len(), 4);
        assert_eq!(encrypted.segments[1], ("http://media.example.com/fileSequence52-B.ts".to_owned(), 15.0));
        assert!(simple.init.is_none() && live.init.is_none());
    }

    #[test]
    fn the_rfc_master_playlists_survive_writing() {
        for name in ["8.4-master", "8.5-master-i-frames", "8.6-master-alternative-audio"] {
            let read = m3u8_rs::parse_master_playlist_res(rfc_example(name).as_bytes()).unwrap();
            let mut written = Vec::new();
            read.write_to(&mut written).unwrap();
            assert_eq!(m3u8_rs::parse_master_playlist_res(&written).unwrap(), read, "{name}");
        }
        let text = rfc_example("8.6-master-alternative-audio");
        let alternatives = m3u8_rs::parse_master_playlist_res(text.as_bytes()).unwrap().alternatives;
        assert_eq!(
            alternatives.iter().map(|media| media.name.as_str()).collect::<Vec<_>>(),
            ["English", "Deutsch", "Commentary"]
        );
    }

    #[test]
    fn playback_starts_on_a_moderate_rung() {
        let order = |sides: Vec<u32>| start_order(sides, |side| *side, 720);
        assert_eq!(order(vec![240, 1080, 480, 720, 360]), vec![720, 1080, 480, 360, 240]);
        assert_eq!(order(vec![1080]), vec![1080]);
        assert_eq!(order(vec![360, 240]), vec![360, 240]);
    }
}
