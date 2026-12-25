/** Images pasted into a session.
 *
 *  A terminal carries bytes, so an image cannot be pasted into one. Claude
 *  Code reads an image from a path, though, which a terminal carries fine: the
 *  clipboard's image is spooled to a PNG under the temp directory and the
 *  panel pastes its path.
 *
 *  The spool is swept on every paste rather than on exit, so a run that is
 *  killed still leaves nothing behind for long. */
use std::fs;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tauri::AppHandle;
use tauri_plugin_clipboard_manager::ClipboardExt;

/// How long a spooled paste is kept. Long enough that a session still reads
/// one pasted this morning, short enough that the directory does not grow.
const KEEP: Duration = Duration::from_secs(24 * 60 * 60);

/// `None` when the clipboard holds no image, which is the ordinary case for a
/// Ctrl+V of text and not an error.
pub fn clipboard_image(app: &AppHandle) -> Result<Option<String>, String> {
    // The plugin reports "no image" as a failure to read one. There is nothing
    // to tell that apart from a clipboard we genuinely could not read, and the
    // caller's next move — paste the text instead — is right either way.
    let Ok(image) = app.clipboard().read_image() else {
        return Ok(None);
    };
    let dir = spool()?;
    sweep(&dir, SystemTime::now());
    let path = free_path(&dir, SystemTime::now());
    write_png(&path, image.rgba(), image.width(), image.height())?;
    Ok(Some(path.to_string_lossy().into_owned()))
}

/// Whether the clipboard holds an image at all, without spooling one.
///
/// What the attached panel asks before a Ctrl+V: an image there means the key
/// is handed to Claude Code, which reads the clipboard itself, and nothing
/// needs writing to disk.
pub fn clipboard_has_image(app: &AppHandle) -> bool {
    app.clipboard().read_image().is_ok()
}

/// The one directory every paste lands in, created on first use.
fn spool() -> Result<PathBuf, String> {
    let dir = std::env::temp_dir().join("fleetview-paste");
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    Ok(dir)
}

/// Named by the clock, so the newest paste is obvious in a file dialog. Two
/// pastes inside one millisecond get a counter rather than one overwriting the
/// other.
fn free_path(dir: &Path, now: SystemTime) -> PathBuf {
    let stamp = now
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let first = dir.join(format!("paste-{stamp}.png"));
    if !first.exists() {
        return first;
    }
    for n in 2.. {
        let next = dir.join(format!("paste-{stamp}-{n}.png"));
        if !next.exists() {
            return next;
        }
    }
    first
}

