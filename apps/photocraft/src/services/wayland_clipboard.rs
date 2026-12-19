//! The focused selection on the window's own connection (#5031). A sandbox can hide
//! data-control without hiding the ordinary `wl_data_device` protocol.

use super::clipboard_reads::{IMAGE_WAIT, ImageResult};
use super::{Answer, MAX_CLIPBOARD_IMAGE_BYTES, MAX_CLIPBOARD_SVG_BYTES, Request, image_from_offers};
use craft_wayland::clipboard::{ReadError, WaylandClipboard};
use std::sync::Arc;
use std::time::Instant;

pub(super) fn attach<D>(window: Option<Arc<D>>) -> Option<Arc<WaylandClipboard>>
where
    D: eframe::wgpu::rwh::HasDisplayHandle + Send + Sync + 'static,
{
    // Attach before the first copy so the helper sees focus and the input serial for that copy.
    match WaylandClipboard::start("photocraft-clipboard", window?) {
        Ok(client) => client.map(Arc::new),
        Err(error) => {
            log::warn!("clipboard: could not attach to the window's Wayland connection: {error}");
            None
        }
    }
}

/// Use the same format order and decoders as the data-control fallback. An absent format or an
/// oversized offer is not a read error; a transport error is not an empty clipboard either.
fn image(offers: &[String], mut read: impl FnMut(&str, u64) -> Result<Option<Vec<u8>>, ReadError>) -> ImageResult {
    let start = Instant::now();
    let mut error = None;
    let pixels = image_from_offers(offers, |mime| {
        // Each transfer has its own deadline; stop starting new ones once the caller's
        // image-read budget runs out, so a long MIME list won't keep its worker busy.
        if start.elapsed() >= IMAGE_WAIT {
            error.get_or_insert_with(|| ReadError::Failed("Wayland clipboard image read timed out".into()));
            return None;
        }
        match read(mime, MAX_CLIPBOARD_IMAGE_BYTES) {
            Ok(bytes) => bytes,
            Err(ReadError::TooLarge) => None,
            Err(why) => {
                error.get_or_insert(why);
                None
            }
        }
    });
    match (pixels, error) {
        (None, Some(why)) => Err(why.to_string()),
        (pixels, _) => Ok(pixels),
    }
}

pub(super) fn answer(clipboard: &WaylandClipboard, request: Request) -> Answer {
    if request == Request::Files {
        // Do not treat sandbox-external paths as files the app can read on this path.
        return Answer::Files(Ok(None));
    }
    let offers = match clipboard.formats() {
        Ok(offers) => offers,
        Err(why) => return Answer::failed(request, why),
    };
    match request {
        Request::Files => Answer::Files(Ok(None)),
        Request::Image => Answer::Image(image(&offers, |mime, limit| clipboard.read(mime, limit))),
        Request::Text => Answer::Text(text(clipboard, &offers)),
        Request::OffersImage => Answer::OffersImage(Ok(offers.iter().any(|mime| mime.starts_with("image/")))),
    }
}

fn text(clipboard: &WaylandClipboard, offers: &[String]) -> Result<Option<String>, String> {
    const TEXT_TYPES: [&str; 4] = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain", "TEXT"];
    let Some(mime) = TEXT_TYPES.into_iter().find(|mime| offers.iter().any(|offer| offer == *mime)) else { return Ok(None) };
    match clipboard.read(mime, MAX_CLIPBOARD_SVG_BYTES) {
        Ok(bytes) => Ok(bytes.and_then(|bytes| String::from_utf8(bytes).ok())),
        Err(ReadError::TooLarge) => Ok(None),
        Err(why) => Err(why.to_string()),
    }
}

pub(super) fn copy_image(clipboard: &WaylandClipboard, w: u32, h: u32, rgba: &[u8]) -> Result<(), String> {
    let mut png = Vec::new();
    craft_png::write_8bit(&mut png, w, h, craft_png::Layout::Rgba, rgba).map_err(|why| why.to_string())?;
    clipboard.write(vec![("image/png".into(), png)]).map_err(|why| why.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_wayland_transfer_is_not_an_empty_clipboard() {
        let mut png = Vec::new();
        let rgba = [21, 61, 141, 82];
        craft_png::write_8bit(&mut png, 1, 1, craft_png::Layout::Rgba, &rgba).unwrap();
        let broken = ["image/webp".to_owned()];
        let failed = || Err(ReadError::Failed("source stopped sending".into()));
        assert!(image(&broken, |_, _| failed()).unwrap_err().contains("source stopped sending"));
        assert!(image(&broken, |_, _| Err(ReadError::TooLarge)).unwrap().is_none());
        let offers = [broken[0].clone(), "image/png".into()];
        let (_, _, pasted) = image(&offers, |mime, _| if mime == "image/png" { Ok(Some(png.clone())) } else { failed() }).unwrap().unwrap();
        assert_eq!(pasted, rgba);
    }
}
