//! What each [`AssetPurpose`] accepts, and what uploaded bytes really are.
//!
//! The client declares a content type when it starts an upload; that only
//! picks the size limit and lets obviously wrong uploads fail early. Once the
//! bytes are stored their type is detected from the content ([`sniff`]) and
//! matched against the purpose again ([`resolve`]). The declared type is
//! never trusted for anything that matters.
use tokuly_proto::media::{AssetKind, AssetPurpose};

use crate::config::{MediaConfig, megabytes};

/// Bytes read from the start of an upload to detect its type.
pub const SNIFF_BYTES: usize = 64 * 1024;

/// Largest dotLottie stamp and subtitle file.
const MAX_LOTTIE_BYTES: i64 = megabytes(2);
const MAX_SUBTITLE_BYTES: i64 = megabytes(2);

pub const LOTTIE_CONTENT_TYPE: &str = "application/zip+dotlottie";
const OCTET_STREAM: &str = "application/octet-stream";

/// Coarse class of uploaded content, as far as the leading bytes tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContentClass {
    /// JPEG, PNG (incl. APNG), WebP or GIF: what the image pipeline decodes.
    Image,
    /// A container that may hold video and/or audio (MP4, MOV, WebM, MKV...).
    AvContainer,
    /// An audio-only format (MP3, M4A, Ogg, FLAC, WAV...).
    Audio,
    /// WebVTT or SubRip text.
    Subtitle,
    /// A ZIP archive (dotLottie stamps are ZIP files).
    Zip,
    /// A JSON document (Google location history exports).
    Json,
    /// A GPX track or waypoint file.
    Gpx,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sniffed {
    pub class: ContentClass,
    pub content_type: String,
}

impl Sniffed {
    fn new(class: ContentClass, content_type: &str) -> Self {
        Self { class, content_type: content_type.to_owned() }
    }
}

/// The purposes a client may upload for, and the largest file of each.
/// `None` for purposes that only the server creates (or that do not exist).
pub fn max_bytes(cfg: &MediaConfig, purpose: AssetPurpose, declared: ContentClass) -> Option<i64> {
    use AssetPurpose::*;
    let mb = match purpose {
        ASSET_PURPOSE_AVATAR
        | ASSET_PURPOSE_BANNER
        | ASSET_PURPOSE_THUMBNAIL
        | ASSET_PURPOSE_CHANNEL_ICON
        | ASSET_PURPOSE_CHANNEL_BANNER
        | ASSET_PURPOSE_COMMUNITY_ICON
        | ASSET_PURPOSE_COMMUNITY_BANNER => cfg.max_avatar_mb,
        ASSET_PURPOSE_COMMENT_IMAGE => cfg.max_comment_image_mb,
        ASSET_PURPOSE_CUSTOM_EMOJI | ASSET_PURPOSE_REALMOJI => cfg.max_emoji_mb,
        ASSET_PURPOSE_STAMP => {
            return Some(if declared == ContentClass::Zip { MAX_LOTTIE_BYTES } else { megabytes(cfg.max_avatar_mb) });
        }
        ASSET_PURPOSE_CHAT_IMAGE
        | ASSET_PURPOSE_NOTE_IMAGE
        | ASSET_PURPOSE_PLACE_PHOTO
        | ASSET_PURPOSE_DAY_MEMO
        | ASSET_PURPOSE_MOMENT => cfg.max_image_mb,
        ASSET_PURPOSE_STORY => {
            if declared == ContentClass::Image {
                cfg.max_image_mb
            } else {
                cfg.max_clip_mb
            }
        }
        ASSET_PURPOSE_AVATAR_VIDEO | ASSET_PURPOSE_CHAT_VIDEO | ASSET_PURPOSE_NOTE_VIDEO => cfg.max_clip_mb,
        ASSET_PURPOSE_VIDEO => cfg.max_video_mb,
        ASSET_PURPOSE_SHORT => cfg.max_short_mb,
        ASSET_PURPOSE_CHAT_AUDIO => cfg.max_audio_mb,
        ASSET_PURPOSE_CHAT_FILE => cfg.max_file_mb,
        ASSET_PURPOSE_LOCATION_IMPORT => cfg.max_location_import_mb,
        ASSET_PURPOSE_SUBTITLE => return Some(MAX_SUBTITLE_BYTES),
        // Live archives are produced by the server (`create_asset_from_file`).
        ASSET_PURPOSE_LIVE_ARCHIVE | ASSET_PURPOSE_UNSPECIFIED => return None,
    };
    Some(megabytes(mb))
}

