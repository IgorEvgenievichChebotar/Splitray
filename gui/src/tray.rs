use crate::i18n::t;
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

pub enum TrayAction {
    Open,
    Toggle,
    Exit,
    Autostart(bool),
}

pub struct Tray {
    icon: TrayIcon,
    open: MenuItem,
    toggle: MenuItem,
    autostart_item: CheckMenuItem,
    exit: MenuItem,
    running: bool,
    autostart: bool,
}

impl Tray {
    pub fn new(running: bool, autostart: bool) -> Option<Self> {
        let open = MenuItem::new(t("Open Splitray"), true, None);
        let toggle = MenuItem::new(
            if running { t("Disconnect") } else { t("Connect") },
            true,
            None,
        );
        let autostart_item =
            CheckMenuItem::new(t("Start with Windows"), true, autostart, None);
        let exit = MenuItem::new(t("Exit"), true, None);
        let sep1 = PredefinedMenuItem::separator();
        let sep2 = PredefinedMenuItem::separator();

        let menu = Menu::new();
        menu.append_items(&[
            &open,
            &sep1,
            &toggle,
            &autostart_item,
            &sep2,
            &exit,
        ])
        .ok()?;

        let icon = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip(tooltip(running))
            .with_icon(make_icon(running))
            .with_menu_on_left_click(false)
            .build()
            .ok()?;

        Some(Self {
            icon,
            open,
            toggle,
            autostart_item,
            exit,
            running,
            autostart,
        })
    }

    pub fn poll(&self) -> Vec<TrayAction> {
        let mut actions = Vec::new();

        while let Ok(event) = TrayIconEvent::receiver().try_recv() {
            match event {
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } => actions.push(TrayAction::Open),
                TrayIconEvent::DoubleClick { .. } => actions.push(TrayAction::Open),
                _ => {}
            }
        }

        while let Ok(event) = MenuEvent::receiver().try_recv() {
            if &event.id == self.open.id() {
                actions.push(TrayAction::Open);
            } else if &event.id == self.toggle.id() {
                actions.push(TrayAction::Toggle);
            } else if &event.id == self.autostart_item.id() {
                actions.push(TrayAction::Autostart(self.autostart_item.is_checked()));
            } else if &event.id == self.exit.id() {
                actions.push(TrayAction::Exit);
            }
        }

        actions
    }

    pub fn refresh_labels(&mut self, running: bool, autostart: bool) {
        self.open.set_text(t("Open Splitray"));
        self.toggle
            .set_text(if running { t("Disconnect") } else { t("Connect") });
        self.autostart_item.set_text(t("Start with Windows"));
        self.exit.set_text(t("Exit"));
        self.autostart_item.set_checked(autostart);
        let _ = self.icon.set_tooltip(Some(tooltip(running)));
    }

    pub fn sync(&mut self, running: bool, autostart: bool) {
        if self.running == running && self.autostart == autostart {
            return;
        }
        self.running = running;
        self.autostart = autostart;
        self.toggle
            .set_text(if running { t("Disconnect") } else { t("Connect") });
        self.autostart_item.set_checked(autostart);
        let _ = self.icon.set_tooltip(Some(tooltip(running)));
        let _ = self.icon.set_icon(Some(make_icon(running)));
    }
}

fn tooltip(running: bool) -> &'static str {
    if running {
        t("Splitray — VPN on")
    } else {
        t("Splitray — VPN off")
    }
}

fn make_icon(running: bool) -> Icon {
    Icon::from_rgba(icon_rgba(32, running), 32, 32).expect("tray icon")
}

/// Simple icon: a circle split diagonally into cyan and violet halves.
/// The disabled state uses grey shades.
pub fn icon_rgba(size: u32, running: bool) -> Vec<u8> {
    let mut data = vec![0u8; (size * size * 4) as usize];
    let c = (size as f32 - 1.0) / 2.0;
    let radius = size as f32 * 0.46;
    let (left, right) = if running {
        ((34u8, 211u8, 238u8), (139u8, 92u8, 246u8))
    } else {
        ((100u8, 116u8, 139u8), (71u8, 85u8, 105u8))
    };

    for y in 0..size {
        for x in 0..size {
            let fx = x as f32;
            let fy = y as f32;
            let dx = fx - c;
            let dy = fy - c;
            let dist = (dx * dx + dy * dy).sqrt();
            if dist > radius {
                continue;
            }

            let idx = ((y * size + x) * 4) as usize;
            // Diagonal from bottom-left to top-right.
            let diagonal = (fx - fy).abs();
            let gap = (size as f32 * 0.07).max(1.5);
            let (r, g, b) = if diagonal < gap {
                (11, 18, 32)
            } else if fx > fy {
                right
            } else {
                left
            };

            let alpha = if dist > radius - 1.0 {
                (((radius - dist).max(0.0)) * 255.0) as u8
            } else {
                255
            };

            data[idx] = r;
            data[idx + 1] = g;
            data[idx + 2] = b;
            data[idx + 3] = alpha;
        }
    }

    data
}
