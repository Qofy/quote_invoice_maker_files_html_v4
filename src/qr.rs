use ::image::DynamicImage;
use ::image::ImageOutputFormat;
// use qrcode::render::unicode;
// use qrcode::render::unicode::Dense1x2;
use qrcode::render::svg;
// use qrcode::render::image;  // Use qrcode's re-exported image module (v0.23)
use ::image::Luma;
use qrcode::QrCode;
use std::io::Cursor;

/// Generate a PNG-encoded QR code for the provided URL.
pub fn generate_qr_png(url: &str) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let code = QrCode::new(url.as_bytes())?;
    let image_buffer = code.render::<Luma<u8>>().min_dimensions(200, 200).build();

    let dyn_image = DynamicImage::ImageLuma8(image_buffer);
    let mut buf = Vec::new();
    dyn_image.write_to(&mut Cursor::new(&mut buf), ImageOutputFormat::Png)?;
    Ok(buf)
}

/// Render a QR code as a string of Unicode block characters.
// pub fn render_qr_unicode(url: &str) -> Result<String, Box<dyn std::error::Error>> {
//     let code = QrCode::new(url.as_bytes())?;
//     let string = code
//         .render::<Dense1x2>()
//         .light_color(Dense1x2::Light)
//         .dark_color(Dense1x2::Dark)
//         .build();
//     Ok(string)
// }

/// Generate an SVG-encoded QR code for the provided URL.
pub fn generate_qr_svg(url: &str) -> Result<String, Box<dyn std::error::Error>> {
    let code = QrCode::new(url.as_bytes())?;
    let svg = code
        .render()
        .min_dimensions(200, 200)
        .dark_color(svg::Color("#000000"))
        .light_color(svg::Color("#ffffff"))
        .build();
    Ok(svg)
}
