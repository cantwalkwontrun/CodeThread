//! Original line icons. Atoms inherit the adjacent text's state and DPI.
use super::*;

#[derive(Clone, Copy)]
pub(crate) enum Icon {
    ShapeLock(bool),
    MotionLock(bool),
    Form,
    Lens,
    Nodes,
    Palette,
    Camera,
    Timing,
    Aperture,
    Shape,
    Motion,
    Light,
    Effects,
    Activity,
    Tag,
    Output,
    Search,
    Keyframe,
    Library,
    Queue,
    Folder,
    Import,
    Save,
    Settings,
    Expand,
    Image,
    Video,
    Undo,
    Redo,
    Reset,
    Shuffle,
    Info,
    Add,
    Check,
    Close,
    Trash,
    Copy,
    Back,
    Next,
    File,
    Code,
    Branch,
    Text,
    Terminal,
    Select,
    Clear,
    Pin,
    Keyboard,
    Refresh,
    Record,
    Play,
}

// Keep the shackle rigid. The fixed leg rises from the left socket and
// the free leg swings through half a turn around it.
fn shackle(body: Rect, closed: bool) -> Vec<Pos2> {
    let radius = body.width() * 0.30;
    let hinge = body.center().x - radius;
    let direction = if closed { 1. } else { -1. };
    let lift = if closed { 0. } else { radius * 0.48 };
    let top = body.top() - radius - lift;
    let mut path = Vec::with_capacity(15);
    path.push(pos2(hinge, body.top()));
    for i in 0..=12 {
        let angle = std::f32::consts::PI * i as f32 / 12.;
        path.push(pos2(
            hinge + direction * radius * (1. - angle.cos()),
            top - radius * angle.sin(),
        ));
    }
    path.push(pos2(hinge + direction * radius * 2., body.top() - lift));
    path
}

pub(crate) fn padlock(p: &Painter, body: Rect, closed: bool, stroke: Stroke) {
    p.add(egui::Shape::line(shackle(body, closed), stroke));
    p.rect_stroke(body, 1.5, stroke, StrokeKind::Middle);
    p.circle_filled(body.center(), body.width() * 0.11, stroke.color);
}

