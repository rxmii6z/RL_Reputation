//! Lecture des manettes en arrière-plan (sans que l'app ait le focus) :
//! - Xbox et compatibles via XInput ;
//! - PS5 (DualSense / Edge) et PS4 (DualShock 4) via HID, en USB ou Bluetooth.
//! On ne fait que lire : le jeu continue de recevoir la manette normalement.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::ffi::CString;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Btn {
    Up,
    Down,
    Left,
    Right,
    A,
    B,
    X,
    Y,
    Start,
    Back,
    Lb,
    Rb,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PadKind {
    Xbox,
    PlayStation,
}

// Masque au format XInput, commun à toutes les manettes.
const DPAD_UP: u16 = 0x0001;
const DPAD_DOWN: u16 = 0x0002;
const DPAD_LEFT: u16 = 0x0004;
const DPAD_RIGHT: u16 = 0x0008;
const START: u16 = 0x0010;
const BACK: u16 = 0x0020;
const LB: u16 = 0x0100;
const RB: u16 = 0x0200;
const A: u16 = 0x1000;
const B: u16 = 0x2000;
const X: u16 = 0x4000;
const Y: u16 = 0x8000;

const BUTTONS: [(u16, Btn); 12] = [
    (DPAD_UP, Btn::Up),
    (DPAD_DOWN, Btn::Down),
    (DPAD_LEFT, Btn::Left),
    (DPAD_RIGHT, Btn::Right),
    (A, Btn::A),
    (B, Btn::B),
    (X, Btn::X),
    (Y, Btn::Y),
    (START, Btn::Start),
    (BACK, Btn::Back),
    (LB, Btn::Lb),
    (RB, Btn::Rb),
];

/// Bouton à maintenir pour que l'app réagisse (évite les appuis involontaires).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Modifier {
    None,
    #[default]
    Back,
    Lb,
    Rb,
    LbRb,
}

impl Modifier {
    pub const ALL: [Modifier; 5] = [Modifier::None, Modifier::Back, Modifier::Lb, Modifier::Rb, Modifier::LbRb];

    pub fn mask(self) -> u16 {
        match self {
            Modifier::None => 0,
            Modifier::Back => BACK,
            Modifier::Lb => LB,
            Modifier::Rb => RB,
            Modifier::LbRb => LB | RB,
        }
    }
    pub fn buttons(self) -> &'static [Btn] {
        match self {
            Modifier::None => &[],
            Modifier::Back => &[Btn::Back],
            Modifier::Lb => &[Btn::Lb],
            Modifier::Rb => &[Btn::Rb],
            Modifier::LbRb => &[Btn::Lb, Btn::Rb],
        }
    }
    pub fn to_u8(self) -> u8 {
        self as u8
    }
    pub fn from_u8(v: u8) -> Self {
        Self::ALL.get(v as usize).copied().unwrap_or_default()
    }
    pub fn label(self) -> &'static str {
        match self {
            Modifier::None => "—",
            Modifier::Back => "View / Create",
            Modifier::Lb => "LB / L1",
            Modifier::Rb => "RB / R1",
            Modifier::LbRb => "LB+RB / L1+R1",
        }
    }
}

/// Nom du bouton selon le type de manette.
pub fn btn_label(b: Btn, kind: PadKind) -> &'static str {
    let ps = kind == PadKind::PlayStation;
    match b {
        Btn::Back => if ps { "Create" } else { "View" },
        Btn::Start => if ps { "Options" } else { "Menu" },
        Btn::Lb => if ps { "L1" } else { "LB" },
        Btn::Rb => if ps { "R1" } else { "RB" },
        Btn::A => if ps { "✕" } else { "A" },
        Btn::B => if ps { "○" } else { "B" },
        Btn::X => if ps { "□" } else { "X" },
        Btn::Y => if ps { "△" } else { "Y" },
        Btn::Up => "↑",
        Btn::Down => "↓",
        Btn::Left => "←",
        Btn::Right => "→",
    }
}

pub enum PadMsg {
    /// Manette(s) connectée(s) : type à afficher (None = aucune).
    Connected(Option<PadKind>),
    Pressed(Btn, PadKind),
}

// ---------------------------------------------------------------------------
// XInput
// ---------------------------------------------------------------------------

#[cfg(windows)]
fn xinput_poll(slot: u32) -> Option<u16> {
    use windows_sys::Win32::UI::Input::XboxController::{XInputGetState, XINPUT_STATE};
    let mut st: XINPUT_STATE = unsafe { std::mem::zeroed() };
    let r = unsafe { XInputGetState(slot, &mut st) };
    (r == 0).then_some(st.Gamepad.wButtons as u16)
}

