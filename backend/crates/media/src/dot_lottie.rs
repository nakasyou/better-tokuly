//! What a dotLottie stamp may unpack to. A `.lottie` file is a ZIP archive
//! (a `manifest.json`, the animations' JSON, their images) that every viewer's
//! app unpacks, so a small upload that unpacks to gigabytes (a zip bomb)
//! would exhaust the memory of every tab that shows it. The archive is read
//! with the `zip` crate: its central directory first (entry count, declared
//! sizes), then every entry is unpacked into nothing through a capped reader,
//! since the declared sizes are the uploader's word. The archive must also
//! read the same to every unzipper: local headers that agree with the
//! central directory, no entries hidden from it or overlapping, no
//! duplicate names, and no name that points outside the archive (`../`).
//!
//! Every image in it, a file or a `data:` URL in an animation's assets, is
//! a pixel bomb when a few bytes declare a huge canvas: each viewer decodes
//! it to that size. Their headers are read with the `image` crate's limits
//! (nothing is decoded) and the declared size is checked.
use std::{
    collections::HashMap,
    io::{Cursor, Read},
};

use base64::Engine as _;
use image::{ImageError, ImageFormat, ImageReader, Limits};
use serde_json::Value;
use zip::ZipArchive;

/// Most entries an archive may hold (a manifest, a few animations, their images).
const MAX_ENTRIES: usize = 64;
/// Most bytes all entries may unpack to together.
const MAX_UNPACKED_BYTES: u64 = 16 * 1024 * 1024;
/// Most bytes one animation's JSON may unpack to: what a player parses at once.
const MAX_ANIMATION_BYTES: u64 = 8 * 1024 * 1024;
/// Most times larger the unpacked entries may be than the archive. Lottie
/// JSON packs well, but not by more than this; bombs pack by thousands.
const MAX_RATIO: u64 = 50;

/// Longest edge of one embedded image: far more than a stamp is shown at.
const MAX_IMAGE_EDGE: u32 = 4096;
/// Most pixels of one embedded image, and of all of them together (what a
/// viewer holds decoded).
const MAX_IMAGE_PIXELS: u64 = 4096 * 4096;
const MAX_TOTAL_PIXELS: u64 = 2 * MAX_IMAGE_PIXELS;

/// Why an archive is refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Refused {
    /// Not a ZIP with a `manifest.json`, or not readable as one.
    NotDotLottie,
    /// Unpacks to more than a stamp may (what is too large).
    TooLarge(&'static str),
}

/// Checks a dotLottie archive and everything it unpacks to.
pub(crate) fn check(bytes: &[u8]) -> Result<(), Refused> {
    let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(|_| Refused::NotDotLottie)?;
    // An app that reads the local headers in order (a streaming unzipper)
    // would otherwise unpack what the checks below never see.
    archive.validate_header_consistency().map_err(|_| Refused::NotDotLottie)?;
    if archive.index_for_name("manifest.json").is_none() {
        return Err(Refused::NotDotLottie);
    }
    if archive.len() > MAX_ENTRIES {
        return Err(Refused::TooLarge("the archive has too many files"));
    }
    let allowed = MAX_UNPACKED_BYTES.min((bytes.len() as u64).saturating_mul(MAX_RATIO));
    // What the central directory declares, to refuse the obvious at once
    // (unknown when entries were written with data descriptors).
    if archive.decompressed_size().is_some_and(|declared| declared > u128::from(allowed)) {
        return Err(Refused::TooLarge("the archive unpacks to too much"));
    }
    // What the entries really unpack to.
    let (mut unpacked, mut pixels) = (0u64, 0u64);
    // Files outside the image directories, and the files the assets name.
    let (mut others, mut referenced) = (HashMap::new(), Vec::new());
    for index in 0..archive.len() {
        let entry = archive.by_index(index).map_err(|_| Refused::NotDotLottie)?;
        let name = entry.name().map_err(|_| Refused::NotDotLottie)?.into_owned();
        if entry.enclosed_name().is_none() || name.starts_with('/') || name.contains('\\') {
            return Err(Refused::NotDotLottie);
        }
        let json = name.ends_with(".json");
        let limit = if json { MAX_ANIMATION_BYTES } else { allowed };
        let cap = limit.min(allowed - unpacked);
        let mut content = Vec::new();
        entry.take(cap + 1).read_to_end(&mut content).map_err(|_| Refused::NotDotLottie)?;
        let size = content.len() as u64;
        if size > cap {
            return Err(Refused::TooLarge(if size > limit && limit < allowed {
                "an animation is too large"
            } else {
                "the archive unpacks to too much"
            }));
        }
        unpacked += size;
        // Images must be ones we read; other files (fonts) wait to see
        // whether an asset points to them.
        if json {
            let (inline, names) = embedded_pixels(&content)?;
            pixels += inline;
            referenced.extend(names);
        } else if is_image_entry(&name) {
            pixels += image_pixels(&content)?;
        } else {
            others.insert(name, content);
        }
        if pixels > MAX_TOTAL_PIXELS {
            return Err(Refused::TooLarge("the images are too large together"));
        }
    }
    // A file outside the image directories that an asset points to is an image too.
    for name in &referenced {
        if let Some(content) = others.get(name) {
            pixels += image_pixels(content)?;
            if pixels > MAX_TOTAL_PIXELS {
                return Err(Refused::TooLarge("the images are too large together"));
            }
        }
    }
    Ok(())
}

