use crate::{
    activity::{self, Workflow},
    export,
    gpu::Renderer,
    scene::Scene,
};
use crate::{
    locks::{Field, Locks},
    mapping::Mode,
    project,
};
use eframe::egui::{self, *};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

#[path = "icons.rs"]
pub(crate) mod icons;
use icons::Icon;
#[path = "desk.rs"]
mod desk;
#[path = "finish_ui.rs"]
mod finish_ui;
#[path = "github.rs"]
mod github;
#[path = "help.rs"]
pub(crate) mod help;
#[path = "keys.rs"]
mod keys;
#[path = "motion.rs"]
mod motion;
#[path = "proof.rs"]
mod proof;
#[path = "session.rs"]
mod session;
#[path = "transport.rs"]
mod transport;
#[path = "update_session.rs"]
mod update_session;
#[path = "workspace.rs"]
mod workspace;
use session::{Action, Preferences, Stamp};
const INK: Color32 = Color32::from_gray(12);
const PANEL: Color32 = Color32::from_gray(32);
const CHROME: Color32 = Color32::from_gray(24);
const FLYOUT: Color32 = Color32::from_gray(39);
const MINT: Color32 = Color32::from_rgb(86, 228, 193);
const MUTED: Color32 = Color32::from_gray(177);
const AMBER: Color32 = Color32::from_rgb(250, 203, 137);
fn control_contrast(s: &mut Style, strong: bool) {
    // Quiet resting surfaces, with a clear focus ring and an outlined contrast mode.
    let widgets = &mut s.visuals.widgets;
    for state in [
        &mut widgets.inactive,
        &mut widgets.hovered,
        &mut widgets.active,
        &mut widgets.open,
    ] {
        state.corner_radius = CornerRadius::same(14);
        state.expansion = 0.;
    }
    widgets.inactive.bg_stroke = if strong {
        Stroke::new(1.5, Color32::WHITE)
    } else {
        Stroke::NONE
    };
    let outline = if strong {
        Stroke::new(2., Color32::WHITE)
    } else {
        Stroke::NONE
    };
    widgets.hovered.bg_stroke = outline;
    widgets.active.bg_stroke = outline;
    widgets.open.bg_stroke = outline;
    widgets.active.weak_bg_fill = Color32::from_gray(65);
    widgets.active.bg_fill = Color32::from_gray(110);
    s.visuals.selection.stroke = if strong {
        outline
    } else {
        Stroke::new(1., Color32::from_gray(220))
    };
    s.visuals.selection.bg_fill = if strong {
        Color32::from_rgb(18, 99, 90)
    } else {
        Color32::from_rgb(26, 77, 72)
    };
}
// Sliders combine a rail, a DragValue and sometimes a caption. Only the
// editable number requests egui's horizontal resize cursor. Use an I-beam
// there until the user drags, leaving rail, caption and disabled states alone.
#[path = "wheel.rs"]
mod wheel;
pub(crate) trait NumericUi {
    fn dial<T: emath::Numeric>(
        &mut self,
        v: &mut T,
        range: std::ops::RangeInclusive<T>,
        step: f64,
    ) -> Response;
    fn slide<T: emath::Numeric>(
        &mut self,
        v: &mut T,
        range: std::ops::RangeInclusive<T>,
        configure: impl for<'a> FnOnce(Slider<'a>) -> Slider<'a>,
    ) -> Response;
    fn number(&mut self, widget: impl Widget) -> Response;
}
impl NumericUi for Ui {
    fn dial<T: emath::Numeric>(
        &mut self,
        v: &mut T,
        range: std::ops::RangeInclusive<T>,
        step: f64,
    ) -> Response {
        let r = self.number(DragValue::new(v).range(range.clone()).speed(step));
        wheel::adjust(self, r, v, range, step)
    }
    fn slide<T: emath::Numeric>(
        &mut self,
        v: &mut T,
        range: std::ops::RangeInclusive<T>,
        configure: impl for<'a> FnOnce(Slider<'a>) -> Slider<'a>,
    ) -> Response {
        let step = wheel::step(&range);
        let r = self.number(configure(Slider::new(v, range.clone())));
        wheel::adjust(self, r, v, range, step)
    }
    fn number(&mut self, widget: impl Widget) -> Response {
        let response = self.add(widget);
        if response.enabled() && response.hovered() && !response.dragged() {
            self.ctx().output_mut(|out| {
                if matches!(
                    out.cursor_icon,
                    CursorIcon::ResizeHorizontal | CursorIcon::ResizeEast | CursorIcon::ResizeWest
                ) {
                    out.cursor_icon = CursorIcon::Text;
                }
            });
        }
        response
    }
}

#[test]
fn number_cursor_only_on_editable_values() {
    use egui_kittest::Harness;
    let mut h = Harness::builder().with_context_setup(theme).build_ui_state(
        |ui, state: &mut [Pos2; 4]| {
            let mut value = 5;
            let slider = ui.number(Slider::new(&mut value, 0..=10).text("Amount"));
            state[0] = slider.rect.left_center()
                + vec2(
                    ui.spacing().slider_width + ui.spacing().item_spacing.x + 18.,
                    0.,
                );
            state[1] = slider.rect.left_center() + vec2(25., 0.);
            let label = ui.label("Count");
            state[2] = ui
                .number(DragValue::new(&mut value))
                .labelled_by(label.id)
                .rect
                .center();
            let disabled = ui.label("Unavailable");
            state[3] = ui
                .add_enabled_ui(false, |ui| {
                    ui.number(DragValue::new(&mut value))
                        .labelled_by(disabled.id)
                })
                .inner
                .rect
                .center();
        },
        [Pos2::ZERO; 4],
    );
    h.run();
    for i in 0..4 {
        h.hover_at(h.state()[i]);
        h.run();
        assert_eq!(
            h.output().platform_output.cursor_icon == CursorIcon::Text,
            matches!(i, 0 | 2),
            "target {i}"
        );
    }
}

fn dialogue_spacing(ui: &mut Ui) {
    let spacing = ui.spacing_mut();
    spacing.item_spacing = vec2(10., 9.);
    spacing.button_padding = vec2(13., 8.);
    spacing.interact_size.y = 34.;
}

fn dialog_frame(ctx: &Context) -> Frame {
    Frame::window(&ctx.global_style()).inner_margin(22)
}

fn dialog_primary(label: &str) -> Button<'_> {
    Button::new(RichText::new(label).strong().color(Color32::from_gray(24)))
        .fill(Color32::from_gray(232))
        .corner_radius(6)
        .min_size(vec2(94., 34.))
}

fn dialog_secondary(label: &str) -> Button<'_> {
    Button::new(label)
        .fill(Color32::from_gray(66))
        .corner_radius(6)
        .min_size(vec2(80., 34.))
}

fn dialog_footer(ui: &mut Ui, actions: impl FnOnce(&mut Ui)) {
    ui.add_space(6.);
    ui.separator();
    ui.add_space(2.);
    dialog_actions(ui, actions);
}

fn dialog_actions(ui: &mut Ui, actions: impl FnOnce(&mut Ui)) {
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), 34.),
        Layout::right_to_left(Align::Center).with_main_wrap(true),
        actions,
    );
}

// Paint the caption in the frame's top margin so long save warnings scroll
// independently. The accessible name comes from the decision in the body.
fn save_title_bar(ui: &mut Ui) {
    let bar = Rect::from_min_size(
        ui.max_rect().min - vec2(22., 52.),
        vec2(ui.max_rect().width() + 44., 34.),
    );
    let radius = CornerRadius {
        nw: 8,
        ne: 8,
        ..CornerRadius::ZERO
    };
    let p = ui.painter();
    p.rect_filled(bar, radius, Color32::from_gray(26));
    let key = Id::unique("window icon");
    let mark = ui
        .ctx()
        .data(|d| d.get_temp::<TextureHandle>(key))
        .unwrap_or_else(|| {
            let image = ::image::load_from_memory(include_bytes!("../assets/CodeThread.png"))
                .expect("Bundled CodeThread icon")
                .thumbnail(36, 36)
                .into_rgba8();
            let texture = ui.ctx().load_texture(
                "Window icon",
                ColorImage::from_rgba_unmultiplied(
                    [image.width() as usize, image.height() as usize],
                    image.as_raw(),
                ),
                TextureOptions::LINEAR,
            );
            ui.ctx().data_mut(|d| d.insert_temp(key, texture.clone()));
            texture
        });
    p.image(
        mark.id(),
        Rect::from_center_size(bar.left_center() + vec2(20., 0.), Vec2::splat(18.)),
        Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
        Color32::WHITE,
    );
    p.text(
        bar.left_center() + vec2(37., 0.),
        Align2::LEFT_CENTER,
        "CodeThread",
        TextStyle::Body.resolve(ui.style()),
        ui.visuals().text_color(),
    );
    let close = Rect::from_center_size(bar.right_center() - vec2(22., 0.), vec2(44., bar.height()));
    let r = ui.interact(
        close,
        ui.scope_id().with("close save prompt"),
        Sense::click(),
    );
    r.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Close dialog"));
    if r.hovered() {
        p.rect_filled(
            close,
            CornerRadius {
                ne: 8,
                ..CornerRadius::ZERO
            },
            Color32::from_gray(60),
        );
    }
    Icon::Close.draw(p, close, ui.visuals().text_color());
    if r.on_hover_text("Return to editing (Esc)").clicked() {
        ui.close();
    }
}

fn dialogue(
    ctx: &Context,
    id: Id,
    width: f32,
    content: impl FnOnce(&mut Ui),
) -> egui::containers::ModalResponse<()> {
    let viewport = ctx.content_rect().size();
    let save = id == Id::unique("unsaved");
    let mut frame = dialog_frame(ctx);
    if save {
        frame = frame.corner_radius(8).inner_margin(Margin {
            top: 52,
            ..Margin::same(22)
        });
    }
    Modal::new(id).frame(frame).show(ctx, |ui| {
        ui.set_width(width.min((viewport.x - 72.).max(160.)));
        let height = (viewport.y - 76. - if save { 30. } else { 0. }).max(66.);
        ui.set_max_height(height);
        dialogue_spacing(ui);
        if save {
            save_title_bar(ui);
        }
        ScrollArea::vertical()
            .auto_shrink([false, true])
            .max_height(height)
            .show(ui, content);
    })
}

// Change only the painted surface. Keep the full hit area, accessible role,
// selected state and keyboard operation of the native egui controls.
struct TextActions;
impl egui::theme::StyleProvider<egui::widget_style::ButtonStyle> for TextActions {
    fn style(
        &mut self,
        args: &egui::widget_style::StyleArgs<'_>,
    ) -> egui::widget_style::ButtonStyle {
        use egui::widget_style::{ButtonStyle, WidgetState};
        let mut style: ButtonStyle = egui::theme::DefaultStyle.style(args);
        let layout = &mut style.atom_layout;
        if args.style.visuals.widgets.inactive.bg_stroke.width == 0. {
            layout.frame.fill = match args.state {
                WidgetState::Active => Color32::from_white_alpha(23),
                WidgetState::Hovered => Color32::from_white_alpha(12),
                _ => Color32::TRANSPARENT,
            };
            layout.frame.stroke = Stroke::NONE;
            layout.frame.corner_radius = CornerRadius::same(3);
            if matches!(args.state, WidgetState::Active | WidgetState::Hovered) {
                layout.text_style.color = if args.has_class(&Button::CLASS_SELECTED) {
                    MINT
                } else {
                    Color32::from_gray(248)
                };
            }
        }
        style
    }
}

// Keep keyboard location visible without leaving a click outline on pointer-driven controls.
fn keyboard_focus(ctx: &Context) {
    let id = Id::unique("keyboard-focus-visible");
    let mode = ctx.input(|i| {
        i.events.iter().rev().find_map(|e| match e {
            Event::PointerButton { pressed: true, .. } => Some(false),
            Event::Key {
                pressed: true,
                key: Key::Tab | Key::ArrowDown | Key::ArrowUp | Key::ArrowLeft | Key::ArrowRight,
                ..
            } => Some(true),
            _ => None,
        })
    });
    if let Some(show) = mode {
        ctx.data_mut(|d| d.insert_temp(id, show));
    }
    if ctx.data(|d| d.get_temp::<bool>(id)).unwrap_or(false)
        && let Some(focus) = ctx.memory(|m| m.focused())
        && let Some(r) = ctx.read_response(focus)
        && r.interact_rect.is_positive()
    {
        ctx.layer_painter(r.layer_id).rect_stroke(
            r.interact_rect,
            3.,
            Stroke::new(1.5, Color32::from_gray(225)),
            StrokeKind::Inside,
        );
    }
}
// Only shade the editor surfaces. The preview and output share untouched colours.
fn shade(ui: &Ui, margin: Margin) {
    let rect = ui.max_rect() + margin;
    if !rect.is_finite() {
        return;
    }
    let mut mesh = Mesh::default();
    let light = Color32::from_white_alpha(6);
    let dark = Color32::from_black_alpha(27);
    mesh.colored_vertex(rect.left_top(), light);
    mesh.colored_vertex(rect.right_top(), light);
    mesh.colored_vertex(rect.left_bottom(), dark);
    mesh.colored_vertex(rect.right_bottom(), dark);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(2, 1, 3);
    ui.painter().add(mesh);
    ui.painter().hline(
        rect.x_range(),
        rect.top() + 0.5,
        Stroke::new(1., Color32::from_white_alpha(13)),
    );
}
pub(crate) fn mark_selected(ui: &Ui, response: Response, active: bool) -> Response {
    if active {
        let r = response.rect.shrink2(vec2(7., 1.));
        ui.painter().hline(
            r.x_range(),
            r.bottom(),
            Stroke::new(2., ui.visuals().strong_text_color()),
        );
    }
    response
}
pub(crate) trait Choice {
    fn choice<'a, T: PartialEq>(
        &mut self,
        current: &mut T,
        value: T,
        label: impl IntoAtoms<'a>,
    ) -> Response;
}
impl Choice for Ui {
    fn choice<'a, T: PartialEq>(
        &mut self,
        current: &mut T,
        value: T,
        label: impl IntoAtoms<'a>,
    ) -> Response {
        let active = *current == value;
        let response = self.selectable_value(current, value, label);
        mark_selected(self, response, active)
    }
}

// The native egui bar is always on the right. Keep its scroll mechanics
// but put the inspector handle in the existing left padding, away from dice.
fn inspector_scroll(ui: &mut Ui, page: Page, content: impl FnOnce(&mut Ui)) {
    let id = ui.make_persistent_id(("inspector-scroll", page));
    let mut area = ScrollArea::vertical()
        .id_salt(page)
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .auto_shrink([false, false]);
    if let Some(offset) = ui.data_mut(|d| d.remove_temp::<f32>(id)) {
        area = area.vertical_scroll_offset(offset);
    }
    // Include the gutter in the wheel hit area without moving the controls.
    let mut bounds = ui.available_rect_before_wrap();
    bounds.min.x -= 10.;
    let mut body = ui.new_child(UiBuilder::new().max_rect(bounds));
    let out = area.show(&mut body, |ui| {
        Frame::new()
            .inner_margin(Margin {
                left: 10,
                ..Default::default()
            })
            .show(ui, content);
    });
    ui.advance_cursor_after_rect(out.inner_rect);
    let view = out.inner_rect;
    let range = out.content_size.y - view.height();
    let anchor = id.with("grab");
    if range <= 0.5 || view.height() <= 8. {
        ui.data_mut(|d| d.remove::<f32>(anchor));
        return;
    }
    let height = (view.height().powi(2) / out.content_size.y)
        .clamp(24_f32.min(view.height() / 2.), view.height() - 1.);
    let travel = view.height() - height;
    let top = view.top() + travel * out.state.clamped_offset().y / range;
    let x = view.left() + 5.;
    let track = Rect::from_center_size(pos2(x, view.center().y), vec2(10., view.height()));
    let handle = Rect::from_min_size(pos2(x - 2., top), vec2(4., height));
    let response = ui.interact(track, id, Sense::click_and_drag());
    let held = response.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_down());
    // A fast drag can end before egui promotes the press to a drag.
    let released = ui.input(|i| i.pointer.primary_released())
        && ui.data(|d| d.get_temp::<f32>(anchor).is_some());
    if (held || response.clicked() || released)
        && let Some(pos) = ui.input(|i| i.pointer.interact_pos())
    {
        let origin = ui.input(|i| i.pointer.press_origin()).unwrap_or(pos);
        let grab = ui.data_mut(|d| {
            if let Some(offset) = d.get_temp::<f32>(anchor) {
                return offset;
            }
            let offset = if handle.y_range().contains(origin.y) {
                origin.y - top
            } else {
                height / 2.
            };
            d.insert_temp(anchor, offset);
            offset
        });
        let target = ((pos.y - view.top() - grab) / travel).clamp(0., 1.) * range;
        if (target - out.state.clamped_offset().y).abs() > 0.1 {
            ui.data_mut(|d| d.insert_temp(id, target));
            ui.ctx().request_repaint();
        }
    }
    if !held {
        ui.data_mut(|d| d.remove::<f32>(anchor));
    }
    let gray = if response.is_pointer_button_down_on() {
        145
    } else if response.hovered() {
        119
    } else {
        86
    };
    ui.painter()
        .rect_filled(handle, 2., Color32::from_gray(gray));
}

