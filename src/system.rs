//! Intégration Windows : icône dans la zone de notification, afficher/cacher
//! la fenêtre, démarrage automatique et instance unique.

use crate::settings::APP_NAME;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::Arc;

static MAIN_HWND: AtomicIsize = AtomicIsize::new(0);

pub fn set_main_hwnd(h: isize) {
    MAIN_HWND.store(h, Ordering::SeqCst);
}

/// Icône de l'app (tête de mort rouge), RGBA 32×32.
pub fn icon_rgba() -> (Vec<u8>, u32, u32) {
    const S: u32 = 32;
    let mut rgba = vec![0u8; (S * S * 4) as usize];
    for y in 0..S {
        for x in 0..S {
            let (fx, fy) = (x as f32 - 15.5, y as f32 - 15.5);
            let d = (fx * fx + fy * fy).sqrt();
            let skull = (fx * fx + ((fy + 3.0) * 1.15).powi(2)).sqrt() < 10.5 || (fx.abs() < 6.0 && fy > 3.0 && fy < 11.0);
            let eye = ((fx.abs() - 4.0).powi(2) + (fy + 2.0).powi(2)).sqrt() < 2.8;
            let px = if d > 15.5 {
                [0, 0, 0, 0]
            } else if skull && !eye {
                [239, 83, 80, 255]
            } else {
                [24, 24, 32, 255]
            };
            let i = ((y * S + x) * 4) as usize;
            rgba[i..i + 4].copy_from_slice(&px);
        }
    }
    (rgba, S, S)
}

/// Instance de test (dossier de données forcé) : on ne touche ni au registre
/// ni à l'instance unique de la vraie app.
pub fn is_test_env() -> bool {
    std::env::var_os("RL_REPUTATION_DATA_DIR").is_some()
}

#[cfg(windows)]
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

// ---------------------------------------------------------------------------
// Fenêtre
// ---------------------------------------------------------------------------

#[cfg(windows)]
pub fn show_main_window() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{IsIconic, SetForegroundWindow, ShowWindow, SW_RESTORE, SW_SHOW};
    let h = MAIN_HWND.load(Ordering::SeqCst);
    if h == 0 {
        return;
    }
    let hwnd = h as windows_sys::Win32::Foundation::HWND;
    unsafe {
        ShowWindow(hwnd, SW_SHOW);
        if IsIconic(hwnd) != 0 {
            ShowWindow(hwnd, SW_RESTORE);
        }
        SetForegroundWindow(hwnd);
    }
}

#[cfg(windows)]
pub fn hide_main_window() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_HIDE};
    let h = MAIN_HWND.load(Ordering::SeqCst);
    if h != 0 {
        unsafe { ShowWindow(h as windows_sys::Win32::Foundation::HWND, SW_HIDE) };
    }
}

#[cfg(windows)]
pub fn is_main_window_visible() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::IsWindowVisible;
    let h = MAIN_HWND.load(Ordering::SeqCst);
    h != 0 && unsafe { IsWindowVisible(h as windows_sys::Win32::Foundation::HWND) } != 0
}

/// Un vote arrive alors que l'app est cachée : on la ré-affiche sans voler
/// le focus au jeu (réduite pour l'overlay, qui a besoin que l'app tourne).
/// Renvoie `true` si elle était cachée.
#[cfg(windows)]
pub fn wake_for_vote(overlay: bool) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_SHOWMINNOACTIVE, SW_SHOWNOACTIVATE};
    let h = MAIN_HWND.load(Ordering::SeqCst);
    if h == 0 || is_main_window_visible() {
        return false;
    }
    let cmd = if overlay { SW_SHOWMINNOACTIVE } else { SW_SHOWNOACTIVATE };
    unsafe { ShowWindow(h as windows_sys::Win32::Foundation::HWND, cmd) };
    true
}

#[cfg(not(windows))]
pub fn wake_for_vote(_overlay: bool) -> bool {
    false
}

#[cfg(not(windows))]
pub fn show_main_window() {}
#[cfg(not(windows))]
pub fn hide_main_window() {}
#[cfg(not(windows))]
pub fn is_main_window_visible() -> bool {
    true
}

// ---------------------------------------------------------------------------
// Icône dans la zone de notification
// ---------------------------------------------------------------------------

pub struct Tray {
    _icon: tray_icon::TrayIcon,
    open: tray_icon::menu::MenuItem,
    quit: tray_icon::menu::MenuItem,
}

impl Tray {
    pub fn set_labels(&self, open: &str, quit: &str) {
        self.open.set_text(open);
        self.quit.set_text(quit);
    }
}