#[cfg(not(windows))]
fn xinput_poll(_slot: u32) -> Option<u16> {
    None
}

// ---------------------------------------------------------------------------
// Sony (HID)
// ---------------------------------------------------------------------------

const SONY_VID: u16 = 0x054C;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum SonyModel {
    DualSense,
    DualShock4,
}

fn sony_model(pid: u16) -> Option<SonyModel> {
    match pid {
        0x0CE6 | 0x0DF2 => Some(SonyModel::DualSense),
        0x05C4 | 0x09CC | 0x0BA0 => Some(SonyModel::DualShock4),
        _ => None,
    }
}

/// Convertit un rapport HID Sony en masque XInput. `buf[0]` = numéro de rapport.
fn sony_buttons(model: SonyModel, buf: &[u8]) -> Option<u16> {
    let (i0, i1) = match (model, *buf.first()?) {
        (SonyModel::DualSense, 0x01) if buf.len() >= 64 => (8, 9), // USB
        (SonyModel::DualSense, 0x01) => (5, 6),                    // Bluetooth simple
        (SonyModel::DualSense, 0x31) => (9, 10),                   // Bluetooth étendu
        (SonyModel::DualShock4, 0x01) => (5, 6),                   // USB / BT simple
        (SonyModel::DualShock4, 0x11) => (7, 8),                   // Bluetooth étendu
        _ => return None,
    };
    let b0 = *buf.get(i0)?;
    let b1 = *buf.get(i1)?;
    let mut m = 0u16;
    let hat = b0 & 0x0F;
    if matches!(hat, 7 | 0 | 1) {
        m |= DPAD_UP;
    }
    if matches!(hat, 1..=3) {
        m |= DPAD_RIGHT;
    }
    if matches!(hat, 3..=5) {
        m |= DPAD_DOWN;
    }
    if matches!(hat, 5..=7) {
        m |= DPAD_LEFT;
    }
    if b0 & 0x10 != 0 {
        m |= X; // carré
    }
    if b0 & 0x20 != 0 {
        m |= A; // croix
    }
    if b0 & 0x40 != 0 {
        m |= B; // rond
    }
    if b0 & 0x80 != 0 {
        m |= Y; // triangle
    }
    if b1 & 0x01 != 0 {
        m |= LB;
    }
    if b1 & 0x02 != 0 {
        m |= RB;
    }
    if b1 & 0x10 != 0 {
        m |= BACK; // Create / Share
    }
    if b1 & 0x20 != 0 {
        m |= START; // Options
    }
    Some(m)
}

struct SonyPad {
    dev: hidapi::HidDevice,
    model: SonyModel,
    state: u16,
}

// ---------------------------------------------------------------------------
// Thread
// ---------------------------------------------------------------------------

/// Détection d'appuis (front montant) + filtre du bouton à maintenir.
struct EdgeDetector {
    prev: u16,
}

impl EdgeDetector {
    fn update(&mut self, now: u16, mask: u16, mut emit: impl FnMut(Btn)) {
        let pressed = now & !self.prev;
        self.prev = now;
        if pressed != 0 && (now & mask) == mask {
            for (bit, btn) in BUTTONS {
                if pressed & bit != 0 && bit & mask == 0 {
                    emit(btn);
                }
            }
        }
    }
}