// egui shares popup rounding between tooltips and menus. Restrict the
// override to the tooltip layer, including its shadow.
fn square_tooltip(shape: &mut Shape) {
    match shape {
        Shape::Rect(rect) => rect.corner_radius = CornerRadius::ZERO,
        Shape::Vec(parts) => parts.iter_mut().for_each(square_tooltip),
        _ => {}
    }
}
fn theme(ctx: &Context) {
    ctx.on_end_pass(
        "tooltip corners",
        std::sync::Arc::new(|ui| {
            let layers = ui.memory(|m| {
                m.layer_ids()
                    .filter(|l| l.order == Order::Tooltip)
                    .collect::<Vec<_>>()
            });
            for layer in layers {
                ui.ctx().graphics_mut(|g| {
                    if let Some(list) = g.get_mut(layer) {
                        for i in 0..list.next_idx().0 {
                            list.mutate_shape(egui::layers::ShapeIdx(i), |s| {
                                square_tooltip(&mut s.shape)
                            });
                        }
                    }
                });
            }
        }),
    );
    ctx.add_widget_theme::<egui::widget_style::ButtonStyle>(TextActions);
    ctx.set_visuals(Visuals::dark());
    ctx.global_style_mut(|s| {
        s.text_styles
            .insert(TextStyle::Small, FontId::proportional(12.));
        s.spacing.item_spacing = vec2(9., 7.);
        s.spacing.button_padding = vec2(11., 7.);
        s.spacing.interact_size = vec2(42., 25.);
        s.spacing.slider_width = 145.;
        let scroll = &mut s.spacing.scroll;
        scroll.foreground_color = false;
        scroll.bar_width = 4.;
        scroll.floating_width = 4.;
        scroll.dormant_handle_opacity = 1.;
        scroll.active_handle_opacity = 1.;
        s.visuals.interact_cursor = Some(CursorIcon::PointingHand);
        s.visuals.handle_shape = egui::style::HandleShape::Circle;
        s.visuals.slider_trailing_fill = true;
        s.visuals.window_corner_radius = CornerRadius::same(18);
        s.visuals.window_shadow = epaint::Shadow {
            offset: [0, 6],
            blur: 20,
            spread: 0,
            color: Color32::from_black_alpha(134),
        };
        s.visuals.menu_corner_radius = CornerRadius::same(14);
        s.visuals.widgets.noninteractive.corner_radius = CornerRadius::same(12);
        s.visuals.panel_fill = PANEL;
        s.visuals.window_fill = FLYOUT;
        s.visuals.extreme_bg_color = INK;

        s.visuals.window_stroke = Stroke::new(1., Color32::from_gray(69));
        s.visuals.widgets.inactive.fg_stroke.color = Color32::from_gray(224);
        s.visuals.widgets.inactive.weak_bg_fill = Color32::from_gray(46);
        s.visuals.widgets.inactive.bg_fill = Color32::from_gray(72);
        s.visuals.widgets.hovered.weak_bg_fill = Color32::from_gray(66);
        s.visuals.widgets.hovered.bg_fill = Color32::from_gray(100);
        s.visuals.widgets.noninteractive.fg_stroke.color = Color32::from_gray(222);
        s.visuals.widgets.noninteractive.bg_stroke.color = Color32::from_gray(64);
        s.visuals.hyperlink_color = MINT;
        control_contrast(s, false);
    });
}
pub fn run(
    input: Option<(Result<PathBuf, String>, bool)>,
    resume: Option<String>,
) -> Result<(), String> {
    let opts = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_inner_size([1580., 900.])
            .with_min_inner_size([920., 595.])
            .with_icon(crate::brand::window_icon()?),
        ..Default::default()
    };
    eframe::run_native(
        "CodeThread",
        opts,
        Box::new(move |cc| {
            theme(&cc.egui_ctx);
            let mut studio = Studio::new()?;
            #[cfg(windows)]
            match crate::brand::tray::Tray::new(&cc.egui_ctx) {
                Ok(tray) => studio.tray = Some(tray),
                Err(e) => studio.note(Err(format!("Tray icon unavailable. {e}"))),
            }
            let (preferences, warning) = Preferences::read();
            studio.prefs = preferences;
            if let Some(message) = warning {
                studio.note(Err(message));
            }
            studio.prefs.apply(&cc.egui_ctx);
            studio.playing = studio.prefs.autoplay();
            if let Some(token) = resume {
                if let Err(e) = studio.resume_update(&token) {
                    studio.note(Err(format!("Update session restore failed. {e}")));
                    studio.details_open = true;
                }
                return Ok(Box::new(studio));
            }
            // A restored scene replaces this clean fallback only on successful load.
            if studio.prefs.random_start {
                match desk::fresh_seed(studio.scene.seed) {
                    Ok(seed) => studio.start_shape(seed),
                    Err(e) => studio.note(Err(e)),
                }
            }
            if input.is_none()
                && studio.prefs.restore
                && let Some(path) = studio.prefs.last.clone()
            {
                studio.open(&cc.egui_ctx, path);
            }
            if let Some((path, buffer)) = input {
                studio.navigate(Page::Activity);
                let path = match path {
                    Ok(path) => path,
                    Err(e) => {
                        studio.note(Err(e));
                        return Ok(Box::new(studio));
                    }
                };
                if buffer {
                    studio.source_tab = 4;
                    studio.import(&cc.egui_ctx, move |_, stop| {
                        let data =
                            crate::bridge::read(std::io::stdin(), stop, Duration::from_secs(15))?;
                        activity::from_buffer(
                            &data,
                            &path.file_name().unwrap_or_default().to_string_lossy(),
                        )
                        .map(|mut w| {
                            Arc::make_mut(&mut w.profile).local.source_title = format!(
                                "Editor · {}",
                                path.file_name().unwrap_or_default().to_string_lossy()
                            );
                            ResultKind::Preview(w)
                        })
                    });
                } else {
                    studio.scan_local(&cc.egui_ctx, path);
                }
            }
            Ok(Box::new(studio))
        }),
    )
    .map_err(|e| e.to_string())
}
enum ResultKind {
    Thumb(PathBuf, ColorImage),
    Loaded(Box<Scene>, PathBuf, Option<std::fs::File>),
    SceneSaved(PathBuf, Box<Scene>, bool),
    Preview(Workflow),
    Discovery(github::Discovery),
    Ends([ColorImage; 2], Box<Scene>),
    Proof(ColorImage, Box<Scene>, u32),
    Check(usize, Result<String, String>, Box<Scene>),
    Picture(crate::Picture),
    Saved(PathBuf),
}
struct Job {
    cancellable: bool,
    rx: mpsc::Receiver<Result<ResultKind, String>>,
    progress: Arc<AtomicU32>,
    cancel: Arc<AtomicBool>,
    total: u32,
    label: &'static str,
}
type FrameResult = Result<ColorImage, String>;
type ThumbnailRequest = (mpsc::Sender<FrameResult>, Arc<AtomicBool>);
type FrameRequest = (Scene, u32, Context, Option<ThumbnailRequest>);
struct PreviewWorker {
    tx: mpsc::Sender<FrameRequest>,
    rx: mpsc::Receiver<(FrameResult, Duration)>,
    busy: bool,
    #[cfg(test)]
    synchronous: bool,
    #[cfg(test)]
    worker: Option<std::thread::JoinHandle<()>>,
}
#[cfg(test)]
impl Drop for PreviewWorker {
    fn drop(&mut self) {
        // Finish renderer teardown before the test releases its adapter guard.
        let (closed, _) = mpsc::channel();
        self.tx = closed;
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
impl PreviewWorker {
    fn new() -> Self {
        let (tx, req) = mpsc::channel::<FrameRequest>();
        let (reply, rx) = mpsc::channel();
        let _worker = std::thread::spawn(move || {
            let mut renderer = None;
            let mut adapter = String::new();
            while let Ok((scene, frame, ctx, thumbnail)) = req.recv() {
                let normal = AtomicBool::new(false);
                let cancel = thumbnail
                    .as_ref()
                    .map_or(&normal, |(_, flag)| flag.as_ref());
                if cancel.load(Ordering::Relaxed) {
                    continue;
                }
                let start = Instant::now();
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    if adapter != scene.visual.gpu {
                        adapter.clone_from(&scene.visual.gpu);
                        renderer = None;
                    }
                    match renderer.get_or_insert_with(|| Renderer::for_adapter(&adapter)) {
                        Ok(r) => r
                            .draw_cancellable_preview(&scene, frame, cancel)
                            .map(|data| {
                                ColorImage::from_rgba_unmultiplied(
                                    [scene.width as usize, scene.height as usize],
                                    &data,
                                )
                            }),
                        Err(e) => Err(e.clone()),
                    }
                }))
                .unwrap_or_else(|_| {
                    renderer = None;
                    Err("Preview renderer stopped unexpectedly. Retry preview.".into())
                });
                if let Some((out, _)) = thumbnail {
                    let _ = out.send(result);
                } else if reply.send((result, start.elapsed())).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        });
        Self {
            tx,
            rx,
            busy: false,
            #[cfg(test)]
            synchronous: true,
            #[cfg(test)]
            worker: Some(_worker),
        }
    }
    fn poll(&mut self) -> Option<(FrameResult, Duration)> {
        if !self.busy {
            return None;
        }
        #[cfg(test)]
        if self.synchronous {
            self.busy = false;
            return Some(
                self.rx
                    .recv_timeout(Duration::from_secs(20))
                    .unwrap_or_else(|_| (Err("Preview timeout".into()), Duration::ZERO)),
            );
        }
        let response = match self.rx.try_recv() {
            Ok(r) => r,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(_) => (Err("Preview worker stopped".into()), Duration::ZERO),
        };
        self.busy = false;
        Some(response)
    }
}
struct Studio {
    desk: desk::Desk,
    capture: Option<usize>,
    batch: crate::batch::Batch,
    live_ui: crate::live::Monitor,
    #[cfg(windows)]
    tray: Option<crate::brand::tray::Tray>,
    window_title: String,
    design: Page,
    movement: Page,
    scene: Scene,
    preview_worker: PreviewWorker,
    texture: Option<TextureHandle>,
    presented: Option<Scene>,
    displayed: Option<(u32, [u32; 2])>,
    issued_size: [u32; 2],
    inactive: bool,
    cache: Option<(Scene, u32)>,
    page: Page,
    knot: usize,
    time: f64,
    last: Option<Instant>,
    hidden: bool,
    take: Option<motion::Take>,
    camera_undo: Option<crate::camera::Camera>,
    countdown: bool,
    pin_browser: finish_ui::Browser,
    motion_tab: usize,
    key_index: usize,
    preview_error: Option<String>,
    confirm: Option<Action>,
    resume: Option<Action>,
    recovered: bool,
    baseline: Scene,
    current_path: Option<PathBuf>,
    prefs: Preferences,
    committed_exit: bool,
    stamp: Option<Stamp>,
    loading_stamp: Option<Stamp>,
    loading_refresh: bool,
    text_stamp: std::cell::OnceCell<u64>,
    resolved: std::cell::RefCell<Option<(Scene, Scene)>>,
    drops: Vec<PathBuf>,
    local_path: Option<PathBuf>,
    refresh: bool,
    checks: [Option<(Scene, String)>; 2],
    proof: proof::Proof,
    ends: Option<(Scene, [TextureHandle; 2])>,
    rate_error: Option<String>,
    saved: Option<PathBuf>,
    details_open: bool,
    reveal: bool,
    trace_offer: Option<PathBuf>,
    loading: Option<PathBuf>,
    preview_size: Vec2,
    preview_pixels: Vec2,
    drag_preview: bool,
    playing: bool,
    preview_rate: f64,
    cinema: bool,
    job: Option<Job>,
    closing: bool,
    text: String,
    text_language: usize,
    picker: github::Picker,
    updates: github::Updates,
    url: String,
    auth: bool,
    source_tab: usize,
    palettes: crate::palettes::PalettePanel,
    editors: crate::ides::Editors,
    note: String,
    opt: project::Options,
    receiver: Option<crate::bridge::Receiver>,
    pending: Option<Workflow>,
    looping: bool,
    rate: String,

    inspect: bool,
    selected_event: usize,
    filter: String,
    error: bool,
}
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum Page {
    Shape,
    Light,
    Activity,
    Output,
    Motion,
    Animate,
    Library,
    Queue,
    Find,
    Shortcuts,
    Effects,
    Labels,
}
#[derive(Clone, Copy)]
struct InspectorGrid {
    col: f32,
}
impl InspectorGrid {
    const GUTTER: f32 = 4.;
    const HEIGHT: f32 = 31.;
    fn new(width: f32) -> Self {
        Self {
            col: (width - 3. * Self::GUTTER) * 0.25,
        }
    }
    fn spacing(self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.x = Self::GUTTER;
        ui.spacing_mut().button_padding = vec2(1., 4.);
    }
    fn tab(self, ui: &mut Ui, id: Page, selected: Page) -> bool {
        let name = id.title();
        let tab = Button::selectable(selected == id, (Icon::tab(id).atom(), name))
            .gap(5.)
            .frame_when_inactive(false);
        let response = ui
            .add_sized([self.col, Self::HEIGHT], tab)
            .on_hover_text(help::page(name))
            .on_disabled_hover_text("Available when the current operation finishes");
        response.clicked()
    }
    fn rule(self, ui: &mut Ui) {
        ui.painter().hline(
            ui.available_rect_before_wrap().x_range(),
            ui.cursor().top() - ui.spacing().item_spacing.y * 0.5,
            ui.visuals().widgets.noninteractive.bg_stroke,
        );
    }
}
impl Page {
    fn title(self) -> &'static str {
        match self {
            Self::Shape => "Shape",
            Self::Light => "Light",
            Self::Activity => "Activity",
            Self::Output => "Output",
            Self::Motion => "Motion",
            Self::Animate => "Animate",
            Self::Library => "Library",
            Self::Queue => "Queue",
            Self::Find => "Find",
            Self::Shortcuts => "Shortcuts",
            Self::Effects => "Effects",
            Self::Labels => "Labels",
        }
    }
    const DESIGN: [Self; 4] = [Self::Shape, Self::Light, Self::Effects, Self::Labels];
    const MOVEMENT: [Self; 4] = [Self::Motion, Self::Animate, Self::Activity, Self::Output];
    fn left(self) -> bool {
        Self::DESIGN.contains(&self) || matches!(self, Self::Library | Self::Find | Self::Shortcuts)
    }
    fn edits(self) -> bool {
        Self::DESIGN.contains(&self) || matches!(self, Self::Motion | Self::Animate)
    }
}
// Control labels are shared with the settings index to keep Find in sync.
pub(crate) mod controls_index {
    use super::Page;
    macro_rules! controls {
        ($($id:ident : $name:literal, $page:ident, $group:literal;)+) => {
            $(pub const $id:&str=$name;)+
            pub const ALL:&[(&str,Page,&str)]=&[$(($id,Page::$page,$group)),+];
        }
    }
    controls! {
        SEED:"Seed",Shape,"Shape"; FILAMENTS:"Filaments",Shape,"Shape"; SECTIONS:"Sections",Shape,"Shape";
        SAMPLES:"Samples",Shape,"Shape"; STRAIGHT:"Straightness",Shape,"Shape"; SQUARE:"Squareness",Shape,"Shape";
        BUNDLE:"Square bundle",Shape,"Shape"; SCALE:"Scale",Shape,"Shape"; VOLUME:"Volume",Shape,"Shape";
        FACETS:"Faceting",Shape,"Shape"; TWIST:"Twist",Shape,"Shape"; SPLIT:"Stream split",Shape,"Shape";
        POINT:"Point",Shape,"Control points"; FAMILY:"Geometry family",Shape,"Lens";
        TAPER:"Taper",Light,"Light"; CONTRAST:"Contrast",Light,"Light"; APERTURE:"Aperture",Shape,"Lens";
        FOCUS:"Focus depth",Shape,"Lens"; SHUTTER:"Shutter °",Shape,"Lens"; AA:"Supersampling",Shape,"Lens";
        BUDGET:"MiB per renderer",Shape,"GPU"; FIT:"Fit projected strands inside frame",Shape,"Lens";
        THREAD:"Thread width",Light,"Light"; LIGHT:"Exposure",Light,"Light"; BLOOM:"Bloom",Light,"Light"; ENERGY:"Pulse energy",Light,"Light";
        CAMERA:"Camera view",Motion,"Motion"; CAMERA_AUTO:"Automate camera",Motion,"Motion";
        DRIFT:"Drift",Motion,"Motion"; SPIN:"Bundle spin",Motion,"Motion"; SPEED:"Export speed",Motion,"Motion"; REVERSE:"Reverse",Motion,"Motion";
        FPS:"FPS",Output,"Output"; QUALITY:"Quality (CRF)",Output,"Output"; SECONDS:"Seconds",Output,"Output"; LOOPS:"Export loops",Output,"Output";
        WIDTH:"Width",Output,"Output"; HEIGHT:"Height",Output,"Output";
    }
    pub const SOURCES: [&str; 5] = ["Local", "Git", "Text", "Trace", "IDEs"];
}
pub(crate) fn target(ui: &Ui) -> Option<&'static str> {
    ui.data(|d| d.get_temp(Id::unique("settings-target")))
}
pub(crate) fn reveal(r: &Response, name: &str) {
    if r.ctx
        .data(|d| d.get_temp::<&'static str>(Id::unique("settings-target")))
        == Some(name)
    {
        r.request_focus();
        r.scroll_to_me(Some(Align::Center));
        r.clone().highlight();
        r.ctx
            .data_mut(|d| d.remove::<&'static str>(Id::unique("settings-target")));
    }
}
pub(crate) fn find_group(ui: &Ui, group: &str) -> Option<bool> {
    let name = target(ui)?;
    controls_index::ALL
        .iter()
        .any(|&(n, _, g)| n == name && (g == group || group == "Lens" && g == "GPU"))
        .then_some(true)
}
// A section is a disclosure row, independent of the scene and undo history.
fn section(ui: &mut Ui, label: &str, initial: bool, reveal: bool) -> bool {
    let id = ui.make_persistent_id(("section", label));
    let mut open = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(initial);
    if ui.cursor().top() > ui.max_rect().top() + 1. {
        ui.add_space(8.);
    }
    let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), 34.), Sense::click());
    if response.clicked() {
        open = !open;
    }
    if reveal
        || ui
            .data(|d| d.get_temp::<usize>(Id::unique("return-slider")))
            .is_some()
    {
        open = true;
    }
    ui.data_mut(|d| d.insert_temp(id, open));
    response.widget_info(|| WidgetInfo::selected(Role::Button, ui.is_enabled(), open, label));
    let p = ui.painter();
    let active = response.has_focus() || response.hovered();
    let strip = r.expand2(vec2(10., 0.));
    p.rect_filled(strip, 0., Color32::from_gray(if active { 59 } else { 45 }));
    p.hline(
        strip.x_range(),
        r.top(),
        Stroke::new(1., Color32::from_gray(61)),
    );
    p.hline(
        strip.x_range(),
        r.bottom(),
        Stroke::new(1., Color32::from_gray(19)),
    );
    let c = r.left_center() + vec2(10., 0.);
    let points = if open {
        [vec2(-4., -2.), vec2(0., 2.), vec2(4., -2.)]
    } else {
        [vec2(-2., -4.), vec2(2., 0.), vec2(-2., 4.)]
    };
    let color = if response.has_focus() {
        MINT
    } else {
        ui.visuals().strong_text_color()
    };
    p.add(Shape::line(
        points.into_iter().map(|v| c + v).collect(),
        Stroke::new(1.4, color),
    ));
    Icon::heading(label).draw(
        p,
        Rect::from_center_size(c + vec2(23., 0.), Vec2::splat(16.)),
        color,
    );
    p.text(
        c + vec2(39., 0.),
        Align2::LEFT_CENTER,
        label,
        TextStyle::Button.resolve(ui.style()),
        color,
    );
    response.on_hover_text(format!(
        "{} {label}",
        if open { "Collapse" } else { "Expand" }
    ));
    open
}
const SECTION_GAP: f32 = 18.;

fn title(ui: &mut Ui, t: &str) {
    // Only separate successive groups. Keep first headings aligned with the panel inset.
    if ui.layout().main_dir().is_vertical() && ui.cursor().top() > ui.max_rect().top() + 1. {
        ui.add_space(SECTION_GAP);
    }
    ui.label(
        RichText::new(t)
            .color(Color32::from_gray(195))
            .small()
            .strong(),
    );
}
static ORIGINAL: std::sync::LazyLock<Scene> = std::sync::LazyLock::new(Scene::default);
impl Locks {
    // Reserve the action column before laying out any variable-width content.
    // A child Ui must not propagate its intrinsic width into the following row.
    pub(crate) fn property(
        &mut self,
        ui: &mut Ui,
        field: Field,
        name: &str,
        body: impl FnOnce(&mut Ui),
    ) {
        let mut actions = Self::property_cells(ui, body);
        self.icon(&mut actions, field, name);
    }
    fn property_cells(ui: &mut Ui, body: impl FnOnce(&mut Ui)) -> Ui {
        let mut area = ui.available_rect_before_wrap();
        let gap = 5.;
        area.max.x -= Self::ACTION_WIDTH + gap;
        area.max.y = area.top() + ui.spacing().interact_size.y;
        let mut content = ui.new_child(
            UiBuilder::new()
                .max_rect(area)
                .layout(Layout::left_to_right(Align::Center)),
        );
        content.shrink_clip_rect(Rect::from_x_y_ranges(
            area.x_range(),
            ui.clip_rect().y_range(),
        ));
        content.spacing_mut().item_spacing.x = gap;
        body(&mut content);
        let height = content
            .min_rect()
            .height()
            .max(ui.spacing().interact_size.y);
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
        let action_rect = Rect::from_min_size(
            pos2(area.right() + gap, row.top()),
            vec2(Self::ACTION_WIDTH, height),
        );
        ui.new_child(
            UiBuilder::new()
                .max_rect(action_rect)
                .layout(Layout::left_to_right(Align::Center)),
        )
    }
    pub(crate) fn slider<T: egui::emath::Numeric>(
        &mut self,
        ui: &mut Ui,
        field: Field,
        name: &str,
        v: &mut T,
        range: std::ops::RangeInclusive<T>,
        default: T,
    ) {
        self.property(ui, field, name, |ui| {
            let channel = match field {
                Field::Scale => Some(0),
                Field::Volume => Some(1),
                Field::Facets => Some(2),
                Field::Split => Some(3),
                Field::Twist => Some(4),
                Field::Straight => Some(5),
                Field::Square => Some(6),
                Field::Profile => Some(7),
                Field::Thread => Some(8),
                Field::Exposure => Some(9),
                Field::Bloom => Some(10),
                Field::Energy => Some(11),
                Field::Drift => Some(13),
                Field::Strength => Some(14),
                Field::Taper => Some(15),
                Field::Contrast => Some(18),
                Field::Rotation(i) => Some(26 + i),
                Field::Point(i, axis) => Some(56 + i * 4 + axis),
                Field::Radius(i) => Some(104 + i),
                Field::FxMix => Some(144),
                Field::FxLevel(i) => Some(145 + i),
                _ => None,
            };
            slider_value(ui, name, v, range, default, channel);
        });
    }
}
pub(crate) fn value_reset<T: egui::emath::Numeric>(
    ui: &mut Ui,
    name: &str,
    v: &mut T,
    range: std::ops::RangeInclusive<T>,
    default: T,
) -> bool {
    let channel = match name {
        "Opacity" => Some(12),
        controls_index::APERTURE => Some(16),
        controls_index::FOCUS => Some(17),
        controls_index::SHUTTER => Some(19),
        "Sweep °" => Some(23),
        "Tilt range °" => Some(24),
        "Zoom travel" => Some(25),
        _ => None,
    };
    slider_value(ui, name, v, range, default, channel)
}