/// Drops pastes older than `KEEP`. Every failure here is ignored: a file we
/// cannot delete must not cost the user the paste they just made.
fn sweep(dir: &Path, now: SystemTime) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let keep = entry
            .metadata()
            .and_then(|m| m.modified())
            .map(|m| now.duration_since(m).map(|age| age < KEEP).unwrap_or(true))
            .unwrap_or(true);
        if !keep {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// Clipboard images arrive as raw RGBA; a file has to be a real format for
/// anything downstream to read it.
fn write_png(path: &Path, rgba: &[u8], width: u32, height: u32) -> Result<(), String> {
    let want = (width as usize)
        .checked_mul(height as usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| "the clipboard image is too large".to_string())?;
    if width == 0 || height == 0 || rgba.len() < want {
        return Err("the clipboard image is malformed".into());
    }
    let file = fs::File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut encoder = png::Encoder::new(BufWriter::new(file), width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
    writer
        .write_image_data(&rgba[..want])
        .map_err(|e| e.to_string())?;
    writer.finish().map_err(|e| e.to_string())?;
    Ok(())
}

/// The largest image the composer will carry as a thumbnail. A preview is a
/// courtesy, not a viewer: past this the chip shows a name and the session
/// still gets the path.
const PREVIEW_MAX: u64 = 12 * 1024 * 1024;

/// An attached image as something the webview can draw.
///
/// The panel cannot point an `<img>` at a path — the window loads its own
/// origin and nothing else — so the bytes come back inline, as the data URL
/// the tag takes. `None` is the ordinary answer for anything that is not a
/// picture or is too big to be one: the attachment is still attached, it just
/// shows as a name.
pub fn preview(path: &str) -> Result<Option<String>, String> {
    let file = Path::new(path);
    let Some(mime) = mime_of(file) else {
        return Ok(None);
    };
    match fs::metadata(file) {
        Ok(meta) if meta.is_file() && meta.len() <= PREVIEW_MAX => {}
        Ok(_) => return Ok(None),
        Err(e) => return Err(format!("{path}: {e}")),
    }
    let bytes = fs::read(file).map_err(|e| format!("{path}: {e}"))?;
    Ok(Some(format!("data:{mime};base64,{}", base64(&bytes))))
}

/// By extension, which is all a thumbnail needs to be right about: a file
/// that lies about its name draws as a broken image and nothing worse.
fn mime_of(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?.to_string_lossy().to_lowercase();
    Some(match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "svg" => "image/svg+xml",
        _ => return None,
    })
}

/// Standard base64, padded. Small enough to keep than to depend on.
fn base64(bytes: &[u8]) -> String {
    const SET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        out.push(SET[(n >> 18) as usize & 63] as char);
        out.push(SET[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            SET[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            SET[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("fleetview-paste-test-{name}"));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_pasted_image_is_written_as_a_png() {
        let dir = scratch("png");
        let path = dir.join("one.png");
        write_png(&path, &[1, 2, 3, 4, 5, 6, 7, 8], 2, 1).unwrap();
        let bytes = fs::read(&path).unwrap();
        assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
    }

    #[test]
    fn a_short_buffer_is_not_written_at_all() {
        let dir = scratch("short");
        let path = dir.join("two.png");
        assert!(write_png(&path, &[1, 2, 3], 4, 4).is_err());
    }

    #[test]
    fn two_pastes_in_one_millisecond_get_two_files() {
        let dir = scratch("names");
        let now = UNIX_EPOCH + Duration::from_millis(7);
        let first = free_path(&dir, now);
        fs::write(&first, b"").unwrap();
        let second = free_path(&dir, now);
        assert_ne!(first, second);
        assert!(second.file_name().unwrap().to_string_lossy().contains("-2"));
    }

    #[test]
    fn a_paste_from_yesterday_is_swept_and_a_fresh_one_is_kept() {
        let dir = scratch("sweep");
        let old = dir.join("paste-1.png");
        let new = dir.join("paste-2.png");
        fs::write(&old, b"").unwrap();
        fs::write(&new, b"").unwrap();
        // The files were written now, so the sweep is aimed from the future
        // instead of backdating them.
        sweep(&dir, SystemTime::now() + KEEP + Duration::from_secs(60));
        assert!(!old.exists() && !new.exists());
        fs::write(&old, b"").unwrap();
        sweep(&dir, SystemTime::now());
        assert!(old.exists());
    }

    #[test]
    fn base64_matches_the_standard_vectors() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn a_png_previews_and_a_text_file_does_not() {
        let dir = scratch("preview");
        let png = dir.join("shot.png");
        write_png(&png, &[1, 2, 3, 4], 1, 1).unwrap();
        let url = preview(&png.to_string_lossy()).unwrap().unwrap();
        assert!(url.starts_with("data:image/png;base64,"));

        let text = dir.join("notes.txt");
        fs::write(&text, b"not a picture").unwrap();
        assert_eq!(preview(&text.to_string_lossy()).unwrap(), None);
    }

    #[test]
    fn a_missing_image_is_an_error_and_not_a_blank_chip() {
        let dir = scratch("missing");
        assert!(preview(&dir.join("gone.png").to_string_lossy()).is_err());
    }
}