/// The kind an upload of `class` becomes for `purpose`, or `None` when the
/// purpose does not take such content.
pub fn resolve(purpose: AssetPurpose, class: ContentClass) -> Option<AssetKind> {
    use AssetKind::*;
    use AssetPurpose::*;
    use ContentClass::*;
    match (purpose, class) {
        (
            ASSET_PURPOSE_AVATAR
            | ASSET_PURPOSE_BANNER
            | ASSET_PURPOSE_THUMBNAIL
            | ASSET_PURPOSE_CHANNEL_ICON
            | ASSET_PURPOSE_CHANNEL_BANNER
            | ASSET_PURPOSE_COMMUNITY_ICON
            | ASSET_PURPOSE_COMMUNITY_BANNER
            | ASSET_PURPOSE_CHAT_IMAGE
            | ASSET_PURPOSE_NOTE_IMAGE
            | ASSET_PURPOSE_COMMENT_IMAGE
            | ASSET_PURPOSE_CUSTOM_EMOJI
            | ASSET_PURPOSE_PLACE_PHOTO
            | ASSET_PURPOSE_DAY_MEMO
            | ASSET_PURPOSE_STAMP
            | ASSET_PURPOSE_STORY
            | ASSET_PURPOSE_MOMENT
            | ASSET_PURPOSE_REALMOJI,
            Image,
        ) => Some(ASSET_KIND_IMAGE),
        (ASSET_PURPOSE_STAMP, Zip) => Some(ASSET_KIND_FILE),
        (
            ASSET_PURPOSE_AVATAR_VIDEO
            | ASSET_PURPOSE_CHAT_VIDEO
            | ASSET_PURPOSE_NOTE_VIDEO
            | ASSET_PURPOSE_STORY
            | ASSET_PURPOSE_VIDEO
            | ASSET_PURPOSE_SHORT
            | ASSET_PURPOSE_LIVE_ARCHIVE,
            AvContainer,
        ) => Some(ASSET_KIND_VIDEO),
        // Browsers record voice messages into WebM/MP4 containers.
        (ASSET_PURPOSE_CHAT_AUDIO, Audio | AvContainer) => Some(ASSET_KIND_AUDIO),
        (ASSET_PURPOSE_CHAT_FILE, _) => Some(ASSET_KIND_FILE),
        (ASSET_PURPOSE_SUBTITLE, Subtitle) => Some(ASSET_KIND_FILE),
        (ASSET_PURPOSE_LOCATION_IMPORT, Zip | Json | Gpx) => Some(ASSET_KIND_FILE),
        _ => None,
    }
}

/// How much longer than its limit a recording may be: phones and browsers
/// stop a 60-second story a few frames late.
pub const DURATION_TOLERANCE_SECONDS: f64 = 1.0;

