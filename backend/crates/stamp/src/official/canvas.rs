//! The official stamp art as vector pictures.
//!
//! A [`Scene`] is a stack of coloured [`Shape`]s on a 100×100 design canvas
//! (x to the right, y down). It is written as SVG ([`Scene::to_svg`], with
//! the `svg` crate: a designer can open and edit it) and drawn by resvg
//! (tiny-skia) at any pixel size: the 512px stamp, the picker thumbnail and
//! the tiny image a thumbhash is computed from.
use resvg::{tiny_skia, usvg};
use svg::node::element::{self as el, path::Data};

/// Side length of the design canvas.
pub const CANVAS: f32 = 100.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

pub const fn pt(x: f32, y: f32) -> Point {
    Point { x, y }
}

/// A colour with straight (not premultiplied) alpha; channels are 0-1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    /// An opaque colour from `0xRRGGBB`.
    pub const fn rgb(hex: u32) -> Self {
        Self {
            r: ((hex >> 16) & 0xff) as f32 / 255.0,
            g: ((hex >> 8) & 0xff) as f32 / 255.0,
            b: (hex & 0xff) as f32 / 255.0,
            a: 1.0,
        }
    }

    pub const fn alpha(self, a: f32) -> Self {
        Self { a, ..self }
    }

    /// `#rrggbb`, as used for `Image.dominant_color` and in the SVG.
    pub fn hex(self) -> String {
        let channel = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        format!("#{:02x}{:02x}{:02x}", channel(self.r), channel(self.g), channel(self.b))
    }
}

#[derive(Debug, Clone)]
pub enum Shape {
    Circle {
        center: Point,
        radius: f32,
    },
    Ellipse {
        center: Point,
        rx: f32,
        ry: f32,
    },
    /// A line with round ends, `radius` thick on each side.
    Capsule {
        from: Point,
        to: Point,
        radius: f32,
    },
    /// A stroke with round ends along part of a circle, from `start` to `end`
    /// degrees. 0° points right and angles grow clockwise on screen (90° is down).
    Arc {
        center: Point,
        radius: f32,
        start: f32,
        end: f32,
        width: f32,
    },
    /// A convex polygon; `rounding` grows it outward with round corners.
    Polygon {
        points: Vec<Point>,
        rounding: f32,
    },
    /// Everything inside any of the shapes.
    Union(Vec<Shape>),
    /// The part of the first shape that lies inside the second.
    Clip(Box<Shape>, Box<Shape>),
    /// The shape grown outward by a margin (used for outlines).
    Grow(Box<Shape>, f32),
}

/// A picture: shapes painted in order, later ones on top.
#[derive(Debug, Clone, Default)]
pub struct Scene {
    layers: Vec<(Shape, Color)>,
}

impl Scene {
    pub fn new() -> Self {
        Self::default()
    }

    /// Paints `shape` on top of what is there.
    pub fn paint(&mut self, shape: Shape, color: Color) -> &mut Self {
        self.layers.push((shape, color));
        self
    }

    /// Paints `shape` with an outline of `ink` around it.
    pub fn paint_outlined(&mut self, shape: Shape, fill: Color, ink: Color, outline: f32) -> &mut Self {
        self.paint(Shape::Grow(Box::new(shape.clone()), outline), ink);
        self.paint(shape, fill)
    }

    /// The scene as an SVG document of the 100×100 canvas.
    pub fn to_svg(&self) -> String {
        let mut writer = Writer::default();
        let layers: Vec<el::Group> = self
            .layers
            .iter()
            .map(|(shape, color)| {
                // The layer's opacity applies once to all of it, as one shape.
                let opaque = Color { a: 1.0, ..*color }.hex();
                let mut group = el::Group::new().set("opacity", color.a);
                for element in writer.shape(shape, 0.0, &opaque) {
                    group = group.add(element);
                }
                group
            })
            .collect();
        let mut document = svg::Document::new()
            .set("viewBox", (0, 0, CANVAS, CANVAS))
            .set("width", CANVAS)
            .set("height", CANVAS)
            .add(writer.definitions);
        for layer in layers {
            document = document.add(layer);
        }
        document.to_string()
    }

