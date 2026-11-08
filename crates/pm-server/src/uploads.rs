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

    // `thumbnail` only shrinks and keeps the aspect ratio, so a photo that
    // already fits is re-encoded untouched rather than resampled for nothing.
    let image = decoded.thumbnail(MAX_EDGE, MAX_EDGE);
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

    #[test]
    fn only_generated_names_pass_the_shape_check() {
        let good = format!("{}.jpg", Uuid::now_v7().simple());
        assert_eq!(good.len(), 36);

        for bad in [
            "../server.pem",
            "uploads/secret.jpg",
            "deadbeef.jpg",
            "DEADBEEFDEADBEEFDEADBEEFDEADBEEF1234.jpg",
            "x.jpg",
            "",
            "a]b]c]d.jpg",
        ] {
            let is_ours = bad.len() == 36
                && bad.ends_with(".jpg")
                && bad[..32].bytes().all(|b| b.is_ascii_hexdigit());
            assert!(!is_ours, "{bad} should not pass");
        }
    }

    #[test]
    fn a_generated_name_passes() {
        let n = format!("{}.jpg", Uuid::now_v7().simple());
        assert!(
            n.len() == 36 && n.ends_with(".jpg") && n[..32].bytes().all(|b| b.is_ascii_hexdigit())
        );
    }
}