/// The longest video or audio a purpose accepts, in whole seconds, checked
/// against the probed duration before anything is transcoded. `None` where
/// the purpose has no limit of its own: live archives are as long as the
/// live domain lets a stream run (`TOKULY_LIVE_MAX_HOURS`), and purposes
/// that take no video or audio never get here.
pub fn max_duration_seconds(cfg: &MediaConfig, purpose: AssetPurpose) -> Option<i64> {
    use AssetPurpose::*;
    match purpose {
        ASSET_PURPOSE_CHAT_AUDIO => Some(5 * 60),
        ASSET_PURPOSE_CHAT_VIDEO | ASSET_PURPOSE_NOTE_VIDEO => Some(10 * 60),
        ASSET_PURPOSE_STORY => Some(60),
        ASSET_PURPOSE_SHORT => Some(3 * 60),
        ASSET_PURPOSE_AVATAR_VIDEO => Some(15),
        ASSET_PURPOSE_VIDEO => Some(cfg.max_video_hours.max(1) * 3600),
        ASSET_PURPOSE_LIVE_ARCHIVE => None,
        ASSET_PURPOSE_AVATAR
        | ASSET_PURPOSE_BANNER
        | ASSET_PURPOSE_CHAT_IMAGE
        | ASSET_PURPOSE_CHAT_FILE
        | ASSET_PURPOSE_NOTE_IMAGE
        | ASSET_PURPOSE_STAMP
        | ASSET_PURPOSE_THUMBNAIL
        | ASSET_PURPOSE_SUBTITLE
        | ASSET_PURPOSE_PLACE_PHOTO
        | ASSET_PURPOSE_DAY_MEMO
        | ASSET_PURPOSE_CHANNEL_ICON
        | ASSET_PURPOSE_CHANNEL_BANNER
        | ASSET_PURPOSE_COMMENT_IMAGE
        | ASSET_PURPOSE_CUSTOM_EMOJI
        | ASSET_PURPOSE_COMMUNITY_ICON
        | ASSET_PURPOSE_COMMUNITY_BANNER
        | ASSET_PURPOSE_MOMENT
        | ASSET_PURPOSE_REALMOJI
        | ASSET_PURPOSE_LOCATION_IMPORT
        | ASSET_PURPOSE_UNSPECIFIED => None,
    }
}

/// [`max_duration_seconds`] for an asset of `kind`: only video and audio
/// have a duration.
pub fn max_duration_of(cfg: &MediaConfig, purpose: AssetPurpose, kind: AssetKind) -> Option<i64> {
    matches!(kind, AssetKind::ASSET_KIND_VIDEO | AssetKind::ASSET_KIND_AUDIO)
        .then(|| max_duration_seconds(cfg, purpose))
        .flatten()
}

/// The `attrs` a new asset row starts with: the duration limit it was
/// created under (shown to its owner, e.g. when it fails as too long), and
/// whether the server made it.
pub fn new_asset_attrs(max_duration_seconds: Option<i64>, server_made: bool) -> serde_json::Value {
    let mut attrs = serde_json::Map::new();
    if let Some(seconds) = max_duration_seconds {
        attrs.insert("max_duration_seconds".into(), seconds.into());
    }
    if server_made {
        attrs.insert("server_made".into(), true.into());
    }
    attrs.into()
}

/// The most of a recording of `purpose` that processing ever reads: its
/// limit plus the tolerance. `None` where the purpose has no limit.
pub fn read_limit_seconds(cfg: &MediaConfig, purpose: AssetPurpose) -> Option<f64> {
    max_duration_seconds(cfg, purpose).map(|max| max as f64 + DURATION_TOLERANCE_SECONDS)
}

/// Whether an encode or decode of a `purpose` recording that produced
/// `seconds` ran into [`read_limit_seconds`]: the source was longer than
/// the purpose takes, however its length was disguised, and the result is a
/// cut-down copy that must not be kept.
pub fn reached_read_limit(cfg: &MediaConfig, purpose: AssetPurpose, seconds: f64) -> bool {
    read_limit_seconds(cfg, purpose).is_some_and(|limit| seconds >= limit - 0.05)
}

/// Whether `duration` (measured, in seconds) is longer than `purpose` takes.
pub fn too_long(cfg: &MediaConfig, purpose: AssetPurpose, duration: f64) -> bool {
    max_duration_seconds(cfg, purpose).is_some_and(|max| duration > max as f64 + DURATION_TOLERANCE_SECONDS)
}

/// Whether an animated upload keeps its animation for this purpose (it is
/// flattened to its first frame everywhere else).
pub fn keeps_animation(purpose: AssetPurpose) -> bool {
    use AssetPurpose::*;
    matches!(
        purpose,
        ASSET_PURPOSE_AVATAR
            | ASSET_PURPOSE_STAMP
            | ASSET_PURPOSE_CHAT_IMAGE
            | ASSET_PURPOSE_NOTE_IMAGE
            | ASSET_PURPOSE_STORY
            | ASSET_PURPOSE_COMMENT_IMAGE
            | ASSET_PURPOSE_CUSTOM_EMOJI
            | ASSET_PURPOSE_COMMUNITY_ICON
    )
}