    /// Renders the scene to `size`×`size` RGBA pixels (straight alpha,
    /// transparent background).
    pub fn render(&self, size: u32) -> Vec<u8> {
        let tree = usvg::Tree::from_str(&self.to_svg(), &svg_options()).expect("a scene is a valid SVG document");
        let mut pixmap = tiny_skia::Pixmap::new(size, size).expect("a stamp has a size");
        let scale = size as f32 / CANVAS;
        resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
        pixmap
            .pixels()
            .iter()
            .flat_map(|pixel| {
                let color = pixel.demultiply();
                [color.red(), color.green(), color.blue(), color.alpha()]
            })
            .collect()
    }
}

/// `element` grown outward by `margin`: a stroke of twice the margin around
/// its outline, round at the corners.
fn grown<T: svg::Node>(mut element: T, color: &str, margin: f32) -> T {
    if margin > 0.0 {
        element.assign("stroke", color);
        element.assign("stroke-width", 2.0 * margin);
        element.assign("stroke-linejoin", "round");
    }
    element
}

/// Writes shapes as SVG elements, keeping the masks clips need.
#[derive(Default)]
struct Writer {
    definitions: el::Definitions,
    masks: usize,
}

impl Writer {
    /// `shape` grown by `margin`, painted `color` (opaque `#rrggbb`).
    fn shape(&mut self, shape: &Shape, margin: f32, color: &str) -> Vec<Box<dyn svg::Node>> {
        match shape {
            Shape::Circle { center, radius } => vec![Box::new(
                el::Circle::new().set("cx", center.x).set("cy", center.y).set("r", radius + margin).set("fill", color),
            )],
            Shape::Ellipse { center, rx, ry } => {
                let ellipse = el::Ellipse::new()
                    .set("cx", center.x)
                    .set("cy", center.y)
                    .set("rx", *rx)
                    .set("ry", *ry)
                    .set("fill", color);
                vec![Box::new(grown(ellipse, color, margin))]
            }
            Shape::Capsule { from, to, radius } => vec![Box::new(
                el::Line::new()
                    .set("x1", from.x)
                    .set("y1", from.y)
                    .set("x2", to.x)
                    .set("y2", to.y)
                    .set("stroke", color)
                    .set("stroke-width", 2.0 * (radius + margin))
                    .set("stroke-linecap", "round"),
            )],
            Shape::Arc { center, radius, start, end, width } => {
                let at = |degrees: f32| {
                    let radians = degrees.to_radians();
                    (center.x + radius * radians.cos(), center.y + radius * radians.sin())
                };
                let sweep = end - start;
                let data = Data::new().move_to(at(*start)).elliptical_arc_to((
                    *radius,
                    *radius,
                    0,
                    u8::from(sweep > 180.0),
                    1,
                    at(*end).0,
                    at(*end).1,
                ));
                vec![Box::new(
                    el::Path::new()
                        .set("d", data)
                        .set("fill", "none")
                        .set("stroke", color)
                        .set("stroke-width", width + 2.0 * margin)
                        .set("stroke-linecap", "round"),
                )]
            }
            Shape::Polygon { points, rounding } => {
                let points: Vec<String> = points.iter().map(|p| format!("{},{}", p.x, p.y)).collect();
                let polygon = el::Polygon::new().set("points", points.join(" ")).set("fill", color);
                vec![Box::new(grown(polygon, color, rounding + margin))]
            }
            Shape::Union(shapes) => shapes.iter().flat_map(|shape| self.shape(shape, margin, color)).collect(),
            // Growing an intersection grows both sides of it.
            Shape::Clip(shape, mask) => {
                self.masks += 1;
                let id = format!("clip-{}", self.masks);
                let mut region = el::Mask::new()
                    .set("id", id.clone())
                    .set("maskUnits", "userSpaceOnUse")
                    .set("x", -CANVAS)
                    .set("y", -CANVAS)
                    .set("width", 3.0 * CANVAS)
                    .set("height", 3.0 * CANVAS);
                for element in self.shape(mask, margin, "#ffffff") {
                    region = region.add(element);
                }
                self.definitions = std::mem::take(&mut self.definitions).add(region);
                let mut group = el::Group::new().set("mask", format!("url(#{id})"));
                for element in self.shape(shape, margin, color) {
                    group = group.add(element);
                }
                vec![Box::new(group)]
            }
            Shape::Grow(shape, more) => self.shape(shape, margin + more, color),
        }
    }
}

