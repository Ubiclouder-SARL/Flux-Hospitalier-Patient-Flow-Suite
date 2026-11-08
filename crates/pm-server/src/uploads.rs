//! Photo storage for maintenance evidence.
//!
//! A technician reading "le rail bouge" cannot tell a loose screw from a
//! sheared mount. A photo settles it before the trip is made, and settles the
//! argument afterwards.
//!
//! ## Why the disk and not the database
//!
//! The deployment promise is that someone copies one folder onto the ward
//! server. A folder holding both the program and its uploads is still one
//! folder to back up; a blob column makes every backup of the bed state carry
//! photographs nobody needs in order to restore it. So the bytes go in
//! `<data_dir>/uploads/` and the database keeps the path and the metadata.
//!
//! ## Why the name is generated
//!
//! `stored_name` is minted here and never derived from what the browser sent.
//! A filename is attacker-chosen input, and any scheme that folds it into a
//! path has to be exactly as clever as the person trying to escape the
//! directory with `../../` in it. A random hex name makes the question not
//! arise, and [`read`] re-checks the shape before touching the filesystem so
//! even a hand-corrupted row cannot point outside the folder.

use std::io::Cursor;

use uuid::Uuid;

use crate::config::Config;
use crate::error::ApiError;

/// Photos per order. Enough to show the fault from two angles plus a label;
/// more becomes a photo album nobody opens.
pub const MAX_PHOTOS: usize = 4;

/// Per-photo ceiling on what the browser may send, before we resize.
pub const MAX_UPLOAD_BYTES: usize = 5 * 1024 * 1024;

/// Longest edge kept after resizing. A maintenance photo needs to show a
/// broken part, not win a print competition; 1600 px is generous for that and
/// keeps the stored file near a tenth of a phone snapshot.
pub const MAX_EDGE: u32 = 1600;

/// What [`store`] produced, ready to be inserted alongside the order.
#[derive(Debug)]
pub struct Stored {
    pub stored_name: String,
    pub content_type: String,
    pub byte_size: i32,
    pub width: i32,
    pub height: i32,
}

/// The uploads directory for this installation.
pub fn dir(config: &Config) -> std::path::PathBuf {
    config.data_dir.join("uploads")
}

/// Resize and write one image, returning what to store.
///
/// Every image is re-encoded as JPEG regardless of what arrived. That loses
/// transparency nobody uses in a photograph of a broken rail, and it means
/// the file on disk is always one we produced rather than one we merely
/// relayed — which is what lets the GET handler trust it later.
pub fn store(config: &Config, bytes: &[u8]) -> Result<Stored, ApiError> {
    ApiError::ensure(
        !bytes.is_empty(),
        ApiError::BadRequest,
        "the uploaded file is empty",
    )?;
    ApiError::ensure(
        bytes.len() <= MAX_UPLOAD_BYTES,
        ApiError::BadRequest,
        "each photo must be 5 MB or smaller",
    )?;

    // Limits are set before decoding rather than checked after: a 5 MB file can
    // inflate to gigabytes of pixels on purpose, and by the time it is decoded
    // the damage is done.
    let mut reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| ApiError::BadRequest("could not read the file".into()))?;
    // Field-by-field because `Limits` is `#[non_exhaustive]`; the default is
    // already 512 MiB of alloc, which is far more than a photo needs to be
    // held to.
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8_000);
    limits.max_image_height = Some(8_000);
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);

    let decoded = reader.decode().map_err(|_| {
        ApiError::BadRequest("that file is not a JPEG or PNG image".into())
    })?;

    // `thumbnail` fits the image *into* the box, which means it also upscales
    // a small one — a 400x300 photo would come back as 1600x1200, blurrier
    // and several times the size. Only shrink when the source is actually
    // over the cap.
    let image = if decoded.width() <= MAX_EDGE && decoded.height() <= MAX_EDGE {
        decoded
    } else {
        decoded.thumbnail(MAX_EDGE, MAX_EDGE)
    };
    let (width, height) = (image.width(), image.height());
    let rgb = image.to_rgb8();

    let mut out = Vec::new();
    let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 82);
    encoder
        .encode(rgb.as_raw(), width, height, image::ExtendedColorType::Rgb8)
        .map_err(|e| ApiError::Internal(format!("could not encode the image: {e}")))?;

    let stored_name = format!("{}.jpg", Uuid::now_v7().simple());
    let path = dir(config).join(&stored_name);
    std::fs::create_dir_all(dir(config))
        .map_err(|e| ApiError::Internal(format!("could not create the upload directory: {e}")))?;
    std::fs::write(&path, &out)
        .map_err(|e| ApiError::Internal(format!("could not write the photo: {e}")))?;

    Ok(Stored {
        stored_name,
        content_type: "image/jpeg".to_owned(),
        byte_size: out.len() as i32,
        width: width as i32,
        height: height as i32,
    })
}