/// The longest edge of the largest still rendered for a purpose (smaller
/// variants follow from it, see `process::image::variant_sizes`). Pictures
/// that are only ever shown small are not stored large: an emoji sits in a
/// line of text, an icon in a list, a comment picture in a thread.
pub fn largest_image_edge(purpose: AssetPurpose) -> u32 {
    use AssetPurpose::*;
    match purpose {
        ASSET_PURPOSE_CUSTOM_EMOJI | ASSET_PURPOSE_REALMOJI => 256,
        ASSET_PURPOSE_COMMUNITY_ICON => 512,
        ASSET_PURPOSE_COMMENT_IMAGE => 1024,
        _ => crate::process::image::LARGEST_EDGE,
    }
}

/// The longest edge of the animated rendition kept for a purpose.
pub fn largest_animation_edge(purpose: AssetPurpose) -> u32 {
    match purpose {
        AssetPurpose::ASSET_PURPOSE_CUSTOM_EMOJI => 256,
        _ => crate::process::animation::MAX_EDGE,
    }
}

/// Whether files of this purpose are published in the media bucket instead
/// of staying private (dotLottie stamps are shown to everyone).
pub fn publishes_files(purpose: AssetPurpose) -> bool {
    purpose == AssetPurpose::ASSET_PURPOSE_STAMP
}

/// Tallest HLS rung produced for a purpose (short side in pixels).
pub fn max_rung(purpose: AssetPurpose) -> u32 {
    use AssetPurpose::*;
    match purpose {
        ASSET_PURPOSE_AVATAR_VIDEO => 480,
        ASSET_PURPOSE_CHAT_VIDEO | ASSET_PURPOSE_NOTE_VIDEO | ASSET_PURPOSE_STORY => 720,
        _ => 1080,
    }
}

/// Class implied by what the client says it is about to upload. Used before
/// any bytes exist; an empty or generic content type falls back to the file
/// extension.
pub fn classify_declared(content_type: &str, file_name: &str) -> Sniffed {
    let essence = content_type.split(';').next().unwrap_or_default().trim().to_ascii_lowercase();
    let extension = extension_of(file_name);
    let class = match essence.as_str() {
        "image/jpeg" | "image/jpg" | "image/png" | "image/apng" | "image/webp" | "image/gif" => ContentClass::Image,
        "text/vtt" | "application/x-subrip" | "text/srt" => ContentClass::Subtitle,
        "application/zip" | "application/x-zip-compressed" | LOTTIE_CONTENT_TYPE => ContentClass::Zip,
        "application/json" => ContentClass::Json,
        "application/gpx+xml" => ContentClass::Gpx,
        t if t.starts_with("video/") => ContentClass::AvContainer,
        t if t.starts_with("audio/") => ContentClass::Audio,
        "" | OCTET_STREAM | "text/plain" => match extension.as_str() {
            "jpg" | "jpeg" | "png" | "apng" | "webp" | "gif" => ContentClass::Image,
            "mp4" | "m4v" | "mov" | "webm" | "mkv" | "avi" | "3gp" => ContentClass::AvContainer,
            "mp3" | "m4a" | "aac" | "ogg" | "oga" | "opus" | "wav" | "flac" | "amr" => ContentClass::Audio,
            "vtt" | "srt" => ContentClass::Subtitle,
            "lottie" | "zip" => ContentClass::Zip,
            "json" => ContentClass::Json,
            "gpx" => ContentClass::Gpx,
            _ => ContentClass::Other,
        },
        _ => ContentClass::Other,
    };
    let content_type = if essence.is_empty() { OCTET_STREAM.to_owned() } else { essence };
    Sniffed { class, content_type }
}

