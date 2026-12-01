use super::{html::escape, types::ReportRequest};
use sha2::{Digest, Sha256};
use std::{fs, io::Cursor, path::Path};

pub fn write(
    request: &ReportRequest,
    selection: &str,
    layer: &str,
    snapshot: &str,
    directory: &Path,
    features: &[serde_json::Value],
    prefix: &str,
) -> Result<String, String> {
    let capture = request.satellite_maps.iter().find(|image| image.selection_id == selection && image.layer_id == layer)
        .ok_or("A satellite snapshot is missing. Generate the report again while connected, or choose the coordinate overview.")?;
    let digest = format!("{:x}", Sha256::digest(snapshot.as_bytes()));
    if capture.snapshot_sha256 != digest {
        return Err(
            "The saved points changed during satellite capture. Generate the report again.".into(),
        );
    }
    chrono::DateTime::parse_from_rfc3339(&capture.captured_at)
        .map_err(|_| "Invalid satellite capture time")?;
    if capture.png.len() > 4 * 1024 * 1024 {
        return Err("Satellite snapshot exceeds 4 MiB".into());
    }
    let mut reader =
        image::ImageReader::with_format(Cursor::new(&capture.png), image::ImageFormat::Png);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(2048);
    limits.max_image_height = Some(2048);
    limits.max_alloc = Some(32 * 1024 * 1024);
    reader.limits(limits);
    let decoded = reader
        .decode()
        .map_err(|error| format!("Invalid satellite PNG: {error}"))?;
    let folder = directory.join("maps");
    fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let hash = format!("{:x}", Sha256::digest(&capture.png));
    let filename = format!("{hash}.png");
    fs::write(folder.join(&filename), &capture.png).map_err(|e| e.to_string())?;
    let width = decoded.width();
    let height = decoded.height();
    let mut plot=format!("<figure class=\"report-map\">{}<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {width} {height}\" tabindex=\"0\" role=\"group\" aria-label=\"Interactive saved satellite map\"><image href=\"maps/{filename}\" width=\"{width}\" height=\"{height}\"/>",super::map_viewer::controls());
    if let Some([west, south, east, north]) = capture.bounds {
        if ![west, south, east, north].iter().all(|n| n.is_finite())
            || west >= east
            || east - west > 1440.0
            || south >= north
            || south <= -90.0
            || north >= 90.0
            || width != 1024
            || height != 672
        {
            return Err("Invalid satellite viewport geometry".into());
        }
        let mercator = |lat: f64| {
            (std::f64::consts::FRAC_PI_4 + lat.to_radians() / 2.0)
                .tan()
                .ln()
        };
        let top = mercator(north);
        let bottom = mercator(south);
        for (index, feature) in features.iter().enumerate() {
            let (lon, lat) = super::points::coordinates(feature)?;
            let projected_lon = lon + (((west + east) / 2.0 - lon) / 360.0).round() * 360.0;
            let x = (projected_lon - west) / (east - west) * 1024.0;
            let y = (top - mercator(lat)) / (top - bottom) * 640.0;
            if !x.is_finite() || !y.is_finite() {
                return Err("Invalid satellite point projection".into());
            }
            plot.push_str(&super::map_viewer::point(x, y, index, lon, lat, prefix));
        }
    }
    plot.push_str(&format!("</svg>{}<noscript><img src=\"maps/{filename}\" alt=\"Saved satellite map\"></noscript><figcaption>Imagery © Esri, Maxar, Earthstar Geographics, and the GIS User Community. North up. Captured {}. Offline zoom magnifies the saved imagery; additional detail outside its coverage is unavailable. Imagery is contextual, not evidence of conditions at point timestamps. PNG SHA-256: {hash}</figcaption></figure>",super::map_viewer::details(),escape(&capture.captured_at)));
    Ok(plot)
}