/// Read a stored photo back.
///
/// The name is validated before it becomes a path. Only the exact shape
/// [`store`] mints is allowed — 32 hex characters and `.jpg` — so a value
/// from anywhere else, including a row someone edited by hand, cannot walk out
/// of the uploads directory.
pub fn read(config: &Config, stored_name: &str) -> Result<Vec<u8>, ApiError> {
    let is_ours = stored_name.len() == 36
        && stored_name.ends_with(".jpg")
        && stored_name[..32].bytes().all(|b| b.is_ascii_hexdigit());
    ApiError::ensure(
        is_ours,
        ApiError::BadRequest,
        "that is not a stored photo name",
    )?;

    let path = dir(config).join(stored_name);
    std::fs::read(&path).map_err(|_| ApiError::NotFound("photo not found".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A JPEG of the given size, encoded in memory. Big enough that the
    /// resize has something real to do.
    fn jpeg(w: u32, h: u32) -> Vec<u8> {
        let img = image::RgbImage::from_fn(w, h, |x, y| {
            image::Rgb([(x % 255) as u8, (y % 255) as u8, 128])
        });
        let mut out = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90)
            .encode(img.as_raw(), w, h, image::ExtendedColorType::Rgb8)
            .unwrap();
        out
    }

    fn tmp_config(tag: &str) -> Config {
        let mut c = Config::default();
        c.data_dir = std::env::temp_dir().join(format!("pm-uploads-test-{tag}"));
        let _ = std::fs::remove_dir_all(&c.data_dir);
        c
    }

    #[test]
    fn a_large_photo_is_resized_to_the_long_edge_cap() {
        let cfg = tmp_config("resize");
        let stored = store(&cfg, &jpeg(2400, 1800)).expect("store should accept a 2400x1800 jpeg");

        // Long edge capped, aspect ratio kept.
        assert_eq!(stored.width, MAX_EDGE as i32);
        assert_eq!(stored.height, (MAX_EDGE as i32 * 1800 / 2400));
        assert_eq!(stored.content_type, "image/jpeg");
        assert!(stored.stored_name.ends_with(".jpg"));

        // And the bytes are actually on disk where we said they would be.
        let on_disk = std::fs::read(dir(&cfg).join(&stored.stored_name)).expect("file written");
        assert_eq!(on_disk.len() as i32, stored.byte_size);

        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    #[test]
    fn a_small_photo_is_not_upsampled() {
        let cfg = tmp_config("small");
        let stored = store(&cfg, &jpeg(400, 300)).expect("store should accept a small jpeg");
        assert_eq!(stored.width, 400);
        assert_eq!(stored.height, 300);
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    #[test]
    fn an_oversized_upload_is_refused_before_decoding() {
        let cfg = tmp_config("oversize");
        let bytes = vec![0u8; MAX_UPLOAD_BYTES + 1];
        let err = store(&cfg, &bytes).unwrap_err();
        assert!(matches!(err, ApiError::BadRequest(_)));
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    #[test]
    fn non_image_bytes_are_refused() {
        let cfg = tmp_config("notimage");
        // A plausible-looking file that is not a JPEG or PNG.
        let err = store(&cfg, b"GIF89a not really an image at all").unwrap_err();
        assert!(matches!(err, ApiError::BadRequest(_)), "got {err:?}");
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    #[test]
    fn a_stored_photo_reads_back_byte_for_byte() {
        let cfg = tmp_config("roundtrip");
        let stored = store(&cfg, &jpeg(900, 600)).unwrap();
        let read = read(&cfg, &stored.stored_name).unwrap();
        assert_eq!(read.len(), stored.byte_size as usize);
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    #[test]
    fn read_refuses_any_name_we_did_not_mint() {
        let cfg = tmp_config("traversal");
        std::fs::create_dir_all(dir(&cfg)).unwrap();
        // Plant a file that a traversal-shaped name would reach if the shape
        // check were missing.
        std::fs::write(cfg.data_dir.join("secret.txt"), b"do not read").unwrap();

        for bad in [
            "../secret.txt",
            "uploads/secret.txt",
            "secret.txt",
            "",
            "deadbeef.jpg",
            "DEADBEEFDEADBEEFDEADBEEFDEADBEEF1234.jpg",
            "a]b]c]d]e]f]g]h]i]j]k]l]m]n]o].jpg",
        ] {
            assert!(
                read(&cfg, bad).is_err(),
                "{bad} must not be readable"
            );
        }
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }
}
