use super::html::escape;

pub fn controls() -> &'static str {
    "<div class=\"report-map-controls\"><button type=\"button\" data-map-in aria-label=\"Zoom in\">+</button><button type=\"button\" data-map-out aria-label=\"Zoom out\">−</button><button type=\"button\" data-map-reset>Fit saved area</button><span data-map-scale>1.0×</span><span>Drag to pan · Scroll to zoom · Click a point for details</span></div>"
}
pub fn details() -> &'static str {
    "<div class=\"report-map-details\"><span data-map-detail role=\"status\" aria-live=\"polite\">Select a point to inspect it.</span> <a data-map-row hidden>View table row</a></div>"
}
pub fn point(x: f64, y: f64, index: usize, lon: f64, lat: f64, prefix: &str) -> String {
    let label = format!("Point {}: latitude {lat:.7}, longitude {lon:.7}", index + 1);
    format!("<circle class=\"report-map-point\" cx=\"{x:.3}\" cy=\"{y:.3}\" r=\"4\" fill=\"#f97316\" stroke=\"#fff\" stroke-width=\"1.5\" vector-effect=\"non-scaling-stroke\" tabindex=\"0\" role=\"button\" aria-label=\"{}\" data-target=\"{}-point-{}\"><title>{}</title></circle>", escape(&label),escape(prefix),index+1,escape(&label))
}