/// The image formats a stamp may carry, as files or `data:` URLs: rasters
/// this server reads the header of.
const IMAGE_FORMATS: [(ImageFormat, &str); 4] =
    [(ImageFormat::Png, "png"), (ImageFormat::Jpeg, "jpeg"), (ImageFormat::WebP, "webp"), (ImageFormat::Gif, "gif")];

/// The directories a dotLottie keeps its images in (`images/`, and `i/`
/// in version 2), where every file must be one of [`IMAGE_FORMATS`].
const IMAGE_DIRECTORIES: [&str; 2] = ["images/", "i/"];

fn is_image_entry(name: &str) -> bool {
    IMAGE_DIRECTORIES.iter().any(|directory| name.starts_with(directory))
}

/// The pixels of the images an animation's assets point to. Each source
/// is built the way players build it (`p` when the asset is embedded,
/// `e: 1`; `u + p` otherwise) and must be a `data:` URL of one of
/// [`IMAGE_FORMATS`] (checked here) or the plain name of a file in the
/// archive's root or image directory. Anything else, an address elsewhere
/// above all, is refused. Also returns the archive files the assets name:
/// each is checked as an image, wherever it is.
fn embedded_pixels(json: &[u8]) -> Result<(u64, Vec<String>), Refused> {
    let animation: Value = serde_json::from_slice(json).map_err(|_| Refused::NotDotLottie)?;
    check_fonts(&animation)?;
    let (mut pixels, mut names) = (0, Vec::new());
    for asset in animation["assets"].as_array().into_iter().flatten() {
        // Precompositions and other assets that load nothing have no `p`.
        let Some(path) = asset["p"].as_str() else { continue };
        let directory = asset["u"].as_str().unwrap_or_default();
        let embedded = asset["e"].as_i64() == Some(1);
        let source = if embedded { path.to_owned() } else { format!("{directory}{path}") };
        let source = source.trim();
        if source.get(..5).is_some_and(|scheme| scheme.eq_ignore_ascii_case("data:")) {
            pixels += data_url_pixels(source)?;
        } else if embedded || !is_archive_file(directory, path) {
            return Err(Refused::NotDotLottie);
        } else {
            names.push(format!("{}{path}", directory.trim_start_matches('/')));
        }
    }
    Ok((pixels, names))
}