fn property_label_width(width: f32) -> f32 {
    (width * 0.39).clamp(95., 140.)
}
pub(crate) fn property_label(ui: &mut Ui, name: &str) -> Response {
    let w = property_label_width(ui.available_width());
    ui.allocate_ui_with_layout(vec2(w, 22.), Layout::left_to_right(Align::Center), |ui| {
        ui.set_width(w);
        ui.add(Label::new(name).truncate()).on_hover_text(name)
    })
    .inner
}
fn slider_columns(ui: &mut Ui) {
    let number_width = if ui.text_style_height(&TextStyle::Body) > 16. {
        88.
    } else {
        76.
    };
    let gap = ui.spacing().item_spacing.x;
    ui.spacing_mut().slider_width = (ui.available_width() - number_width - gap - 2.).max(40.);
    ui.spacing_mut().interact_size.x = number_width;
    ui.spacing_mut().button_padding.x = 3.;
}
fn slider_value<T: egui::emath::Numeric>(
    ui: &mut Ui,
    name: &str,
    v: &mut T,
    range: std::ops::RangeInclusive<T>,
    default: T,
    channel: Option<usize>,
) -> bool {
    let old = *v;
    let compact = ui.available_width() < 230.
        || (ui.text_style_height(&TextStyle::Body) > 16. && ui.available_width() < 380.);
    let row = |ui: &mut Ui| {
        let label_width = if compact {
            ui.available_width()
        } else {
            property_label_width(ui.available_width())
        };
        let caption = ui
            .allocate_ui_with_layout(
                vec2(label_width, 22.),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.set_width(label_width);
                    ui.add(Label::new(name).truncate()).on_hover_ui(|ui| {
                        ui.strong(name);
                        ui.label(help::setting(name));
                    })
                },
            )
            .inner;
        slider_columns(ui);
        let idle = &mut ui.visuals_mut().widgets.inactive;
        idle.weak_bg_fill = Color32::from_gray(24);
        idle.corner_radius = CornerRadius::same(3);
        let r = ui
            .slide(v, range, |slider| slider.clamping(SliderClamping::Edits))
            .labelled_by(caption.id)
            .on_hover_ui(|ui| {
                ui.strong(name);
                ui.label(help::setting(name));
                ui.small("Wheel to adjust · Shift for fine decimal steps");
                ui.small(if channel.is_some() {
                    "Right-click to set a keyframe or reset. Alt+Backspace resets."
                } else {
                    "Alt+Backspace or right-click to reset."
                });
            });
        reveal(&r, name);
        if let Some(ch) = channel
            && ui.data(|d| d.get_temp::<usize>(Id::unique("return-slider"))) == Some(ch)
        {
            r.request_focus();
            r.scroll_to_me(Some(Align::Center));
            r.clone().highlight();
            ui.data_mut(|d| d.remove::<usize>(Id::unique("return-slider")));
        }
        if r.has_focus() && ui.input_mut(|i| i.consume_key(Modifiers::ALT, Key::Backspace)) {
            *v = default;
        }
        r.context_menu(|ui| {
            if let Some((undo, redo)) =
                ui.data(|d| d.get_temp::<(bool, bool)>(Id::unique("slider-history")))
            {
                for (forward, available, icon, label) in [
                    (false, undo, Icon::Undo, "Undo"),
                    (true, redo, Icon::Redo, "Redo"),
                ] {
                    if ui
                        .add_enabled(available, Button::new((icon.atom(), label, Atom::grow())))
                        .clicked()
                    {
                        ui.data_mut(|d| d.insert_temp(Id::unique("slider-travel"), forward));
                        ui.close();
                    }
                }
                ui.separator();
            }
            if let Some(ch) = channel
                && ui
                    .add(Button::new((
                        Icon::Keyframe.atom(),
                        "Set keyframe at playhead",
                        Atom::grow(),
                    )))
                    .on_hover_text("Store this slider value and open its track in Animate.")
                    .clicked()
            {
                ui.data_mut(|d| d.insert_temp(Id::unique("slider-key"), ch));
                ui.close();
            }
            if ui
                .add(Button::new((
                    Icon::Reset.atom(),
                    format!("Reset {name}"),
                    Atom::grow(),
                )))
                .on_hover_text("Restore the default value of this setting.")
                .clicked()
            {
                *v = default;
                ui.close();
            }
        });
    };
    if compact {
        ui.vertical(row);
    } else {
        ui.horizontal(row);
    }
    *v != old
}
fn save_dialog(suffix: &str, filename: &str) -> Option<PathBuf> {
    save_named(suffix, filename, "Save as")
}
fn save_named(suffix: &str, filename: &str, title: &str) -> Option<PathBuf> {
    let mut out = rfd::FileDialog::new()
        .set_title(title)
        .add_filter(suffix, &[suffix])
        .set_file_name(filename)
        .save_file()?;
    if out.extension().is_none() {
        out.set_extension(suffix);
    }
    Some(out)
}
impl Studio {
    fn new() -> Result<Self, String> {
        Ok(Self {
            #[cfg(windows)]
            tray: None,
            desk: desk::Desk::new(),
            capture: None,
            batch: Default::default(),
            live_ui: Default::default(),
            window_title: String::new(),
            design: Page::Shape,
            movement: Page::Motion,
            scene: Scene::default(),
            preview_worker: PreviewWorker::new(),
            texture: None,
            presented: None,
            displayed: None,
            issued_size: [0; 2],
            inactive: false,
            cache: None,
            page: Page::Shape,
            knot: 0,
            time: 0.,
            last: None,
            hidden: false,
            take: None,
            camera_undo: None,
            countdown: true,
            pin_browser: Default::default(),
            motion_tab: 0,
            key_index: 0,
            preview_error: None,
            confirm: None,
            resume: None,
            recovered: false,
            baseline: Scene::default(),
            current_path: None,
            prefs: Preferences::default(),
            committed_exit: false,
            stamp: None,
            loading_stamp: None,
            loading_refresh: false,
            text_stamp: Default::default(),
            resolved: Default::default(),
            drops: Vec::new(),
            local_path: None,
            refresh: false,
            checks: [None, None],
            ends: None,
            proof: Default::default(),
            rate_error: None,
            saved: None,
            details_open: false,
            reveal: false,
            trace_offer: None,
            loading: None,
            preview_size: Vec2::ZERO,
            preview_pixels: vec2(1280., 720.),
            drag_preview: false,
            playing: false,
            preview_rate: 1.,
            cinema: false,
            job: None,
            closing: false,
            text: String::new(),
            text_language: 0,
            picker: Default::default(),
            updates: Default::default(),
            url: String::new(),
            auth: false,
            source_tab: 0,
            palettes: crate::palettes::PalettePanel::new(),
            editors: crate::ides::Editors::new(),
            opt: Default::default(),
            receiver: None,
            pending: None,
            looping: true,
            rate: "30".into(),

            inspect: false,
            selected_event: 0,
            filter: String::new(),
            note: "Drop a project here or use File > Import.".into(),
            error: false,
        })
    }
    fn start_shape(&mut self, seed: u32) {
        // Start from the immutable master and randomise shape only. Project sizing
        // remains available, but never takes over a user's starting geometry.
        let mut scene = Scene {
            auto_detail: false,
            ..Default::default()
        };
        desk::roll_one(
            &mut scene,
            crate::locks::Roll::Section(crate::locks::Section::Shape),
            &self.prefs.locks,
            seed,
        );
        self.baseline = scene.clone();
        self.scene = scene;
    }
    fn note(&mut self, res: Result<String, String>) {
        self.error = res.is_err();
        self.note = res.unwrap_or_else(|e| e);
    }
    fn frame(&self) -> u32 {
        self.scene.frame_at(self.time)
    }
    fn start(
        &mut self,
        ctx: &Context,
        label: &'static str,
        total: u32,
        f: impl FnOnce(&AtomicU32, &AtomicBool) -> Result<ResultKind, String> + Send + 'static,
    ) {
        let (tx, rx) = mpsc::channel();
        let progress = Arc::new(AtomicU32::new(0));
        let cancel = Arc::new(AtomicBool::new(false));
        self.last = None;
        self.job = Some(Job {
            cancellable: true,
            rx,
            progress: progress.clone(),
            cancel: cancel.clone(),
            total,
            label,
        });
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(&progress, &cancel)))
                    .unwrap_or_else(|_| Err("Worker stopped unexpectedly".into()));
            let _ = tx.send(result);
            ctx.request_repaint();
        });
    }
    fn scan_local(&mut self, ctx: &Context, path: PathBuf) {
        self.local_path = Some(path.clone());
        let opt = self.import_options();
        self.import(ctx, move |_, c| {
            let w = activity::scan_options(&path, &opt, || c.load(Ordering::Relaxed))?;
            Ok(ResultKind::Preview(w))
        });
    }
    fn map_import(scene: &mut Scene, w: Workflow, refresh: bool) {
        crate::live::import_source(scene, w, refresh);
    }
    fn preview_import(&self) -> Option<&Workflow> {
        self.pending.as_ref().filter(|_| self.take.is_none())
    }
    fn stale_import(&self) -> bool {
        self.pending.is_some() && self.stamp.as_ref() != Some(&self.stamp())
    }
    fn discard_import(&mut self) {
        self.pending = None;
        self.resolved.get_mut().take();
        self.selected_event = 0;
        self.inspect = false;
        self.note(Ok("Preview discarded".into()));
    }
    fn require_review(&mut self) -> bool {
        if !self.stale_import() {
            return false;
        }
        self.navigate(Page::Activity);
        self.desk.focus = false;
        self.note(Err(
            "Source changed. Import the new source or discard the preview in Activity.".into(),
        ));
        true
    }
    // Transfer the reviewed source once, before controls read or edit the scene.
    // Reapplying the mapping each frame would overwrite subsequent edits.
    fn edit_import(&mut self) {
        if !self.require_review()
            && self.preview_import().is_some()
            && let Some(w) = self.pending.take()
        {
            self.apply_workflow(w);
        }
    }
    fn apply_workflow(&mut self, w: Workflow) {
        self.pending = None;
        self.resolved.get_mut().take();
        self.desk.source_changed();
        self.inspect = false;
        self.selected_event = 0;
        self.note(Ok(if w.profile.recorded > 0 {
            format!(
                "{} recorded events, {} retained",
                w.profile.recorded,
                w.profile.trace.len()
            )
        } else {
            format!(
                "{} {}   /   {} tokens   /   {} skipped",
                w.files,
                if w.files == 1 { "file" } else { "files" },
                w.tokens,
                w.skipped
            )
        }));
        let previous = self.scene.finish.labels.pins.len();
        Self::map_import(&mut self.scene, w, self.refresh);
        let removed = previous.saturating_sub(self.scene.finish.labels.pins.len());
        if removed > 0 {
            self.note(Ok(format!(
                "Source changed. {removed} point(s) detached. Check Labels for points available to relink."
            )));
        }
        self.last = None;
    }
    fn poll(&mut self, ctx: &Context) {
        if let Some(j) = &self.job {
            let result = j.rx.try_recv();
            if j.cancel.load(Ordering::Acquire)
                && !matches!(&result, Ok(Ok(ResultKind::Saved(_))) | Err(_))
                && !matches!(&result, Ok(Err(msg)) if msg.starts_with("Sequence stopped.") || msg.starts_with("Worker stopped"))
            {
                self.job = None;
                self.last = None;
                self.note(Ok("Cancelled".into()));
                return;
            }
            match result {
                Ok(Ok(ResultKind::Thumb(p, img))) => {
                    if self.desk.thumbs.len() >= 24 {
                        self.desk.thumbs.clear();
                    }
                    self.desk.thumbs.insert(
                        p,
                        ctx.load_texture("Scene preview", img, TextureOptions::LINEAR),
                    );
                    self.note(Ok("Thumbnail ready".into()));
                }
                Ok(Ok(ResultKind::Loaded(s, path, lease))) => self.loaded(*s, path, lease),
                Ok(Ok(ResultKind::SceneSaved(path, snapshot, apply_preview))) => {
                    if apply_preview
                        && self
                            .pending
                            .as_ref()
                            .is_some_and(|w| Arc::ptr_eq(&w.profile, &snapshot.workflow.profile))
                    {
                        self.edit_import();
                    }
                    self.desk.thumbs.remove(&path);
                    self.recovered = false;
                    self.baseline = *snapshot;
                    let message = format!("Scene saved to {}", path.display());
                    let status = match self.remember(path.clone()) {
                        Ok(()) => Ok(message),
                        Err(e) => Err(format!("{message}. Preferences could not be saved. {e}")),
                    };
                    self.note(status);
                    self.saved = Some(path);
                }
                Ok(Ok(ResultKind::Proof(image, scene, frame))) => {
                    self.proof_ready(ctx, image, scene, frame)
                }
                Ok(Ok(ResultKind::Ends(images, snapshot))) => {
                    self.ends = Some((
                        *snapshot,
                        images.map(|im| {
                            ctx.load_texture("Loop boundary", im, TextureOptions::LINEAR)
                        }),
                    ));
                    self.note(Ok("Last and first frames ready in Output.".into()));
                }
                Ok(Ok(ResultKind::Check(i, result, snapshot))) => {
                    let stamp = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_secs()
                        % 86400;
                    let text = format!(
                        "{:02}:{:02}:{:02} UTC · {}",
                        stamp / 3600,
                        stamp / 60 % 60,
                        stamp % 60,
                        match &result {
                            Ok(x) | Err(x) => x,
                        }
                    );
                    self.checks[i] = Some((*snapshot, text));
                    self.note(
                        result
                            .map(|_| "Check complete. See Output for the tested settings.".into())
                            .map_err(|_| "Check failed. See Output for details.".into()),
                    );
                }
                Ok(Ok(ResultKind::Picture(pic))) => {
                    let before = self.scene.clone();
                    self.scene.picture = Some(pic);
                    self.scene.background = crate::Background::Picture;
                    self.desk.log(before, &self.scene, false);
                    self.note(Ok(
                        "Picture loaded. Scene saves include the original image and its metadata."
                            .into(),
                    ));
                }
                Ok(Ok(ResultKind::Discovery(result))) => self.github_result(result),
                Ok(Ok(ResultKind::Preview(w))) => {
                    self.stamp = self.loading_stamp.take();
                    self.refresh = self.loading_refresh;
                    self.resolved.get_mut().take();
                    self.inspect = false;
                    self.selected_event = 0;
                    self.pending = Some(w);
                    self.navigate(Page::Activity);
                    self.note(Ok(
                        "Review the import in Activity before applying it.".into()
                    ));
                }
                Ok(Ok(ResultKind::Saved(p))) => {
                    self.note(Ok(format!("Saved {}", p.display())));
                    self.saved = Some(p);
                }
                Ok(Err(mut e)) => {
                    let label = j.label;
                    if matches!(label, "Rendering film" | "Saving frame" | "Saving scene") {
                        e = format!(
                            "{} · {e}",
                            if label == "Saving scene" {
                                "Save failed"
                            } else {
                                "Export failed"
                            }
                        );
                    }
                    if let Some(path) = self.loading.clone()
                        && self.forget_missing_last(&path)
                    {
                        e.push_str(" Missing startup path forgotten.");
                    }
                    self.resume = None;
                    if e.contains("execution trace") {
                        self.trace_offer = self.loading.clone();
                    }
                    self.note(Err(e));
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.resume = None;
                    self.note(Err("Worker stopped unexpectedly".into()))
                }
                _ => return,
            }
            self.job = None;
            self.loading = None;
            self.last = None;
            if let Some(action) = self.resume.take() {
                self.proceed(ctx, action);
            }
        }
    }
    fn review_key(&mut self) -> bool {
        if !self.desk.has_draft() {
            return false;
        }
        self.navigate(Page::Animate);
        self.desk.focus = false;
        self.note(Err(
            "Apply or cancel the key in Animate before importing, saving or exporting.".into(),
        ));
        true
    }
    fn export_blocker(&self) -> Option<&str> {
        if self.desk.has_draft() {
            Some("Apply or cancel the draft key in Animate before exporting.")
        } else if self.batch.active() {
            Some("Wait for the render queue to finish.")
        } else if self.job.is_some() {
            Some("Wait for the current job to finish.")
        } else if self.rate_error.is_some() {
            Some("Correct the frame rate in Output.")
        } else if self.stale_import() {
            Some("Refresh or discard the outdated preview in Activity.")
        } else if self.take.is_some() {
            Some("Finish the camera recording first.")
        } else {
            None
        }
    }
    fn export_ready(&self) -> bool {
        self.export_blocker().is_none()
    }
    fn gallery_visible(&self) -> bool {
        self.page == Page::Library
            && self.desk.compare
            && !self.cinema
            && self.job.is_none()
            && self.pending.is_none()
    }
    fn displayed_frame(&self, full: &Scene) -> Option<u32> {
        let (index, size) = self.displayed?;
        let old = self.presented.as_ref()?;
        if self.texture.is_none()
            || self.preview_error.is_some()
            || self.gallery_visible()
            || size != [full.width, full.height]
            || !Arc::ptr_eq(&old.workflow.profile, &full.workflow.profile)
        {
            return None;
        }
        let mut scaled = full.clone();
        scaled.width = old.width;
        scaled.height = old.height;
        scaled.preview_repository = old.preview_repository;
        (old == &scaled).then_some(index)
    }
    fn render(&mut self, ctx: &Context, movie: bool) {
        if self.review_key() || self.require_review() || !self.export_ready() {
            return;
        }
        let s = self.render_scene();
        let Some(frame) = (if movie {
            Some(0)
        } else {
            self.displayed_frame(&s)
        }) else {
            self.note(Err(
                "Wait for the current scene to appear before saving a frame.".into(),
            ));
            return;
        };
        self.render_choice(ctx, s, movie, frame);
    }
    fn render_choice(&mut self, ctx: &Context, s: Scene, movie: bool, frame: u32) {
        if let Err(e) = if movie { s.video_ready() } else { s.validate() } {
            self.note(Err(e));
            return;
        }
        if movie {
            let alpha = s.background == crate::Background::Transparent;
            if let Some(p) = if alpha {
                save_dialog("mov", "CodeThread.mov")
            } else {
                save_dialog("mp4", "CodeThread.mp4")
            } {
                self.start(ctx, "Rendering film", s.total(), move |progress, cancel| {
                    export::movie(
                        &p,
                        &s,
                        &mut Renderer::for_adapter(&s.visual.gpu)?,
                        |i| {
                            progress.store(i, Ordering::Relaxed);
                            !cancel.load(Ordering::Relaxed)
                        },
                        cancel,
                    )?;
                    Ok(ResultKind::Saved(p))
                });
            }
        } else if let Some(p) = save_dialog("png", "CodeThread.png") {
            self.start(ctx, "Saving frame", 0, move |_, c| {
                export::still(&p, &s, &mut Renderer::for_adapter(&s.visual.gpu)?, frame, c)?;
                Ok(ResultKind::Saved(p))
            });
        }
    }
    fn cancel_shortcut_capture(&mut self) {
        if self.capture.take().is_some() && self.note.starts_with("Press a shortcut for ") {
            self.note(Ok("Shortcut change cancelled.".into()));
        }
    }
    fn toggle(&mut self, ctx: &Context) {
        self.cancel_shortcut_capture();
        if self.take.is_some() {
            return;
        }
        self.cinema = !self.cinema;
        ctx.send_viewport_cmd(ViewportCommand::Fullscreen(self.cinema));
        ctx.send_viewport_cmd(ViewportCommand::CursorVisible(!self.cinema));
    }
    fn top(&mut self, ui: &mut Ui) {
        if let Some(take) = &self.take {
            ui.heading(take.label());
            return;
        }
        ui.horizontal_centered(|ui| {
            let compact=ui.available_width()<1140.;
            ui.spacing_mut().button_padding=vec2(if compact{3.}else{7.},4.);
            ui.spacing_mut().item_spacing.x=if compact{3.}else{6.};
            // Use the spare width between command groups, keeping each menu compact.
            let group_space = ((ui.available_width() - 1210.) * 0.16).clamp(6., 30.);
            let divider = |ui: &mut Ui| {
                ui.add(Separator::default().spacing(group_space));
            };
            self.history_actions(ui,false);
            ui.spacing_mut().interact_size.x=0.;
            divider(ui);
            ui.add_enabled_ui(self.job.is_none(),|ui|{
              ui.menu_button("File",|ui|{
                ui.spacing_mut().button_padding=vec2(9.,6.);
                ui.set_min_width(176.);
                if ui
                    .add(Icon::Folder.action("Open scene").shortcut_text(self.prefs.keys.name(9).to_owned()))
                    .on_hover_text("Open a previously saved CodeThread scene.")
                    .clicked()
                    && let Some(p) = rfd::FileDialog::new()
                        .add_filter("Scene", &["json"])
                        .pick_file()
                {
                    ui.close();self.request(ui.ctx(), Action::Open(p));
                }
                if ui
                    .add(Icon::Import.action("Import").shortcut_text(self.prefs.keys.name(11).to_owned()))
                    .on_hover_text(
                        "Choose a folder, repository, text, trace or editor as the source.",
                    )
                    .clicked()
                {
                    self.navigate(Page::Activity);
                    ui.close();
                }
                if ui
                    .add_enabled(self.rate_error.is_none(), Icon::Save.action("Save as").shortcut_text(self.prefs.keys.name(10).to_owned()))
                    .on_hover_text("Save the full editable scene, including its source mapping, settings and label text.")
                    .on_disabled_hover_text(
                        "Save an editable scene file with a new name or location.",
                    )
                    .clicked()
                {
                    self.save_scene(ui.ctx(), None);
                    ui.close();
                }
                ui.separator();
                if ui.add(Button::new((Icon::Close.atom(),"Exit CodeThread",Atom::grow())).gap(6.)).clicked(){ui.close();self.request(ui.ctx(),Action::Exit);}
              }).response.on_hover_text("Open, import or save a scene.");
              self.edit_menu(ui);
              self.view_menu(ui);
              self.window_menu(ui);
            });
            divider(ui);
            self.workspace_menus(ui);
            divider(ui);
            for id in [Page::Library,Page::Find,Page::Queue]{
                let available=self.job.is_none() || (self.batch.active() && id==Page::Queue);
                let action=if compact{
                    ui.scope(|ui|{ui.spacing_mut().interact_size=vec2(28.,28.);ui.add_enabled(available,Icon::tab(id).compact(id.title()))}).inner
                }else{ui.add_enabled(available,Button::selectable(self.page==id,(Icon::tab(id).atom(),id.title())).gap(4.))};
                if mark_selected(ui,action,self.page==id && !self.prefs.hidden.inspector(id.left())).on_hover_text(help::page(id.title())).clicked(){
                    if id==Page::Find{self.open_find();}else{self.navigate(id);}
                }
            }
            // Place the trailing actions in visual order for Tab and screen readers.
            let source = self.render_scene();
            let export = if source.background == crate::Background::Transparent {
                "Export MOV"
            } else {
                "Export MP4"
            };
            let button_width = |label: &str| {
                let text = ui.painter().layout_no_wrap(
                    label.to_owned(),
                    TextStyle::Button.resolve(ui.style()),
                    MUTED,
                );
                (text.size().x + 22. + 2. * ui.spacing().button_padding.x)
                    .ceil()
                    .max(ui.spacing().interact_size.x)
            };
            let actions = button_width("Save PNG")
                + button_width(export)
                + 2. * ui.spacing().item_spacing.x
                + 2.;
            let key = self.prefs.keys.name(4);
            let full = format!("Cinema   {key}");
            let label = if !key.is_empty() && (key.len() <= 12 || ui.max_rect().width() >= 1400.) && actions + button_width(&full) <= ui.available_width()
            {
                full.as_str()
            } else {
                "Cinema"
            };
            let tip = if key.is_empty() {
                "Esc to return to the editor".to_owned()
            } else {
                format!("Cinema · {key}\nEsc to return to the editor")
            };
            let spare=ui.available_width()-actions-button_width(label);
            let switch=spare>=112.;
            ui.add_space((spare-if switch{102.}else{0.}).max(0.));
            if switch { self.layout_switch(ui,ui.max_rect().width()); }
            if ui
                .add(Icon::Expand.action(label))
                .on_hover_text(tip)
                .clicked()
            {
                self.toggle(ui.ctx());
            }
            let blocker = self.export_blocker();
            let png_hint = blocker
                .unwrap_or(if self.gallery_visible() {
                    "Close Show gallery or export a single variation."
                } else {
                    "Wait for a valid preview frame."
                })
                .to_owned();
            let movie_hint = blocker
                .map(str::to_owned)
                .or_else(|| source.video_ready().err())
                .unwrap_or_default();
            ui.add_enabled_ui(self.export_ready(), |ui| {
                if ui
                    .add_enabled(
                        source.validate().is_ok() && self.displayed_frame(&source).is_some(),
                        Icon::Image.action("Save PNG"),
                    )
                    .on_disabled_hover_text(png_hint)
                    .on_hover_text(format!(
                        "Save displayed frame {}",
                        self.displayed_frame(&source).unwrap_or_default()
                    ))
                    .clicked()
                {
                    self.render(ui.ctx(), false);
                }
                if ui
                    .add_enabled(
                        source.video_ready().is_ok(),
                        Button::new((
                            Icon::Video.atom(),
                            RichText::new(export).strong().color(MINT),
                        ))
                        .gap(6.),
                    )
                    .on_hover_text(format!("Render {} · {}", source.workflow.title(), crate::batch::delivery_summary(&source)))
                    .on_disabled_hover_text(movie_hint)
                    .clicked()
                {
                    self.render(ui.ctx(), true);
                }
            });
        });
    }
    fn shape(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.small("Scene");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(8.);
                let locks = &mut self.prefs.locks;
                let count=locks.unlocked(&self.scene,None);
                let tip = format!("{count} unlocked across Shape, Motion, Light and enabled effects. Keeps source, background, camera, timeline and output.");
                let action = Button::new((Icon::Shuffle.atom(),RichText::new("Randomise all").color(MINT)));
                let roll = ui.add_enabled(count>0, action)
                    .on_disabled_hover_text("Unlock a setting first")
                    .on_hover_text(tip).clicked();
                ui.separator();
                crate::locks::global_actions(ui, locks);
                if roll {
                    match desk::fresh_seed(self.scene.seed) {
                        Ok(seed) => {
                            let palette = self.scene.palette;
                            desk::randomise_threads(&mut self.scene, seed, locks);
                            if palette != self.scene.palette {
                                self.palettes.loaded(&self.scene.palette);
                            }
                        }
                        Err(error) => self.note(Err(error)),
                    }
                }
            });
        });
        let s = &mut self.scene;
        if section(
            ui,
            "Geometry",
            true,
            find_group(ui, "Shape").is_some() || target(ui) == Some(controls_index::FAMILY),
        ) {
            crate::visual::family_panel(ui, s, &mut self.prefs.locks);
            if s.mode != Mode::Obsidian && !s.fixed_weave {
                let (sections, filaments) = s.counts();
                let toggle = ui
                    .checkbox(&mut s.auto_detail, "Size weave from project")
                    .on_hover_text(
                        "Let the imported project determine filament and section counts.",
                    );
                if s.auto_detail
                    && let Some(
                        name @ (crate::studio::controls_index::SECTIONS
                        | crate::studio::controls_index::FILAMENTS),
                    ) = target(ui)
                {
                    reveal(&toggle, name);
                    self.note = "Switch off project sizing to adjust sections or filaments.".into();
                }
                if toggle.changed() && !s.auto_detail {
                    s.sections = sections;
                    s.filaments = filaments;
                }
            }
            if s.auto_detail && !s.fixed_weave && s.mode != Mode::Obsidian {
                let (sections, strands) = s.counts();
                ui.label(format!("{strands} filaments   /   {sections} sections"));
            } else {
                self.prefs.locks.slider(
                    ui,
                    Field::Filaments,
                    crate::studio::controls_index::FILAMENTS,
                    &mut s.filaments,
                    4..=1024,
                    ORIGINAL.filaments,
                );
                self.prefs.locks.slider(
                    ui,
                    Field::Sections,
                    crate::studio::controls_index::SECTIONS,
                    &mut s.sections,
                    3..=48,
                    ORIGINAL.sections,
                );
            }
            self.prefs.locks.slider(
                ui,
                Field::Samples,
                crate::studio::controls_index::SAMPLES,
                &mut s.samples,
                24..=256,
                ORIGINAL.samples,
            );
            ui.small(format!(
                "{} / 4,000,000 points",
                s.counts().0 * s.counts().1 * s.samples
            ));
            let (sec, strands) = s.counts();
            let min = s.twist.unsigned_abs() * 2 / sec + 1;
            let max = (4_000_000 / (sec * strands)).min(256);
            if s.samples < min || s.samples > max {
                ui.colored_label(
                    AMBER,
                    format!(
                        "Use {}–{max} samples for this twist and point budget.",
                        min.max(24)
                    ),
                );
                if min <= max
                    && ui
                        .button("Adjust samples")
                        .on_hover_text(
                            "Adjust sampling to fit the current geometry and rendering limits.",
                        )
                        .clicked()
                {
                    s.samples = s.samples.clamp(min.max(24), max);
                }
            }
            self.prefs
                .locks
                .property(ui, Field::Seed, controls_index::SEED, |ui| {
                    let caption = property_label(ui, controls_index::SEED);
                    reveal(
                        &ui.dial(&mut s.seed, 0..=u32::MAX, 1.)
                            .on_hover_text(
                                "Enter a whole number to reproduce this procedural variation.",
                            )
                            .labelled_by(caption.id),
                        crate::studio::controls_index::SEED,
                    );
                    if ui
                        .add(Icon::Reset.compact("Reset seed"))
                        .on_hover_text("Restore the original seed (7389)")
                        .clicked()
                    {
                        s.seed = ORIGINAL.seed;
                    }
                });
        }
        if section(ui, "Form", true, find_group(ui, "Shape").is_some()) {
            ui.horizontal(|ui| {
                for (label, straight, square, profile) in [
                    ("Rounded", 0., 0., 0.),
                    ("Straight", 1., 0., 0.),
                    ("Angular", 0.6, 0.4, 0.8),
                    ("Square", 1., 1., 1.),
                ] {
                    let active =
                        (s.straight, s.square, s.profile_square) == (straight, square, profile);
                    let option = ui.selectable_label(active, label);
                    if mark_selected(ui, option, active)
                        .on_hover_text("Set straightness, squareness and bundle shape together.")
                        .clicked()
                    {
                        s.straight = straight;
                        s.square = square;
                        s.profile_square = profile;
                    }
                }
            });
            self.prefs.locks.slider(
                ui,
                Field::Straight,
                crate::studio::controls_index::STRAIGHT,
                &mut s.straight,
                0.0..=1.,
                ORIGINAL.straight,
            );
            self.prefs.locks.slider(
                ui,
                Field::Square,
                crate::studio::controls_index::SQUARE,
                &mut s.square,
                0.0..=1.,
                ORIGINAL.square,
            );
            self.prefs.locks.slider(
                ui,
                Field::Profile,
                crate::studio::controls_index::BUNDLE,
                &mut s.profile_square,
                0.0..=1.,
                ORIGINAL.profile_square,
            );
            title(ui, "STRUCTURE");
            self.prefs.locks.slider(
                ui,
                Field::Scale,
                crate::studio::controls_index::SCALE,
                &mut s.scale,
                0.3..=1.5,
                ORIGINAL.scale,
            );
            self.prefs.locks.slider(
                ui,
                Field::Volume,
                crate::studio::controls_index::VOLUME,
                &mut s.volume,
                0.1..=2.5,
                ORIGINAL.volume,
            );
            self.prefs.locks.slider(
                ui,
                Field::Facets,
                crate::studio::controls_index::FACETS,
                &mut s.facets,
                0.0..=1.,
                ORIGINAL.facets,
            );
            self.prefs.locks.slider(
                ui,
                Field::Twist,
                crate::studio::controls_index::TWIST,
                &mut s.twist,
                -64..=64,
                ORIGINAL.twist,
            );
            self.prefs.locks.slider(
                ui,
                Field::Split,
                crate::studio::controls_index::SPLIT,
                &mut s.split,
                0.0..=2.,
                ORIGINAL.split,
            );
        }
        if section(ui, "Lens and GPU", false, find_group(ui, "Lens").is_some()) {
            crate::visual::panel(ui, s, &mut self.prefs.locks);
        }
        if section(
            ui,
            "Control points",
            false,
            find_group(ui, "Control points").is_some(),
        ) {
            value_reset(
                ui,
                crate::studio::controls_index::POINT,
                &mut self.knot,
                0..=11,
                0,
            );
            let original = &*ORIGINAL;
            for (i, axis) in ["X", "Y", "Z", "W"].iter().enumerate() {
                self.prefs.locks.slider(
                    ui,
                    Field::Point(self.knot, i),
                    axis,
                    &mut s.knots[self.knot][i],
                    -900.0..=900.,
                    original.knots[self.knot][i],
                );
            }
            self.prefs.locks.slider(
                ui,
                Field::Radius(self.knot),
                "Radius",
                &mut s.radii[self.knot],
                1.0..=240.,
                original.radii[self.knot],
            );
        }
    }
    fn light(&mut self, ui: &mut Ui) {
        let s = &mut self.scene;
        if section(ui, "Palette", true, false) {
            self.palettes
                .show(ui, &mut s.palette, &mut self.prefs.locks);
        }
        let pick = section(ui, "Background", true, false)
            && Self::background_controls(ui, s, &mut self.palettes);
        if section(ui, "Material", true, find_group(ui, "Light").is_some()) {
            crate::visual::material(ui, &mut s.visual, &mut self.prefs.locks);
            self.prefs.locks.slider(
                ui,
                Field::Thread,
                crate::studio::controls_index::THREAD,
                &mut s.thread,
                0.2..=3.,
                ORIGINAL.thread,
            );
            self.prefs.locks.slider(
                ui,
                Field::Exposure,
                crate::studio::controls_index::LIGHT,
                &mut s.exposure,
                0.1..=3.,
                ORIGINAL.exposure,
            );
            self.prefs.locks.slider(
                ui,
                Field::Bloom,
                crate::studio::controls_index::BLOOM,
                &mut s.bloom,
                0.0..=3.,
                ORIGINAL.bloom,
            );
            self.prefs.locks.slider(
                ui,
                Field::Energy,
                crate::studio::controls_index::ENERGY,
                &mut s.energy,
                0.0..=4.,
                ORIGINAL.energy,
            );
        }
        if pick
            && let Some(path) = rfd::FileDialog::new()
                .add_filter(
                    "Image",
                    &["png", "jpg", "jpeg", "gif", "webp", "bmp", "tif", "tiff"],
                )
                .pick_file()
        {
            self.start(ui.ctx(), "Loading picture", 0, move |_, _| {
                crate::Picture::load(&path).map(ResultKind::Picture)
            });
        }
    }
    fn flow(&mut self, ui: &mut Ui) {
        title(ui, "IMPORT");
        ui.add(
            Label::new(format!(
                "Current   ·   {}   /   {}",
                self.scene.workflow.title(),
                if self.scene.mode == Mode::Obsidian {
                    self.scene.visual.family.name()
                } else {
                    self.scene.mode.label()
                }
            ))
            .truncate(),
        );
        ui.horizontal(|ui| {
            ui.spacing_mut().button_padding.x = 4.;
            ui.spacing_mut().item_spacing.x = 4.;
            let icons = [
                Icon::Folder,
                Icon::Branch,
                Icon::Text,
                Icon::Activity,
                Icon::Terminal,
            ];
            for (i, label) in controls_index::SOURCES.iter().enumerate() {
                reveal(
                    &ui.choice(&mut self.source_tab, i, (icons[i].atom(), *label))
                        .on_hover_text(crate::studio::help::setting(label)),
                    label,
                );
            }
        });
        match self.source_tab {
            0 => {
                ui.horizontal(|ui| {
                    if ui
                        .add(Icon::Folder.action("Folder"))
                        .on_hover_text("Preview source code from a local directory.")
                        .clicked()
                        && let Some(p) = rfd::FileDialog::new().pick_folder()
                    {
                        self.scan_local(ui.ctx(), p);
                    }
                    if ui
                        .add_enabled(
                            self.opt.branch.is_empty() && self.opt.range.is_empty(),
                            Icon::File.action("File or ZIP"),
                        )
                        .on_hover_text("Preview a local source file or supported archive.")
                        .on_disabled_hover_text("Preview a local source file or supported archive.")
                        .on_disabled_hover_text("Clear Git comparison to import a file or ZIP.")
                        .clicked()
                        && let Some(p) = rfd::FileDialog::new().pick_file()
                    {
                        self.scan_local(ui.ctx(), p);
                    }
                    if ui
                        .add_enabled(
                            self.opt.branch.is_empty() && self.opt.range.is_empty(),
                            Button::new("IDE project"),
                        )
                        .on_hover_text("Read project folders from an editor workspace.")
                        .on_disabled_hover_text("Read project folders from an editor workspace.")
                        .on_disabled_hover_text("Choose a Git folder or clear comparison first.")
                        .clicked()
                        && let Some(p) = rfd::FileDialog::new()
                            .add_filter(
                                "IDE projects",
                                &[
                                    "code-workspace",
                                    "sublime-project",
                                    "sln",
                                    "slnx",
                                    "csproj",
                                    "fsproj",
                                    "vbproj",
                                    "vcxproj",
                                    "iml",
                                    "uproject",
                                    "project",
                                    "cbp",
                                    "pro",
                                    "toml",
                                    "xml",
                                    "json",
                                    "gradle",
                                    "kts",
                                    "mod",
                                    "txt",
                                ],
                            )
                            .pick_file()
                    {
                        self.scan_local(ui.ctx(), p);
                    }
                });
                ui.small("Use a trusted workspace, solution or project folder. Workspace files may reference several folders.");
            }
            1 => self.github_panel(ui),
            2 => {
                ScrollArea::vertical()
                    .id_salt("paste")
                    .max_height(120.)
                    .show(ui, |ui| {
                        if ui
                            .add(
                                TextEdit::multiline(&mut self.text)
                                    .desired_width(f32::INFINITY)
                                    .desired_rows(4)
                                    .hint_text("Paste text, Markdown or code..."),
                            )
                            .on_hover_text("Text or source code")
                            .changed()
                        {
                            self.text_stamp.take();
                        }
                    });
                const LANGS: [(&str, &str); 13] = [
                    ("Auto", ""),
                    ("Text / Markdown", "txt"),
                    ("Lua", "lua"),
                    ("Rust", "rs"),
                    ("C", "c"),
                    ("C++", "cpp"),
                    ("C#", "cs"),
                    ("Go", "go"),
                    ("Python", "py"),
                    ("Java", "java"),
                    ("JavaScript", "js"),
                    ("TypeScript", "ts"),
                    ("TSX", "tsx"),
                ];
                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_salt("text-language")
                        .selected_text(LANGS[self.text_language].0)
                        .width(154.)
                        .show_ui(ui, |ui| {
                            for (i, (label, _)) in LANGS.iter().enumerate() {
                                ui.choice(&mut self.text_language, i, *label)
                                    .on_hover_text("Use this language or text mode for analysis.");
                            }
                        })
                        .response
                        .on_hover_text("Choose how the pasted text should be interpreted.");
                    if ui
                        .add(Icon::Search.action("Analyse text"))
                        .on_hover_text("Generate an editable preview from the supplied text.")
                        .clicked()
                    {
                        let text = self.text.clone();
                        let ext = LANGS[self.text_language].1;
                        self.import(ui.ctx(), move |_, _| {
                            if ext.is_empty() {
                                activity::from_text(&text)
                            } else {
                                activity::from_buffer(&text, &format!("selection.{ext}"))
                            }
                            .map(ResultKind::Preview)
                        });
                    }
                });
            }
            4 => {
                self.connect_ui(ui);
                if let Some(path) = self.editors.panel(ui) {
                    self.scan_local(ui.ctx(), path);
                }
            }
            _ => {
                if ui
                    .add(Icon::Activity.action("Open execution trace"))
                    .on_hover_text("Load a file of recorded events to drive the animation.")
                    .clicked()
                    && let Some(path) = rfd::FileDialog::new()
                        .add_filter("Chrome Trace Event", &["json"])
                        .pick_file()
                {
                    self.import(ui.ctx(), move |_, c| {
                        project::trace(&path, || c.load(Ordering::Relaxed)).map(ResultKind::Preview)
                    });
                }
                ui.small("Chrome Trace Event JSON with complete, paired or instant events.");
            }
        }
        if self.source_tab <= 1 {
            let compare = !self.opt.branch.is_empty() || !self.opt.range.is_empty();
            CollapsingHeader::new((
                Icon::Branch.atom(),
                if compare {
                    "Import options · Git comparison active"
                } else {
                    "Import options and Git comparison"
                },
            ))
            .id_salt("import-options")
            .show(ui, |ui| self.git_controls(ui));
        }
        ui.separator();
        self.import_panel(ui);
        if self.pending.is_some() {
            return;
        }
        if ui
            .add(Icon::Activity.action("Event inspector"))
            .on_hover_text("Inspect individual events and their position in the timeline.")
            .clicked()
        {
            self.inspect = true;
            self.playing = false;
        }
        let w = &self.scene.workflow;
        ui.add(Label::new(RichText::new(w.title()).size(17.)).truncate());
        let p = &w.profile;
        if w.files > 0 {
            if p.recorded > 0 {
                ui.label(format!(
                    "{} events across {} threads",
                    p.recorded, p.threads
                ));
            } else {
                ui.label(format!(
                    "{} files   /   {} parsed   /   {} skipped",
                    w.files, p.parsed, w.skipped
                ));
            }
            ui.collapsing((crate::studio::icons::Icon::Search.atom(),"Analysis details"), |ui| {
                if p.recorded>0 {
                    ui.label(format!("{} distinct operations, {} sampled events",p.modules.len(),p.trace.len()));
                    ui.small("Thread activity is grouped into four streams. Event times are scaled to one loop.");
                    return;
                }
                let sum =
                    |f: fn(&crate::structure::Module) -> u32| p.modules.iter().map(f).sum::<u32>();
                ui.label(format!(
                    "{} tokens, {} functions, {} classes or types",
                    w.tokens,
                    p.functions.len(),
                    sum(|m| m.classes)
                ));
                ui.label(format!(
                    "{} imports, {} call sites, {} resolved",
                    sum(|m| m.imports),
                    sum(|m| m.calls),
                    sum(|m| m.incoming)
                ));
                ui.label(format!(
                    "{} branches, {} entry points",
                    sum(|m| m.branches),
                    sum(|m| m.entries)
                ));
                ui.label(format!(
                    "{} recursive functions, {} async markers",
                    sum(|m| m.recursive),
                    sum(|m| m.parallel)
                ));
                ui.label(format!(
                    "{} commits, {} partial parses",
                    p.commits.len(),
                    p.partial
                ));
                if !p.history_note.is_empty() {
                    ui.label(&p.history_note);
                }
                for (lang, count) in &p.languages {
                    ui.label(format!("{lang}   {count}"));
                }
            }).header_response.on_hover_text("Inspect the imported source, analysis coverage and history.");
        }
        if w.files > 0 {
            ui.collapsing(
                (
                    crate::studio::icons::Icon::Folder.atom(),
                    "Files, links and coverage",
                ),
                |ui| {
                    Self::details(ui, &self.scene, &mut self.filter);
                },
            )
            .header_response
            .on_hover_text("Review included files, excluded paths and inferred source links.");
        }
        title(ui, "VISUALISATION");
        let mode = &mut self.scene.mode;
        Grid::new("modes").num_columns(2).show(ui, |ui| {
            for (i, m) in Mode::ALL.into_iter().enumerate() {
                let reason = m.reason(p);
                ui.add_enabled_ui(reason.is_none(), |ui| {
                    ui.choice(mode, m, m.label()).on_hover_text(match m {
                        Mode::Obsidian => "Use the Obsidian Weave with simulated activity.",
                        Mode::Architectural => {
                            "Shape the weave from project structure and inferred dependencies."
                        }
                        Mode::Execution => {
                            "Time pulses using events from an imported execution trace."
                        }
                        Mode::Evolution => {
                            "Animate the project using changes recorded in Git history."
                        }
                    });
                })
                .response
                .on_disabled_hover_text(reason.unwrap_or(""));
                if i % 2 == 1 {
                    ui.end_row();
                }
            }
        });
        ui.small(match mode {
            Mode::Obsidian => "Simulated activity on the current shape.",
            Mode::Architectural => "Structure, connections and complexity shape the weave.",
            Mode::Execution => "Recorded timing and duration drive each pulse.",
            Mode::Evolution => "Commits play from oldest to newest. Deletions flow backwards.",
        });
        if self.scene.mode != Mode::Obsidian {
            ui.checkbox(&mut self.scene.fixed_weave, "Keep current geometry")
                .on_hover_text(
                    "Retain the existing shape while applying activity from the imported source.",
                );
        }
        if matches!(self.scene.mode, Mode::Execution | Mode::Evolution) {
            return;
        }
        ui.separator();
        value_reset(
            ui,
            "Cycles",
            &mut self.scene.cycles,
            1..=16,
            ORIGINAL.cycles,
        );
        let simulated = self.scene.mode == Mode::Obsidian;
        let w = &mut self.scene.workflow;
        if !simulated && w.profile.source_lanes.is_empty() {
            return;
        }
        title(ui, "PARALLEL STREAMS");
        if !w.profile.source_lanes.is_empty() {
            ui.small(if simulated {
                "Timing weights start from source size."
            } else {
                "Primary streams by source size. Parallel work can use all four."
            });
        } else if w.files == 0 {
            ui.small("Simulation only. Import a folder or workspace to map its streams.");
        }
        ui.collapsing(
            (crate::studio::icons::Icon::Tag.atom(), "Custom labels"),
            |ui| {
                ui.small(
                    "Only labels you type are saved. Clear a label to restore its automatic name.",
                );
                for (i, label) in w.stream_labels.iter_mut().enumerate() {
                    let auto = &w.profile.local.stream_names[i];
                    ui.horizontal(|ui| {
                        let l = ui.label(activity::LANES[i]);
                        ui.add(
                            TextEdit::singleline(label)
                                .hint_text(auto)
                                .char_limit(60)
                                .desired_width(185.),
                        )
                        .on_hover_text(
                            "Override this stream’s name. Clear the field to use the source name.",
                        )
                        .labelled_by(l.id);
                    });
                }
                if simulated {
                    for (i, label) in w.stage_labels.iter_mut().enumerate() {
                        ui.horizontal(|ui| {
                            let l = ui.label(format!("Stage {}", i + 1));
                            ui.add(
                                TextEdit::singleline(label)
                                    .hint_text(activity::STAGES[i])
                                    .char_limit(60)
                                    .desired_width(185.),
                            )
                            .on_hover_text(
                                "Override this stage’s name. Clear the field to use the default.",
                            )
                            .labelled_by(l.id);
                        });
                    }
                }
            },
        )
        .header_response
        .on_hover_text("Rename the streams and stages displayed in the editor.");
        if !simulated {
            for i in 0..4 {
                ui.horizontal(|ui| {
                    ui.small(format!("{}  ", i + 1));
                    ui.add(Label::new(w.stream(i)).truncate())
                        .on_hover_text(w.stream(i));
                });
            }
            return;
        }
        for i in 0..4 {
            let name = self.scene.workflow.stream(i).to_owned();
            value_reset(
                ui,
                &name,
                &mut self.scene.workflow.lanes[i],
                0.1..=4.,
                ORIGINAL.workflow.lanes[i],
            );
        }
        ui.collapsing(
            (
                crate::studio::icons::Icon::Timing.atom(),
                "Stage timing weights",
            ),
            |ui| {
                for i in 0..12 {
                    let name = self.scene.workflow.stage(i).to_owned();
                    let other = self.scene.workflow.stage(8).to_owned();
                    let weights = &mut self.scene.workflow.weights;
                    if i == 8 {
                        continue;
                    }
                    ui.horizontal(|ui| {
                        let mut v = if i == 7 {
                            weights[7] + weights[8]
                        } else {
                            weights[i]
                        };
                        let range = if i == 7 { 0.2..=8. } else { 0.1..=4. };
                        let r = ui
                            .dial(&mut v, range, 0.01)
                            .on_hover_text("Set the relative time assigned to this stage.");
                        let text = if i == 7 {
                            format!("{name} + {other}")
                        } else {
                            name
                        };
                        let l = ui.add(Label::new(&text).truncate()).on_hover_text(&text);
                        if r.labelled_by(l.id).changed() {
                            if i == 7 {
                                weights[7] = v / 2.;
                                weights[8] = v / 2.;
                            } else {
                                weights[i] = v;
                            }
                        }
                    });
                }
            },
        )
        .header_response
        .on_hover_text("Adjust how long activity spends in each stage relative to the others.");
    }
    fn scene_strip(&mut self, ui: &mut Ui) {
        let source = self.render_scene();
        let mode = source.mode;
        let flow = match mode {
            Mode::Execution => "Recorded events",
            Mode::Evolution => "Git history",
            Mode::Architectural => "Inferred flow",
            _ => "Simulation",
        };
        let name = self
            .current_path
            .as_ref()
            .and_then(|p| p.file_stem())
            .and_then(|x| x.to_str())
            .unwrap_or("Untitled");
        let status = if self.dirty() { "  ·  Unsaved" } else { "" };
        let family = if mode == Mode::Obsidian {
            source.visual.family.name()
        } else {
            mode.label()
        };
        let project = source.workflow.title();
        let mut title = format!("CodeThread  —  {name}{status}  /  {family}  ·  {project}");
        if flow != project {
            title.push_str(&format!("    ·    {flow}"));
        }
        if self.preview_import().is_some() {
            title.push_str("  ·  Import preview");
        }
        title.retain(|ch| !ch.is_control());
        if title != self.window_title {
            ui.ctx()
                .send_viewport_cmd(ViewportCommand::Title(title.clone()));
            self.window_title = title;
        }
        if let Some(w) = self.preview_import() {
            let stale = self.stale_import();
            let title = if stale {
                format!("Source changed · {}", w.title())
            } else {
                format!("Preview · {} · {flow}", w.title())
            };
            ui.horizontal_wrapped(|ui| {
                ui.add_enabled_ui(self.job.is_none(), |ui| {
                    if ui
                        .add_enabled(!stale, Icon::Check.action("Keep import"))
                        .on_hover_text("Use this project. Opening an editing tab also keeps it.")
                        .on_disabled_hover_text("Reimport the changed source in Activity.")
                        .clicked()
                    {
                        self.edit_import();
                    }
                    if ui
                        .button("Dismiss preview")
                        .on_hover_text("Discard this import and return to the previous scene.")
                        .clicked()
                    {
                        self.discard_import();
                    }
                });
                ui.add(
                    Label::new(RichText::new(&title).color(if stale { AMBER } else { MUTED }))
                        .truncate(),
                )
                .on_hover_text(title);
            });
        }
    }
    // In compact windows both tab strips share one inspector. The active page
    // routes commands and shortcuts, while each dock retains its own selection.
    fn dock(&mut self, ui: &mut Ui, left: Option<bool>, width: f32) {
        let design = left == Some(true);
        let max = if left.is_some() {
            ((width - 540.) / 2.).clamp(362., 620.)
        } else {
            (width - 510.).clamp(382., 640.)
        };
        let saved = match left {
            Some(true) => self.prefs.design_width,
            Some(false) => self.prefs.sidebar_width,
            None => self
                .prefs
                .combined_width
                .unwrap_or(self.prefs.sidebar_width),
        };
        let initial = if saved > 0. {
            saved
        } else if left.is_some() {
            (width * 0.175).clamp(336., 400.)
        } else {
            (width * 0.33).clamp(382., 460.)
        };
        let panel = if design {
            Panel::left("design")
        } else if left.is_some() {
            Panel::right("movement")
        } else {
            Panel::left("combined-settings")
        };
        let min = if ui.spacing().interact_size.y > 25. || left.is_none() {
            362.
        } else {
            336.
        };
        let margin = Margin::symmetric(10, 5);
        let hidden = self.prefs.hidden;
        let recording = self.take.is_some();
        let visible = recording
            || match left {
                Some(side) => !hidden.inspector(side),
                None => !hidden.left || !hidden.right,
            };
        let mut expanded = visible;
        let panel = panel
            .size_range(min..=max)
            .default_size(initial.clamp(min, max))
            .resizable(true)
            .frame(Frame::new().fill(PANEL).inner_margin(margin));
        let draw = |ui: &mut Ui| {
            shade(ui, margin);
            ui.spacing_mut().button_padding = vec2(7., 5.);
            ui.spacing_mut().item_spacing = vec2(7., 6.);
            // The painted frame and its draggable boundary share the same
            // rectangle, even when a descendant requests extra width.
            let bounds = ui.max_rect();
            ui.expand_to_include_rect(bounds);
            let mut body = ui.new_child(UiBuilder::new().max_rect(bounds));
            if !visible {
                body.disable();
            }
            self.side(&mut body, left)
        };
        // Camera takes have mandatory controls. Regular inspectors slide with
        // the viewport and keep their last expanded width in egui panel state.
        let result = if recording {
            Some(panel.show(ui, draw))
        } else {
            panel.show_collapsible(ui, &mut expanded, draw)
        };
        if expanded != visible {
            match left {
                Some(true) => self.prefs.hidden.left = !expanded,
                Some(false) => self.prefs.hidden.right = !expanded,
                None => {
                    self.prefs.hidden.left = !expanded;
                    self.prefs.hidden.right = !expanded;
                }
            }
            self.remember_layout();
            ui.ctx().request_repaint();
            return;
        }
        let Some(result) = result else { return };
        let r = result.response;
        if !expanded || r.rect.width() < min {
            return;
        }
        let edge = if design || left.is_none() {
            r.rect.right()
        } else {
            r.rect.left()
        };
        if ui.ctx().input(|i| {
            i.pointer.any_released()
                && i.pointer
                    .interact_pos()
                    .is_some_and(|p| (p.x - edge).abs() < 8.)
        }) && (saved - r.rect.width()).abs() > 1.
        {
            match left {
                Some(true) => self.prefs.design_width = r.rect.width(),
                Some(false) => self.prefs.sidebar_width = r.rect.width(),
                None => self.prefs.combined_width = Some(r.rect.width()),
            }
            #[cfg(not(test))]
            if let Err(e) = self.prefs.write() {
                self.note(Err(e));
            }
        }
    }
    fn side(&mut self, ui: &mut Ui, left: Option<bool>) {
        if self.take.is_some() {
            self.take_panel(ui);
            return;
        }
        let grid = InspectorGrid::new(ui.available_width());
        let mut page = left.map_or(self.page, |side| self.active_inspector(side));
        for (is_left, row) in [(true, Page::DESIGN), (false, Page::MOVEMENT)] {
            if left.is_some_and(|side| side != is_left)
                || (left.is_none()
                    && self.prefs.hidden.inspector(is_left)
                    && !self.prefs.hidden.inspector(!is_left))
            {
                continue;
            }
            ui.horizontal(|ui| {
                grid.spacing(ui);
                for id in row {
                    if ui
                        .add_enabled_ui(self.job.is_none(), |ui| grid.tab(ui, id, page))
                        .inner
                    {
                        self.page = id;
                        page = id;
                    }
                }
            });
        }
        grid.rule(ui);
        if self.page != Page::Activity && self.stale_import() {
            self.require_review();
        }
        if self.job.is_none()
            && !self.stale_import()
            && ui.rect_contains_pointer(ui.available_rect_before_wrap())
            && ui.input(|i| i.pointer.any_pressed())
        {
            self.page = page;
        }
        if self.page == page && page.edits() && self.job.is_none() {
            self.edit_import();
        }
        if Page::DESIGN.contains(&page) {
            self.design = page;
        }
        if Page::MOVEMENT.contains(&page) {
            self.movement = page;
        }
        ui.add_enabled_ui(
            (self.job.is_none() || (page == Page::Queue && self.batch.active()))
                && !(self.stale_import() && page.edits()),
            |ui| {
                if self.page == page
                    && self.desk.has_draft()
                    && page != Page::Animate
                    && ui
                        .button("Review draft in Animate")
                        .on_hover_text("Apply or cancel this key to enable export.")
                        .clicked()
                {
                    self.navigate(Page::Animate);
                }
                if page == Page::Animate && self.page == page {
                    self.key_back(ui);
                }
                if page != Page::Motion || self.motion_tab == 0 {
                    self.prefs.locks.section_button(ui, page, &self.scene);
                }
                if page == Page::Output {
                    let source = self.render_scene();
                    ui.label(RichText::new(crate::batch::delivery_summary(&source)).strong())
                        .on_hover_text("Movie settings for the applied frame rate.");
                    if self.rate_error.is_some() {
                        ui.colored_label(AMBER, "Apply or restore FPS to export.");
                    }
                    ui.separator();
                }
                let enter = page == Page::Find && self.find_header(ui);
                inspector_scroll(ui, page, |ui| match page {
                    Page::Shape => self.shape(ui),
                    Page::Effects => self.effects(ui),
                    Page::Labels => self.labels(ui),
                    Page::Animate => self.timeline(ui),
                    Page::Library => self.library(ui),
                    Page::Queue => {
                        if !self.batch.active()
                            && let Some(reason) = self.export_blocker()
                        {
                            ui.colored_label(AMBER, reason);
                        }
                        ui.add_enabled_ui(self.export_ready() || self.batch.active(), |ui| {
                            let source = self.render_scene();
                            let frame = self.displayed_frame(&source);
                            self.batch.panel(ui, &source, frame)
                        });
                    }
                    Page::Find => self.find_settings(ui, enter),
                    Page::Shortcuts => self.shortcuts(ui),
                    Page::Light => self.light(ui),
                    Page::Activity => {
                        self.flow(ui);
                        ui.separator();
                        if self.pending.is_none() {
                            self.live_ui.panel(ui, &mut self.scene);
                        } else {
                            ui.small("Live updates pause while reviewing an import.");
                        }
                    }
                    Page::Motion => self.motion(ui),
                    Page::Output => self.output(ui),
                });
            },
        );
        if self.page != Page::Animate && page == Page::Animate {
            self.desk.key_origin = None;
        }
        if let Some(ch) = ui.data_mut(|d| d.remove_temp::<usize>(Id::unique("slider-key"))) {
            self.page = page;
            self.key_slider(ch);
            ui.ctx().request_repaint();
        }
    }
    fn draw_texture(&mut self, ui: &mut Ui) {
        let rect = ui.max_rect();
        let size = self.preview_size;
        if let Some(tex) = &self.texture {
            let zoom = if self.cinema || self.take.is_some() || self.desk.focus {
                1.
            } else {
                ui.data(|d| d.get_temp::<u32>(Id::unique("preview-zoom")))
                    .unwrap_or(100) as f32
                    / 100.
            };
            let scale = (rect.width() / size.x).min(rect.height() / size.y) * zoom;
            let dpi = ui.ctx().pixels_per_point();
            let extent = (size * scale * dpi).round() / dpi;
            let top_left = ((rect.center() - extent * 0.5).to_vec2() * dpi).round() / dpi;
            let dst = Rect::from_min_size(top_left.to_pos2(), extent);
            ui.painter().with_clip_rect(rect).image(
                tex.id(),
                dst,
                Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                Color32::WHITE,
            );
            self.preview_gestures(ui, dst.intersect(rect));
        }
    }
    // Work in physical pixels. At 2x an aligned bilinear lookup averages
    // exactly four adjacent texels, even at fractional desktop DPI scales.
    // Resolve the source before applying viewport-only scaling.
    fn render_scene(&self) -> Scene {
        let Some(w) = self.preview_import() else {
            return self.scene.clone();
        };
        let mut cache = self.resolved.borrow_mut();
        if let Some((base, rendered)) = cache.as_ref()
            && Arc::ptr_eq(&base.workflow.profile, &self.scene.workflow.profile)
            && Arc::ptr_eq(&rendered.workflow.profile, &w.profile)
            && base == &self.scene
        {
            return rendered.clone();
        }
        let mut scene = self.scene.clone();
        Self::map_import(&mut scene, w.clone(), self.refresh);
        *cache = Some((self.scene.clone(), scene.clone()));
        scene
    }
    #[cfg(test)]
    fn preview_scene(&self) -> Scene {
        self.resize_preview(self.desk.with_draft(self.render_scene()), 4096)
    }
    fn resize_preview(&self, mut scene: Scene, texture_limit: usize) -> Scene {
        let source = vec2(scene.width as f32, scene.height as f32);
        let fit = self.preview_pixels / source;
        let size = (source * fit.x.min(fit.y)).round().max(Vec2::splat(1.));
        let constrained = self.playing && self.desk.adaptive && !self.cinema && self.take.is_none();
        let limit = if self.batch.active() && !self.cinema {
            640.
        } else if constrained {
            self.desk.limit as f32
        } else {
            4096.
        };
        let max_scale = (limit / size.max_elem()).min((9_437_184.0 / (size.x * size.y)).sqrt());
        let double = (!self.playing || self.desk.smooth_playback) && max_scale >= 2.;
        let target = size * if double { 2. } else { max_scale.min(1.) };
        let target = target * (texture_limit as f32 / target.max_elem()).min(1.);
        scene.width = (target.x.round() as u32).max(1);
        scene.height = (target.y.round() as u32).max(1);
        scene
    }
    fn poll_visible(&mut self, target: &Scene, frame: u32) -> Option<FrameResult> {
        let (reply, elapsed) = self.preview_worker.poll()?;
        let (issued, index) = self.cache.as_ref()?;
        // A playing preview may trail the transport. A paused seek or a
        // source change must never present the previous request as current.
        if !Arc::ptr_eq(&issued.workflow.profile, &target.workflow.profile)
            || (issued != target && !self.drag_preview)
            || (!self.playing && *index != frame)
        {
            self.cache = None;
            return None;
        }
        if reply.is_ok() {
            self.presented = Some(issued.clone());
            self.displayed = Some((*index, self.issued_size));
            if self.desk.adaptive
                && self.take.is_none()
                && self.playing
                && !self.cinema
                && !self.batch.active()
            {
                self.desk.observe_preview(elapsed);
            }
        }
        Some(reply)
    }
    fn preview(&mut self, ui: &mut Ui) {
        let source = self.desk.with_draft(self.render_scene());
        if self
            .presented
            .as_ref()
            .is_some_and(|old| !Arc::ptr_eq(&old.workflow.profile, &source.workflow.profile))
        {
            self.cache = None;
            self.texture = None;
            self.presented = None;
            self.displayed = None;
        }
        if self.desk.suspend && !ui.ctx().input(|i| i.focused) && self.take.is_none() {
            self.draw_texture(ui);
            return;
        }
        if !self.gallery_visible() {
            self.desk.leave_gallery();
        }
        if self.gallery_visible() {
            self.gallery(ui);
            return;
        }

        if source.validate().is_err() {
            if self.cinema {
                self.toggle(ui.ctx());
                return;
            }
            self.draw_texture(ui);
            ui.colored_label(AMBER, "Preview on hold  ·  showing last valid frame");
            return;
        }
        self.preview_pixels = ui.max_rect().size() * ui.ctx().pixels_per_point();
        let output_size = [source.width, source.height];
        let mut s = self.resize_preview(source, ui.input(|i| i.max_texture_side));
        s.preview_repository = Self::repository_highlight(ui.ctx(), &s.workflow);
        let frame = self.frame();
        self.drag_preview = ui.ctx().dragged_id().is_some();
        let result = self.poll_visible(&s, frame);
        if !self.preview_worker.busy
            && self.cache.as_ref().is_none_or(|(old, i)| {
                !Arc::ptr_eq(&old.workflow.profile, &s.workflow.profile)
                    || self.issued_size != output_size
                    || old != &s
                    || frame != *i
            })
        {
            if self
                .preview_worker
                .tx
                .send((s.clone(), frame, ui.ctx().clone(), None))
                .is_ok()
            {
                self.preview_worker.busy = true;
                self.issued_size = output_size;
                self.cache = Some((s.clone(), frame));
            } else {
                self.preview_error = Some("GPU preview unavailable".into());
                self.playing = false;
            }
        }
        #[cfg(test)]
        let result = result.or_else(|| self.poll_visible(&s, frame));
        if let Some(reply) = result {
            match reply {
                Ok(image) => {
                    self.preview_error = None;
                    ui.ctx().request_repaint();
                    self.preview_size =
                        vec2(image.resolution()[0] as f32, image.resolution()[1] as f32);
                    if let Some(t) = &mut self.texture {
                        t.set(image, TextureOptions::LINEAR);
                    } else {
                        self.texture = Some(ui.ctx().load_texture(
                            "Weave",
                            image,
                            TextureOptions::LINEAR,
                        ));
                    }
                }
                Err(e) => {
                    self.preview_error = Some(e);
                    self.playing = false;
                }
            }
        }
        self.draw_texture(ui);
        if self.preview_error.is_some() && self.cinema {
            self.toggle(ui.ctx());
            return;
        }
        if let Some(e) = &self.preview_error {
            ui.colored_label(AMBER, format!("Preview stopped · {e}"));
            if ui
                .button("Retry preview")
                .on_hover_text("Attempt to render the preview again with the current settings.")
                .clicked()
            {
                self.preview_worker = PreviewWorker::new();
                self.presented = None;
                self.displayed = None;
                self.cache = None;
            }
        }
    }
    fn set_daily(&mut self, enabled: bool, ctx: &Context) {
        let was = self.prefs.daily_updates;
        self.prefs.daily_updates = enabled;
        if let Err(message) = self.prefs.write() {
            self.prefs.daily_updates = was;
            self.note(Err(message));
        }
        ctx.request_repaint();
    }
    #[cfg(windows)]
    fn tray_action(&mut self, ctx: &Context, action: crate::brand::tray::Action) {
        use crate::brand::tray::Action as TrayAction;
        if action == TrayAction::Daily {
            self.set_daily(!self.prefs.daily_updates, ctx);
            return;
        }
        if matches!(action, TrayAction::Show | TrayAction::Exit) {
            return;
        }
        if self.take.is_some() {
            self.note(Err(
                "Finish camera recording before opening tray shortcuts.".into(),
            ));
            return;
        }
        if self.cinema {
            self.toggle(ctx);
        }
        self.cancel_shortcut_capture();
        self.desk.focus = false;
        match action {
            TrayAction::Library => self.navigate(Page::Library),
            TrayAction::Queue => self.navigate(Page::Queue),
            TrayAction::Shortcuts => self.navigate(Page::Shortcuts),
            TrayAction::Updates => self.updates.start(ctx),
            _ => {}
        }
    }
    fn lifecycle(&mut self, ctx: &Context) {
        self.poll(ctx);
        if self.committed_exit {
            return;
        }
        if self.batch.active() && (self.closing || ctx.input(|i| i.viewport().close_requested())) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.closing = true;
            self.batch.cancel();
            if let Some(j) = &self.job
                && j.cancellable
            {
                j.cancel.store(true, Ordering::Relaxed);
            }
            ctx.request_repaint_after(Duration::from_millis(100));
            return;
        }
        if self.closing && self.job.is_none() {
            self.closing = false;
            self.request(ctx, Action::Exit);
            return;
        }
        if ctx.input(|i| i.viewport().close_requested()) && (self.job.is_some() || self.dirty()) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            if let Some(j) = &self.job {
                self.closing = true;
                if j.cancellable {
                    j.cancel.store(true, Ordering::Relaxed);
                }
            } else {
                self.request(ctx, Action::Exit);
            }
        }
    }
    fn paint(&mut self, ui: &mut Ui) {
        wheel::begin(ui.ctx());
        let mut before = self.scene.clone();
        let take = self.take.is_some();
        #[cfg(not(test))]
        let previous_locks = self.prefs.locks.clone();
        ui.data_mut(|d| d.insert_temp(Id::unique("slider-history"), self.slider_history()));
        self.paint_content(ui, &mut before);
        if let Some(redo) = ui.data_mut(|d| d.remove_temp::<bool>(Id::unique("slider-travel"))) {
            self.history(redo);
        }
        if !self.cinema && self.confirm.is_none() {
            keyboard_focus(ui.ctx());
        }
        if self.scene.finish.labels != before.finish.labels {
            self.desk.labels_changed();
        }
        if !self.desk.travel && Arc::ptr_eq(&self.scene.workflow.profile, &before.workflow.profile)
        {
            self.scene.workflow.remember_weights(&before.workflow);
        }
        if self.desk.expire_draft(self.scene.phase(self.frame())) {
            self.note(Ok("Unset key cleared after moving the playhead.".into()));
        }
        #[cfg(not(test))]
        if self.prefs.locks != previous_locks
            && let Err(error) = self.prefs.write()
        {
            self.note(Err(format!("Could not save randomisation locks: {error}")));
        }
        if !Arc::ptr_eq(&before.workflow.profile, &self.scene.workflow.profile) {
            self.desk.source_changed();
            self.selected_event = 0;
            self.inspect = false;
        }
        if !take && self.take.is_none() {
            self.desk.log(
                before,
                &self.scene,
                ui.ctx()
                    .input(|i| i.pointer.primary_down() || i.pointer.secondary_down()),
            );
        }
    }
    fn accept_drop(&mut self, ctx: &Context, p: PathBuf) {
        if picture_file(&p) {
            self.navigate(Page::Light);
            self.start(ctx, "Loading picture", 0, move |_, _| {
                crate::Picture::load(&p).map(ResultKind::Picture)
            });
        } else {
            self.navigate(Page::Activity);
            self.source_tab = 0;
            self.scan_local(ctx, p);
        }
    }

    fn drop_dialog(&mut self, ctx: &Context) {
        let mut chosen = None;
        let dialog = dialogue(ctx, Id::unique("dropped files"), 540., |ui| {
            ui.heading("Open a dropped item");
            ui.label("Select one item. To combine source files, drop their project folder.");
            ScrollArea::vertical().max_height(300.).show(ui, |ui| {
                for (i, p) in self.drops.iter().enumerate() {
                    let kind = if picture_file(p) {
                        "Set background"
                    } else {
                        "Preview import"
                    };
                    if ui
                        .push_id(i, |ui| {
                            ui.add(Button::new(format!("{kind}  ·  {}", p.display())).wrap())
                                .on_hover_text("Choose how to open the dropped file.")
                        })
                        .inner
                        .clicked()
                    {
                        chosen = Some(i);
                    }
                }
            });
            dialog_footer(ui, |ui| {
                if ui
                    .add(dialog_secondary("Cancel"))
                    .on_hover_text("Keep the current scene.")
                    .clicked()
                {
                    ui.close();
                }
            });
        });
        if let Some(i) = chosen {
            let path = self.drops.swap_remove(i);
            self.drops.clear();
            self.accept_drop(ctx, path);
        } else if dialog.should_close() {
            self.drops.clear();
        }
    }
    fn can_choose_drop(&self) -> bool {
        !self.drops.is_empty()
            && self.take.is_none()
            && self.job.is_none()
            && !self.cinema
            && !self.desk.focus
            && self.pending.is_none()
            && !self.picker.open
            && self.confirm.is_none()
            && self.trace_offer.is_none()
            && !self.closing
            && !self.desk.has_draft()
    }
    fn paint_content(&mut self, ui: &mut Ui, before: &mut Scene) {
        let ctx = ui.ctx().clone();
        if self.hidden || ctx.input(|i| i.viewport().minimized == Some(true)) {
            self.cancel_shortcut_capture();
            self.last = None;
            return;
        }
        let old = self.scene.period();
        self.drops.extend(ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect::<Vec<_>>()
        }));
        if !self.drops.is_empty() && !self.can_choose_drop() {
            self.note(Ok("Dropped items waiting. Return to the editor and finish the current operation to review.".into()));
        }
        let free = self.confirm.is_none()
            && self.trace_offer.is_none()
            && !self.picker.open
            && !self.can_choose_drop();
        let update_prompt = free && !self.cinema && self.take.is_none() && self.updates.ready();
        let free = free && !update_prompt;
        if self.page != Page::Shortcuts
            || self.desk.focus
            || self.cinema
            || !free
            || self.job.is_some()
            || self.take.is_some()
            || self.details_open
            || self.updates.open
            || self.inspect
            || !ctx.input(|i| i.focused)
            || Popup::is_any_open(&ctx)
        {
            self.cancel_shortcut_capture();
        }
        if free
            && self.take.is_none()
            && (self.cinema || self.desk.focus)
            && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
        {
            self.desk.focus = false;
            if self.cinema {
                self.toggle(&ctx);
            }
        } else if free && self.take.is_none() && self.job.is_none() {
            // Take the history baseline after incoming data, before any user action.
            if self.pending.is_none() && self.live_ui.tick(&ctx, &mut self.scene) {
                self.desk.rebase_source(
                    before,
                    &self.live_ui.revision_defaults(&self.scene.workflow),
                );
                self.selected_event = 0;
                *before = self.scene.clone();
            }
            self.key_event(&ctx);
        }
        if free
            && self.job.is_none()
            && self.take.is_none()
            && self.pending.is_none()
            && !self.desk.has_draft()
            && let Some(frame) = self.live_ui.follow_frame(&self.scene)
        {
            self.selected_event = self.scene.workflow.profile.trace.len().saturating_sub(1);
            self.time = frame as f64 / self.scene.rate();
            self.last = None;
        }
        self.autosave(&ctx, false);
        if free
            && self.take.is_some()
            && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
        {
            self.discard_take();
        }
        if self.job.is_some() {
            ctx.request_repaint_after(Duration::from_millis(120));
        }
        let now = Instant::now();
        let dt = self
            .last
            .replace(now)
            .map_or(0., |prev| (now - prev).as_secs_f64());
        let suspended = self.desk.suspend && !ctx.input(|i| i.focused) && self.take.is_none();
        if !suspended && free && !self.picker.open {
            self.advance_clock(dt);
        } else {
            self.last = None;
        }
        if !suspended && self.playing && self.job.is_none() && free {
            ctx.request_repaint_after(Duration::from_secs_f64(
                0.8 / self
                    .scene
                    .rate()
                    .clamp(if self.take.is_some() { 30. } else { 1. }, 60.),
            ));
        }
        if self.take.is_none() && !self.cinema && self.inspect {
            self.inspector(&ctx);
        }
        if self.take.is_none()
            && self.job.is_none()
            && !self.closing
            && free
            && self.pending.is_none()
            && !self.cinema
            && !self.desk.has_draft()
            && let Some(item) = self.receiver.as_ref().and_then(|r| r.take())
        {
            self.source_tab = 4;
            let opt = self.import_options();
            self.import(&ctx, move |_, c| {
                let w = if let Some(ref data) = item.data {
                    let (name, doc) = item.document();
                    let mut w = activity::from_buffer(data, name)?;
                    Arc::make_mut(&mut w.profile).local.editor_document = Some(doc.to_owned());
                    Arc::make_mut(&mut w.profile).local.source_title = format!(
                        "Editor · {}",
                        std::path::Path::new(&item.path)
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                    );
                    w
                } else {
                    activity::scan_options(std::path::Path::new(&item.path), &opt, || {
                        c.load(Ordering::Relaxed)
                    })?
                };
                Ok(ResultKind::Preview(w))
            });
            self.loading_refresh = self.scene.workflow.files > 0
                || self.scene.mode != Mode::Obsidian
                || self.scene.fixed_weave;
        }
        if !self.cinema {
            if !self.prefs.hidden.status || self.job.is_some() {
                Panel::bottom("status-bar")
                    .exact_size(30.)
                    .frame(
                        Frame::new()
                            .fill(CHROME)
                            .inner_margin(Margin::symmetric(10, 2)),
                    )
                    .show(ui, |ui| self.status_bar(ui));
            }
            if !self.desk.focus {
                let margin = Margin::symmetric(10, 2);
                Panel::top("header")
                    .exact_size(34.)
                    .frame(Frame::new().fill(CHROME).inner_margin(margin))
                    .show(ui, |ui| {
                        shade(ui, margin);
                        self.top(ui);
                    });
                let width = ui.available_width();
                let split = width >= 1280. && !self.prefs.single_inspector && self.take.is_none();
                let hidden = self.prefs.hidden;
                if hidden.inspector(self.page.left()) && !hidden.inspector(!self.page.left()) {
                    self.page = self.active_inspector(!self.page.left());
                }
                if split {
                    self.dock(ui, Some(true), width);
                    self.dock(ui, Some(false), width);
                } else {
                    self.dock(ui, None, width);
                }
                if let Some(target) = self.prefs.locks.pending.take() {
                    match desk::fresh_seed(self.scene.seed) {
                        Ok(seed) => {
                            let palette = self.scene.palette;
                            desk::roll_one(&mut self.scene, target, &self.prefs.locks, seed);
                            if self.scene.palette != palette {
                                self.palettes.rolled(&mut self.scene.palette, palette);
                            }
                        }
                        Err(error) => self.note(Err(error)),
                    }
                }
            }
            self.retime(old);
            let hidden = self.prefs.hidden;
            let curves = self.take.is_none()
                && !hidden.timeline
                && !hidden.curves
                && ui.available_height() >= 685.
                && ui.available_width() >= 480.;
            let height = match (self.take.is_some(), hidden.timeline, hidden.playback) {
                (true, _, _) | (_, false, false) => 80.,
                (_, true, false) => 50.,
                (_, false, true) => 38.,
                _ => 0.,
            } + if curves { 116. } else { 0. };
            if height > 0. && (!hidden.bottom || self.take.is_some()) {
                Panel::bottom("transport")
                    .exact_size(height)
                    .frame(
                        Frame::new()
                            .fill(CHROME)
                            .inner_margin(Margin::symmetric(14, 5)),
                    )
                    .show(ui, |ui| {
                        shade(ui, Margin::symmetric(14, 5));
                        self.transport(ui);
                        if curves {
                            self.curves(ui);
                        }
                    });
            }
        }
        CentralPanel::default()
            .frame(Frame::new().fill(if self.cinema { Color32::BLACK } else { INK }))
            .show(ui, |ui| {
                if !self.cinema {
                    self.scene_strip(ui);
                    if !self.desk.focus
                        && self.take.is_none()
                        && !self.gallery_visible()
                        && ui.available_height() > 220.
                    {
                        self.viewer_bar(ui);
                    }
                    ui.allocate_ui(ui.available_size(), |ui| self.preview(ui));
                } else {
                    self.preview(ui);
                }
            });
        if self.take.is_some() {
            self.record_view(false);
        }
        if self.confirm.is_none() && self.trace_offer.is_none() {
            self.repository_dialog(&ctx);
        }
        if update_prompt {
            let busy = self.job.is_some()
                || self.batch.active()
                || self.closing
                || self.pending.is_some()
                || self.desk.has_draft()
                || self.rate_error.is_some();
            if let Some(installer) = self.updates.prompt(&ctx, busy) {
                self.request(&ctx, Action::Install(installer));
            }
        } else if free && !self.cinema && self.take.is_none() {
            self.updates.show(&ctx);
        }
        self.dialogs(&ctx);
        if self.can_choose_drop() {
            self.drop_dialog(&ctx);
        }
    }
}
#[path = "controls.rs"]
mod controls;
fn picture_file(p: &std::path::Path) -> bool {
    p.is_file()
        && matches!(
            project::extension(p).as_str(),
            "png" | "jpeg" | "jpg" | "bmp" | "tiff" | "tif" | "gif" | "webp"
        )
}
impl eframe::App for Studio {
    fn raw_input_hook(&mut self, ctx: &Context, raw: &mut RawInput) {
        wheel::clear_tail(ctx, raw);
    }
    fn logic(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        let minimized = ctx.input(|i| i.viewport().minimized == Some(true));
        let inactive = minimized || self.hidden || !ctx.input(|i| i.focused);
        if inactive && (!self.inactive || self.desk.flush_pending()) {
            self.autosave(ctx, true);
        }
        self.inactive = inactive;
        if minimized || self.hidden {
            self.last = None;
        }
        #[cfg(windows)]
        if let Some(tray) = &self.tray {
            if let Some(action) = tray.dispatch(ctx) {
                if action != crate::brand::tray::Action::Daily {
                    self.hidden = false;
                }
                self.tray_action(ctx, action);
            } else if minimized && !self.hidden {
                self.hidden = true;
                ctx.send_viewport_cmd(ViewportCommand::Visible(false));
            }
        }
        if let Err(error) = self.updates.tick(ctx, &mut self.prefs) {
            self.note(Err(error));
        }
        #[cfg(windows)]
        if let Some(tray) = &self.tray {
            tray.sync_daily(self.prefs.daily_updates);
        }
        self.lifecycle(ctx);
    }
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        self.paint(ui);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{Harness, kittest::Queryable};
    #[cfg(windows)]
    #[test]
    fn tray_shortcuts_restore_the_requested_panel() {
        use crate::brand::tray::Action as TrayAction;
        let ctx = Context::default();
        let mut app = Studio::new().unwrap();
        let scene = app.scene.clone();
        for (action, page) in [
            (TrayAction::Library, Page::Library),
            (TrayAction::Queue, Page::Queue),
            (TrayAction::Shortcuts, Page::Shortcuts),
        ] {
            app.cinema = true;
            app.desk.focus = true;
            app.tray_action(&ctx, action);
            assert!(!app.cinema && !app.desk.focus);
            assert_eq!(app.page, page);
            assert!(app.scene == scene);
        }
    }
    #[test]
    fn delayed_preview_never_replaces_a_new_source_or_seek() {
        let mut a = Studio::new().unwrap();
        let (reply, rx) = mpsc::channel();
        a.preview_worker.rx = rx;
        a.preview_worker.synchronous = false;
        let scene = a.scene.clone();
        let push = |a: &mut Studio, frame| {
            a.cache = Some((scene.clone(), frame));
            a.preview_worker.busy = true;
            assert!(a.poll_visible(&scene, frame).is_none());
            reply
                .send((
                    Ok(ColorImage::filled([1, 1], Color32::WHITE)),
                    Duration::from_millis(10),
                ))
                .unwrap();
        };
        push(&mut a, 0);
        let mut identical = scene.clone();
        Arc::make_mut(&mut identical.workflow.profile);
        assert_eq!(scene, identical);
        assert!(a.poll_visible(&identical, 0).is_none());
        assert!(a.cache.is_none());
        push(&mut a, 0);
        let mut b = scene.clone();
        b.workflow = activity::from_text("changed").unwrap();
        assert!(a.poll_visible(&b, 0).is_none());
        assert!(a.presented.is_none());
        push(&mut a, 0);
        assert!(a.poll_visible(&scene, 1).is_none());
        push(&mut a, 1);
        assert!(a.poll_visible(&scene, 1).unwrap().is_ok());
        assert_eq!(a.presented, Some(scene.clone()));
        a.drops.push("one.rs".into());
        a.drops.push("two.rs".into());
        a.cinema = true;
        assert!(!a.can_choose_drop());
        a.cinema = false;
        assert!(a.can_choose_drop());
        assert_eq!(a.drops.len(), 2);
        a.issued_size = [scene.width, scene.height];
        a.playing = true;
        push(&mut a, 4);
        assert!(a.poll_visible(&scene, 7).unwrap().is_ok());
        a.texture = Some(Context::default().load_texture(
            "test",
            ColorImage::filled([1, 1], Color32::BLACK),
            TextureOptions::LINEAR,
        ));
        assert_eq!(a.displayed_frame(&scene), Some(4));
        assert_eq!(a.displayed_frame(&identical), None);
        let mut resized = scene.clone();
        resized.width *= 2;
        assert_eq!(a.displayed_frame(&resized), None);
    }
    #[test]
    fn pending_undo_and_modal_clock() {
        let _guard = crate::gpu::test_adapter();
        let mut a = Studio::new().unwrap();
        a.page = Page::Activity;
        let original = a.scene.clone();
        a.scene.workflow = activity::from_text("A").unwrap();
        a.desk.log(original, &a.scene, false);
        let committed = a.scene.clone();
        a.pending = Some(activity::from_text("B").unwrap());
        a.stamp = Some(a.stamp());
        assert!(a.dirty());
        a.history(false);
        assert!(a.pending.is_none());
        assert_eq!(a.scene, committed);
        a.playing = true;
        a.picker.open = true;
        let mut h = Harness::builder()
            .with_size(vec2(1320., 810.))
            .with_context_setup(theme)
            .build_ui_state(|ui, a: &mut Studio| a.paint(ui), a);
        h.run();
        let time = h.state().time;
        h.state_mut().last = Some(Instant::now() - Duration::from_secs(5));
        h.step();
        assert_eq!(h.state().time, time);
    }
    #[test]
    fn capped_record_readiness() {
        let mut a = Studio::new().unwrap();
        a.preview_pixels = vec2(1600., 1000.);
        let ctx = Context::default();
        a.texture = Some(ctx.load_texture(
            "test",
            ColorImage::filled([1, 1], Color32::BLACK),
            Default::default(),
        ));
        a.presented = Some(a.resize_preview(a.render_scene(), 2048));
        a.displayed = Some((0, [a.scene.width, a.scene.height]));
        assert!(a.camera_ready());
        a.time = 1.;
        assert!(!a.camera_ready());
        a.playing = true;
        assert!(a.camera_ready());
        a.scene.seed += 1;
        assert!(!a.camera_ready());
    }
    #[test]
    fn record_from_focus_shows_review() {
        let mut a = Studio::new().unwrap();
        a.desk.focus = true;
        a.begin_take(false);
        assert!(a.take.is_some() && !a.desk.focus);
    }
    #[test]
    fn escape_leaves_animate_behind_modal() {
        let _guard = crate::gpu::test_adapter();
        let mut a = Studio::new().unwrap();
        a.navigate(Page::Animate);
        a.desk.key_origin = Some((Page::Shape, 0));
        a.desk.focus = true;
        let mut h = Harness::builder()
            .with_size(vec2(1320., 810.))
            .with_context_setup(theme)
            .build_ui_state(|ui, a: &mut Studio| a.paint(ui), a);
        h.run();
        h.key_press(Key::Escape);
        h.run();
        assert!(!h.state().desk.focus && h.state().desk.key_origin.is_some());
        h.state_mut().confirm = Some(Action::Exit);
        h.run();
        h.key_press(Key::Escape);
        h.run();
        assert!(h.state().confirm.is_none() && h.state().desk.key_origin.is_some());
        h.key_press(Key::Escape);
        h.run();
        assert!(h.state().desk.key_origin.is_none());
    }
    #[test]
    fn physical_preview_size_and_budget() {
        let mut a = Studio::new().unwrap();
        let original = a.scene.clone();
        let dims = |s: Scene| (s.width, s.height);
        a.preview_pixels = vec2(1600., 1000.);
        assert_eq!(dims(a.preview_scene()), (3200, 1800));
        assert_eq!(dims(a.resize_preview(original.clone(), 2048)), (2048, 1152));
        a.playing = true;
        assert_eq!(dims(a.preview_scene()), (1600, 900));
        a.preview_pixels = vec2(3840., 2160.);
        assert_eq!(dims(a.preview_scene()), (3840, 2160));
        a.desk.adaptive = true;
        a.desk.limit = 640;
        assert_eq!(dims(a.preview_scene()), (640, 360));
        a.playing = false;
        assert_eq!(dims(a.preview_scene()), (3840, 2160));
        a.preview_pixels = vec2(7680., 4320.);
        assert_eq!(dims(a.preview_scene()), (4096, 2304));
        assert_eq!(a.scene, original);
        a.scene.width = 360;
        a.scene.height = 640;
        a.preview_pixels = vec2(1500., 1280.);
        assert_eq!(dims(a.preview_scene()), (1440, 2560));
    }
    #[test]
    fn start_paused_and_keep_launch_preference() {
        let mut studio = Studio::new().unwrap();
        assert!(!studio.playing && !studio.prefs.autoplay());
        studio.advance_clock(15.);
        assert_eq!(studio.frame(), 0);
        studio.toggle_playback();
        studio.advance_clock(1.);
        assert_eq!(studio.frame(), 30);
        assert!(!studio.prefs.autoplay());
        studio.toggle_playback();
        studio.advance_clock(7.);
        assert_eq!(studio.frame(), 30);
        let mut prefs: Preferences = serde_json::from_str("{}").unwrap();
        assert!(!prefs.autoplay());
        prefs.paused = false;
        let mut saved: Preferences =
            serde_json::from_slice(&serde_json::to_vec(&prefs).unwrap()).unwrap();
        assert!(saved.autoplay());
        saved.reduced = true;
        assert!(!saved.autoplay());
    }
    #[test]
    fn cinema_escape_during_job_and_cancel_hidden_capture() {
        let mut a = Studio::new().unwrap();
        a.playing = false;
        let (_tx, rx) = mpsc::channel();
        a.job = Some(Job {
            cancellable: true,
            rx,
            progress: Arc::new(AtomicU32::new(0)),
            cancel: Arc::new(AtomicBool::new(false)),
            total: 1,
            label: "Test",
        });
        a.cinema = true;
        let mut h = Harness::builder()
            .with_size(vec2(1100., 740.))
            .with_context_setup(theme)
            .build_ui_state(|ui, a: &mut Studio| a.paint(ui), a);
        h.key_press(Key::Escape);
        h.step();
        assert!(!h.state().cinema);
        assert!(h.state().job.is_some());
        let a = h.state_mut();
        a.job = None;
        a.capture = Some(0);
        a.page = Page::Shortcuts;
        a.desk.focus = true;
        h.step();
        assert!(h.state().capture.is_none());
    }
    #[test]
    fn committed_export_survives_late_cancel() {
        let mut studio = Studio::new().unwrap();
        let (tx, rx) = mpsc::channel();
        tx.send(Ok(ResultKind::Saved("done.mp4".into()))).unwrap();
        studio.job = Some(Job {
            cancellable: true,
            rx,
            progress: Arc::new(AtomicU32::new(1)),
            cancel: Arc::new(AtomicBool::new(true)),
            total: 1,
            label: "Test",
        });
        studio.poll(&Context::default());
        assert_eq!(studio.note, "Saved done.mp4");
    }
    #[test]
    fn record_camera_and_replay() {
        let _adapter = crate::gpu::test_adapter();
        let mut studio = Studio::new().unwrap();
        studio.countdown = false;
        studio.begin_take(false);
        studio.time = 9.;
        studio.scene.camera.view = [60., -10., 1.4];
        studio.record_view(false);
        studio.time = 34.;
        studio.record_view(true);
        studio.keep_take();
        assert!(studio.take.is_none());
        assert!(studio.scene.camera.replay);
        let saved = serde_json::to_vec(&studio.scene).unwrap();
        let s: Scene = serde_json::from_slice(&saved).unwrap();
        s.validate().unwrap();
        assert_eq!(s.camera.recorded(0.25), [60., -10., 1.4]);
        let mut r = Renderer::new().unwrap();
        let frame = r.draw(&s, 270).unwrap();
        assert!(frame == r.draw(&s, 270 + s.count()).unwrap());
        assert!(frame != r.draw(&Scene::default(), 270).unwrap());
    }

