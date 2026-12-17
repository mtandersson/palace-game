//! Board text is specified in design units, not font-atlas pixels.
use macroquad::prelude::*;

pub struct Fonts {
    pub regular: Face,
    pub bold: Face,
}

impl Fonts {
    pub fn load() -> Self {
        Self {
            regular: Face::load(include_bytes!("../assets/fonts/OpenSans-Regular.ttf")),
            bold: Face::load(include_bytes!("../assets/fonts/OpenSans-Bold.ttf")),
        }
    }
}

pub struct Face(Font);

// A few oversampled atlas sizes avoid caching new glyphs for every single
// pixel of a window resize. Macroquad already multiplies font_size by DPI
// and rounds up. Cancel that rounding so layout stays in design units.
fn raster(size: u16, zoom: f32, dpi: f32) -> (u16, f32) {
    let density = (2.0 * zoom * dpi).round().clamp(1.0, 5.0);
    let pixels = (f32::from(size) * density / dpi).round().max(1.0) as u16;
    let scale = f32::from(size) * dpi / (f32::from(pixels) * dpi).ceil();
    (pixels, scale)
}

impl Face {
    fn load(bytes: &[u8]) -> Self {
        let mut font = load_ttf_font_from_bytes(bytes).expect("embedded Open Sans");
        font.set_filter(FilterMode::Linear);
        Self(font)
    }

    pub fn label<'a>(&'a self, s: &'a str, size: u16) -> Label<'a> {
        let zoom = (screen_width() / super::W).min(screen_height() / super::H);
        let (font_size, font_scale) = raster(size, zoom, screen_dpi_scale());
        let width = measure_text(s, Some(&self.0), font_size, font_scale).width;
        Label {
            s,
            width,
            params: TextParams {
                font: Some(&self.0),
                font_size,
                font_scale,
                ..Default::default()
            },
        }
    }
}

pub struct Label<'a> {
    s: &'a str,
    width: f32,
    params: TextParams<'a>,
}

impl Label<'_> {
    pub fn fit(mut self, max_width: f32) -> Self {
        if self.width > max_width && self.width > 0. {
            self.params.font_scale *= max_width / self.width;
            self.width = max_width;
        }
        self
    }

    pub fn center(self, x: f32, y: f32, color: Color) {
        let left = x - self.width / 2.;
        self.draw(left, y, color);
    }

    pub fn right(self, x: f32, y: f32, color: Color) {
        let left = x - self.width;
        self.draw(left, y, color);
    }

    pub fn draw(mut self, x: f32, y: f32, color: Color) {
        self.params.color = color;
        draw_text_ex(self.s, x, y, self.params);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fractional_dpi_and_resizing_keep_design_sizes() {
        for dpi in [1., 1.25, 1.5, 2.] {
            for zoom in [0.25, 0.8, 1.06, 1.7, 3.8] {
                for size in [13, 17, 19, 33] {
                    let (px, scale) = raster(size, zoom, dpi);
                    let em = (f32::from(px) * dpi).ceil() * scale / dpi;
                    assert!((em - f32::from(size)).abs() < 0.001);
                }
            }
        }
    }
}