/// Refuses fonts an animation would load from elsewhere
/// (`"fonts": {"list": [{"fPath": "https://…"}]}`): a player that fetches
/// them tells the stamp's author who viewed it, from where and when. A font
/// is the archive's (a relative path without a scheme) or the player's own
/// (no path). Fonts loaded as a stylesheet or a script (`origin` 1 and 2,
/// `fOrigin` `g` and `t`) are refused whatever their path, and so is an
/// absolute path, which a web player resolves against our own origin. A
/// font's names are plain names: lottie-web writes `fFamily` and `fPath`
/// into a stylesheet (`@font-face {font-family: …; src: url('…')}`), where
/// anything else could add a source of its own.
fn check_fonts(animation: &Value) -> Result<(), Refused> {
    let fonts = match &animation["fonts"]["list"] {
        Value::Null => return Ok(()),
        Value::Array(fonts) => fonts,
        // A list that is not one may be read as one by a lenient player.
        _ => return Err(Refused::NotDotLottie),
    };
    for font in fonts {
        // 0 / `n`: the player's own; 3 / `p`: a font file. Anything else may load code or styles.
        let origin_ok =
            matches!(&font["origin"], Value::Null) || font["origin"].as_i64().is_some_and(|o| o == 0 || o == 3);
        let letter_ok = matches!(&font["fOrigin"], Value::Null) || matches!(font["fOrigin"].as_str(), Some("n" | "p"));
        if !origin_ok || !letter_ok {
            return Err(Refused::NotDotLottie);
        }
        for name in ["fFamily", "fName"] {
            let plain = match &font[name] {
                Value::Null => true,
                Value::String(name) => name.chars().all(|c| c.is_alphanumeric() || " -_.,".contains(c)),
                _ => false,
            };
            if !plain {
                return Err(Refused::NotDotLottie);
            }
        }
        let path = match &font["fPath"] {
            Value::Null => continue,
            Value::String(path) => path.trim(),
            // Present but not text (an object, an array, a number): a player
            // may still turn it into an address.
            _ => return Err(Refused::NotDotLottie),
        };
        let elsewhere = path.starts_with('/') || path.contains([':', '\\', '\'', '"', '(', ')']) || path.contains("..");
        if elsewhere {
            return Err(Refused::NotDotLottie);
        }
    }
    Ok(())
}

/// The pixels of a `data:image/<png|jpeg|webp|gif>;base64,…` URL; any
/// other `data:` URL (SVG, not base64, another type) is refused.
fn data_url_pixels(url: &str) -> Result<u64, Refused> {
    let (header, data) = url[5..].split_once(',').ok_or(Refused::NotDotLottie)?;
    let header = header.to_ascii_lowercase();
    let known = IMAGE_FORMATS.iter().any(|(_, name)| header == format!("image/{name};base64"));
    if !known {
        return Err(Refused::NotDotLottie);
    }
    let bytes = base64::engine::general_purpose::STANDARD.decode(data.trim()).map_err(|_| Refused::NotDotLottie)?;
    image_pixels(&bytes)
}

/// Whether `directory + path` names a file in the archive: `directory` is
/// the root or an image directory and `path` a plain file name (no
/// scheme, no directory of its own, no way up).
fn is_archive_file(directory: &str, path: &str) -> bool {
    let directory = directory.trim_start_matches('/');
    let in_images = directory.is_empty() || IMAGE_DIRECTORIES.contains(&directory);
    let plain = !path.is_empty() && !path.contains([':', '/', '\\']) && path != "..";
    in_images && plain
}

