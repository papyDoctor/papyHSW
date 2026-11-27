//! A photograph of the wall, laid under the drawing to trace over.

use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};
use hsw_core::Point;
use hsw_core::polygon::Bounds;
use image::ImageDecoder as _;

/// The longest side kept, in pixels. A phone's photograph is several times
/// this, which is more than tracing needs and more than some graphics cards
/// take in one texture.
const LONGEST_SIDE: u32 = 2048;

pub struct Photo {
    pub texture: TextureHandle,
    /// Height over width.
    pub aspect: f64,
    /// Where on the wall its bottom-left corner is.
    pub corner: Point,
    /// How wide it is on the wall, in millimetres. This is its scale.
    pub width: f64,
    /// From 0, invisible, to 1.
    pub opacity: f32,
}

impl Photo {
    /// Decodes a JPEG or PNG and lays it over `wall`, as wide as the wall.
    pub fn load(ctx: &egui::Context, bytes: &[u8], wall: Bounds) -> Result<Photo, String> {
        let image = decode(bytes)?;
        let aspect = image.size[1] as f64 / image.size[0] as f64;
        Ok(Photo {
            texture: ctx.load_texture("photo", image, TextureOptions::LINEAR),
            aspect,
            corner: wall.min,
            width: wall.width(),
            opacity: 0.6,
        })
    }

    /// The box it covers on the wall.
    pub fn bounds(&self) -> Bounds {
        Bounds {
            min: self.corner,
            max: Point::new(
                self.corner.x + self.width,
                self.corner.y + self.width * self.aspect,
            ),
        }
    }
}

/// The picture the right way up (a phone stores how it was held beside the
/// pixels, not in them) and no larger than [`LONGEST_SIDE`].
fn decode(bytes: &[u8]) -> Result<ColorImage, String> {
    let failed = |e: image::ImageError| e.to_string();
    let reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let mut decoder = reader.into_decoder().map_err(failed)?;
    let orientation = decoder.orientation().map_err(failed)?;
    let mut picture = image::DynamicImage::from_decoder(decoder).map_err(failed)?;
    picture.apply_orientation(orientation);
    if picture.width().max(picture.height()) > LONGEST_SIDE {
        picture = picture.thumbnail(LONGEST_SIDE, LONGEST_SIDE);
    }
    let pixels = picture.to_rgba8();
    let size = [pixels.width() as usize, pixels.height() as usize];
    Ok(ColorImage::from_rgba_unmultiplied(size, pixels.as_raw()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageFormat, Rgb, RgbImage};

    fn encoded(width: u32, height: u32, format: ImageFormat) -> Vec<u8> {
        let mut picture = RgbImage::new(width, height);
        picture.put_pixel(0, 0, Rgb([255, 0, 0]));
        let mut bytes = std::io::Cursor::new(Vec::new());
        picture.write_to(&mut bytes, format).unwrap();
        bytes.into_inner()
    }

    #[test]
    fn png_and_jpeg_are_decoded() {
        for format in [ImageFormat::Png, ImageFormat::Jpeg] {
            let image = decode(&encoded(40, 30, format)).unwrap();
            assert_eq!(image.size, [40, 30], "{format:?}");
        }
        let png = decode(&encoded(40, 30, ImageFormat::Png)).unwrap();
        assert_eq!(png.pixels[0], egui::Color32::from_rgb(255, 0, 0));
    }

    #[test]
    fn a_large_picture_is_shrunk_in_proportion() {
        let image = decode(&encoded(4096, 1024, ImageFormat::Png)).unwrap();
        assert_eq!(image.size, [2048, 512]);
    }

    #[test]
    fn what_is_not_a_picture_is_refused() {
        assert!(decode(b"not a picture").is_err());
        assert!(decode(&[]).is_err());
    }

    #[test]
    fn a_photo_starts_as_wide_as_the_wall() {
        let ctx = egui::Context::default();
        let wall = Bounds {
            min: Point::new(100.0, 50.0),
            max: Point::new(4100.0, 2050.0),
        };
        let photo = Photo::load(&ctx, &encoded(40, 30, ImageFormat::Png), wall).unwrap();
        assert_eq!(photo.bounds().min, wall.min);
        assert_eq!(photo.bounds().max, Point::new(4100.0, 3050.0));
    }
}