impl Icon {
    pub(super) fn tab(page: Page) -> Self {
        match page {
            Page::Shape => Self::Shape,
            Page::Motion => Self::Motion,
            Page::Light => Self::Light,
            Page::Effects => Self::Effects,
            Page::Activity => Self::Activity,
            Page::Labels => Self::Tag,
            Page::Output => Self::Output,
            Page::Find => Self::Search,
            Page::Animate => Self::Keyframe,
            Page::Library => Self::Library,
            Page::Queue => Self::Queue,
            Page::Shortcuts => Self::Keyboard,
        }
    }
    pub(crate) fn atom(self) -> Atom<'static> {
        let size = match self {
            Self::ShapeLock(_) | Self::MotionLock(_) => vec2(20., 18.),
            _ => Vec2::splat(16.),
        };
        Atom::paint(size, move |ui, args| {
            self.draw(ui.painter(), args.rect, args.fallback_text_color)
        })
    }
    pub(crate) fn action(self, label: &str) -> Button<'_> {
        Button::new((self.atom(), label)).gap(6.)
    }
    // Compact history actions keep an accessible name even without visible text.
    pub(super) fn compact(self, label: &str) -> impl Widget + '_ {
        move |ui: &mut Ui| {
            let r = ui.allocate_response(ui.spacing().interact_size, Sense::click());
            r.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), label));
            let color = if r.hovered() || r.has_focus() {
                MINT
            } else {
                ui.visuals().text_color()
            };
            self.draw(ui.painter(), r.rect, color);
            r.on_hover_cursor(CursorIcon::PointingHand)
        }
    }
    pub(super) fn heading(name: &str) -> Self {
        match name {
            "Geometry" => Self::Shape,
            "Form" => Self::Form,
            "Lens and GPU" => Self::Lens,
            "Control points" => Self::Nodes,
            "Palette" => Self::Palette,
            "Background" => Self::Image,
            "Material" => Self::Light,
            "Playback settings" => Self::Play,
            "4D motion" => Self::Motion,
            "Camera" => Self::Camera,
            "Automation" => Self::Activity,
            "Output size" => Self::Expand,
            "Loop timing" => Self::Timing,
            "Encoding" => Self::Video,
            "Monitor" => Self::Output,
            "Lens and film" => Self::Aperture,
            "Display and tape" => Self::Video,
            "Softness and colour" => Self::Palette,
            _ => Self::Settings,
        }
    }
    pub(super) fn draw(self, p: &Painter, r: Rect, color: Color32) {
        let pos = |x: u8, y: u8| r.center() + vec2(x as f32 - 8., y as f32 - 8.);
        let stroke = Stroke::new(1.35, color);
        let line = |points: &[(u8, u8)]| {
            if let &[(x, y), (u, v)] = points {
                p.line_segment([pos(x, y), pos(u, v)], stroke);
                return;
            }
            p.add(egui::Shape::line(
                points.iter().map(|&(x, y)| pos(x, y)).collect(),
                stroke,
            ));
        };
        let ring = |x, y, radius| {
            p.circle_stroke(pos(x, y), radius, stroke);
        };
        let rect = |x, y, w, h| {
            p.rect_stroke(
                Rect::from_min_max(pos(x, y), pos(w, h)),
                1.5,
                stroke,
                StrokeKind::Middle,
            );
        };
        use self::Icon::*;
        match self {
            ShapeLock(closed) | MotionLock(closed) => {
                // Leave clear space around the foreground lock on every theme.
                let origin = r.center() - vec2(9., 8.);
                let at = |x, y| origin + vec2(x, y);
                if matches!(self, ShapeLock(_)) {
                    let bottom = if closed { 7.5 } else { 4. };
                    p.add(egui::Shape::line(
                        vec![
                            at(bottom, 9.),
                            at(0., 9.),
                            at(0., 0.),
                            at(9., 0.),
                            at(9., if closed { 4. } else { 2. }),
                        ],
                        stroke,
                    ));
                } else {
                    p.line_segment([at(0., 2.5), at(7., 2.5)], stroke);
                    p.add(egui::Shape::line(
                        vec![at(4., -0.5), at(7., 2.5), at(4., 5.5)],
                        stroke,
                    ));
                }
                padlock(
                    p,
                    Rect::from_center_size(at(14., 13.), vec2(8., 6.)),
                    closed,
                    stroke,
                );
            }
            Form => {
                rect(1, 1, 10, 10);
                ring(10, 10, 5.);
            }
            Lens => {
                ring(8, 8, 7.);
                ring(8, 8, 4.);
                line(&[(6, 8), (7, 6), (8, 6)]);
            }
            Nodes => {
                line(&[(2, 12), (6, 4), (13, 9)]);
                for (x, y) in [(2, 12), (6, 4), (13, 9)] {
                    rect(x - 1, y - 1, x + 1, y + 1);
                }
            }
            Palette => {
                ring(6, 6, 4.);
                ring(10, 6, 4.);
                ring(8, 10, 4.);
            }
            Camera => {
                rect(1, 5, 15, 14);
                ring(8, 9, 3.);
                line(&[(4, 5), (5, 2), (11, 2), (12, 5)]);
            }
            Timing => {
                ring(8, 8, 7.);
                line(&[(8, 4), (8, 8), (11, 10)]);
            }
            Aperture => {
                ring(8, 8, 7.);
                for i in 0..6 {
                    let a = i as f32 * std::f32::consts::TAU / 6.;
                    p.line_segment(
                        [
                            r.center() + Vec2::angled(a) * 7.,
                            r.center() + Vec2::angled(a + 1.) * 3.,
                        ],
                        stroke,
                    );
                }
            }
            Shape => {
                line(&[(8, 1), (14, 4), (14, 12), (8, 15), (2, 12), (2, 4), (8, 1)]);
                line(&[(2, 4), (8, 7), (14, 4)]);
                line(&[(8, 7), (8, 15)]);
            }
            Motion => {
                line(&[(1, 5), (6, 5)]);
                line(&[(1, 11), (6, 11)]);
                line(&[(4, 8), (15, 8)]);
                line(&[(10, 3), (15, 8), (10, 13)]);
            }
            Light => {
                ring(8, 8, 3.);
                for i in 0..8 {
                    let d = Vec2::angled(i as f32 * std::f32::consts::FRAC_PI_4);
                    p.line_segment([r.center() + 5. * d, r.center() + 7.5 * d], stroke);
                }
            }
            Effects => {
                line(&[
                    (6, 3),
                    (8, 8),
                    (12, 9),
                    (8, 10),
                    (6, 15),
                    (5, 11),
                    (1, 9),
                    (5, 8),
                    (6, 3),
                ]);
                line(&[(12, 1), (12, 6)]);
                line(&[(9, 3), (15, 3)]);
            }
            Activity => line(&[(1, 8), (4, 8), (6, 2), (9, 14), (11, 8), (15, 8)]),
            Tag => {
                line(&[(2, 2), (8, 2), (15, 9), (9, 15), (2, 8), (2, 2)]);
                ring(5, 5, 0.9);
            }
            Output => {
                rect(1, 2, 15, 12);
                line(&[(5, 15), (11, 15)]);
                line(&[(8, 12), (8, 15)]);
            }
            Search => {
                ring(7, 7, 5.);
                line(&[(11, 11), (15, 15)]);
            }
            Keyframe => line(&[(8, 1), (15, 8), (8, 15), (1, 8), (8, 1)]),
            Library => {
                for x in [2, 5, 9] {
                    line(&[(x, 2), (x, 14)]);
                }
                line(&[(12, 2), (15, 14)]);
            }
            Queue => {
                for y in [3, 8, 13] {
                    line(&[(1, y), (3, y)]);
                    line(&[(5, y), (15, y)]);
                }
            }
            Folder => line(&[(1, 3), (6, 3), (8, 5), (15, 5), (14, 13), (2, 13), (1, 3)]),
            Import => {
                line(&[(8, 1), (8, 10)]);
                line(&[(4, 6), (8, 10), (12, 6)]);
                line(&[(2, 10), (2, 14), (14, 14), (14, 10)]);
            }
            Save => {
                line(&[(2, 2), (11, 2), (14, 5), (14, 14), (2, 14), (2, 2)]);
                line(&[(5, 2), (5, 6), (10, 6), (10, 2)]);
                line(&[(5, 14), (5, 9), (11, 9), (11, 14)]);
            }
            Settings => {
                for (y, x) in [(3, 5), (8, 11), (13, 7)] {
                    line(&[(1, y), (x - 2, y)]);
                    ring(x, y, 1.8);
                    line(&[(x + 2, y), (15, y)]);
                }
            }
            Expand => {
                for (x, y, a, b) in [
                    (2, 2, 6, 6),
                    (14, 2, 10, 6),
                    (2, 14, 6, 10),
                    (14, 14, 10, 10),
                ] {
                    line(&[(a, y), (x, y), (x, b)]);
                }
            }
            Image => {
                rect(1, 2, 15, 14);
                ring(5, 6, 1.2);
                line(&[(2, 13), (6, 9), (8, 11), (12, 7), (15, 10)]);
            }
            Video => {
                rect(1, 3, 11, 13);
                line(&[(11, 7), (15, 4), (15, 12), (11, 9)]);
            }
            Undo | Redo => {
                let x = |v| if matches!(self, Undo) { v } else { 16 - v };
                line(&[(x(6), 2), (x(2), 6), (x(6), 10)]);
                line(&[(x(2), 6), (x(10), 6), (x(13), 8), (x(14), 11), (x(14), 13)]);
            }
            Reset | Refresh => {
                line(&[(2, 2), (2, 6), (6, 6)]);
                line(&[
                    (2, 6),
                    (5, 3),
                    (8, 2),
                    (11, 3),
                    (14, 6),
                    (14, 10),
                    (12, 13),
                    (8, 14),
                    (4, 13),
                    (2, 10),
                ]);
            }
            Shuffle => {
                line(&[(1, 4), (5, 4), (11, 12), (15, 12)]);
                line(&[(1, 12), (5, 12), (7, 10)]);
                line(&[(9, 6), (11, 4), (15, 4)]);
                for y in [4, 12] {
                    line(&[(12, y - 3), (15, y), (12, y + 3)]);
                }
            }
            Info => {
                ring(8, 8, 6.5);
                line(&[(8, 7), (8, 12)]);
                p.circle_filled(pos(8, 5), 0.95, color);
            }
            Add => {
                line(&[(2, 8), (14, 8)]);
                line(&[(8, 2), (8, 14)]);
            }
            Check => line(&[(2, 8), (6, 12), (14, 4)]),
            Close => {
                line(&[(3, 3), (13, 13)]);
                line(&[(3, 13), (13, 3)]);
            }
            Trash => {
                line(&[(1, 4), (15, 4)]);
                line(&[(6, 2), (10, 2)]);
                line(&[(3, 4), (4, 14), (12, 14), (13, 4)]);
                for x in [7, 9] {
                    line(&[(x, 6), (x, 12)]);
                }
            }
            Copy => {
                rect(5, 5, 14, 15);
                line(&[(2, 11), (2, 1), (11, 1), (11, 3)]);
            }
            Back => line(&[(10, 3), (5, 8), (10, 13)]),
            Next => line(&[(6, 3), (11, 8), (6, 13)]),
            File => {
                line(&[(3, 1), (9, 1), (13, 5), (13, 15), (3, 15), (3, 1)]);
                line(&[(9, 1), (9, 5), (13, 5)]);
            }
            Code => {
                line(&[(5, 4), (1, 8), (5, 12)]);
                line(&[(11, 4), (15, 8), (11, 12)]);
                line(&[(9, 2), (7, 14)]);
            }
            Branch => {
                ring(4, 3, 2.);
                ring(12, 4, 2.);
                ring(4, 13, 2.);
                line(&[(4, 5), (4, 11)]);
                line(&[(4, 10), (10, 9), (12, 6)]);
            }
            Text => {
                line(&[(2, 5), (2, 3), (14, 3), (14, 5)]);
                line(&[(8, 3), (8, 14)]);
                line(&[(5, 14), (11, 14)]);
            }
            Terminal => {
                rect(1, 2, 15, 14);
                line(&[(4, 5), (7, 8), (4, 11)]);
                line(&[(8, 11), (12, 11)]);
            }
            Select | Clear => {
                rect(2, 2, 14, 14);
                if matches!(self, Select) {
                    line(&[(4, 8), (7, 11), (12, 5)]);
                } else {
                    line(&[(5, 8), (11, 8)]);
                }
            }
            Pin => {
                ring(8, 6, 4.);
                ring(8, 6, 1.);
                line(&[(8, 10), (8, 15)]);
            }
            Keyboard => {
                rect(1, 3, 15, 13);
                for x in [4, 7, 10, 13] {
                    line(&[(x, 5), (x, 7)]);
                }
                line(&[(5, 10), (11, 10)]);
            }
            Record => {
                ring(8, 8, 6.);
                p.circle_filled(pos(8, 8), 3., color);
            }
            Play => line(&[(4, 2), (14, 8), (4, 14), (4, 2)]),
        }
    }
}