pub fn spawn(modifier: Arc<AtomicU8>, tx: Sender<PadMsg>, repaint: Arc<dyn Fn() + Send + Sync>) {
    thread::Builder::new()
        .name("gamepad".into())
        .spawn(move || {
            let mut hid = hidapi::HidApi::new().ok();
            let mut sony: HashMap<CString, SonyPad> = HashMap::new();
            let mut sony_edges: HashMap<CString, EdgeDetector> = HashMap::new();
            let mut last_scan = Instant::now() - Duration::from_secs(10);

            let mut x_edges: Vec<EdgeDetector> = (0..4).map(|_| EdgeDetector { prev: 0 }).collect();
            let mut x_connected = [false; 4];
            let mut x_probe = [Instant::now() - Duration::from_secs(10); 4];

            // Anti-doublon : une manette PS vue aussi en XInput (DS4Windows, Steam Input…).
            let mut last_press: HashMap<Btn, Instant> = HashMap::new();
            let mut last_status: Option<Option<PadKind>> = None;
            let mut last_kind = PadKind::Xbox;

            loop {
                let mask = Modifier::from_u8(modifier.load(Ordering::Relaxed)).mask();
                let mut presses: Vec<(Btn, PadKind)> = vec![];

                // --- Sony : recherche des manettes toutes les 2 s
                if last_scan.elapsed() > Duration::from_secs(2) {
                    last_scan = Instant::now();
                    if let Some(api) = hid.as_mut() {
                        let _ = api.refresh_devices();
                        for info in api.device_list() {
                            if info.vendor_id() != SONY_VID {
                                continue;
                            }
                            let Some(model) = sony_model(info.product_id()) else { continue };
                            let path = info.path().to_owned();
                            if sony.contains_key(&path) {
                                continue;
                            }
                            if let Ok(dev) = api.open_path(&path) {
                                let _ = dev.set_blocking_mode(false);
                                sony_edges.insert(path.clone(), EdgeDetector { prev: 0 });
                                sony.insert(path, SonyPad { dev, model, state: 0 });
                            }
                        }
                    }
                }
                let mut dead = vec![];
                let mut buf = [0u8; 128];
                for (path, pad) in sony.iter_mut() {
                    // On vide la file et on garde le dernier état.
                    loop {
                        match pad.dev.read(&mut buf) {
                            Ok(0) => break,
                            Ok(n) => {
                                if let Some(s) = sony_buttons(pad.model, &buf[..n]) {
                                    pad.state = s;
                                }
                            }
                            Err(_) => {
                                dead.push(path.clone());
                                break;
                            }
                        }
                    }
                    if let Some(e) = sony_edges.get_mut(path) {
                        e.update(pad.state, mask, |b| presses.push((b, PadKind::PlayStation)));
                    }
                }
                for p in dead {
                    sony.remove(&p);
                    sony_edges.remove(&p);
                }

                // --- XInput (ports vides sondés seulement toutes les 2 s : c'est lent)
                for slot in 0..4 {
                    if !x_connected[slot] && x_probe[slot].elapsed() < Duration::from_secs(2) {
                        continue;
                    }
                    x_probe[slot] = Instant::now();
                    match xinput_poll(slot as u32) {
                        Some(b) => {
                            x_connected[slot] = true;
                            x_edges[slot].update(b, mask, |btn| presses.push((btn, PadKind::Xbox)));
                        }
                        None => {
                            x_connected[slot] = false;
                            x_edges[slot].prev = 0;
                        }
                    }
                }

                for (btn, kind) in presses {
                    let dup = last_press.get(&btn).is_some_and(|t| t.elapsed() < Duration::from_millis(90));
                    last_press.insert(btn, Instant::now());
                    if dup {
                        continue;
                    }
                    last_kind = kind;
                    let _ = tx.send(PadMsg::Pressed(btn, kind));
                    repaint();
                }

                let any_x = x_connected.iter().any(|c| *c);
                let status = match (sony.is_empty(), any_x) {
                    (true, false) => None,
                    (false, false) => Some(PadKind::PlayStation),
                    (true, true) => Some(PadKind::Xbox),
                    (false, true) => Some(last_kind),
                };
                if last_status != Some(status) {
                    last_status = Some(status);
                    let _ = tx.send(PadMsg::Connected(status));
                    repaint();
                }
                thread::sleep(Duration::from_millis(16));
            }
        })
        .expect("thread gamepad");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dualsense_usb_cross_and_dpad_up() {
        let mut r = [0u8; 64];
        r[0] = 0x01;
        r[8] = 0x20 | 0x00; // croix + croix directionnelle haut
        r[9] = 0x10; // Create
        let m = sony_buttons(SonyModel::DualSense, &r).unwrap();
        assert_eq!(m, A | DPAD_UP | BACK);
    }

    #[test]
    fn dualsense_bt_extended_neutral() {
        let mut r = [0u8; 78];
        r[0] = 0x31;
        r[9] = 0x08; // aucune direction
        assert_eq!(sony_buttons(SonyModel::DualSense, &r), Some(0));
    }

    #[test]
    fn ds4_bt_circle() {
        let mut r = [0u8; 78];
        r[0] = 0x11;
        r[7] = 0x08 | 0x40;
        assert_eq!(sony_buttons(SonyModel::DualShock4, &r), Some(B));
    }

    #[test]
    fn modifier_filters() {
        let mut e = EdgeDetector { prev: 0 };
        let mut got = vec![];
        e.update(A, BACK, |b| got.push(b));
        assert!(got.is_empty(), "A sans maintenir View : ignoré");
        e.update(BACK, BACK, |b| got.push(b));
        e.update(BACK | A, BACK, |b| got.push(b));
        assert_eq!(got, vec![Btn::A]);
    }
}