/// Crée l'icône. Clic gauche = ouvrir ; menu clic droit = Ouvrir / Quitter.
pub fn create_tray(open_label: &str, quit_label: &str, repaint: Arc<dyn Fn() + Send + Sync>) -> Option<Tray> {
    use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
    use tray_icon::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

    let menu = Menu::new();
    let open = MenuItem::new(open_label, true, None);
    let quit = MenuItem::new(quit_label, true, None);
    menu.append_items(&[&open, &PredefinedMenuItem::separator(), &quit]).ok()?;
    let (rgba, w, h) = icon_rgba();
    let icon = tray_icon::Icon::from_rgba(rgba, w, h).ok()?;
    let tray = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .with_tooltip(APP_NAME)
        .with_icon(icon)
        .build()
        .ok()?;

    let r = repaint.clone();
    TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| match e {
        TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. }
        | TrayIconEvent::DoubleClick { button: MouseButton::Left, .. } => {
            show_main_window();
            r();
        }
        _ => {}
    }));
    let (open_id, quit_id) = (open.id().clone(), quit.id().clone());
    MenuEvent::set_event_handler(Some(Arc::new(move |e: MenuEvent| {
        if e.id == open_id {
            show_main_window();
            repaint();
        } else if e.id == quit_id {
            // Les écritures SQLite sont déjà validées : on peut quitter tout de suite.
            std::process::exit(0);
        }
    })));
    Some(Tray { _icon: tray, open, quit })
}

// ---------------------------------------------------------------------------
// Démarrage avec Windows (HKCU\...\Run)
// ---------------------------------------------------------------------------

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

fn autostart_command(hidden: bool) -> String {
    let exe = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default();
    if hidden {
        format!("\"{exe}\" --tray")
    } else {
        format!("\"{exe}\"")
    }
}

#[cfg(windows)]
pub fn autostart_value() -> Option<String> {
    use winreg::enums::HKEY_CURRENT_USER;
    if is_test_env() {
        return None;
    }
    winreg::RegKey::predef(HKEY_CURRENT_USER).open_subkey(RUN_KEY).ok()?.get_value(APP_NAME).ok()
}

#[cfg(windows)]
pub fn set_autostart(on: bool, hidden: bool) -> std::io::Result<()> {
    use winreg::enums::HKEY_CURRENT_USER;
    if is_test_env() {
        return Ok(());
    }
    let (key, _) = winreg::RegKey::predef(HKEY_CURRENT_USER).create_subkey(RUN_KEY)?;
    if on {
        key.set_value(APP_NAME, &autostart_command(hidden))
    } else {
        match key.delete_value(APP_NAME) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }
}

#[cfg(not(windows))]
pub fn autostart_value() -> Option<String> {
    None
}
#[cfg(not(windows))]
pub fn set_autostart(_on: bool, _hidden: bool) -> std::io::Result<()> {
    Ok(())
}

/// Si le démarrage auto est actif mais pointe vers un ancien emplacement de
/// l'exe (ou un autre mode), on le remet à jour.
pub fn sync_autostart(hidden: bool) {
    if let Some(v) = autostart_value() {
        if v != autostart_command(hidden) {
            let _ = set_autostart(true, hidden);
        }
    }
}

// ---------------------------------------------------------------------------
// Instance unique
// ---------------------------------------------------------------------------

/// Renvoie `false` si l'app tourne déjà ; si `show_existing`, on demande
/// alors à l'instance déjà lancée de s'afficher.
#[cfg(windows)]
pub fn ensure_single_instance(show_existing: bool) -> bool {
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows_sys::Win32::System::Threading::{CreateEventW, CreateMutexW, SetEvent, WaitForSingleObject, INFINITE};
    use windows_sys::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY};

    let suffix = if is_test_env() { "_test" } else { "" };
    let mutex_name = wide(&format!("Local\\RL_Reputation_SingleInstance{suffix}"));
    let event_name = wide(&format!("Local\\RL_Reputation_Show{suffix}"));
    unsafe {
        let _mutex = CreateMutexW(std::ptr::null(), 0, mutex_name.as_ptr());
        let already = GetLastError() == ERROR_ALREADY_EXISTS;
        let event = CreateEventW(std::ptr::null(), 0, 0, event_name.as_ptr());
        if already {
            AllowSetForegroundWindow(ASFW_ANY);
            if show_existing && !event.is_null() {
                SetEvent(event);
            }
            return false;
        }
        // Première instance : on attend les demandes d'affichage des suivantes.
        if !event.is_null() {
            let ev = event as isize;
            std::thread::spawn(move || loop {
                if WaitForSingleObject(ev as windows_sys::Win32::Foundation::HANDLE, INFINITE) == 0 {
                    show_main_window();
                }
            });
        }
        true
    }
}

#[cfg(not(windows))]
pub fn ensure_single_instance(_show_existing: bool) -> bool {
    true
}