/// How a scene's SVG is read: nothing outside the document is ever loaded. A
/// scene refers to nothing, but usvg's default reads the file an `<image>`
/// names (relative to the working directory); here no `href` resolves.
fn svg_options() -> usvg::Options<'static> {
    usvg::Options {
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, _, _| None),
            resolve_string: Box::new(|_, _| None),
        },
        ..usvg::Options::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_svg_reader_loads_no_file() {
        // A real file next to the document: usvg's default options would load it as an image.
        let dir = std::env::temp_dir().join(format!("tokuly-stamp-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("outside.svg");
        std::fs::write(
            &file,
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><rect width="10" height="10"/></svg>"#,
        )
        .unwrap();
        let document = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100"><image href="{}" width="100" height="100"/><image href="data:image/svg+xml;base64,PHN2Zy8+" width="1" height="1"/></svg>"#,
            file.display()
        );
        fn images(group: &usvg::Group) -> usize {
            group
                .children()
                .iter()
                .map(|node| match node {
                    usvg::Node::Image(_) => 1,
                    usvg::Node::Group(group) => images(group),
                    _ => 0,
                })
                .sum()
        }
        let images = |options: &usvg::Options| images(usvg::Tree::from_str(&document, options).unwrap().root());
        assert!(images(&usvg::Options::default()) > 0, "the default reads it");
        assert_eq!(images(&svg_options()), 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn pixel(pixels: &[u8], size: u32, x: u32, y: u32) -> [u8; 4] {
        let at = ((y * size + x) * 4) as usize;
        [pixels[at], pixels[at + 1], pixels[at + 2], pixels[at + 3]]
    }

    fn alpha_at(scene: &Scene, x: u32, y: u32) -> u8 {
        pixel(&scene.render(100), 100, x, y)[3]
    }

    fn one(shape: Shape) -> Scene {
        let mut scene = Scene::new();
        scene.paint(shape, Color::rgb(0x000000));
        scene
    }

    #[test]
    fn primitives_cover_what_they_say() {
        let capsule = one(Shape::Capsule { from: pt(10.0, 10.0), to: pt(30.0, 10.0), radius: 2.0 });
        assert_eq!((alpha_at(&capsule, 20, 10), alpha_at(&capsule, 34, 10)), (255, 0));
        assert!(alpha_at(&capsule, 31, 10) > 200, "a round end past the line's end");
        let ellipse = one(Shape::Ellipse { center: pt(50.0, 50.0), rx: 20.0, ry: 10.0 });
        assert_eq!((alpha_at(&ellipse, 65, 50), alpha_at(&ellipse, 50, 63)), (255, 0));
    }

    #[test]
    fn polygons_work_in_both_winding_orders() {
        let square = vec![pt(10.0, 10.0), pt(30.0, 10.0), pt(30.0, 30.0), pt(10.0, 30.0)];
        let reversed: Vec<Point> = square.iter().rev().copied().collect();
        for points in [square, reversed] {
            let polygon = one(Shape::Polygon { points: points.clone(), rounding: 0.0 });
            assert_eq!((alpha_at(&polygon, 20, 20), alpha_at(&polygon, 33, 20)), (255, 0));
            // Rounding grows it with round corners: the corner itself stays empty.
            let rounded = one(Shape::Polygon { points, rounding: 3.0 });
            assert_eq!((alpha_at(&rounded, 32, 20), alpha_at(&rounded, 32, 32)), (255, 0));
        }
    }

    #[test]
    fn arcs_cover_only_their_sweep() {
        // The lower half of a circle: a smile.
        let smile = one(Shape::Arc { center: pt(50.0, 50.0), radius: 10.0, start: 0.0, end: 180.0, width: 2.0 });
        assert_eq!(alpha_at(&smile, 50, 59), 255, "bottom of the arc");
        assert_eq!(alpha_at(&smile, 50, 40), 0, "the top is not part of it");
        assert_eq!(alpha_at(&smile, 50, 50), 0, "nor the middle");
    }

    #[test]
    fn clip_and_grow_combine_shapes() {
        let disc = Shape::Circle { center: pt(50.0, 50.0), radius: 10.0 };
        let lower_half = Shape::Polygon {
            points: vec![pt(0.0, 50.0), pt(100.0, 50.0), pt(100.0, 100.0), pt(0.0, 100.0)],
            rounding: 0.0,
        };
        let bowl = Shape::Clip(Box::new(disc.clone()), Box::new(lower_half));
        let scene = one(bowl.clone());
        assert_eq!((alpha_at(&scene, 50, 55), alpha_at(&scene, 50, 45)), (255, 0));
        let grown = one(Shape::Grow(Box::new(disc), 3.0));
        assert_eq!((alpha_at(&grown, 62, 50), alpha_at(&grown, 64, 50)), (255, 0));
        // An outlined bowl: the outline grows both the disc and the half it is cut to.
        let mut outlined = Scene::new();
        outlined.paint_outlined(bowl, Color::rgb(0xffffff), Color::rgb(0x000000), 2.0);
        let pixels = outlined.render(100);
        assert_eq!(pixel(&pixels, 100, 50, 49)[..3], [0, 0, 0], "the ink shows just above the cut");
        assert_eq!(pixel(&pixels, 100, 50, 55)[..3], [255, 255, 255], "the fill inside");
        assert!(outlined.to_svg().contains("<mask"));
    }

    #[test]
    fn rendering_fills_shapes_and_leaves_the_background_transparent() {
        let mut scene = Scene::new();
        scene.paint(Shape::Circle { center: pt(50.0, 50.0), radius: 30.0 }, Color::rgb(0xff0000));
        scene.paint(Shape::Circle { center: pt(50.0, 50.0), radius: 10.0 }, Color::rgb(0x0000ff).alpha(0.5));
        let size = 64;
        let pixels = scene.render(size);
        assert_eq!(pixels.len(), (size * size * 4) as usize);
        assert_eq!(pixel(&pixels, size, 0, 0), [0, 0, 0, 0], "corner is outside the circle");
        assert_eq!(pixel(&pixels, size, 32, 14), [255, 0, 0, 255], "inside the red ring");
        let centre = pixel(&pixels, size, 32, 32);
        assert_eq!(centre[3], 255);
        assert!(centre[0] > 100 && centre[2] > 100 && centre[1] == 0, "half-transparent blue over red: {centre:?}");
    }

    #[test]
    fn edges_are_anti_aliased() {
        let mut scene = Scene::new();
        scene.paint(Shape::Circle { center: pt(50.0, 50.0), radius: 30.0 }, Color::rgb(0x000000));
        let size = 100;
        let pixels = scene.render(size);
        // Along a row just off the centre the edge passes through pixels
        // partly: full inside, empty outside, partial between.
        let alphas: Vec<u8> = (74..86).map(|x| pixel(&pixels, size, x, 60)[3]).collect();
        assert_eq!(alphas[0], 255);
        assert_eq!(*alphas.last().unwrap(), 0);
        assert!(alphas.iter().any(|alpha| (1..255).contains(alpha)), "partly covered pixels at the edge: {alphas:?}");
    }

    #[test]
    fn colours_format_as_hex() {
        assert_eq!(Color::rgb(0xffd23f).hex(), "#ffd23f");
        assert_eq!(Color::rgb(0x000000).alpha(0.3).hex(), "#000000");
    }
}