/// Detects what `prefix` (the first [`SNIFF_BYTES`] of an upload) is.
pub fn sniff(prefix: &[u8]) -> Sniffed {
    // Text formats first: `infer` takes any XML for `text/xml`.
    if let Some(sniffed) = sniff_location_history(prefix) {
        return sniffed;
    }
    if let Some(kind) = infer::get(prefix) {
        let mime = kind.mime_type();
        let class = match kind.matcher_type() {
            infer::MatcherType::Image if matches!(mime, "image/jpeg" | "image/png" | "image/webp" | "image/gif") => {
                ContentClass::Image
            }
            infer::MatcherType::Video => ContentClass::AvContainer,
            infer::MatcherType::Audio if mime != "audio/midi" => ContentClass::Audio,
            _ if mime == "application/zip" => ContentClass::Zip,
            _ => ContentClass::Other,
        };
        return Sniffed::new(class, mime);
    }
    if let Some(subtitle) = sniff_subtitle(prefix) {
        return Sniffed::new(ContentClass::Subtitle, subtitle);
    }
    if looks_like_text(prefix) {
        return Sniffed::new(ContentClass::Other, "text/plain");
    }
    Sniffed::new(ContentClass::Other, OCTET_STREAM)
}

fn looks_like_text(prefix: &[u8]) -> bool {
    !prefix.is_empty() && !prefix.contains(&0)
}

/// JSON (an object or a list) and GPX (XML whose root element is `gpx`).
/// Only the start is read: whether the rest is valid is for whoever parses it.
fn sniff_location_history(prefix: &[u8]) -> Option<Sniffed> {
    if !looks_like_text(prefix) {
        return None;
    }
    let text = String::from_utf8_lossy(prefix);
    let mut text = text.trim_start_matches('\u{feff}').trim_start();
    if text.starts_with(['{', '[']) {
        return Some(Sniffed::new(ContentClass::Json, "application/json"));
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
    root.starts_with(|c: char| c.is_whitespace() || c == '>')
        .then(|| Sniffed::new(ContentClass::Gpx, "application/gpx+xml"))
}

/// WebVTT starts with its magic word; SubRip has no magic, so the first cue
/// must look like one ("1", then a line with a timing arrow).
fn sniff_subtitle(prefix: &[u8]) -> Option<&'static str> {
    if !looks_like_text(prefix) {
        return None;
    }
    let text = String::from_utf8_lossy(prefix);
    let text = text.trim_start_matches('\u{feff}');
    if text.starts_with("WEBVTT") {
        return Some("text/vtt");
    }
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    let counter = lines.next()?;
    let timing = lines.next()?;
    let is_cue = counter.bytes().all(|b| b.is_ascii_digit())
        && timing.contains("-->")
        && timing.starts_with(|c: char| c.is_ascii_digit());
    is_cue.then_some("application/x-subrip")
}

/// Lowercase extension of a file name, limited to short alphanumeric ones
/// (it becomes part of an object key).
pub fn extension_of(file_name: &str) -> String {
    file_name
        .rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase())
        .filter(|ext| (1..=8).contains(&ext.len()) && ext.bytes().all(|b| b.is_ascii_alphanumeric()))
        .unwrap_or_default()
}