    #[test]
    fn draft_discard_review_and_retime() {
        let mut a = Studio::new().unwrap();
        a.scene = export::load(std::path::Path::new("examples/Camera-Path.json")).unwrap();
        a.countdown = false;
        a.playing = false;
        a.time = a.scene.period() / 3.;
        let original = a.scene.clone();
        let start = a.time;
        for t in [0.4, 0.98] {
            a.begin_take(false);
            a.scene.camera.view[0] = 73.;
            a.advance_clock(a.scene.period() * t);
            a.record_view(false);
            a.discard_take();
            assert_eq!(a.scene, original);
            assert!(!a.playing);
            assert_eq!(a.time, start);
        }
        a.scene.width += 1;
        a.begin_take(false);
        assert!(a.take.is_none());
        a.scene.width -= 1;
        let before = a.scene.period();
        a.scene.speed *= 2.;
        a.retime(before);
        assert!((a.time / a.scene.period() - 1. / 3.).abs() < 1e-8);
        a.looping = false;
        a.seek_frame(a.scene.count() - 1);
        a.toggle_playback();
        assert_eq!(a.frame(), 0);
        a.advance_clock(1.25);
        assert_eq!(a.time, 1.25);
        for f in 0..a.scene.count() {
            a.seek_frame(f);
            assert_eq!(a.frame(), f);
        }
    }
    #[test]
    fn failed_load_and_import_preserve_current_scene() {
        let ctx = Context::default();
        let mut a = Studio::new().unwrap();
        a.scene.twist = 33;
        a.request(&ctx, Action::Open("Cargo.toml".into()));
        assert!(a.confirm.is_some());
        a.confirm = None;
        a.open(&ctx, "Cargo.toml".into());
        let poll = |a: &mut Studio| {
            for _ in 0..200 {
                a.poll(&ctx);
                if a.job.is_none() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            panic!("worker timeout")
        };
        poll(&mut a);
        assert!(a.error);
        assert_eq!(a.scene.twist, 33);
        assert!(a.dirty());
        a.pending = Some(Workflow::default());
        a.stamp = Some(a.stamp());
        a.opt.ignore = true;
        assert!(a.stamp.as_ref() != Some(&a.stamp()));
        a.import(&ctx, |_, _| Err("Failed comparison".into()));
        poll(&mut a);
        assert!(a.pending.is_some());
        assert!(a.stale_import());
        assert!(a.error);
    }
    #[test]
    fn code_preview_matches_applied_scene_and_discards_cleanly() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("main.rs"), "fn main(){go()} fn go(){}").unwrap();
        let mut app = Studio::new().unwrap();
        app.page = Page::Activity;
        app.preview_pixels = vec2(800., 450.);
        let original = app.preview_scene();
        app.stamp = Some(app.stamp());
        app.pending = Some(crate::activity::scan(dir.path()).unwrap());
        let preview = app.preview_scene();
        assert_eq!(preview.mode, Mode::Architectural);
        assert!(preview.live.dependencies);
        assert!(preview.visual.auto_frame);
        assert!(!original.visual.auto_frame);
        let mut manual = preview.clone();
        manual.visual.auto_frame = false;
        Studio::map_import(&mut manual, preview.workflow.clone(), true);
        assert!(!manual.visual.auto_frame);
        assert_ne!(preview.layout(0.).knots, original.layout(0.).knots);
        let project = app.pending.take().unwrap();
        assert_eq!(app.preview_scene(), original);
        app.apply_workflow(project);
        assert_eq!(app.preview_scene(), preview);
    }
    #[test]
    fn pending_project_export_matches_visible_frame() {
        let _guard = crate::gpu::test_adapter();
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("lib.rs"),
            "fn entry(){dispatch()} fn dispatch(){}",
        )
        .unwrap();
        let mut app = Studio::new().unwrap();
        app.scene.width = 640;
        app.scene.height = 360;
        app.scene.seconds = 1;
        app.scene.fps = 12;
        app.time = 0.5;
        app.playing = false;
        app.preview_pixels = vec2(320., 180.);
        app.page = Page::Activity;
        app.source_tab = 1;
        app.url = "https://github.com/demo/test".into();
        app.stamp = Some(app.stamp());
        app.pending = Some(crate::activity::scan(dir.path()).unwrap());
        let original = app.scene.clone();
        let snapshot = app.render_scene();
        assert_ne!(snapshot, original);
        assert_eq!(app.preview_scene(), snapshot);
        let mut r = Renderer::new().unwrap();
        let frame = app.frame();
        assert_ne!(frame, 0);
        let expected = r.draw_preview(&app.preview_scene(), frame).unwrap();
        assert_ne!(expected, r.draw_preview(&original, frame).unwrap());
        let path = dir.path().join("preview.png");
        export::still(&path, &snapshot, &mut r, frame, &AtomicBool::new(false)).unwrap();
        assert_eq!(image::open(path).unwrap().into_rgba8().as_raw(), &expected);
        if let Some(folder) = std::env::var_os("CT_EXPORT_CHECK") {
            let folder = PathBuf::from(folder);
            export::movie(
                &folder.join("pending.mp4"),
                &snapshot,
                &mut r,
                |_| true,
                &AtomicBool::new(false),
            )
            .unwrap();
            for i in 0..snapshot.count() {
                std::fs::write(
                    folder.join(format!("preview-{i}.rgba")),
                    r.draw_preview(&app.preview_scene(), i).unwrap(),
                )
                .unwrap();
            }
        }
        app.preview_pixels = vec2(160., 90.);
        for page in [Page::Activity, Page::Output, Page::Queue] {
            app.page = page;
            assert_eq!(app.render_scene(), snapshot);
            assert_eq!(app.preview_scene().width, 320);
            assert_eq!(app.preview_scene().workflow, snapshot.workflow);
        }
        app.url.push('2');
        assert!(app.stale_import());
        assert_eq!(app.render_scene(), snapshot);
        app.edit_import();
        assert_eq!(app.page, Page::Activity);
        assert_eq!(app.scene, original);
        app.url.pop();
        app.pending = None;
        assert_eq!(app.render_scene(), original);
        assert_eq!(app.scene, original);
    }
    #[test]
    fn editing_a_preview_keeps_the_import_and_current_counts() {
        let _guard = crate::gpu::test_adapter();
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("main.rs"),
            "fn main(){dispatch()} fn dispatch(){}",
        )
        .unwrap();
        let mut app = Studio::new().unwrap();
        app.page = Page::Activity;
        app.playing = false;
        app.time = 3.25;
        app.scene.twist = 17;
        let original = app.scene.clone();
        app.source_tab = 1;
        app.url = "https://github.com/demo/test".into();
        app.stamp = Some(app.stamp());
        app.pending = Some(crate::activity::scan(dir.path()).unwrap());
        let preview = app.render_scene();
        assert_ne!(preview.counts(), original.counts());
        let mut h = Harness::builder()
            .with_size(vec2(1320., 810.))
            .with_context_setup(theme)
            .with_accessibility_check(true)
            .build_ui_state(|ui, a: &mut Studio| a.paint(ui), app);
        h.run();
        h.get_by_label("Library").click();
        h.run();
        assert!(h.state().pending.is_some());
        assert_eq!(h.state().scene, original);
        h.get_by_label("Shape").click();
        h.run();
        assert_eq!(h.state().page, Page::Shape);
        assert!(h.state().pending.is_none());
        assert_eq!(h.state().scene, preview);
        assert_eq!(h.state().time, 3.25);
        h.get_by_label("Undo").click();
        h.run();
        assert_eq!(h.state().scene, original);
        h.get_by_label("Redo").click();
        h.run();
        assert_eq!(h.state().scene, preview);
        h.get_by_label("Size weave from project").click();
        h.run();
        assert!(!h.state().scene.auto_detail);
        assert_eq!(h.state().scene.counts(), preview.counts());
        h.get_by_label("Light").click();
        h.run();
        h.get_by_label("Violet Mint").click();
        h.run();
        let edited = h.state().scene.clone();
        assert_ne!(edited.palette, preview.palette);
        assert_eq!(edited.workflow, preview.workflow);
        for tab in ["Motion", "Output", "Activity", "Animate", "Shape"] {
            h.get_by_label(tab).click();
            h.run();
            assert_eq!(h.state().render_scene(), edited, "{tab}");
        }
        let file = dir.path().join("edited.json");
        export::save(&file, &edited).unwrap();
        assert_eq!(export::load(&file).unwrap(), edited);
    }
    #[test]
    fn scaled_controls_and_camera_keys() {
        let _adapter = crate::gpu::test_adapter();
        for scale in [1., 1.5, 2.] {
            let mut studio = Studio::new().unwrap();
            studio.playing = false;
            studio.page = Page::Motion;
            studio.scene.auto_motion = 3.4;
            let mut h = Harness::builder()
                .with_size(vec2(1100., 740.))
                .with_pixels_per_point(scale)
                .with_context_setup(theme)
                .with_accessibility_check(true)
                .build_ui_state(|ui, a: &mut Studio| a.paint(ui), studio);
            h.run();
            for mute in [true, false] {
                h.get_by_label("Automate motion").click();
                h.run();
                assert_eq!(h.state().scene.mute_motion, mute);
                assert_eq!(h.state().scene.auto_motion, 3.4);
            }
            h.get_by_label("Camera view").click();
            h.run();
            h.get_by_label("Keyframes and easing").click();
            h.run();
            h.get_by_label("Add key at playhead").click();
            h.run();
            assert_eq!(h.state().scene.camera.path.len(), 1);
            h.get_by_label("Linear").click();
            h.run();
            assert_eq!(h.state().scene.camera.ease, crate::camera::Ease::Linear);
            h.get_by_label("Output").click();
            h.run();
            h.get_by_label("Render checks and estimates").scroll_to_me();
            h.run();
            h.get_by_label("Render checks and estimates").click();
            h.run();
            h.get_by_label("Compare ends");
            h.state_mut().confirm = Some(Action::Exit);
            h.run();
            h.get_by_label("Cancel").click();
            h.run();
            assert!(h.state().confirm.is_none());
            assert!(h.state().dirty());
        }
    }
    #[test]
    fn stale_ide_and_wrong_origin_cannot_reload() {
        let mut a = Studio::new().unwrap();
        a.source_tab = 4;
        let stamp = a.stamp();
        a.opt.ignore = true;
        assert!(stamp != a.stamp());
        a.source_tab = 1;
        a.url = "https://github.com/sample/a".into();
        let git = a.stamp();
        a.opt.branch = "main".into();
        assert!(git.matches_origin(&a));
        a.url.push('b');
        assert!(!git.matches_origin(&a));
        a.source_tab = 0;
        a.local_path = Some("folder".into());
        assert!(!git.matches_origin(&a));
        let local = a.stamp();
        a.source_tab = 1;
        assert!(!local.matches_origin(&a));
    }
    #[test]
    fn pending_fps_edit_protects_save_and_capture() {
        let mut a = Studio::new().unwrap();
        a.rate_error = Some("Invalid rate".into());
        assert!(a.dirty());
        a.begin_take(false);
        assert!(a.take.is_none());
        a.save_scene(&Context::default(), Some(Action::Exit));
        assert!(a.confirm.is_some() && a.job.is_none() && !a.committed_exit);
    }
    #[test]
    fn picture_scene_can_load_while_the_editor_processes_input() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("picture.bmp");
        image::RgbImage::new(3840, 2160).save(&path).unwrap();
        let scene = Scene {
            picture: Some(crate::Picture::load(&path).unwrap()),
            background: crate::Background::Picture,
            ..Default::default()
        };
        let saved = tmp.path().join("scene.json");
        export::save(&saved, &scene).unwrap();
        let ctx = Context::default();
        let mut a = Studio::new().unwrap();
        a.open(&ctx, saved);
        assert!(a.job.is_some());
        assert!(a.scene.picture.is_none());
        a.seek_frame(17);
        assert_eq!(a.frame(), 17);
        let started = Instant::now();
        while a.job.is_some() {
            assert!(started.elapsed() < Duration::from_secs(30));
            a.poll(&ctx);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(a.scene, scene);
        assert!(!a.dirty());
    }
    #[test]
    fn inspector_scroll_left_edge() {
        let _adapter = crate::gpu::test_adapter();
        let mut h = Harness::builder()
            .with_size(vec2(380., 360.))
            .with_context_setup(theme)
            .wgpu()
            .build_ui_state(
                |ui, top: &mut f32| {
                    Frame::new()
                        .fill(PANEL)
                        .inner_margin(Margin::symmetric(10, 5))
                        .show(ui, |ui| {
                            ui.add_enabled_ui(true, |ui| {
                                inspector_scroll(ui, Page::Shape, |ui| {
                                    *top = ui.cursor().top();
                                    for i in 0..45 {
                                        ui.label(format!("Setting {i}"));
                                    }
                                })
                            });
                        });
                },
                0.,
            );
        h.run();
        let initial = *h.state();
        let start = pos2(13., 30.);
        h.hover_at(start);
        h.run();
        let pixels = h.render().unwrap();
        let at = |x: u32| pixels[(x, 30)][0];
        assert!(at(13) > at(9) && at(13) < 160 && at(13) > at(16));
        h.drag_at(start);
        h.step();
        let end = pos2(13., 170.);
        h.hover_at(end);
        h.run_steps(3);
        h.drop_at(end);
        h.run();
        assert!(*h.state() < initial - 100.);
        let click = pos2(13., 30.);
        h.hover_at(click);
        h.step();
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        h.input_mut()
            .events
            .extend([button(click, true), button(click, false)]);
        h.run();
        assert!((*h.state() - initial).abs() < 1., "quick click");
        h.drag_at(start);
        h.step();
        h.input_mut()
            .events
            .extend([Event::PointerMoved(end), button(end, false)]);
        h.run();
        assert!(*h.state() < initial - 100., "fast release");
        let old = *h.state();
        h.event(Event::MouseWheel {
            source: MouseWheelSource::Unknown,
            phase: TouchPhase::Move,
            unit: MouseWheelUnit::Point,
            delta: vec2(0., 60.),
            modifiers: Modifiers::NONE,
        });
        h.run_steps(6);
        assert!(*h.state() > old, "wheel on thumb");
    }
    #[test]
    fn split_workspace() {
        let _adapter = crate::gpu::test_adapter();
        let mut h = Harness::builder()
            .with_max_steps(10)
            .with_size(vec2(1920., 1080.))
            .with_theme(Theme::Dark)
            .with_context_setup(theme)
            .with_accessibility_check(true)
            .wgpu()
            .build_ui_state(|ui, a: &mut Studio| a.paint(ui), Studio::new().unwrap());
        h.run();
        assert!(h.state().window_title.contains("Untitled"));
        assert!(h.query_by_label_contains("Open scene").is_none());
        assert!(h.get_by_label("Shape").rect().right() < h.get_by_label("Play").rect().left());
        assert!(h.get_by_label("Motion").rect().left() > h.get_by_label("Play").rect().right());
        if let Some(dir) = std::env::var_os("CODETHREAD_TEST_IMAGES") {
            let mut png = png::Encoder::new(
                std::fs::File::create(PathBuf::from(dir).join("workspace.png")).unwrap(),
                1920,
                1080,
            );
            png.set_color(png::ColorType::Rgba);
            png.write_header()
                .unwrap()
                .write_image_data(&h.render().unwrap())
                .unwrap();
        }
        h.get_by_label("File").click();
        h.run();
        h.get_by_label_contains("Open scene");
        h.get_by_label_contains("Save as");
        h.get_by_label_contains("Ctrl+I").click();
        h.run();
        assert_eq!(h.state().page, Page::Activity);
        h.get_by_label("Light").click();
        h.run();
        h.get_by_label("Animate").click();
        h.run();
        h.get_by_label("Colour sets");
        h.get_by_label("Motion director");
        h.get_by_label("Window").click();
        h.run();
        h.get_by_label("Use one inspector").click();
        h.run();
        assert!(h.state().prefs.single_inspector);
        assert!(h.get_by_label("Shape").rect().right() < h.get_by_label("Play").rect().left());
    }
    #[test]
    fn compact_editor() {
        let _adapter = crate::gpu::test_adapter();
        let mut studio = Studio::new().unwrap();
        studio.playing = false;
        studio.page = Page::Activity;
        studio.source_tab = 2;
        studio.text = "Long line of input\n".repeat(2500);
        let mut h = Harness::builder()
            .with_size(vec2(920., 595.))
            .with_theme(Theme::Dark)
            .with_context_setup(theme)
            .with_accessibility_check(true)
            .wgpu()
            .build_ui_state(|ui, a: &mut Studio| a.paint(ui), studio);
        h.run();
        h.get_by_label("Analyse text");
        if let Some(dir) = std::env::var_os("CODETHREAD_TEST_IMAGES") {
            let mut png = png::Encoder::new(
                std::fs::File::create(PathBuf::from(dir).join("compact.png")).unwrap(),
                920,
                595,
            );
            png.set_color(png::ColorType::Rgba);
            png.write_header()
                .unwrap()
                .write_image_data(&h.render().unwrap())
                .unwrap();
        }
        h.get_by_label("Motion").click();
        h.run();
        h.get_by_label("Camera view").click();
        h.run();
        h.state_mut().scene.width = 1921;
        h.run();
        assert!(h.state().texture.is_some());
        h.get_by_label("Record camera").click();
        h.run();
        assert!(h.state().take.is_none());
    }
    #[test]
    fn editor() {
        let _adapter = crate::gpu::test_adapter();
        let studio = Studio::new().unwrap();
        let mut h = Harness::builder()
            // Randomising the complete scene can require several asynchronous GPU passes.
            .with_max_steps(48)
            .with_size(vec2(1320., 810.))
            .with_theme(Theme::Dark)
            .with_context_setup(theme)
            .with_accessibility_check(true)
            .wgpu()
            .build_ui_state(|ui, app: &mut Studio| app.paint(ui), studio);
        h.run();
        assert_eq!(h.state().frame(), 0);
        assert!(h.state().texture.is_some());
        assert!(!h.state().playing);
        assert_eq!(h.state().cache.as_ref().unwrap().1, 0);
        let master = h.state().scene.clone();
        h.get_by_label("Random seed").click();
        h.run();
        let mut expected = master.clone();
        expected.seed = h.state().scene.seed;
        assert_ne!(expected.seed, master.seed);
        assert_eq!(expected, h.state().scene);
        h.get_by_label("Reset seed").click();
        h.run();
        assert_eq!(master, h.state().scene);
        h.get_by_label("Lock all").click();
        h.run();
        h.get_by_label("Randomise Filaments").click();
        h.run();
        let mut rolled = master.clone();
        rolled.filaments = h.state().scene.filaments;
        assert_ne!(master.filaments, rolled.filaments);
        assert_eq!(h.state().scene, rolled);
        assert!(h.state().prefs.locks.all_locked());
        h.get_by_label("Undo").focus();
        h.run();
        h.key_press(Key::Enter);
        h.run();
        assert_eq!(h.state().scene, master);
        h.get_by_label("Redo").focus();
        h.run();
        h.key_press(Key::Enter);
        h.run();
        assert_eq!(h.state().scene, rolled);
        h.get_by_label("Undo").click();
        h.run();
        h.get_by_label("Unlock Seed").click();
        h.run();
        h.get_by_label("Randomise all").click();
        h.run();
        let mut only_seed = master.clone();
        only_seed.seed = h.state().scene.seed;
        assert_ne!(only_seed.seed, master.seed);
        assert_eq!(h.state().scene, only_seed);
        h.get_by_label("Undo").click();
        h.run();
        assert_eq!(h.state().scene, master);
        h.get_by_label("Unlock all").click();
        h.run();
        h.get_by_label("Lock Filaments").click();
        h.run();
        h.get_by_label("Randomise all").click();
        h.run();
        let variation = h.state().scene.clone();
        if let Some(dir) = std::env::var_os("CODETHREAD_TEST_IMAGES") {
            let mut png = png::Encoder::new(
                std::fs::File::create(PathBuf::from(dir).join("variation.png")).unwrap(),
                1320,
                810,
            );
            png.set_color(png::ColorType::Rgba);
            png.write_header()
                .unwrap()
                .write_image_data(&h.render().unwrap())
                .unwrap();
        }
        assert_eq!(variation.filaments, master.filaments);
        h.get_by_label("Unlock Filaments").click();
        h.run();
        assert_ne!(variation.seed, master.seed);
        assert_ne!(variation.knots, master.knots);
        assert_eq!(variation.palette[0], master.palette[0]);
        h.get_by_label("Undo").click();
        h.run();
        assert_eq!(h.state().scene, master);
        h.get_by_label("Redo").click();
        h.run();
        assert_eq!(h.state().scene, variation);
        h.get_by_label("Undo").click();
        h.run();
        h.get_by_label("Next frame").click();
        h.run();
        assert_eq!(h.state().frame(), 1);
        h.get_by_label("Previous frame").click();
        h.run();
        assert_eq!(h.state().frame(), 0);
        h.state_mut().preview_rate = 0.5;
        h.state_mut().toggle_playback();
        h.state_mut().advance_clock(2.);
        assert_eq!(h.state().time, 1.);
        h.state_mut().toggle_playback();
        h.state_mut().preview_rate = 1.;
        h.state_mut().time = 5.;
        h.get_by_label("Play").click();
        h.step();
        h.step();
        assert!(h.state().playing);
        h.get_by_label("Pause").click();
        h.run();
        let held = h.state().frame();
        assert!(held >= 150);
        h.step();
        assert_eq!(h.state().frame(), held);
        h.get_by_label("Play").click();
        h.step();
        h.step();
        h.get_by_label("Stop").click();
        h.run();
        assert!(!h.state().playing);
        assert_eq!(h.state().frame(), 0);
        h.state_mut().time = 5.;
        h.get_by_label("Restart").click();
        h.run();
        assert_eq!(h.state().frame(), 0);
        for (i, name) in [
            "Shape", "Light", "Activity", "Output", "Motion", "Animate", "Library", "Queue", "Find",
        ]
        .iter()
        .enumerate()
        {
            h.get_by_label(name).click();
            h.run();
            assert_eq!(h.state().page as usize, i);
            let im = h.render().unwrap();
            assert_eq!(im.dimensions(), (1320, 810));
            if let Some(dir) = std::env::var_os("CODETHREAD_TEST_IMAGES") {
                let mut png = png::Encoder::new(
                    std::fs::File::create(PathBuf::from(dir).join(format!("tab{i}.png"))).unwrap(),
                    1320,
                    810,
                );
                png.set_color(png::ColorType::Rgba);
                png.write_header().unwrap().write_image_data(&im).unwrap();
            }
        }
        h.get_by_label("Light").click();
        h.run();
        h.get_by_label("Violet Mint").click();
        h.run();
        let violet = crate::palettes::builtins()[1].colours;
        assert_eq!(h.state().scene.palette, violet);
        for (button, expect) in [
            ("Undo colour", Scene::default().palette),
            ("Redo colour", violet),
            ("Next", crate::palettes::builtins()[2].colours),
            ("Prev", violet),
        ] {
            h.get_by_label(button).click();
            h.run();
            assert_eq!(h.state().scene.palette, expect);
        }
        for image in ["sets", "edit"] {
            if image == "edit" {
                h.get_by_label("Edit colours").click();
                h.run();
            }
            if let Some(dir) = std::env::var_os("CODETHREAD_TEST_IMAGES") {
                let mut png = png::Encoder::new(
                    std::fs::File::create(PathBuf::from(dir).join(format!("{image}.png"))).unwrap(),
                    1320,
                    810,
                );
                png.set_color(png::ColorType::Rgba);
                png.write_header()
                    .unwrap()
                    .write_image_data(&h.render().unwrap())
                    .unwrap();
            }
        }
        h.query_all_by_value("#AB87FF").next().unwrap().click();
        h.run();
        h.input_mut()
            .events
            .push(egui::Event::Text("#DEFC9A".into()));
        h.run();
        h.key_press(Key::Enter);
        h.run();
        assert_eq!(h.state().scene.palette[1], [222, 252, 154]);
        h.get_by_label("Undo colour").click();
        h.run();
        assert_eq!(h.state().scene.palette, violet);
        h.get_by_label("Restore colours").click();
        h.run();
        assert_eq!(h.state().scene.palette, Scene::default().palette);
        h.get_by_label("Activity").click();
        h.run();
        h.get_by_label("IDEs").click();
        h.run();
        h.get_by_label("Copy Neovim setup");
        h.get_by_label("Add IDE").click();
        h.run();
        h.get_by_label("Buffer via stdin").click();
        h.run();
        h.get_by_label("Cancel").click();
        h.run();
        for pane in ["Git", "Text", "Trace", "Local"] {
            h.get_by_label(pane).click();
            h.run();
        }
        h.state_mut().scene.workflow = crate::activity::scan(std::path::Path::new("src")).unwrap();
        h.step();
        h.get_by_label("Architectural").click();
        h.run();
        assert_eq!(h.state().scene.mode, Mode::Architectural);
        h.get_by_label("Analysis details").click();
        h.run();
        if let Some(dir) = std::env::var_os("CODETHREAD_TEST_IMAGES") {
            let mut png = png::Encoder::new(
                std::fs::File::create(PathBuf::from(dir).join("project.png")).unwrap(),
                1320,
                810,
            );
            png.set_color(png::ColorType::Rgba);
            png.write_header()
                .unwrap()
                .write_image_data(&h.render().unwrap())
                .unwrap();
        }
        h.get_by_label("Light").click();
        h.run();
        h.get_by_label("Colour sets").click();
        h.run();
        h.get_by_label("Violet Mint").click();
        h.run();
        assert_eq!(h.state().scene.palette, violet);
        h.get_by_label("Reset").click();
        h.run();
        assert_eq!(h.state().scene.mode, Mode::Architectural);
        assert_eq!(h.state().scene.palette, Scene::default().palette);
        h.state_mut().countdown = false;
        h.get_by_label("Motion").click();
        h.run();
        h.get_by_label("Camera view").click();
        h.run();
        h.get_by_label("Automate camera").click();
        h.run();
        assert!(h.state().scene.camera.automate);
        h.get_by_label("Record camera").click();
        h.step();
        h.step();
        assert!(h.state().take.is_some());
        h.get_by_label("Stop and review").click();
        h.step();
        h.state_mut().playing = false;
        h.run();
        assert!(h.state().scene.camera.replay);
        h.get_by_label("Keep take").click();
        h.run();
        let before = h.state().scene.camera.clone();
        h.get_by_label("Shape").click();
        h.run();
        h.get_by_label("Angular").click();
        h.run();
        h.get_by_label("Reset").click();
        h.run();
        assert_eq!(h.state().scene.square, Scene::default().square);
        assert_eq!(h.state().scene.camera, before);
        h.get_by_label("Undo").click();
        h.run();
        assert_eq!(h.state().scene.square, 0.4);
        h.get_by_label("Redo").click();
        h.run();
        assert_eq!(h.state().scene.square, Scene::default().square);
        assert_eq!(h.state().scene.camera, before);
        h.get_by_label("Motion").click();
        h.run();
        h.get_by_label("Reset").click();
        h.run();
        assert_eq!(h.state().scene.camera, crate::camera::Camera::default());
        h.get_by_label("Shape").click();
        h.run();
        h.get_by_label("Angular").click();
        h.run();
        assert_eq!(h.state().scene.square, 0.4);
        h.get_by_label("Light").click();
        h.run();
        h.get_by_label("Transparent").click();
        h.run();
        assert_eq!(h.state().scene.background, crate::Background::Transparent);
        h.get_by_label("Export MOV");
        h.get_by_label("Solid").click();
        h.run();
        h.get_by_label("Export MP4");
        h.get_by_label("Output").click();
        h.run();
        h.get_by_label("16K").click();
        h.run();
        assert_eq!(h.state().scene.width, 15360);
        h.get_by_label("Reset").click();
        h.run();
        assert_eq!(h.state().scene.width, Scene::default().width);
        h.get_by_label("Undo").click();
        h.run();
        assert_eq!(h.state().scene.width, 15360);
        h.get_by_label("1080p").click();
        h.run();
        h.get_by_label("Loop").click();
        h.run();
        assert!(!h.state().looping);
        h.get_by_label("Activity").click();
        h.run();
        let trace =
            project::trace(std::path::Path::new("examples/sample-trace.json"), || false).unwrap();
        h.state_mut().stamp = Some(h.state().stamp());
        h.state_mut().pending = Some(trace);
        h.run();
        h.get_by_label("Use project").click();
        h.run();
        assert_eq!(h.state().scene.mode, Mode::Execution);
        h.get_by_label("Event inspector").click();
        h.run();
        assert!(h.state().inspect);
        h.get_by_label("Next event").click();
        h.run();
        assert_eq!(h.state().selected_event, 1);
        if let Some(dir) = std::env::var_os("CODETHREAD_TEST_IMAGES") {
            let mut png = png::Encoder::new(
                std::fs::File::create(PathBuf::from(dir).join("inspector.png")).unwrap(),
                1320,
                810,
            );
            png.set_color(png::ColorType::Rgba);
            png.write_header()
                .unwrap()
                .write_image_data(&h.render().unwrap())
                .unwrap();
        }
        h.state_mut().cinema = true;
        h.step();
        assert!(h.query_by_label("Export MP4").is_none());
    }
}

