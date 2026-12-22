//! Pictures of the pak and where the PS2's 4:3 screen lies in the window.
use anyhow::Context;
use kumite_sdk::ui::{pos2, vec2, Color32, Rect, Texture};
use std::path::Path;

/// A whole texture.
pub const WHOLE: Rect = Rect { min: pos2(0.0, 0.0), max: pos2(1.0, 1.0) };

/// The largest 4:3 area of the window, centred.
pub fn fit(window: Rect) -> Rect {
    let (w, h) = (window.width(), window.height());
    let (fw, fh) = if w / h > 4.0 / 3.0 { (h * 4.0 / 3.0, h) } else { (w, w * 3.0 / 4.0) };
    Rect::from_center_size(window.center(), vec2(fw, fh))
}

/// Light: it adds to what is below.
pub fn additive(c: Color32) -> Color32 {
    Color32::from_rgba_premultiplied(c.r(), c.g(), c.b(), 0)
}

/// A PNG's size and RGBA texels.
pub fn picture(path: &Path) -> anyhow::Result<([u32; 2], Vec<u8>)> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(kumite_fs::read(path)?));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16 | png::Transformations::ALPHA);
    let mut reader = decoder.read_info()?;
    let mut buf = vec![0; reader.output_buffer_size().context("too large")?];
    let info = reader.next_frame(&mut buf)?;
    buf.truncate(info.buffer_size());
    if info.color_type == png::ColorType::GrayscaleAlpha {
        buf = buf.as_chunks::<2>().0.iter().flat_map(|p| [p[0], p[0], p[0], p[1]]).collect();
    }
    Ok(([info.width, info.height], buf))
}

/// A picture as a texture, each texel changed first. None: it does not read, and the log says so.
pub fn texture(path: &Path, change: impl Fn(&mut [u8; 4])) -> Option<Texture> {
    let (size, mut rgba) = picture(path).map_err(|e| crate::note!("{}: {e:#}", path.display())).ok()?;
    rgba.as_chunks_mut::<4>().0.iter_mut().for_each(change);
    Some(Texture::new(size, true, &rgba))
}
