use eframe::egui::{self, IconData};

pub fn window_icon() -> Result<IconData, String> {
    eframe::icon_data::from_png_bytes(include_bytes!("../assets/CodeThread.png"))
        .map_err(|e| e.to_string())
}

pub fn logo(ctx: &egui::Context) -> egui::TextureHandle {
    let image =
        eframe::icon_data::from_png_bytes(include_bytes!(concat!(env!("OUT_DIR"), "/logo.png")))
            .expect("Build-generated CodeThread wordmark");
    ctx.load_texture(
        "CodeThread",
        egui::ColorImage::from_rgba_unmultiplied(
            [image.width as usize, image.height as usize],
            &image.rgba,
        ),
        egui::TextureOptions::LINEAR,
    )
}

#[cfg(windows)]
#[path = "tray_skin.rs"]
mod tray_skin;
#[cfg(windows)]
pub mod tray {
    use super::tray_skin::Skin;
    use eframe::egui::{Context, ViewportCommand};
    use std::sync::{Arc, mpsc};
    use tray_icon::{
        Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
        menu::{CheckMenuItem, ContextMenu, Menu, MenuEvent, MenuItem},
    };

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) enum Action {
        Show,
        Library,
        Queue,
        Shortcuts,
        Updates,
        Daily,
        Exit,
    }

    pub(super) const ITEMS: &[(Action, &str, &str)] = &[
        (Action::Show, "show", "Show CodeThread"),
        (Action::Library, "library", "Scene library"),
        (Action::Queue, "queue", "Export queue"),
        (Action::Shortcuts, "keys", "Keyboard shortcuts"),
        (Action::Updates, "updates", "Check for updates"),
        (Action::Daily, "daily", "Check daily"),
        (Action::Exit, "exit", "Exit CodeThread"),
    ];

    struct Sender {
        tx: mpsc::Sender<Action>,
        ctx: Context,
    }
    impl Sender {
        fn send(&self, action: Action) {
            if self.tx.send(action).is_ok() {
                self.ctx.request_repaint();
            }
        }
    }

    pub struct Tray {
        _skin: Option<Skin>,
        daily: CheckMenuItem,
        _icon: TrayIcon,
        _sender: Arc<Sender>,
        rx: mpsc::Receiver<Action>,
    }

    impl Tray {
        pub fn new(ctx: &Context) -> Result<Self, Box<dyn std::error::Error>> {
            let menu = Menu::new();
            let mut daily = None;
            for &(action, id, label) in ITEMS {
                if action == Action::Daily {
                    let item = CheckMenuItem::with_id(id, label, true, false, None);
                    menu.append(&item)?;
                    daily = Some(item);
                } else {
                    menu.append(&MenuItem::with_id(id, label, true, None))?;
                }
            }
            let popup = menu.hpopupmenu();
            let icon = TrayIconBuilder::new()
                .with_icon(Icon::from_resource(1, None)?)
                .with_tooltip("CodeThread")
                .with_menu(Box::new(menu))
                .with_menu_on_left_click(false)
                .with_menu_on_right_click(true)
                .build()?;
            let skin = Skin::install(&icon, popup as _);
            let window = icon.window_handle() as usize;
            if skin.is_some() {
                icon.set_show_menu_on_right_click(false);
            }
            let (tx, rx) = mpsc::channel();
            let sender = Arc::new(Sender {
                tx,
                ctx: ctx.clone(),
            });
            // Process-wide callbacks must not keep the window or renderer alive.
            let click = Arc::downgrade(&sender);
            TrayIconEvent::set_event_handler(Some(move |event| {
                if let TrayIconEvent::Click {
                    button: MouseButton::Right,
                    button_state: MouseButtonState::Up,
                    position,
                    ..
                } = event
                    && click.upgrade().is_some()
                {
                    Skin::request(window, position.x as i32, position.y as i32);
                } else if let TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } = event
                    && let Some(s) = click.upgrade()
                {
                    s.send(Action::Show);
                }
            }));
            let menu_sender = Arc::downgrade(&sender);
            MenuEvent::set_event_handler(Some(Arc::new(move |event| {
                if let Some(s) = menu_sender.upgrade()
                    && let Some(&(action, _, _)) =
                        ITEMS.iter().find(|(_, id, _)| *id == event.id.as_ref())
                {
                    s.send(action);
                }
            })));
            Ok(Self {
                _skin: skin,
                daily: daily.ok_or("Missing daily updates command")?,
                _icon: icon,
                _sender: sender,
                rx,
            })
        }
        pub fn sync_daily(&self, enabled: bool) {
            if self.daily.is_checked() != enabled {
                self.daily.set_checked(enabled);
            }
        }
        pub fn dispatch(&self, ctx: &Context) -> Option<Action> {
            dispatch_actions(ctx, self.rx.try_iter())
        }
    }

    fn dispatch_actions(ctx: &Context, actions: impl Iterator<Item = Action>) -> Option<Action> {
        let mut restore = None;
        for action in actions {
            match action {
                Action::Daily => restore = Some(action),
                Action::Exit => ctx.send_viewport_cmd(ViewportCommand::Close),
                _ => {
                    restore = Some(action);
                    ctx.send_viewport_cmd(ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(ViewportCommand::Focus);
                }
            }
        }
        restore
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        fn tray_actions_work_without_paint() {
            let ctx = Context::default();
            let output = ctx.run_logic(&Default::default(), |ctx| {
                assert_eq!(
                    dispatch_actions(ctx, [Action::Show].into_iter()),
                    Some(Action::Show)
                );
            });
            assert!(matches!(
                output.viewport_commands[&eframe::egui::ViewportId::ROOT].as_slice(),
                [
                    ViewportCommand::Visible(true),
                    ViewportCommand::Minimized(false),
                    ViewportCommand::Focus
                ]
            ));
            let output = ctx.run_logic(&Default::default(), |ctx| {
                assert_eq!(dispatch_actions(ctx, [Action::Exit].into_iter()), None);
            });
            assert!(matches!(
                output.viewport_commands[&eframe::egui::ViewportId::ROOT].as_slice(),
                [ViewportCommand::Close]
            ));
        }
        #[test]
        #[ignore = "Displays the native CodeThread tray menu for one second"]
        fn dark_popup() {
            use crate::brand::tray_skin::PAINTED;
            use std::sync::atomic::Ordering;
            use windows_sys::Win32::{
                Foundation::HWND,
                UI::WindowsAndMessaging::{EndMenu, KillTimer, SetTimer},
            };
            unsafe extern "system" fn dismiss(hwnd: HWND, _: u32, id: usize, _: u32) {
                unsafe {
                    KillTimer(hwnd, id);
                    EndMenu();
                }
            }
            let tray = Tray::new(&Context::default()).unwrap();
            assert!(tray._skin.is_some(), "Requires normal Windows contrast");
            PAINTED.store(0, Ordering::Relaxed);
            let hwnd = tray._icon.window_handle();
            let timer = unsafe { SetTimer(hwnd, 0x4354, 1000, Some(dismiss)) };
            assert_ne!(timer, 0);
            tray._skin.as_ref().unwrap().test_popup();
            unsafe {
                KillTimer(hwnd, timer);
            }
            assert_eq!(
                PAINTED.load(Ordering::Relaxed),
                (1 << ITEMS.len()) - 1,
                "Every command row should paint its icon and dark background"
            );
        }
        #[test]
        fn windows_icon_resources() {
            for px in [16, 20, 24, 32, 40, 48, 64, 128, 256] {
                Icon::from_resource(1, Some((px, px))).unwrap();
            }
        }
        #[test]
        #[ignore = "Requires an interactive Windows shell to register the notification icon"]
        fn shell_registration() {
            let tray = Tray::new(&Context::default()).unwrap();
            tray._icon.set_tooltip(Some("CodeThread")).unwrap();
            drop(tray);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn violet_mint() {
        let icon = window_icon().unwrap();
        assert_eq!((icon.width, icon.height), (512, 512));
        for color in [[171, 135, 255, 255], [73, 244, 193, 255], [0, 0, 0, 0]] {
            assert!(icon.rgba.as_chunks::<4>().0.contains(&color));
        }
        assert_eq!(logo(&egui::Context::default()).resolution(), [536, 128]);
    }
}