#[test]
fn lock_glyphs() {
    for width in [8., 11.] {
        let body = Rect::from_center_size(pos2(12., 12.), vec2(width, 8.));
        let closed = shackle(body, true);
        let open = shackle(body, false);
        assert_eq!(closed[0], open[0]);
        assert!(open.last().unwrap().x < body.left() && open.last().unwrap().y < body.top());
        for (i, point) in closed.iter().enumerate() {
            let opposite = closed[closed.len() - 1 - i];
            assert!((point.x + opposite.x - 2. * body.center().x).abs() < 0.001);
            assert!((point.y - opposite.y).abs() < 0.001);
            assert!((open[i].x + point.x - 2. * closed[0].x).abs() < 0.001);
        }
    }
    if let Some(dir) = std::env::var_os("CODETHREAD_TEST_IMAGES") {
        let mut h = egui_kittest::Harness::builder()
            .with_size(vec2(224., 48.))
            .with_context_setup(theme)
            .wgpu()
            .build_ui(|ui| {
                for (i, closed) in [true, false].into_iter().enumerate() {
                    let x = 32. + 112. * i as f32;
                    padlock(
                        ui.painter(),
                        Rect::from_center_size(pos2(x, 27.), vec2(11., 8.)),
                        closed,
                        Stroke::new(1.5, Color32::WHITE),
                    );
                    for (dx, icon) in [
                        (32., Icon::ShapeLock(closed)),
                        (64., Icon::MotionLock(closed)),
                    ] {
                        icon.draw(
                            ui.painter(),
                            Rect::from_center_size(pos2(x + dx, 24.), vec2(20., 18.)),
                            Color32::WHITE,
                        );
                    }
                }
            });
        h.run();
        let mut png = png::Encoder::new(
            std::fs::File::create(PathBuf::from(dir).join("locks.png")).unwrap(),
            224,
            48,
        );
        png.set_color(png::ColorType::Rgba);
        png.write_header()
            .unwrap()
            .write_image_data(&h.render().unwrap())
            .unwrap();
    }
}