/// The pixels an image declares, read from its header within the image
/// crate's limits. Anything but a readable image of [`IMAGE_FORMATS`] is
/// refused: what cannot be checked does not pass.
fn image_pixels(bytes: &[u8]) -> Result<u64, Refused> {
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format().map_err(|_| Refused::NotDotLottie)?;
    if !reader.format().is_some_and(|format| IMAGE_FORMATS.iter().any(|(known, _)| *known == format)) {
        return Err(Refused::NotDotLottie);
    }
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_IMAGE_EDGE);
    limits.max_image_height = Some(MAX_IMAGE_EDGE);
    reader.limits(limits);
    let decoder = match reader.into_decoder() {
        Ok(decoder) => decoder,
        Err(ImageError::Limits(_)) => return Err(Refused::TooLarge("an image is too large")),
        Err(_) => return Err(Refused::NotDotLottie),
    };
    let (width, height) = image::ImageDecoder::dimensions(&decoder);
    let pixels = u64::from(width) * u64::from(height);
    if pixels > MAX_IMAGE_PIXELS {
        return Err(Refused::TooLarge("an image is too large"));
    }
    Ok(pixels)
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use zip::{ZipWriter, write::SimpleFileOptions};

    use super::*;

    const WAVE: &[u8] = include_bytes!("../tests/fixtures/lottie/wave.lottie");
    /// 200 MiB of one animation, packed into 200 KB.
    const BOMB: &[u8] = include_bytes!("../tests/fixtures/lottie/bomb.lottie");
    /// A 30 MiB entry whose headers say 1 KiB.
    const LYING: &[u8] = include_bytes!("../tests/fixtures/lottie/lying-sizes.lottie");
    /// A 109 KB PNG of 30,000 × 30,000 pixels (900 megapixels), stored as an
    /// image file and as a `data:` URL in the animation's assets.
    const PIXEL_BOMB: &[u8] = include_bytes!("../tests/fixtures/lottie/pixel-bomb.lottie");
    const PIXEL_BOMB_DATA_URL: &[u8] = include_bytes!("../tests/fixtures/lottie/pixel-bomb-data-url.lottie");

    /// A PNG of that size, black.
    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        image::GrayImage::new(width, height).write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    /// A PNG of random pixels: as large packed as unpacked.
    fn noisy_png(width: u32, height: u32) -> Vec<u8> {
        let pixels = image::RgbImage::from_raw(width, height, noise((width * height * 3) as usize)).unwrap();
        let mut out = Cursor::new(Vec::new());
        pixels.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    /// The 30,000 × 30,000 PNG of the pixel-bomb fixture.
    fn bomb_png() -> Vec<u8> {
        let mut archive = ZipArchive::new(Cursor::new(PIXEL_BOMB)).unwrap();
        let mut png = Vec::new();
        archive.by_name("images/bomb.png").unwrap().read_to_end(&mut png).unwrap();
        png
    }

    /// An animation whose one asset is `asset`.
    fn with_asset(asset: serde_json::Value) -> Vec<u8> {
        serde_json::json!({ "v": "5.7.4", "layers": [], "assets": [asset] }).to_string().into_bytes()
    }

    fn with_data_url(png: &[u8]) -> Vec<u8> {
        let url = format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(png));
        serde_json::json!({ "v": "5.7.4", "layers": [], "assets": [{ "id": "image_0", "e": 1, "p": url }] })
            .to_string()
            .into_bytes()
    }

    /// Bytes that do not pack (xorshift).
    fn noise(len: usize) -> Vec<u8> {
        let mut state = 0x2545_f491_4f6c_dd1du64;
        (0..len)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                state as u8
            })
            .collect()
    }

    fn archive(entries: &[(&str, Vec<u8>)]) -> Vec<u8> {
        archive_with(entries, SimpleFileOptions::default())
    }

    /// Entries stored as they are: no packing ratio in the way of other limits.
    fn stored(entries: &[(&str, Vec<u8>)]) -> Vec<u8> {
        archive_with(entries, SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored))
    }

    fn archive_with(entries: &[(&str, Vec<u8>)], options: SimpleFileOptions) -> Vec<u8> {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data) in entries {
            zip.start_file(*name, options).unwrap();
            zip.write_all(data).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    #[test]
    fn a_dot_lottie_animation_passes() {
        assert_eq!(check(WAVE), Ok(()));
        let images = archive(&[
            ("manifest.json", b"{}".to_vec()),
            ("animations/a.json", format!(r#"{{"v":"5.7.4","nm":"{}","layers":[]}}"#, "x".repeat(5000)).into_bytes()),
            // Image data barely packs.
            ("images/a.png", noisy_png(160, 160)),
            // Files outside the image directory are limited by their size only.
            ("fonts/a.ttf", noise(10_000)),
        ]);
        assert_eq!(check(&images), Ok(()));
    }

    #[test]
    fn what_is_not_a_dot_lottie_is_refused() {
        assert_eq!(check(b"PK\x03\x04....manifest.json...."), Err(Refused::NotDotLottie));
        assert_eq!(check(b"manifest.json"), Err(Refused::NotDotLottie));
        assert_eq!(check(&archive(&[("other.json", b"{}".to_vec())])), Err(Refused::NotDotLottie));
        // Names that leave the archive.
        for name in ["../a.json", "/etc/a.json", "images\\..\\..\\a.png"] {
            let outside = archive(&[("manifest.json", b"{}".to_vec()), (name, b"{}".to_vec())]);
            assert_eq!(check(&outside), Err(Refused::NotDotLottie), "{name}");
        }
        // Two entries of one name: unzippers disagree on which one counts.
        let mut twice = archive(&[("manifest.json", b"{}".to_vec()), ("manifesX.json", b"{}".to_vec())]);
        for at in 0..twice.len() - 8 {
            if &twice[at..at + 8] == b"manifesX" {
                twice[at + 7] = b't';
            }
        }
        assert_eq!(check(&twice), Err(Refused::NotDotLottie));
    }

    #[test]
    fn zip_bombs_are_refused() {
        assert_eq!(check(BOMB), Err(Refused::TooLarge("the archive unpacks to too much")));
        // Its headers lie, the data does not: the read finds it.
        assert_ne!(check(LYING), Ok(()));
    }

    #[test]
    fn pixel_bombs_are_refused() {
        assert_eq!(check(PIXEL_BOMB), Err(Refused::TooLarge("an image is too large")));
        assert_eq!(check(PIXEL_BOMB_DATA_URL), Err(Refused::TooLarge("an image is too large")));
        // An image of a stamp's size passes, as a file and as a data: URL.
        let manifest = ("manifest.json", b"{}".to_vec());
        let small = archive(&[manifest.clone(), ("images/a.png", png(256, 256))]);
        assert_eq!(check(&small), Ok(()));
        let inline = archive(&[manifest.clone(), ("animations/a.json", with_data_url(&png(256, 256)))]);
        assert_eq!(check(&inline), Ok(()));
        // Each of these is allowed alone, not three at once.
        let edge = MAX_IMAGE_EDGE;
        let three = stored(&[
            manifest,
            ("images/a.png", png(edge, edge)),
            ("images/b.png", png(edge, edge)),
            ("animations/a.json", with_data_url(&png(edge, edge))),
        ]);
        assert_eq!(check(&three), Err(Refused::TooLarge("the images are too large together")));
        // A broken image or data: URL is not a dotLottie.
        let broken = archive(&[("manifest.json", b"{}".to_vec()), ("images/a.png", png(8, 8)[..40].to_vec())]);
        assert_eq!(check(&broken), Err(Refused::NotDotLottie));
        let not_json = archive(&[("manifest.json", b"{".to_vec())]);
        assert_eq!(check(&not_json), Err(Refused::NotDotLottie));
    }

    #[test]
    fn what_cannot_be_checked_does_not_pass() {
        use base64::engine::general_purpose::STANDARD;
        let bomb = STANDARD.encode(bomb_png());
        let manifest = ("manifest.json", b"{}".to_vec());
        let animation = |asset| stored(&[manifest.clone(), ("animations/a.json", with_asset(asset))]);
        let file = |name, data| stored(&[manifest.clone(), (name, data)]);
        let too_large = Err(Refused::TooLarge("an image is too large"));
        // The scheme of a URL has no case.
        let upper = animation(serde_json::json!({ "e": 1, "p": format!("DATA:image/png;base64,{bomb}") }));
        assert_eq!(check(&upper), too_large);
        // Players load `u + p` when the asset is not embedded.
        let split = animation(serde_json::json!({ "e": 0, "u": format!("data:image/png;base64,{bomb}"), "p": "" }));
        assert_eq!(check(&split), too_large);
        // An address elsewhere: nothing to check, and every viewer would be sent there.
        let elsewhere = animation(serde_json::json!({ "e": 0, "u": "https://elsewhere.example/", "p": "huge.png" }));
        assert_eq!(check(&elsewhere), Err(Refused::NotDotLottie));
        // SVG can hold anything, a data URL of a bomb among it.
        let svg = format!(r#"<svg width="30000" height="30000"><image href="data:image/png;base64,{bomb}"/></svg>"#);
        assert_eq!(check(&file("images/a.svg", svg.into_bytes())), Err(Refused::NotDotLottie));
        let inline_svg = animation(
            serde_json::json!({ "e": 1, "p": format!("data:image/svg+xml;base64,{}", STANDARD.encode("<svg/>")) }),
        );
        assert_eq!(check(&inline_svg), Err(Refused::NotDotLottie));
        // AVIF, which this build does not read.
        let avif = b"\0\0\0\x1cftypavif\0\0\0\0avifmif1miaf".to_vec();
        assert_eq!(check(&file("images/a.avif", avif)), Err(Refused::NotDotLottie));
        // Bytes that are no image, under an image's name.
        assert_eq!(check(&file("images/a.png", noise(1000))), Err(Refused::NotDotLottie));
        // Other ways out of the archive.
        for path in ["../a.png", "/etc/a.png", "C:a.png", "a\\b.png"] {
            let outside = animation(serde_json::json!({ "e": 0, "u": "/images/", "p": path }));
            assert_eq!(check(&outside), Err(Refused::NotDotLottie), "{path}");
        }
        let not_embedded = animation(serde_json::json!({ "e": 1, "p": "a.png" }));
        assert_eq!(check(&not_embedded), Err(Refused::NotDotLottie), "embedded means a data URL");
        // What players load from the archive passes.
        for directory in ["", "images/", "/images/", "/i/"] {
            let named = stored(&[
                manifest.clone(),
                ("animations/a.json", with_asset(serde_json::json!({ "e": 0, "u": directory, "p": "a.png" }))),
                ("images/a.png", png(16, 16)),
            ]);
            assert_eq!(check(&named), Ok(()), "{directory:?}");
        }
    }

    #[test]
    fn every_file_an_asset_names_is_checked_as_an_image() {
        let manifest = ("manifest.json", b"{}".to_vec());
        let asset = |u: &str, p: &str| ("animations/a.json", with_asset(serde_json::json!({ "e": 0, "u": u, "p": p })));
        // A directory in `p` is refused, with or without `u`.
        for (u, p) in [("", "fonts/bomb.png"), ("/images/", "sub/a.png")] {
            assert_eq!(check(&stored(&[manifest.clone(), asset(u, p)])), Err(Refused::NotDotLottie), "{u}{p}");
        }
        // A file at the root that an asset names is an image like those in `images/`.
        let rooted = stored(&[manifest.clone(), asset("", "bomb.png"), ("bomb.png", bomb_png())]);
        assert_eq!(check(&rooted), Err(Refused::TooLarge("an image is too large")));
        let not_an_image = stored(&[manifest.clone(), ("a.png", noise(1000)), asset("", "a.png")]);
        assert_eq!(check(&not_an_image), Err(Refused::NotDotLottie), "named before the animation is read");
        // Files no asset names stay limited by their size.
        let font = stored(&[manifest, asset("", "a.png"), ("a.png", png(16, 16)), ("fonts/a.ttf", noise(1000))]);
        assert_eq!(check(&font), Ok(()));
    }

    #[test]
    fn fonts_from_elsewhere_are_refused() {
        let with_font = |path: &str| {
            let animation = serde_json::json!({
                "v": "5.7.4",
                "layers": [],
                "fonts": { "list": [{ "fName": "Sans", "fFamily": "Sans", "fStyle": "Regular", "origin": 3, "fPath": path }] },
            });
            check(&stored(&[
                ("manifest.json", b"{}".to_vec()),
                ("animations/a.json", animation.to_string().into_bytes()),
            ]))
        };
        for path in [
            "https://fonts.example/a.css",
            "HTTP://fonts.example/a.ttf",
            "//fonts.example/a.ttf",
            "data:font/ttf;base64,AA",
            "../a.ttf",
            // Absolute: our own origin's files.
            "/f/a.ttf",
            "/api/anything",
        ] {
            assert_eq!(with_font(path), Err(Refused::NotDotLottie), "{path}");
        }
        // A path that is not text, or a list that is not one, is refused too.
        let animation_with = |fonts: serde_json::Value| {
            let animation = serde_json::json!({ "v": "5.7.4", "layers": [], "fonts": fonts });
            check(&stored(&[
                ("manifest.json", b"{}".to_vec()),
                ("animations/a.json", animation.to_string().into_bytes()),
            ]))
        };
        for fonts in [
            serde_json::json!({ "list": [{ "fName": "Sans", "fPath": { "href": "https://fonts.example/a.ttf" } }] }),
            serde_json::json!({ "list": [{ "fName": "Sans", "fPath": ["https://fonts.example/a.ttf"] }] }),
            serde_json::json!({ "list": [{ "fName": "Sans", "fPath": 1 }] }),
            serde_json::json!({ "list": { "0": { "fName": "Sans", "fPath": "https://fonts.example/a.ttf" } } }),
        ] {
            assert_eq!(animation_with(fonts.clone()), Err(Refused::NotDotLottie), "{fonts}");
        }
        assert_eq!(animation_with(serde_json::json!({ "list": [{ "fName": "Sans", "fPath": null }] })), Ok(()));
        assert_eq!(animation_with(serde_json::json!({ "list": [{ "fName": "Sans" }] })), Ok(()));
        // A stylesheet or a script is refused whatever it points to.
        for font in [
            serde_json::json!({ "fName": "Sans", "origin": 1, "fPath": "fonts/a.css" }),
            serde_json::json!({ "fName": "Sans", "origin": 2, "fPath": "fonts/a.js" }),
            serde_json::json!({ "fName": "Sans", "fOrigin": "g", "fPath": "" }),
            serde_json::json!({ "fName": "Sans", "fOrigin": "t" }),
            serde_json::json!({ "fName": "Sans", "origin": "1" }),
        ] {
            assert_eq!(
                animation_with(serde_json::json!({ "list": [font.clone()] })),
                Err(Refused::NotDotLottie),
                "{font}"
            );
        }
        // Names and paths go into a stylesheet: nothing there may add a source of its own.
        for font in [
            serde_json::json!({ "fName": "Sans", "fFamily": "X;src:url(https://attacker.example/f.woff)", "origin": 3, "fPath": "f/a.ttf" }),
            serde_json::json!({ "fName": "Sans", "fFamily": "X}@font-face{font-family:Y", "fOrigin": "p", "fPath": "f/a.ttf" }),
            serde_json::json!({ "fName": "a'b", "origin": 0 }),
            serde_json::json!({ "fName": "Sans", "fFamily": ["Sans"], "origin": 0 }),
            serde_json::json!({ "fName": "Sans", "origin": 3, "fPath": "f/a.ttf');}" }),
        ] {
            assert_eq!(
                animation_with(serde_json::json!({ "list": [font.clone()] })),
                Err(Refused::NotDotLottie),
                "{font}"
            );
        }
        for family in ["Noto Sans JP", "M PLUS 1p", "ヒラギノ角ゴ", "Font_Name-2.0", "Arial, Helvetica"] {
            let font = serde_json::json!({ "fName": family, "fFamily": family, "origin": 3, "fPath": "f/a.ttf" });
            assert_eq!(animation_with(serde_json::json!({ "list": [font] })), Ok(()), "{family}");
        }
        // The archive's own fonts, and the player's.
        for path in ["", "f/a.ttf", "fonts/a.ttf"] {
            assert_eq!(with_font(path), Ok(()), "{path:?}");
        }
        for font in [
            serde_json::json!({ "fName": "Sans", "origin": 0 }),
            serde_json::json!({ "fName": "Sans", "fOrigin": "n" }),
            serde_json::json!({ "fName": "Sans", "fOrigin": "p", "fPath": "f/a.ttf" }),
        ] {
            assert_eq!(animation_with(serde_json::json!({ "list": [font.clone()] })), Ok(()), "{font}");
        }
    }

    #[test]
    fn every_limit_is_its_own() {
        let many: Vec<(String, Vec<u8>)> = (0..=MAX_ENTRIES).map(|n| (format!("images/{n}.png"), vec![1])).collect();
        let mut entries: Vec<(&str, Vec<u8>)> = vec![("manifest.json", b"{}".to_vec())];
        entries.extend(many.iter().map(|(name, data)| (name.as_str(), data.clone())));
        assert_eq!(check(&archive(&entries)), Err(Refused::TooLarge("the archive has too many files")));

        // Packs 1000 to 1: under the size limits, over the ratio.
        let packed_well = archive(&[("manifest.json", b"{}".to_vec()), ("images/a.png", vec![0; 4 * 1024 * 1024])]);
        assert!(packed_well.len() < 64 * 1024);
        assert_eq!(check(&packed_well), Err(Refused::TooLarge("the archive unpacks to too much")));

        // Random bytes do not pack: a 10 MiB animation stays as large.
        let big = archive(&[("manifest.json", b"{}".to_vec()), ("animations/a.json", noise(10 * 1024 * 1024))]);
        assert_eq!(check(&big), Err(Refused::TooLarge("an animation is too large")));
    }
}