/// A display-safe version of a client-supplied file name: no directories, no
/// control characters, bounded length, never empty.
pub fn sanitize_file_name(file_name: &str) -> String {
    let base = file_name.rsplit(['/', '\\']).next().unwrap_or_default();
    let clean: String = base.chars().filter(|c| !c.is_control()).collect();
    let clean = clean.trim().trim_matches('.').trim();
    let mut out: String = clean.chars().take(200).collect();
    if out.is_empty() {
        out.push_str("upload");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";
    const MP4: &[u8] = b"\0\0\0\x18ftypmp42\0\0\0\0mp42isom";

    #[test]
    fn sniffing_ignores_what_the_client_claims() {
        assert_eq!(sniff(PNG).class, ContentClass::Image);
        assert_eq!(sniff(MP4).class, ContentClass::AvContainer);
        assert_eq!(sniff(b"ID3\x03\0\0\0\0\0\0").class, ContentClass::Audio);
        assert_eq!(sniff(b"MZ\x90\0\x03\0\0\0").class, ContentClass::Other);
        assert_eq!(sniff(b"<html><script>alert(1)</script>").class, ContentClass::Other);
        assert_eq!(sniff(b"plain words").content_type, "text/plain");
        assert_eq!(sniff(b"\0\x01\x02\x03").content_type, "application/octet-stream");
        assert_eq!(sniff(b"").class, ContentClass::Other);
    }

    #[test]
    fn subtitles_are_recognised_by_their_first_cue() {
        assert_eq!(sniff(b"WEBVTT\n\n00:00.000 --> 00:01.000\nhi").content_type, "text/vtt");
        assert_eq!(
            sniff("\u{feff}1\r\n00:00:01,000 --> 00:00:02,000\r\nこんにちは".as_bytes()).content_type,
            "application/x-subrip"
        );
        assert_eq!(sniff(b"just some notes --> not a cue").class, ContentClass::Other);
    }

    #[test]
    fn location_history_is_recognised_by_its_start() {
        assert_eq!(sniff(b"{\"locations\": [").class, ContentClass::Json);
        assert_eq!(sniff("\u{feff}\n  [{\"startTime\": \"".as_bytes()).class, ContentClass::Json);
        let gpx = b"<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!-- exported -->\n<gpx version=\"1.1\" creator=\"x\">";
        assert_eq!(sniff(gpx).content_type, "application/gpx+xml");
        assert_eq!(sniff(b"<gpx>").class, ContentClass::Gpx);
        assert_eq!(sniff(b"<?xml version=\"1.0\"?><kml>").class, ContentClass::Other);
        assert_eq!(sniff(b"<gpxish/>").class, ContentClass::Other);
        assert_eq!(classify_declared("", "Records.json").class, ContentClass::Json);
        assert_eq!(classify_declared("application/gpx+xml", "walk").class, ContentClass::Gpx);
    }

    #[test]
    fn purposes_only_take_their_own_kind_of_content() {
        use AssetPurpose::*;
        assert_eq!(resolve(ASSET_PURPOSE_AVATAR, ContentClass::Image), Some(AssetKind::ASSET_KIND_IMAGE));
        assert_eq!(resolve(ASSET_PURPOSE_AVATAR, ContentClass::AvContainer), None);
        assert_eq!(resolve(ASSET_PURPOSE_VIDEO, ContentClass::Image), None);
        assert_eq!(resolve(ASSET_PURPOSE_STORY, ContentClass::AvContainer), Some(AssetKind::ASSET_KIND_VIDEO));
        assert_eq!(resolve(ASSET_PURPOSE_CHAT_AUDIO, ContentClass::AvContainer), Some(AssetKind::ASSET_KIND_AUDIO));
        assert_eq!(resolve(ASSET_PURPOSE_CHAT_FILE, ContentClass::Other), Some(AssetKind::ASSET_KIND_FILE));
        assert_eq!(resolve(ASSET_PURPOSE_SUBTITLE, ContentClass::Other), None);
        assert_eq!(resolve(ASSET_PURPOSE_STAMP, ContentClass::Zip), Some(AssetKind::ASSET_KIND_FILE));
        for history in [ContentClass::Zip, ContentClass::Json, ContentClass::Gpx] {
            assert_eq!(resolve(ASSET_PURPOSE_LOCATION_IMPORT, history), Some(AssetKind::ASSET_KIND_FILE));
        }
        assert_eq!(resolve(ASSET_PURPOSE_LOCATION_IMPORT, ContentClass::Image), None);
        assert_eq!(resolve(ASSET_PURPOSE_LOCATION_IMPORT, ContentClass::Other), None);
        assert_eq!(resolve(ASSET_PURPOSE_SUBTITLE, ContentClass::Json), None);
        assert_eq!(resolve(ASSET_PURPOSE_UNSPECIFIED, ContentClass::Image), None);
        for picture in [
            ASSET_PURPOSE_COMMENT_IMAGE,
            ASSET_PURPOSE_CUSTOM_EMOJI,
            ASSET_PURPOSE_COMMUNITY_ICON,
            ASSET_PURPOSE_COMMUNITY_BANNER,
            ASSET_PURPOSE_MOMENT,
            ASSET_PURPOSE_REALMOJI,
        ] {
            assert_eq!(resolve(picture, ContentClass::Image), Some(AssetKind::ASSET_KIND_IMAGE), "{picture:?}");
            assert_eq!(resolve(picture, ContentClass::AvContainer), None, "{picture:?}");
            assert_eq!(resolve(picture, ContentClass::Zip), None, "{picture:?}: no dotLottie outside stamps");
            assert_eq!(max_duration_seconds(&MediaConfig::default(), picture), None);
        }
    }

    #[test]
    fn comment_images_emoji_and_community_art_have_limits_and_sizes_of_their_own() {
        use AssetPurpose::*;
        let cfg = MediaConfig {
            max_comment_image_mb: 7,
            max_emoji_mb: 3,
            max_avatar_mb: 5,
            max_image_mb: 40,
            ..MediaConfig::default()
        };
        let max = |purpose| max_bytes(&cfg, purpose, ContentClass::Image);
        assert_eq!(max(ASSET_PURPOSE_COMMENT_IMAGE), Some(megabytes(7)), "not the notes' or the chat's limit");
        assert_eq!(max(ASSET_PURPOSE_CUSTOM_EMOJI), Some(megabytes(3)), "not the stamps' limit");
        assert_eq!(max(ASSET_PURPOSE_COMMUNITY_ICON), Some(megabytes(5)));
        assert_eq!(max(ASSET_PURPOSE_COMMUNITY_BANNER), Some(megabytes(5)));
        let defaults = MediaConfig::default();
        assert_eq!(max_bytes(&defaults, ASSET_PURPOSE_COMMENT_IMAGE, ContentClass::Image), Some(megabytes(10)));
        assert_eq!(max_bytes(&defaults, ASSET_PURPOSE_CUSTOM_EMOJI, ContentClass::Image), Some(megabytes(2)));

        // Rendered no larger than they are shown.
        assert_eq!(largest_image_edge(ASSET_PURPOSE_CUSTOM_EMOJI), 256);
        assert_eq!(largest_image_edge(ASSET_PURPOSE_COMMUNITY_ICON), 512);
        assert_eq!(largest_image_edge(ASSET_PURPOSE_COMMENT_IMAGE), 1024);
        for full in
            [ASSET_PURPOSE_COMMUNITY_BANNER, ASSET_PURPOSE_NOTE_IMAGE, ASSET_PURPOSE_STAMP, ASSET_PURPOSE_AVATAR]
        {
            assert_eq!(largest_image_edge(full), 2048, "{full:?}");
        }
        assert_eq!(largest_animation_edge(ASSET_PURPOSE_CUSTOM_EMOJI), 256);
        assert_eq!(largest_animation_edge(ASSET_PURPOSE_STAMP), 512);

        // Emoji, comment pictures and icons move; a banner is a still.
        for animated in [ASSET_PURPOSE_COMMENT_IMAGE, ASSET_PURPOSE_CUSTOM_EMOJI, ASSET_PURPOSE_COMMUNITY_ICON] {
            assert!(keeps_animation(animated), "{animated:?}");
        }
        assert!(!keeps_animation(ASSET_PURPOSE_COMMUNITY_BANNER));
        assert!(!publishes_files(ASSET_PURPOSE_CUSTOM_EMOJI));

        // A moment's pictures are photos; a RealMoji is a small selfie, never animated.
        assert_eq!(max(ASSET_PURPOSE_MOMENT), Some(megabytes(40)));
        assert_eq!(max(ASSET_PURPOSE_REALMOJI), Some(megabytes(3)));
        assert_eq!(largest_image_edge(ASSET_PURPOSE_MOMENT), 2048);
        assert_eq!(largest_image_edge(ASSET_PURPOSE_REALMOJI), 256);
        assert!(!keeps_animation(ASSET_PURPOSE_MOMENT) && !keeps_animation(ASSET_PURPOSE_REALMOJI));
    }

    #[test]
    fn limits_depend_on_purpose_and_declared_content() {
        let cfg = MediaConfig::default();
        use AssetPurpose::*;
        assert_eq!(max_bytes(&cfg, ASSET_PURPOSE_AVATAR, ContentClass::Image), Some(megabytes(10)));
        assert_eq!(max_bytes(&cfg, ASSET_PURPOSE_CHAT_VIDEO, ContentClass::AvContainer), Some(megabytes(200)));
        assert_eq!(max_bytes(&cfg, ASSET_PURPOSE_VIDEO, ContentClass::AvContainer), Some(megabytes(20 * 1024)));
        assert_eq!(max_bytes(&cfg, ASSET_PURPOSE_SHORT, ContentClass::AvContainer), Some(megabytes(1024)));
        assert_eq!(max_bytes(&cfg, ASSET_PURPOSE_STORY, ContentClass::Image), Some(megabytes(25)));
        assert_eq!(max_bytes(&cfg, ASSET_PURPOSE_STORY, ContentClass::AvContainer), Some(megabytes(200)));
        assert_eq!(max_bytes(&cfg, ASSET_PURPOSE_LIVE_ARCHIVE, ContentClass::AvContainer), None);
    }

    #[test]
    fn every_purpose_has_its_longest_duration() {
        use AssetPurpose::*;
        let cfg = MediaConfig::default();
        let max = |purpose| max_duration_seconds(&cfg, purpose);
        assert_eq!(max(ASSET_PURPOSE_CHAT_AUDIO), Some(300), "voice messages: 5 minutes");
        assert_eq!(max(ASSET_PURPOSE_CHAT_VIDEO), Some(600), "chat videos: 10 minutes");
        assert_eq!(max(ASSET_PURPOSE_NOTE_VIDEO), Some(600));
        assert_eq!(max(ASSET_PURPOSE_STORY), Some(60));
        assert_eq!(max(ASSET_PURPOSE_SHORT), Some(180));
        assert_eq!(max(ASSET_PURPOSE_AVATAR_VIDEO), Some(15));
        assert_eq!(max(ASSET_PURPOSE_VIDEO), Some(3 * 3600), "long-form video: 3 hours by default");
        assert_eq!(max(ASSET_PURPOSE_LIVE_ARCHIVE), None, "live limits its own streams");
        let longer = MediaConfig { max_video_hours: 12, ..MediaConfig::default() };
        assert_eq!(max_duration_seconds(&longer, ASSET_PURPOSE_VIDEO), Some(12 * 3600));

        assert!(!too_long(&cfg, ASSET_PURPOSE_STORY, 60.0));
        assert!(!too_long(&cfg, ASSET_PURPOSE_STORY, 60.9), "a recorder stopping a few frames late is fine");
        assert!(too_long(&cfg, ASSET_PURPOSE_STORY, 61.5));
        assert!(too_long(&cfg, ASSET_PURPOSE_AVATAR_VIDEO, 16.5));
        assert!(too_long(&cfg, ASSET_PURPOSE_CHAT_AUDIO, 5.0 * 60.0 + 2.0));
        assert!(!too_long(&cfg, ASSET_PURPOSE_LIVE_ARCHIVE, 20.0 * 3600.0));

        // An output that ran into the read limit (61 s for a story) means
        // the source was longer.
        assert!(!reached_read_limit(&cfg, ASSET_PURPOSE_STORY, 60.5));
        assert!(reached_read_limit(&cfg, ASSET_PURPOSE_STORY, 61.0));
        assert!(!reached_read_limit(&cfg, ASSET_PURPOSE_LIVE_ARCHIVE, 99_999.0));
    }

    #[test]
    fn declared_types_fall_back_to_the_extension() {
        assert_eq!(classify_declared("image/jpeg", "a.bin").class, ContentClass::Image);
        assert_eq!(classify_declared("video/mp4; codecs=avc1", "a").class, ContentClass::AvContainer);
        assert_eq!(classify_declared("", "clip.MOV").class, ContentClass::AvContainer);
        assert_eq!(classify_declared("", "sticker.lottie").class, ContentClass::Zip);
        assert_eq!(classify_declared("application/pdf", "a.png").class, ContentClass::Other);
        assert_eq!(classify_declared("", "noext").content_type, "application/octet-stream");
    }

    #[test]
    fn file_names_are_made_safe() {
        assert_eq!(sanitize_file_name("../../etc/passwd"), "passwd");
        assert_eq!(sanitize_file_name("C:\\Users\\me\\写真.jpg"), "写真.jpg");
        assert_eq!(sanitize_file_name("  \u{7}\n "), "upload");
        assert_eq!(sanitize_file_name(&"x".repeat(500)).chars().count(), 200);
        assert_eq!(extension_of("a.tar.GZ"), "gz");
        assert_eq!(extension_of("weird.ex/../t"), "");
        assert_eq!(extension_of("noext"), "");
    }
}