#[test]
fn suspended_import_discard_reissues_preview() {
    let _guard = crate::gpu::test_adapter();
    let mut app = Studio::new().unwrap();
    app.playing = false;
    app.desk.suspend = true;
    let ctx = Context::default();
    let render = |app: &mut Studio, focused: bool| {
        let _ = ctx.run_ui(
            RawInput {
                focused,
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(480., 270.))),
                ..Default::default()
            },
            |ui| app.preview(ui),
        );
    };
    render(&mut app, true);
    assert!(app.texture.is_some());
    app.stamp = Some(app.stamp());
    app.pending = Some(crate::activity::from_text("new project").unwrap());
    render(&mut app, false);
    assert!(app.texture.is_none() && app.cache.is_none());
    app.discard_import();
    render(&mut app, true);
    assert!(app.texture.is_some());
    app.page = Page::Library;
    app.desk.compare = true;
    app.pending = Some(crate::activity::from_text("a third project").unwrap());
    render(&mut app, true);
    assert!(app.displayed_frame(&app.render_scene()).is_some());
}
#[test]
fn pins_follow_edits_only_in_same_editor_document() {
    let source = |id: &str, code: &str| {
        let mut w = crate::activity::from_buffer(code, "buffer.rs").unwrap();
        Arc::make_mut(&mut w.profile).local.editor_document = Some(id.to_string());
        w
    };
    let mut s = Scene::default();
    let code = "fn main(){}\n";
    Studio::map_import(&mut s, source("a", code), false);
    assert_eq!(s.mode, Mode::Architectural);
    s.finish.labels.enabled = true;
    s.finish.labels.source = s.workflow.fingerprint;
    for function in [None, Some(0)] {
        s.finish.labels.pins.push(crate::finish::Pin {
            module: 0,
            function,
            caption: "Internal A".into(),
            detail: "Detail A".into(),
            side: 0,
            offset: 0.,
        });
    }
    Studio::map_import(&mut s, source("a", "\nfn main(){}\n"), true);
    assert_eq!(s.finish.labels.pins.len(), 2);
    Studio::map_import(&mut s, source("b", "\nfn main(){}\n"), true);
    assert!(s.finish.labels.pins.is_empty());
    assert_eq!(s.finish.labels.unresolved.len(), 2);
    s.validate().unwrap();
}
