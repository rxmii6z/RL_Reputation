use crate::core::{self as rec, LivePlayer, LiveView, SharedRef};
use crate::db::{self, Db, MatchRow, NameRow, PlayerMatchRow, PlayerStats, Relation};
use crate::gamepad::{self, Btn, Modifier, PadKind, PadMsg};
use crate::i18n::{fmt, t, Lang, T};
use crate::net::{self, NetRef, Status};
use crate::rl_paths::{self, Detected, StatsIni};
use crate::settings::{self, Settings, TimeoutAction, VoteDisplay, APP_NAME};
use crate::stats_api::{self, ApiPlayer};
use crate::system;
use crate::update::{self, UpdateRef};
use crate::widgets::{self as w, Tip, BLUE, CARD, CARD_HI, DIM, GREEN, ORANGE, RED, TEXT};
use eframe::egui::{self, Color32, CornerRadius, RichText};
use egui_phosphor::regular as ph;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn fmt_date(ts: i64, lang: Lang, short: bool) -> String {
    use chrono::TimeZone;
    let Some(d) = chrono::Local.timestamp_opt(ts, 0).single() else { return "?".into() };
    let f = match (lang, short) {
        (Lang::Fr, true) => "%d/%m %H:%M",
        (Lang::Fr, false) => "%d/%m/%Y %H:%M",
        (Lang::En, true) => "%m-%d %H:%M",
        (Lang::En, false) => "%Y-%m-%d %H:%M",
    };
    d.format(f).to_string()
}

fn arena_name(a: &str) -> String {
    let a = a.trim_end_matches("_P").trim_end_matches("_p");
    a.replace('_', " ")
}

fn beep() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Diagnostics::Debug::MessageBeep;
        use windows_sys::Win32::UI::WindowsAndMessaging::MB_ICONASTERISK;
        MessageBeep(MB_ICONASTERISK);
    }
}

fn relation_icon(r: Relation, tr: &T) -> (String, Color32, &'static str) {
    match r {
        Relation::Against => (ph::SWORD.to_string(), ORANGE, tr.rel_against),
        Relation::With => (ph::HANDSHAKE.to_string(), BLUE, tr.rel_with),
        Relation::Unknown => (ph::QUESTION.to_string(), DIM, tr.rel_unknown),
    }
}

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Live,
    Players,
    Matches,
    Settings,
    About,
}

#[derive(PartialEq, Clone, Copy)]
enum SortBy {
    Recent,
    Against,
    Worst,
    Name,
}

/// Assistant de premier lancement.
struct Wizard {
    step: usize,
    autostart: bool,
}

const WIZARD_STEPS: usize = 7;

/// Réputation commune pour le tableau du Direct.
struct RepView {
    share: bool,
    offline: bool,
    rep: HashMap<String, net::Rep>,
}

struct VoteEntry {
    player_id: String,
    name: String,
    relation: Relation,
    team: i64,
    /// −1, 0 (par défaut) ou +1.
    rep: i64,
    score: i64,
    known_neg: i64,
    known_pos: i64,
}

struct VoteSession {
    match_guid: String,
    entries: Vec<VoteEntry>,
    cursor: usize,
    deadline: Instant,
    /// Durée totale, pour la barre de temps.
    total_secs: f32,
}

#[derive(Clone, Copy)]
enum VoteAction {
    Confirm,
    Nobody,
    Later,
}

struct PlayerDetail {
    stats: PlayerStats,
    names: Vec<NameRow>,
    matches: Vec<PlayerMatchRow>,
    notes: String,
}

pub struct App {
    settings: Settings,
    db: Option<Db>,
    db_error: Option<String>,
    shared: SharedRef,
    db_version: u64,
    pad_rx: Receiver<PadMsg>,
    api_target: Arc<Mutex<(String, u16)>>,
    api_reconnect: Arc<AtomicBool>,
    pad_modifier: Arc<AtomicU8>,
    api_connected: bool,
    pad_status: Option<PadKind>,
    pad_kind: PadKind,

    detected: Detected,
    ini: Option<StatsIni>,
    live: Option<LiveView>,
    vote: Option<VoteSession>,
    /// Re-cacher la fenêtre une fois le vote fermé (elle était dans la barre).
    rehide_after_vote: bool,
    vote_pos: Option<egui::Pos2>,
    vote_dragged: bool,
    tab: Tab,

    players: Vec<PlayerStats>,
    players_dirty: bool,
    search: String,
    sort: SortBy,
    detail: Option<PlayerDetail>,

    matches: Vec<MatchRow>,
    matches_dirty: bool,
    only_pending: bool,
    pending: i64,

    toast: Option<(String, Instant)>,

    tray: Option<system::Tray>,
    tray_lang: Lang,
    start_hidden: bool,
    frames: u64,
    autostart: bool,
    wizard: Option<Wizard>,

    /// Réputation partagée (thread réseau).
    net: NetRef,
    net_kick: Sender<()>,
    /// « Supprimer mes données du serveur » : en attente de confirmation / de réponse.
    forget_armed: bool,
    forget_pending: bool,
    /// Recherche de mise à jour sur GitHub.
    update: UpdateRef,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, start_hidden: bool) -> Self {
        let settings = Settings::load();
        let _ = std::fs::create_dir_all(settings::data_dir());
        let (db, db_error) = match Db::open(&settings::db_path()) {
            Ok(db) => (Some(db), None),
            Err(e) => (None, Some(e.to_string())),
        };
        cc.egui_ctx.set_zoom_factor(settings.ui_scale);

        // HWND de la fenêtre principale : pour la cacher / l'afficher depuis la barre.
        #[cfg(windows)]
        {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if let Ok(h) = cc.window_handle() {
                if let RawWindowHandle::Win32(h) = h.as_raw() {
                    system::set_main_hwnd(h.hwnd.get());
                }
            }
        }

        let ctx = cc.egui_ctx.clone();
        let repaint: Arc<dyn Fn() + Send + Sync> = Arc::new(move || ctx.request_repaint());

        // Enregistreur en arrière-plan : continue même fenêtre cachée.
        let shared: SharedRef = Arc::default();
        let api_target = Arc::new(Mutex::new((settings.host.clone(), settings.port)));
        let api_reconnect = Arc::new(AtomicBool::new(false));
        let (api_tx, api_rx) = channel();
        stats_api::spawn(api_target.clone(), api_reconnect.clone(), api_tx, repaint.clone());
        // Réputation partagée : thread réseau, réveillé dès qu'un envoi attend.
        let (net_kick, kick_rx) = channel();
        rec::spawn(settings::db_path(), api_rx, shared.clone(), net_kick.clone(), repaint.clone());
        let net: NetRef = Arc::default();
        net::spawn(settings::db_path(), net.clone(), shared.clone(), kick_rx, repaint.clone());
        let update: UpdateRef = Arc::default();
        update.lock().unwrap().enabled = settings.check_updates;
        update::spawn(update.clone(), repaint.clone());

        let tr = t(settings.lang);
        let tray = system::create_tray(tr.tray_open, tr.tray_quit, repaint.clone());
        if system::autostart_value().is_some() {
            system::sync_autostart(settings.autostart_hidden);
        }
        let wizard = (!settings.onboarded).then_some(Wizard { step: 0, autostart: true });

        let pad_modifier = Arc::new(AtomicU8::new(settings.modifier.to_u8()));
        let (pad_tx, pad_rx) = channel();
        gamepad::spawn(pad_modifier.clone(), pad_tx, repaint);

        let detected = rl_paths::detect(&settings.log_path_override);
        let ini = detected.install_dir.as_deref().and_then(rl_paths::read_stats_ini);

        let mut app = App {
            tray_lang: settings.lang,
            settings,
            db,
            db_error,
            shared,
            db_version: 0,
            pad_rx,
            api_target,
            api_reconnect,
            pad_modifier,
            api_connected: false,
            pad_status: None,
            pad_kind: PadKind::Xbox,
            detected,
            ini,
            live: None,
            vote: None,
            rehide_after_vote: false,
            vote_pos: None,
            vote_dragged: false,
            tab: Tab::Live,
            players: vec![],
            players_dirty: true,
            search: String::new(),
            sort: SortBy::Recent,
            detail: None,
            matches: vec![],
            matches_dirty: true,
            only_pending: false,
            pending: 0,
            toast: None,
            tray,
            start_hidden: start_hidden && wizard.is_none(),
            frames: 0,
            autostart: system::autostart_value().is_some(),
            wizard,
            net,
            net_kick,
            forget_armed: false,
            forget_pending: false,
            update,
        };
        app.refresh_pending();
        app.push_config();
        app
    }

    /// Envoie à l'enregistreur la config dont il a besoin.
    fn push_config(&self) {
        let my_id = self.my_id();
        {
            let mut s = self.shared.lock().unwrap();
            s.my_id = my_id.clone();
            s.record_offline = self.settings.record_offline;
            s.vote_popup = self.settings.vote_popup;
            s.overlay = self.settings.vote_display == VoteDisplay::Overlay;
            s.share = self.settings.share;
        }
        self.update.lock().unwrap().enabled = self.settings.check_updates;
        let mut n = self.net.lock().unwrap();
        let changed = n.share != self.settings.share || n.server != self.settings.server_url || n.my_id != my_id;
        n.share = self.settings.share;
        n.server = self.settings.server_url.clone();
        n.my_id = my_id;
        drop(n);
        if changed {
            net::kick(&self.net_kick);
        }
    }

    /// Partage désactivé : on vide la boîte d'envoi (plus rien ne part).
    fn on_share_changed(&mut self, before: bool) {
        if before && !self.settings.share {
            if let Some(db) = &self.db {
                let _ = db.outbox_clear();
            }
        }
    }

    /// Envoie des votes au serveur (si le partage est activé).
    fn share_votes(&self, guid: &str, votes: &[(String, i64)]) {
        if !self.settings.share || votes.is_empty() {
            return;
        }
        if let Some(db) = &self.db {
            net::enqueue_votes(db, guid, votes);
            net::kick(&self.net_kick);
        }
    }

    fn tr(&self) -> &'static T {
        t(self.settings.lang)
    }

    fn my_id(&self) -> Option<String> {
        let o = self.settings.my_id_override.trim();
        if !o.is_empty() {
            return Some(o.to_string());
        }
        self.detected.my_id.clone()
    }

    fn api_disabled_in_ini(&self) -> bool {
        self.ini.as_ref().is_some_and(|i| i.packet_rate.unwrap_or(0.0) <= 0.0)
    }

    fn toast(&mut self, s: impl Into<String>) {
        self.toast = Some((s.into(), Instant::now()));
    }

    /// Recharge les listes. `local` : l'écriture vient de l'interface, il faut
    /// aussi prévenir l'enregistreur (stats du match en direct).
    fn mark_dirty(&mut self, local: bool) {
        self.players_dirty = true;
        self.matches_dirty = true;
        self.refresh_pending();
        if local {
            self.shared.lock().unwrap().refresh_stats = true;
        }
        if let Some(id) = self.detail.as_ref().map(|d| d.stats.id.clone()) {
            self.open_detail(&id);
        }
    }

    fn refresh_pending(&mut self) {
        self.pending = self.db.as_ref().map(|d| d.pending_votes()).unwrap_or(0);
    }

    // ------------------------------------------------------------------
    // Événements
    // ------------------------------------------------------------------

    fn pump(&mut self, ctx: &egui::Context) {
        // Manette d'abord : les appuis faits pendant que la fenêtre était
        // cachée ne doivent pas s'appliquer au vote qui va s'ouvrir.
        while let Ok(m) = self.pad_rx.try_recv() {
            match m {
                PadMsg::Connected(k) => {
                    self.pad_status = k;
                    if let Some(k) = k {
                        self.pad_kind = k;
                    }
                }
                PadMsg::Pressed(b, k) => {
                    self.pad_kind = k;
                    self.on_pad(b);
                }
            }
        }

        let forget = self.net.lock().unwrap().forget_result.take();
        if let Some(r) = forget {
            self.forget_pending = false;
            match r {
                Ok(()) => {
                    self.settings.share = false;
                    self.settings.save();
                    let msg = format!("{} {}", ph::CHECK_CIRCLE, self.tr().forget_ok);
                    self.toast(msg);
                }
                Err(e) => {
                    let msg = format!("{} : {e}", self.tr().error);
                    self.toast(msg);
                }
            }
        }
        self.push_config();
        let (votes, version, error, woke) = {
            let mut s = self.shared.lock().unwrap();
            self.api_connected = s.api_connected;
            self.live = s.live.clone();
            (std::mem::take(&mut s.votes), s.db_version, s.error.take(), std::mem::take(&mut s.woke_for_vote))
        };
        if let Some(e) = error {
            let msg = format!("{} : {e}", self.tr().error);
            self.toast(msg);
        }
        if version != self.db_version {
            self.db_version = version;
            self.mark_dirty(false);
        }
        // Seul le dernier match encore « frais » ouvre un vote ; les autres
        // restent à voter dans l'onglet Matchs.
        let timeout = Duration::from_secs(self.settings.vote_timeout_secs.max(5) as u64);
        if let Some(req) = votes.into_iter().rev().find(|r| r.at.elapsed() < timeout) {
            if self.settings.vote_popup {
                let entries = req
                    .entries
                    .into_iter()
                    .map(|e| VoteEntry {
                        player_id: e.player_id,
                        name: e.name,
                        relation: e.relation,
                        team: e.team,
                        rep: 0,
                        score: e.score,
                        known_neg: e.known_neg,
                        known_pos: e.known_pos,
                    })
                    .collect();
                self.open_vote(req.guid, entries, ctx);
                self.rehide_after_vote |= woke;
            }
        } else if woke {
            system::hide_main_window();
        }
    }

    // ------------------------------------------------------------------
    // Vote
    // ------------------------------------------------------------------

    fn open_vote(&mut self, guid: String, entries: Vec<VoteEntry>, ctx: &egui::Context) {
        if self.vote.is_some() {
            self.close_vote(VoteAction::Later);
        }
        self.vote = Some(VoteSession {
            match_guid: guid,
            entries,
            cursor: 0,
            deadline: Instant::now() + Duration::from_secs(self.settings.vote_timeout_secs.max(5) as u64),
            total_secs: self.settings.vote_timeout_secs.max(5) as f32,
        });
        if self.settings.vote_display == VoteDisplay::InApp {
            // Pas de focus forcé (ça sortirait le jeu du plein écran) : on fait juste clignoter.
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(egui::UserAttentionType::Informational));
        }
        if self.settings.sound {
            beep();
        }
    }

    fn test_vote(&mut self, ctx: &egui::Context) {
        let names = [("Rival_1", 412, Relation::Against, 2, 0), ("Rival_2", 268, Relation::Against, 0, 0), ("Mate", 345, Relation::With, 0, 1)];
        let entries = names
            .iter()
            .map(|(n, score, rel, neg, pos)| VoteEntry {
                player_id: String::new(),
                name: n.to_string(),
                relation: *rel,
                team: if *rel == Relation::With { 0 } else { 1 },
                score: *score,
                rep: 0,
                known_neg: *neg,
                known_pos: *pos,
            })
            .collect();
        self.open_vote(String::new(), entries, ctx);
    }

    fn on_pad(&mut self, b: Btn) {
        let Some(v) = &mut self.vote else { return };
        if let Some(a) = apply_vote_input(v, b) {
            self.close_vote(a);
        }
    }

    fn close_vote(&mut self, action: VoteAction) {
        let Some(v) = self.vote.take() else { return };
        if let Some(p) = self.vote_pos.take().filter(|_| self.vote_dragged) {
            self.settings.popup_pos = [p.x, p.y];
            self.settings.save();
        }
        self.vote_dragged = false;
        if std::mem::take(&mut self.rehide_after_vote) {
            system::hide_main_window();
        }
        if v.match_guid.is_empty() {
            return; // vote de test
        }
        let Some(db) = &self.db else { return };
        for e in &v.entries {
            let vote = match action {
                VoteAction::Confirm => Some(e.rep),
                VoteAction::Nobody => Some(0),
                VoteAction::Later => continue,
            };
            let _ = db.set_vote(&v.match_guid, &e.player_id, vote);
        }
        // Seuls les ±1 partent : le rapport de match suffit pour les neutres.
        if matches!(action, VoteAction::Confirm) {
            let votes: Vec<(String, i64)> = v.entries.iter().filter(|e| e.rep != 0).map(|e| (e.player_id.clone(), e.rep)).collect();
            self.share_votes(&v.match_guid, &votes);
        }
        if !matches!(action, VoteAction::Later) {
            let msg = format!("{} {}", ph::CHECK_CIRCLE, self.tr().vote_saved);
            self.toast(msg);
        }
        self.mark_dirty(true);
    }

    fn check_vote_timeout(&mut self) {
        if self.vote.as_ref().is_some_and(|v| Instant::now() >= v.deadline) {
            let a = match self.settings.timeout_action {
                TimeoutAction::KeepPending => VoteAction::Later,
                TimeoutAction::NotToxic => VoteAction::Nobody,
            };
            self.close_vote(a);
        }
    }

    fn overlay_window(&mut self, ctx: &egui::Context) {
        let Some(vote) = self.vote.as_mut() else { return };
        let tr = t(self.settings.lang);
        // Taille en points : egui applique déjà le zoom de l'interface.
        let n = vote.entries.len() as f32;
        let size = [540.0, (230.0 + 48.0 * n).min(760.0)];
        let (modifier, kind) = (self.settings.modifier, self.pad_kind);
        let mut action = None;
        let mut new_pos = None;
        let mut dragged = false;

        let builder = egui::ViewportBuilder::default()
            .with_title(format!("{APP_NAME} — {}", tr.vote_title))
            .with_inner_size(size)
            .with_position(self.settings.popup_pos)
            .with_always_on_top()
            .with_decorations(false)
            .with_resizable(false)
            .with_taskbar(false)
            .with_active(false);

        ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("rlrep_vote"), builder, |ctx, _| {
            new_pos = ctx.input(|i| i.viewport().outer_rect.map(|r| r.min));
            action = vote_keys(ctx, vote);
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(w::PANEL).inner_margin(egui::Margin::same(12)))
                .show(ctx, |ui| {
                    let (a, d) = vote_card(ui, vote, tr, modifier, kind);
                    action = action.or(a);
                    dragged = d;
                });
            if ctx.input(|i| i.viewport().close_requested()) {
                action = Some(VoteAction::Later);
            }
        });
        if dragged {
            self.vote_dragged = true;
        }
        if self.vote_dragged && new_pos.is_some() {
            self.vote_pos = new_pos;
        }
        if let Some(a) = action {
            self.close_vote(a);
        }
    }

    // ------------------------------------------------------------------
    // Barre du haut
    // ------------------------------------------------------------------

    fn top_bar(&mut self, ctx: &egui::Context) {
        let tr = self.tr();
        egui::TopBottomPanel::top("top")
            .frame(egui::Frame::new().fill(w::PANEL).inner_margin(egui::Margin::symmetric(14, 10)))
            .show(ctx, |ui| {
                let narrow = ui.available_width() < 780.0;
                // Texte « en ligne » raccourci quand la place manque (sinon il chevauche les onglets).
                let roomy = ui.available_width() >= 1280.0;
                ui.horizontal(|ui| {
                    let logo = if narrow { ph::SKULL.to_string() } else { format!("{}  {APP_NAME}", ph::SKULL) };
                    ui.label(RichText::new(logo).strong().size(21.0).color(RED));
                    ui.add_space(10.0);
                    for (tab, icon, label) in [
                        (Tab::Live, ph::BROADCAST, tr.tab_live),
                        (Tab::Players, ph::USERS, tr.tab_players),
                        (Tab::Matches, ph::LIST_BULLETS, tr.tab_matches),
                        (Tab::Settings, ph::GEAR_SIX, tr.tab_settings),
                        (Tab::About, ph::INFO, tr.tab_about),
                    ] {
                        let text = if narrow { icon.to_string() } else { format!("{icon}  {label}") };
                        let r = ui.selectable_value(&mut self.tab, tab, RichText::new(text).size(16.0));
                        if narrow {
                            r.tip(label);
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let (txt, col, tip) = match self.pad_status {
                            Some(PadKind::PlayStation) => (format!("{} PS", ph::GAME_CONTROLLER), GREEN, tr.tip_pad),
                            Some(PadKind::Xbox) => (format!("{} Xbox", ph::GAME_CONTROLLER), GREEN, tr.tip_pad),
                            None => (ph::GAME_CONTROLLER.to_string(), DIM, tr.tip_pad_none),
                        };
                        ui.label(RichText::new(txt).size(17.0).color(col)).tip(tip);
                        ui.add_space(6.0);
                        let (icon, col, tip) = if self.api_connected {
                            (ph::LINK, GREEN, tr.tip_api_on)
                        } else {
                            (ph::LINK_BREAK, ORANGE, tr.tip_api_off)
                        };
                        ui.label(RichText::new(icon).size(19.0).color(col)).tip(tip);
                        ui.add_space(8.0);
                        if self.online_badge(ui, narrow, roomy) {
                            self.tab = Tab::Settings;
                        }
                        if self.pending > 0 {
                            ui.add_space(6.0);
                            let r = ui
                                .add(egui::Button::new(RichText::new(format!("{} {}", ph::HOURGLASS, self.pending)).color(ORANGE)).frame(false))
                                .tip(tr.tip_pending);
                            if r.clicked() {
                                self.tab = Tab::Matches;
                                self.only_pending = true;
                                self.matches_dirty = true;
                            }
                        }
                    });
                });
            });
    }

    /// Joueurs en ligne (réponse au ping) : point vert, gris hors ligne.
    /// Renvoie `true` si on clique dessus (ouvre les réglages).
    fn online_badge(&self, ui: &mut egui::Ui, narrow: bool, roomy: bool) -> bool {
        let tr = self.tr();
        if !self.settings.share {
            let b = egui::Button::new(RichText::new(ph::GLOBE_X).size(18.0).color(DIM)).frame(false);
            return ui.add(b).tip(tr.tip_share_off).clicked();
        }
        let (status, online) = {
            let n = self.net.lock().unwrap();
            (n.status.clone(), n.online)
        };
        let short = |s: &str| if narrow { String::new() } else { s.to_string() };
        let (dot, text, tip) = match (&status, online) {
            (Status::Online, Some(o)) => {
                let full = if o.online == 1 { tr.online_one } else { tr.online_fmt };
                let label = fmt(if roomy { full } else { tr.online_short_fmt }, &[("n", &o.online)]);
                let text = if narrow { o.online.to_string() } else { label };
                (GREEN, text, fmt(tr.online_tip_fmt, &[("n", &o.online), ("m", &o.in_match)]))
            }
            (Status::Offline(e), _) => (DIM, short(tr.offline), format!("{}\n{e}", tr.tip_rep_offline)),
            (Status::Banned, _) => (RED, short(tr.offline), tr.st_banned.to_string()),
            (Status::TooManyInstalls, _) => (ORANGE, short(tr.offline), tr.st_too_many.to_string()),
            _ => (DIM, "…".to_string(), tr.st_connecting.to_string()),
        };
        // De droite à gauche : le texte, puis le point à sa gauche.
        let col = if dot == GREEN { TEXT } else { DIM };
        let r = ui.add(egui::Button::new(RichText::new(text).size(14.5).color(col)).frame(false)).tip(&tip);
        let (rect, dot_r) = ui.allocate_exact_size(egui::vec2(10.0, 18.0), egui::Sense::click());
        ui.painter().circle_filled(rect.center(), 4.5, dot);
        r.clicked() || dot_r.tip(tip).clicked()
    }

    // ------------------------------------------------------------------
    // Direct
    // ------------------------------------------------------------------

    fn live_tab(&mut self, ui: &mut egui::Ui) {
        let tr = self.tr();
        ui.horizontal(|ui| match self.my_id() {
            Some(id) => {
                let name = self.detected.my_name.clone().unwrap_or_else(|| "?".into());
                ui.label(RichText::new(format!("{}  {name}", ph::IDENTIFICATION_CARD)).color(DIM)).tip(id);
            }
            None => {
                ui.label(RichText::new(format!("{}  {}", ph::WARNING, tr.me_unknown)).color(ORANGE));
            }
        });
        // Carte du match en cours, sur la même ligne.
        if let Some(m) = &self.live {
            let r = ui.min_rect();
            ui.painter().text(
                egui::pos2(r.right(), r.top() + 10.0),
                egui::Align2::RIGHT_CENTER,
                format!("{}  {}", ph::MAP_PIN, arena_name(&m.arena)),
                egui::FontId::proportional(16.0),
                DIM,
            );
        }
        ui.add_space(8.0);

        let Some(m) = &self.live else {
            ui.add_space(50.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(ph::BROADCAST).size(64.0).color(Color32::from_rgb(70, 72, 88)));
                ui.add_space(6.0);
                ui.label(RichText::new(tr.live_none).size(22.0).color(TEXT));
                ui.label(RichText::new(tr.live_help).color(DIM));
                if self.api_disabled_in_ini() {
                    ui.add_space(14.0);
                    if ui.button(RichText::new(format!("{}  {}", ph::WARNING, tr.live_api_off)).color(ORANGE)).clicked() {
                        self.tab = Tab::Settings;
                    }
                }
            });
            return;
        };

        let score_of = |team: i64| {
            m.teams
                .iter()
                .find(|t| t.num == team)
                .map(|t| t.score)
                .unwrap_or_else(|| m.players.iter().filter(|lp| lp.p.team == team).map(|lp| lp.p.goals).sum())
        };
        ui.vertical_centered(|ui| scoreboard_hud(ui, m, tr, score_of(0), score_of(1)));
        let rv = {
            let n = self.net.lock().unwrap();
            RepView {
                share: self.settings.share,
                offline: matches!(n.status, Status::Offline(_) | Status::Banned | Status::TooManyInstalls),
                rep: n.rep.clone(),
            }
        };
        let mut open_settings = false;
        if !rv.share {
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("{}  {}", ph::LOCK_SIMPLE, tr.live_share_off)).color(DIM));
                open_settings = ui.small_button(tr.live_share_btn).clicked();
            });
        }
        ui.add_space(12.0);
        // Comme dans le jeu : en fin de match, l'équipe gagnante passe en haut.
        let order = if m.ended && m.winner == Some(1) { [1, 0] } else { [0, 1] };
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for (i, team) in order.into_iter().enumerate() {
                if i > 0 {
                    ui.add_space(16.0);
                }
                team_board(ui, m, team, score_of(team), tr, &rv);
            }
        });
        if open_settings {
            self.tab = Tab::Settings;
        }
    }

    // ------------------------------------------------------------------
    // Joueurs
    // ------------------------------------------------------------------

    fn players_tab(&mut self, ui: &mut egui::Ui) {
        let tr = self.tr();
        if self.players_dirty {
            self.players = self.db.as_ref().and_then(|d| d.all_stats().ok()).unwrap_or_default();
            self.players_dirty = false;
        }
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.search)
                    .hint_text(format!("{}  {}", ph::MAGNIFYING_GLASS, tr.search_hint))
                    .desired_width(240.0),
            );
            egui::ComboBox::from_id_salt("sort")
                .selected_text(match self.sort {
                    SortBy::Recent => format!("{} {}", ph::CLOCK_COUNTER_CLOCKWISE, tr.sort_recent),
                    SortBy::Against => format!("{} {}", ph::SWORD, tr.sort_against),
                    SortBy::Worst => format!("{} {}", ph::THUMBS_DOWN, tr.sort_worst),
                    SortBy::Name => format!("{} {}", ph::TEXT_AA, tr.sort_name),
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.sort, SortBy::Recent, format!("{} {}", ph::CLOCK_COUNTER_CLOCKWISE, tr.sort_recent));
                    ui.selectable_value(&mut self.sort, SortBy::Against, format!("{} {}", ph::SWORD, tr.sort_against));
                    ui.selectable_value(&mut self.sort, SortBy::Worst, format!("{} {}", ph::THUMBS_DOWN, tr.sort_worst));
                    ui.selectable_value(&mut self.sort, SortBy::Name, format!("{} {}", ph::TEXT_AA, tr.sort_name));
                });
            ui.label(RichText::new(format!("{} {}", ph::USERS, self.players.len())).color(DIM));
        });
        ui.add_space(8.0);
        if self.players.is_empty() {
            ui.add_space(40.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(ph::USERS).size(56.0).color(Color32::from_rgb(70, 72, 88)));
                ui.label(RichText::new(tr.no_players).color(DIM));
            });
            return;
        }
        let q = self.search.to_lowercase();
        let mut list: Vec<&PlayerStats> = self
            .players
            .iter()
            .filter(|p| q.is_empty() || p.name.to_lowercase().contains(&q) || p.id.to_lowercase().contains(&q))
            .collect();
        match self.sort {
            SortBy::Recent => list.sort_by_key(|p| std::cmp::Reverse(p.last_seen)),
            SortBy::Against => list.sort_by_key(|p| std::cmp::Reverse((p.against, p.last_seen))),
            SortBy::Worst => list.sort_by_key(|p| std::cmp::Reverse((p.neg - p.pos, p.neg, p.last_seen))),
            SortBy::Name => list.sort_by_key(|p| p.name.to_lowercase()),
        }
        let lang = self.settings.lang;
        let wide = ui.available_width() > 640.0;
        let selected = self.detail.as_ref().map(|d| d.stats.id.clone());
        let mut clicked: Option<String> = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            w::card().inner_margin(egui::Margin::symmetric(12, 10)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                let cols = if wide { 7 } else { 4 };
                let gap = ((ui.available_width() - 620.0) / cols as f32).clamp(16.0, 70.0);
                egui::Grid::new("players").striped(true).num_columns(cols).spacing([gap, 8.0]).min_col_width(28.0).show(ui, |ui| {
                    let head = |ui: &mut egui::Ui, icon: &str, tip: &str| {
                        ui.label(RichText::new(icon).strong().color(DIM).size(17.0)).tip(tip);
                    };
                    ui.label(RichText::new(tr.col_name).strong().color(DIM));
                    if wide {
                        head(ui, ph::GAME_CONTROLLER, tr.tip_platform);
                    }
                    head(ui, ph::SWORD, tr.tip_against);
                    if wide {
                        head(ui, ph::HANDSHAKE, tr.tip_with);
                        head(ui, ph::TROPHY, tr.tip_record);
                    }
                    head(ui, ph::THUMBS_UP, tr.tip_rep_col);
                    head(ui, ph::CALENDAR, tr.tip_last);
                    ui.end_row();

                    for p in list {
                        ui.horizontal(|ui| {
                            let mut name = RichText::new(&p.name).strong().size(16.0);
                            if p.neg > p.pos {
                                name = name.color(RED);
                            }
                            if ui.selectable_label(selected.as_deref() == Some(&p.id), name).clicked() {
                                clicked = Some(p.id.clone());
                            }
                            if p.names_count > 1 {
                                ui.label(RichText::new(format!("{}{}", ph::CLOCK_COUNTER_CLOCKWISE, p.names_count - 1)).small().color(DIM))
                                    .tip(tr.d_names);
                            }
                        });
                        if wide {
                            w::platform_badge(ui, &p.platform);
                        }
                        ui.label(p.against.to_string());
                        if wide {
                            ui.label(p.with.to_string());
                            ui.label(
                                RichText::new(format!("{}-{}", p.wins_against, p.losses_against)).color(
                                    if p.wins_against > p.losses_against {
                                        GREEN
                                    } else if p.wins_against < p.losses_against {
                                        RED
                                    } else {
                                        TEXT
                                    },
                                ),
                            );
                        }
                        rep_labels(ui, p.neg, p.pos, 15.0);
                        ui.label(RichText::new(fmt_date(p.last_seen, lang, true)).color(DIM)).tip(fmt_date(p.last_seen, lang, false));
                        ui.end_row();
                    }
                });
            });
        });
        if let Some(id) = clicked {
            self.open_detail(&id);
        }
    }

    fn open_detail(&mut self, id: &str) {
        let Some(db) = &self.db else { return };
        let Ok(Some(stats)) = db.stats(id) else {
            self.detail = None;
            return;
        };
        let notes = match &self.detail {
            Some(d) if d.stats.id == id => d.notes.clone(),
            _ => stats.notes.clone(),
        };
        self.detail = Some(PlayerDetail {
            names: db.names(id).unwrap_or_default(),
            matches: db.player_matches(id).unwrap_or_default(),
            notes,
            stats,
        });
    }

    fn detail_panel(&mut self, ctx: &egui::Context) {
        let tr = self.tr();
        let lang = self.settings.lang;
        let mut close = false;
        let mut save_notes: Option<(String, String)> = None;
        let mut vote_change: Option<(String, String, Option<i64>)> = None;
        let Some(d) = &mut self.detail else { return };
        egui::SidePanel::right("detail")
            .default_width(400.0)
            .min_width(320.0)
            .resizable(true)
            .frame(egui::Frame::new().fill(w::PANEL).inner_margin(egui::Margin::same(14)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&d.stats.name).strong().size(22.0).color(if d.stats.neg > d.stats.pos { RED } else { TEXT }));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button(RichText::new(ph::X).size(16.0)).clicked() {
                            close = true;
                        }
                    });
                });
                ui.horizontal(|ui| {
                    w::platform_badge(ui, &d.stats.platform);
                    let short: String = rl_paths::id_key(&d.stats.id).chars().take(26).collect();
                    ui.label(RichText::new(short).small().color(DIM)).tip(&d.stats.id);
                    if ui.small_button(ph::COPY).tip(tr.tip_copy).clicked() {
                        ui.ctx().copy_text(d.stats.id.clone());
                    }
                });
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    let s = &d.stats;
                    ui.label(RichText::new(format!("{} {}", ph::SWORD, s.against)).size(17.0)).tip(tr.tip_against);
                    ui.add_space(6.0);
                    ui.label(RichText::new(format!("{} {}", ph::HANDSHAKE, s.with)).size(17.0)).tip(tr.tip_with);
                    ui.add_space(6.0);
                    ui.label(RichText::new(format!("{} {}-{}", ph::TROPHY, s.wins_against, s.losses_against)).size(17.0)).tip(tr.tip_record);
                    ui.add_space(6.0);
                    ui.label(RichText::new(format!("{} {}", ph::THUMBS_DOWN, s.neg)).size(17.0).color(if s.neg > 0 { RED } else { DIM }))
                        .tip(tr.tip_rep_col);
                    ui.add_space(6.0);
                    ui.label(RichText::new(format!("{} {}", ph::THUMBS_UP, s.pos)).size(17.0).color(if s.pos > 0 { GREEN } else { DIM }))
                        .tip(tr.tip_rep_col);
                });
                ui.label(RichText::new(format!("{} {}", ph::CALENDAR, fmt_date(d.stats.first_seen, lang, false))).color(DIM))
                    .tip(tr.tip_first);
                ui.add_space(8.0);
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    w::section_title(ui, ph::CLOCK_COUNTER_CLOCKWISE, tr.d_names);
                    for n in &d.names {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&n.name).strong());
                            ui.label(RichText::new(format!("{} – {}", fmt_date(n.first_seen, lang, true), fmt_date(n.last_seen, lang, true))).small().color(DIM));
                        });
                    }
                    ui.add_space(10.0);
                    w::section_title(ui, ph::NOTE_PENCIL, tr.d_notes);
                    ui.add(egui::TextEdit::multiline(&mut d.notes).desired_rows(3).desired_width(f32::INFINITY));
                    if d.notes != d.stats.notes && ui.button(format!("{} {}", ph::CHECK, tr.save)).clicked() {
                        save_notes = Some((d.stats.id.clone(), d.notes.clone()));
                    }
                    ui.add_space(10.0);
                    w::section_title(ui, ph::LIST_BULLETS, tr.d_matches);
                    for m in &d.matches {
                        w::card().inner_margin(egui::Margin::same(10)).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal_wrapped(|ui| {
                                let (icon, col, tip) = relation_icon(m.relation, tr);
                                ui.label(RichText::new(icon).color(col)).tip(tip);
                                result_icon(ui, tr, m.won, m.abandoned);
                                ui.label(fmt_date(m.ended_at, lang, true));
                                ui.label(RichText::new(arena_name(&m.arena)).color(DIM));
                                if m.name != d.stats.name {
                                    ui.label(RichText::new(format!("« {} »", m.name)).italics().color(DIM));
                                }
                            });
                            if let Some(v) = vote_selector(ui, tr, m.rep) {
                                vote_change = Some((m.guid.clone(), d.stats.id.clone(), v));
                            }
                        });
                        ui.add_space(4.0);
                    }
                });
            });
        if close {
            self.detail = None;
        }
        if let Some((id, notes)) = save_notes {
            if let Some(db) = &self.db {
                let _ = db.set_notes(&id, &notes);
            }
            if let Some(d) = &mut self.detail {
                d.stats.notes = notes;
            }
            self.players_dirty = true;
        }
        if let Some((guid, id, v)) = vote_change {
            if let Some(db) = &self.db {
                let _ = db.set_vote(&guid, &id, v);
            }
            // 0 retire un vote déjà envoyé (refusé par le serveur après 30 min).
            self.share_votes(&guid, &[(id, v.unwrap_or(0))]);
            self.mark_dirty(true);
        }
    }

    // ------------------------------------------------------------------
    // Matchs
    // ------------------------------------------------------------------

    fn matches_tab(&mut self, ui: &mut egui::Ui) {
        let tr = self.tr();
        let lang = self.settings.lang;
        if ui.checkbox(&mut self.only_pending, format!("{} {}", ph::HOURGLASS, tr.only_pending)).changed() {
            self.matches_dirty = true;
        }
        if self.matches_dirty {
            self.matches = self.db.as_ref().and_then(|d| d.matches(500, self.only_pending).ok()).unwrap_or_default();
            self.matches_dirty = false;
        }
        ui.add_space(8.0);
        if self.matches.is_empty() {
            ui.add_space(40.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(ph::LIST_BULLETS).size(56.0).color(Color32::from_rgb(70, 72, 88)));
                ui.label(RichText::new(tr.no_matches).color(DIM));
            });
            return;
        }
        let mut vote_change: Option<(String, String, Option<i64>)> = None;
        let mut open_player: Option<String> = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for m in &self.matches {
                let pending = m.players.iter().filter(|p| p.rep.is_none()).count();
                let neg = m.players.iter().filter(|p| p.rep == Some(-1)).count();
                let pos = m.players.iter().filter(|p| p.rep == Some(1)).count();
                let (res_icon, res) = match db::won(m.my_team, m.winner_team) {
                    Some(true) => (ph::TROPHY, tr.res_win),
                    Some(false) => (ph::X_CIRCLE, tr.res_loss),
                    None => (ph::MINUS, "—"),
                };
                let mut header = format!("{}    {} {}    {} {}", fmt_date(m.ended_at, lang, true), ph::MAP_PIN, arena_name(&m.arena), res_icon, res);
                if m.abandoned {
                    header.push_str(&format!(" ({})", tr.abandoned));
                }
                if neg > 0 {
                    header.push_str(&format!("    {} {neg}", ph::THUMBS_DOWN));
                }
                if pos > 0 {
                    header.push_str(&format!("    {} {pos}", ph::THUMBS_UP));
                }
                if pending > 0 {
                    header.push_str(&format!("    {} {pending}", ph::HOURGLASS));
                }
                let col = if neg > 0 { RED } else if pending > 0 { ORANGE } else { TEXT };
                w::card().inner_margin(egui::Margin::symmetric(12, 6)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    egui::CollapsingHeader::new(RichText::new(header).color(col))
                        .id_salt(&m.guid)
                        .default_open(pending > 0 && self.only_pending)
                        .show(ui, |ui| {
                            egui::Grid::new(("mp", &m.guid)).num_columns(4).spacing([14.0, 6.0]).show(ui, |ui| {
                                for p in &m.players {
                                    let (icon, c, tip) = relation_icon(p.relation, tr);
                                    ui.label(RichText::new(icon).color(c)).tip(tip);
                                    if ui.link(RichText::new(&p.name).strong().color(w::team_color(p.team))).clicked() {
                                        open_player = Some(p.player_id.clone());
                                    }
                                    ui.label(RichText::new(format!("{} {}  {} {}", ph::STAR, p.score, ph::SOCCER_BALL, p.goals)).color(DIM));
                                    if let Some(v) = vote_selector(ui, tr, p.rep) {
                                        vote_change = Some((m.guid.clone(), p.player_id.clone(), v));
                                    }
                                    ui.end_row();
                                }
                            });
                        });
                });
                ui.add_space(6.0);
            }
        });
        if let Some((guid, id, v)) = vote_change {
            if let Some(db) = &self.db {
                let _ = db.set_vote(&guid, &id, v);
            }
            // 0 retire un vote déjà envoyé (refusé par le serveur après 30 min).
            self.share_votes(&guid, &[(id, v.unwrap_or(0))]);
            self.mark_dirty(true);
        }
        if let Some(id) = open_player {
            self.open_detail(&id);
            self.tab = Tab::Players;
        }
    }

    // ------------------------------------------------------------------
    // Réglages
    // ------------------------------------------------------------------

    fn settings_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let tr = self.tr();
        let before = self.settings.clone();
        let mut test = false;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let wide = ui.available_width() > 860.0;
            let col_w = if wide { (ui.available_width() - 14.0) / 2.0 } else { ui.available_width() };

            let general = |s: &mut Self, ui: &mut egui::Ui| {
                w::card().show(ui, |ui| {
                    ui.set_width(col_w - 28.0);
                    w::section_title(ui, ph::GEAR_SIX, tr.s_general);
                    egui::Grid::new("g_general").num_columns(2).spacing([16.0, 10.0]).show(ui, |ui| {
                        ui.label(format!("{}  {}", ph::TRANSLATE, tr.s_lang));
                        ui.horizontal(|ui| {
                            ui.selectable_value(&mut s.settings.lang, Lang::Fr, "Français");
                            ui.selectable_value(&mut s.settings.lang, Lang::En, "English");
                        });
                        ui.end_row();
                        ui.label(format!("{}  {}", ph::ARROW_CIRCLE_UP, tr.s_updates));
                        ui.horizontal(|ui| {
                            ui.checkbox(&mut s.settings.check_updates, "");
                            w::info(ui, tr.tip_updates);
                        });
                        ui.end_row();
                        ui.label(format!("{}  {}", ph::TEXT_AA, tr.s_scale));
                        ui.add(
                            egui::Slider::new(&mut s.settings.ui_scale, 0.8..=1.8)
                                .step_by(0.05)
                                .custom_formatter(|v, _| format!("{:.0} %", v * 100.0)),
                        );
                        ui.end_row();
                    });
                    ui.add_space(6.0);
                    if ui.button(format!("{}  {}", ph::HAND_WAVING, tr.s_intro)).clicked() {
                        s.wizard = Some(Wizard { step: 0, autostart: s.autostart });
                    }
                });
            };

            let vote = |s: &mut Self, ui: &mut egui::Ui, test: &mut bool| {
                w::card().show(ui, |ui| {
                    ui.set_width(col_w - 28.0);
                    w::section_title(ui, ph::SKULL, tr.s_vote);
                    egui::Grid::new("g_vote").num_columns(2).spacing([16.0, 10.0]).show(ui, |ui| {
                        ui.label(format!("{}  {}", ph::BELL, tr.s_enabled));
                        ui.checkbox(&mut s.settings.vote_popup, "");
                        ui.end_row();

                        ui.label(format!("{}  {}", ph::MONITOR, tr.s_display));
                        ui.horizontal(|ui| {
                            ui.selectable_value(&mut s.settings.vote_display, VoteDisplay::InApp, format!("{} {}", ph::APP_WINDOW, tr.s_inapp))
                                .tip(tr.tip_inapp);
                            ui.selectable_value(&mut s.settings.vote_display, VoteDisplay::Overlay, format!("{} {}", ph::PICTURE_IN_PICTURE, tr.s_overlay))
                                .tip(tr.tip_overlay);
                            w::info(ui, if s.settings.vote_display == VoteDisplay::InApp { tr.tip_inapp } else { tr.tip_overlay });
                        });
                        ui.end_row();

                        ui.label(format!("{}  {}", ph::GAME_CONTROLLER, tr.s_hold));
                        ui.horizontal(|ui| {
                            egui::ComboBox::from_id_salt("modifier").selected_text(s.settings.modifier.label()).show_ui(ui, |ui| {
                                for m in Modifier::ALL {
                                    ui.selectable_value(&mut s.settings.modifier, m, m.label());
                                }
                            });
                            w::info(ui, tr.tip_hold);
                        });
                        ui.end_row();

                        ui.label(format!("{}  {}", ph::TIMER, tr.s_timeout));
                        ui.add(egui::Slider::new(&mut s.settings.vote_timeout_secs, 10..=300).suffix(" s"));
                        ui.end_row();

                        ui.label(format!("{}  {}", ph::HOURGLASS, tr.s_on_timeout));
                        ui.horizontal(|ui| {
                            ui.selectable_value(&mut s.settings.timeout_action, TimeoutAction::KeepPending, tr.s_ta_pending);
                            ui.selectable_value(&mut s.settings.timeout_action, TimeoutAction::NotToxic, tr.s_ta_fine);
                        });
                        ui.end_row();

                        ui.label(format!("{}  {}", ph::SPEAKER_HIGH, tr.s_sound));
                        ui.checkbox(&mut s.settings.sound, "");
                        ui.end_row();

                        ui.label(format!("{}  {}", ph::WIFI_SLASH, tr.s_offline));
                        ui.horizontal(|ui| {
                            ui.checkbox(&mut s.settings.record_offline, "");
                            w::info(ui, tr.tip_offline);
                        });
                        ui.end_row();
                    });
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button(format!("{}  {}", ph::PLAY, tr.s_test)).clicked() {
                            *test = true;
                        }
                        let (txt, col) = match s.pad_status {
                            Some(PadKind::PlayStation) => (format!("{} PS", ph::GAME_CONTROLLER), GREEN),
                            Some(PadKind::Xbox) => (format!("{} Xbox", ph::GAME_CONTROLLER), GREEN),
                            None => (format!("{} —", ph::GAME_CONTROLLER), DIM),
                        };
                        ui.label(RichText::new(txt).color(col));
                        w::info(ui, tr.s_pads_info);
                    });
                });
            };

            let share = |s: &mut Self, ui: &mut egui::Ui| {
                w::card().show(ui, |ui| {
                    ui.set_width(col_w - 28.0);
                    w::section_title(ui, ph::GLOBE, tr.s_share);
                    ui.checkbox(&mut s.settings.share, RichText::new(tr.s_share_on).strong());
                    ui.add(egui::Label::new(RichText::new(tr.s_share_what).small().color(DIM)).wrap());
                    ui.add_space(6.0);
                    let (status, online, queued) = {
                        let n = s.net.lock().unwrap();
                        (n.status.clone(), n.online, n.queued)
                    };
                    let (icon, col, text, tip) = match &status {
                        _ if !s.settings.share => (ph::GLOBE_X, DIM, tr.st_off.to_string(), String::new()),
                        Status::Off | Status::Connecting => (ph::HOURGLASS, DIM, tr.st_connecting.to_string(), String::new()),
                        Status::Online => {
                            let text = match online {
                                Some(o) => fmt(tr.st_online_fmt, &[("n", &o.online)]),
                                None => tr.st_connected.to_string(),
                            };
                            (ph::CHECK_CIRCLE, GREEN, text, String::new())
                        }
                        Status::Offline(e) => (ph::CLOUD_SLASH, ORANGE, tr.st_offline.to_string(), e.clone()),
                        Status::Banned => (ph::PROHIBIT, RED, tr.st_banned.to_string(), String::new()),
                        Status::TooManyInstalls => (ph::WARNING, ORANGE, tr.st_too_many.to_string(), String::new()),
                    };
                    ui.horizontal_wrapped(|ui| {
                        let r = ui.label(RichText::new(format!("{icon} {text}")).color(col));
                        if !tip.is_empty() {
                            r.tip(tip);
                        }
                        if queued > 0 && s.settings.share {
                            ui.label(RichText::new(format!("· {} {}", ph::CLOUD_ARROW_UP, fmt(tr.s_queued_fmt, &[("n", &queued)]))).color(DIM));
                        }
                    });
                    ui.add_space(4.0);
                    ui.hyperlink_to(format!("{}  {}", ph::CHART_BAR, tr.s_site), s.settings.server_url.trim());
                    // Supprimer mes données : seulement si une identité existe sur ce PC.
                    if net::has_identity() || s.forget_pending {
                        ui.add_space(6.0);
                        ui.horizontal_wrapped(|ui| {
                            if s.forget_pending {
                                ui.add(egui::Spinner::new());
                                ui.label(RichText::new(tr.s_forget).color(DIM));
                            } else if s.forget_armed {
                                let yes = egui::Button::new(RichText::new(format!("{} {}", ph::TRASH, tr.s_forget_confirm)).strong()).fill(Color32::from_rgb(150, 35, 45));
                                if ui.add(yes).clicked() {
                                    s.forget_armed = false;
                                    s.forget_pending = true;
                                    s.net.lock().unwrap().forget = true;
                                    net::kick(&s.net_kick);
                                }
                                if ui.button(tr.s_cancel).clicked() {
                                    s.forget_armed = false;
                                }
                            } else {
                                if ui.button(format!("{} {}", ph::TRASH, tr.s_forget)).clicked() {
                                    s.forget_armed = true;
                                }
                                w::info(ui, tr.tip_forget);
                            }
                        });
                    }
                    egui::CollapsingHeader::new(RichText::new(tr.s_advanced).color(DIM)).id_salt("share_adv").show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(tr.s_server);
                            ui.add(egui::TextEdit::singleline(&mut s.settings.server_url).desired_width(240.0));
                            if s.settings.server_url != net::DEFAULT_SERVER && ui.small_button(tr.s_default).clicked() {
                                s.settings.server_url = net::DEFAULT_SERVER.into();
                            }
                        });
                    });
                });
            };

            let api = |s: &mut Self, ui: &mut egui::Ui| {
                w::card().show(ui, |ui| {
                    ui.set_width(col_w - 28.0);
                    ui.horizontal(|ui| {
                        w::section_title(ui, ph::LINK, tr.s_api);
                        w::info(ui, tr.tip_api);
                    });
                    match s.ini.clone() {
                        Some(ini) => {
                            match ini.packet_rate {
                                Some(r) if r > 0.0 => {
                                    ui.label(RichText::new(format!("{} {}", ph::CHECK_CIRCLE, fmt(tr.s_api_on_fmt, &[("n", &r)]))).color(GREEN))
                                        .tip(ini.path.display().to_string());
                                }
                                _ => {
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new(format!("{} {}", ph::WARNING, tr.s_api_off)).strong().color(ORANGE))
                                            .tip(ini.path.display().to_string());
                                        if ui.button(RichText::new(format!("{} {}", ph::LIGHTNING, tr.s_enable)).strong()).clicked() {
                                            match rl_paths::set_packet_rate(&ini.path, 30) {
                                                Ok(()) => s.toast(format!("{} {}", ph::CHECK_CIRCLE, tr.s_enabled_ok)),
                                                Err(e) => s.toast(format!("{} : {e}", tr.error)),
                                            }
                                            s.ini = s.detected.install_dir.as_deref().and_then(rl_paths::read_stats_ini);
                                        }
                                    });
                                }
                            }
                            if let Some(p) = s.ini.as_ref().and_then(|i| i.port) {
                                if p != s.settings.port {
                                    ui.label(RichText::new(format!("{} {}", ph::WARNING, fmt(tr.s_port_mismatch_fmt, &[("n", &p)]))).color(ORANGE));
                                }
                            }
                        }
                        None => {
                            ui.label(RichText::new(format!("{} {}", ph::WARNING, tr.s_rl_missing)).color(ORANGE));
                        }
                    }
                    egui::CollapsingHeader::new(RichText::new(tr.s_advanced).color(DIM)).id_salt("api_adv").show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(tr.s_host);
                            ui.add(egui::TextEdit::singleline(&mut s.settings.host).desired_width(130.0));
                            ui.label(tr.s_port);
                            ui.add(egui::DragValue::new(&mut s.settings.port).range(1..=65535));
                        });
                    });
                });
            };

            let identity = |s: &mut Self, ui: &mut egui::Ui| {
                w::card().show(ui, |ui| {
                    ui.set_width(col_w - 28.0);
                    w::section_title(ui, ph::IDENTIFICATION_CARD, tr.s_identity);
                    match &s.detected.my_id {
                        Some(id) => {
                            let name = s.detected.my_name.clone().unwrap_or_else(|| "?".into());
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(format!("{} {name}", ph::CHECK_CIRCLE)).color(GREEN));
                                w::platform_badge(ui, rl_paths::platform_of(id));
                            })
                            .response
                            .tip(id);
                        }
                        None => {
                            ui.label(RichText::new(format!("{} {}", ph::WARNING, tr.s_not_detected)).color(ORANGE));
                        }
                    }
                    egui::CollapsingHeader::new(RichText::new(tr.s_advanced).color(DIM)).id_salt("id_adv").show(ui, |ui| {
                        ui.label(tr.s_my_id);
                        ui.add(egui::TextEdit::singleline(&mut s.settings.my_id_override).hint_text("Epic|…|0").desired_width(f32::INFINITY));
                        ui.label("Launch.log");
                        let hint = s.detected.log_path.as_ref().map(|p| p.display().to_string()).unwrap_or_default();
                        ui.add(egui::TextEdit::singleline(&mut s.settings.log_path_override).hint_text(hint).desired_width(f32::INFINITY));
                        if ui.button(format!("{} {}", ph::ARROWS_CLOCKWISE, tr.s_redetect)).clicked() {
                            s.detected = rl_paths::detect(&s.settings.log_path_override);
                            s.ini = s.detected.install_dir.as_deref().and_then(rl_paths::read_stats_ini);
                        }
                    });
                });
            };

            let background = |s: &mut Self, ui: &mut egui::Ui| {
                w::card().show(ui, |ui| {
                    ui.set_width(col_w - 28.0);
                    w::section_title(ui, ph::TRAY, tr.s_background);
                    egui::Grid::new("g_bg").num_columns(2).spacing([16.0, 10.0]).show(ui, |ui| {
                        ui.label(format!("{}  {}", ph::POWER, tr.s_autostart));
                        let mut on = s.autostart;
                        if ui.checkbox(&mut on, "").changed() {
                            match system::set_autostart(on, s.settings.autostart_hidden) {
                                Ok(()) => s.autostart = on,
                                Err(e) => s.toast(format!("{} : {e}", tr.error)),
                            }
                        }
                        ui.end_row();

                        ui.label(format!("{}  {}", ph::EYE_SLASH, tr.s_start_hidden));
                        ui.horizontal(|ui| {
                            ui.add_enabled(s.autostart, egui::Checkbox::new(&mut s.settings.autostart_hidden, ""));
                            w::info(ui, tr.tip_start_hidden);
                        });
                        ui.end_row();

                        ui.label(format!("{}  {}", ph::X_SQUARE, tr.s_close_tray));
                        ui.horizontal(|ui| {
                            ui.checkbox(&mut s.settings.close_to_tray, "");
                            w::info(ui, tr.tip_close_tray);
                        });
                        ui.end_row();
                    });
                    ui.add_space(6.0);
                    if ui.button(format!("{}  {}", ph::TRAY, tr.s_hide_now)).clicked() {
                        system::hide_main_window();
                    }
                });
            };

            let data = |s: &mut Self, ui: &mut egui::Ui| {
                w::card().show(ui, |ui| {
                    ui.set_width(col_w - 28.0);
                    w::section_title(ui, ph::DATABASE, tr.s_data);
                    let dir = settings::data_dir();
                    ui.horizontal(|ui| {
                        if ui.button(format!("{} {}", ph::FOLDER_OPEN, tr.s_open)).clicked() {
                            let _ = std::process::Command::new("explorer").arg(&dir).spawn();
                        }
                        ui.add(egui::Label::new(RichText::new(dir.display().to_string()).small().color(DIM)).truncate()).tip(dir.display().to_string());
                    });
                    if let Some(e) = &s.db_error {
                        ui.label(RichText::new(format!("{} {} : {e}", ph::WARNING, tr.error)).color(RED));
                    }
                });
            };

            if wide {
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(col_w);
                        general(self, ui);
                        ui.add_space(12.0);
                        share(self, ui);
                        ui.add_space(12.0);
                        vote(self, ui, &mut test);
                    });
                    ui.add_space(14.0);
                    ui.vertical(|ui| {
                        ui.set_width(col_w);
                        api(self, ui);
                        ui.add_space(12.0);
                        identity(self, ui);
                        ui.add_space(12.0);
                        background(self, ui);
                        ui.add_space(12.0);
                        data(self, ui);
                    });
                });
            } else {
                general(self, ui);
                ui.add_space(12.0);
                share(self, ui);
                ui.add_space(12.0);
                api(self, ui);
                ui.add_space(12.0);
                vote(self, ui, &mut test);
                ui.add_space(12.0);
                identity(self, ui);
                ui.add_space(12.0);
                background(self, ui);
                ui.add_space(12.0);
                data(self, ui);
            }
        });

        if test {
            self.test_vote(ctx);
        }
        if self.settings != before {
            self.on_share_changed(before.share);
            if self.settings.host != before.host || self.settings.port != before.port {
                if let Ok(mut t) = self.api_target.lock() {
                    *t = (self.settings.host.clone(), self.settings.port);
                }
                self.api_reconnect.store(true, Ordering::SeqCst);
            }
            self.pad_modifier.store(self.settings.modifier.to_u8(), Ordering::Relaxed);
            if self.settings.autostart_hidden != before.autostart_hidden && self.autostart {
                let _ = system::set_autostart(true, self.settings.autostart_hidden);
            }
            self.settings.save();
        }
    }

    // ------------------------------------------------------------------
    // Introduction (premier lancement)
    // ------------------------------------------------------------------

    fn finish_wizard(&mut self, apply_autostart: bool) {
        let Some(wz) = self.wizard.take() else { return };
        if apply_autostart {
            match system::set_autostart(wz.autostart, self.settings.autostart_hidden) {
                Ok(()) => self.autostart = wz.autostart,
                Err(e) => {
                    let msg = format!("{} : {e}", self.tr().error);
                    self.toast(msg);
                }
            }
        }
        self.settings.onboarded = true;
        self.settings.save();
        self.tab = Tab::Live;
    }

    fn wizard_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let Some(wz) = &self.wizard else { return };
        let (mut step, mut autostart) = (wz.step, wz.autostart);
        let before = self.settings.clone();
        let mut test = false;
        let mut finish = None;

        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.vertical_centered(|ui| {
                // Colonne centrée, mais contenu aligné à gauche.
                let layout = egui::Layout::top_down(egui::Align::Min);
                ui.allocate_ui_with_layout(egui::vec2(ui.available_width().min(680.0), 0.0), layout, |ui| {
                    let tr = self.tr();
                    // Progression + « Passer ».
                    ui.horizontal(|ui| {
                        for i in 0..WIZARD_STEPS {
                            let (icon, col) = if i == step {
                                (ph::CIRCLE, RED)
                            } else if i < step {
                                (ph::CHECK_CIRCLE, GREEN)
                            } else {
                                (ph::CIRCLE, DIM)
                            };
                            ui.label(RichText::new(icon).size(16.0).color(col));
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if step + 1 < WIZARD_STEPS && ui.add(egui::Button::new(RichText::new(tr.w_skip).color(DIM)).frame(false)).clicked() {
                                finish = Some(false);
                            }
                        });
                    });
                    ui.add_space(10.0);

                    w::card().fill(w::PANEL).inner_margin(egui::Margin::same(22)).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.set_min_height(320.0);
                        match step {
                            0 => self.wz_welcome(ui),
                            1 => self.wz_rocket_league(ui),
                            2 => self.wz_screens(ui),
                            3 => self.wz_pad(ui, &mut test),
                            4 => self.wz_share(ui),
                            5 => self.wz_background(ui, &mut autostart),
                            _ => self.wz_done(ui, autostart),
                        }
                    });

                    ui.add_space(12.0);
                    let tr = self.tr();
                    ui.horizontal(|ui| {
                        let big = |s: String| egui::Button::new(RichText::new(s).size(17.0)).min_size(egui::vec2(130.0, 36.0));
                        if step > 0 && ui.add(big(format!("{}  {}", ph::ARROW_LEFT, tr.w_back))).clicked() {
                            step -= 1;
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if step + 1 < WIZARD_STEPS {
                                let b = big(format!("{}  {}", tr.w_next, ph::ARROW_RIGHT)).fill(Color32::from_rgb(150, 45, 55));
                                if ui.add(b).clicked() {
                                    step += 1;
                                }
                            } else {
                                let b = big(format!("{}  {}", ph::ROCKET_LAUNCH, tr.w_go)).fill(Color32::from_rgb(40, 110, 65));
                                if ui.add(b).clicked() {
                                    finish = Some(true);
                                }
                            }
                        });
                    });
                });
            });
        });

        if let Some(wz) = &mut self.wizard {
            wz.step = step;
            wz.autostart = autostart;
        }
        if self.settings != before {
            self.on_share_changed(before.share);
            self.pad_modifier.store(self.settings.modifier.to_u8(), Ordering::Relaxed);
            self.settings.save();
        }
        if test {
            self.test_vote(ctx);
        }
        if let Some(apply) = finish {
            self.finish_wizard(apply);
        }
    }

    fn wz_header(ui: &mut egui::Ui, icon: &str, title: &str, col: Color32) {
        ui.horizontal(|ui| {
            ui.label(RichText::new(icon).size(30.0).color(col));
            ui.label(RichText::new(title).strong().size(26.0).color(TEXT));
        });
        ui.add_space(14.0);
    }

    /// Ligne d'état : coche verte ou avertissement orange.
    fn wz_status(ui: &mut egui::Ui, ok: bool, text: &str) -> egui::Response {
        let (icon, col) = if ok { (ph::CHECK_CIRCLE, GREEN) } else { (ph::WARNING, ORANGE) };
        ui.horizontal(|ui| {
            ui.label(RichText::new(icon).size(20.0).color(col));
            ui.label(RichText::new(text).size(17.0).color(if ok { TEXT } else { ORANGE }));
        })
        .response
    }

    fn wz_welcome(&mut self, ui: &mut egui::Ui) {
        let tr = self.tr();
        ui.vertical_centered(|ui| {
            ui.label(RichText::new(ph::SKULL).size(64.0).color(RED));
            ui.label(RichText::new(APP_NAME).strong().size(32.0).color(TEXT));
            ui.add_space(4.0);
            ui.label(RichText::new(format!("{} {}", ph::HAND_WAVING, tr.w_welcome)).size(22.0));
            ui.label(RichText::new(tr.w_welcome_sub).size(16.0).color(DIM));
        });
        ui.add_space(22.0);
        egui::Grid::new("wz_lang").num_columns(2).spacing([18.0, 14.0]).show(ui, |ui| {
            ui.label(RichText::new(format!("{}  {}", ph::TRANSLATE, tr.s_lang)).size(17.0));
            ui.horizontal(|ui| {
                for (l, name) in [(Lang::Fr, "Français"), (Lang::En, "English")] {
                    ui.selectable_value(&mut self.settings.lang, l, RichText::new(name).size(17.0));
                }
            });
            ui.end_row();
            ui.label(RichText::new(format!("{}  {}", ph::TEXT_AA, tr.s_scale)).size(17.0));
            ui.add(
                egui::Slider::new(&mut self.settings.ui_scale, 0.8..=1.8)
                    .step_by(0.05)
                    .custom_formatter(|v, _| format!("{:.0} %", v * 100.0)),
            );
            ui.end_row();
        });
    }

    fn wz_rocket_league(&mut self, ui: &mut egui::Ui) {
        let tr = self.tr();
        Self::wz_header(ui, ph::ROCKET_LAUNCH, "Rocket League", BLUE);

        match &self.detected.install_dir {
            Some(dir) => {
                Self::wz_status(ui, true, tr.w_rl_found).tip(dir.display().to_string());
            }
            None => {
                Self::wz_status(ui, false, tr.s_rl_missing);
            }
        }
        ui.add_space(6.0);
        match (&self.detected.my_id, &self.detected.my_name) {
            (Some(id), name) => {
                let name = name.clone().unwrap_or_else(|| "?".into());
                ui.horizontal(|ui| {
                    Self::wz_status(ui, true, &fmt(tr.w_account_fmt, &[("n", &name)]));
                    w::platform_badge(ui, rl_paths::platform_of(id));
                });
            }
            (None, _) => {
                Self::wz_status(ui, false, tr.w_account_missing);
            }
        }
        ui.add_space(6.0);
        let ini = self.ini.clone();
        match ini.as_ref().and_then(|i| i.packet_rate) {
            Some(r) if r > 0.0 => {
                Self::wz_status(ui, true, &format!("{} : {}", tr.s_api, fmt(tr.s_api_on_fmt, &[("n", &r)])));
            }
            _ => {
                Self::wz_status(ui, false, tr.w_api_need);
                if let Some(ini) = &ini {
                    ui.add_space(6.0);
                    let b = egui::Button::new(RichText::new(format!("{}  {}", ph::LIGHTNING, tr.s_enable)).strong().size(17.0))
                        .fill(Color32::from_rgb(150, 45, 55))
                        .min_size(egui::vec2(160.0, 34.0));
                    if ui.add(b).clicked() {
                        match rl_paths::set_packet_rate(&ini.path, 30) {
                            Ok(()) => self.toast(format!("{} {}", ph::CHECK_CIRCLE, tr.s_enabled_ok)),
                            Err(e) => self.toast(format!("{} : {e}", tr.error)),
                        }
                        self.ini = self.detected.install_dir.as_deref().and_then(rl_paths::read_stats_ini);
                    }
                }
            }
        }
        ui.add_space(8.0);
        ui.label(RichText::new(format!("{}  {}", ph::INFO, tr.w_restart)).color(DIM));
        ui.add_space(10.0);
        if ui.button(format!("{}  {}", ph::ARROWS_CLOCKWISE, tr.s_redetect)).clicked() {
            self.detected = rl_paths::detect(&self.settings.log_path_override);
            self.ini = self.detected.install_dir.as_deref().and_then(rl_paths::read_stats_ini);
        }
    }

    /// Grande case à choisir (introduction).
    fn wz_choice(ui: &mut egui::Ui, tr: &T, on: bool, icons: &str, title: &str, sub: &str, rec: bool) -> bool {
        {
            let frame = egui::Frame::new()
                .fill(if on { CARD_HI } else { CARD })
                .stroke(if on { egui::Stroke::new(2.0_f32, RED) } else { egui::Stroke::new(1.0_f32, Color32::from_rgb(60, 62, 78)) })
                .corner_radius(CornerRadius::same(10))
                .inner_margin(egui::Margin::same(14));
            let r = frame
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(icons).size(30.0).color(if on { RED } else { DIM }));
                        ui.vertical(|ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(title).strong().size(19.0).color(TEXT));
                                if rec {
                                    w::badge(ui, &format!("{} {}", ph::STAR, tr.w_recommended), Color32::from_rgb(35, 70, 45), GREEN);
                                }
                            });
                            ui.add(egui::Label::new(RichText::new(sub).color(DIM)).wrap());
                        });
                    });
                })
                .response
                .interact(egui::Sense::click());
            r.clicked()
        }
    }

    fn wz_screens(&mut self, ui: &mut egui::Ui) {
        let tr = self.tr();
        Self::wz_header(ui, ph::MONITOR, tr.w_screen_title, BLUE);
        let choice = |ui: &mut egui::Ui, on: bool, icons: &str, title: &str, sub: &str, rec: bool| Self::wz_choice(ui, tr, on, icons, title, sub, rec);
        let inapp = self.settings.vote_display == VoteDisplay::InApp;
        let two = format!("{}{}", ph::MONITOR, ph::MONITOR);
        if choice(ui, inapp, &two, tr.w_two, tr.w_two_sub, true) {
            self.settings.vote_display = VoteDisplay::InApp;
        }
        ui.add_space(8.0);
        if choice(ui, !inapp, ph::PICTURE_IN_PICTURE, tr.w_one, tr.w_one_sub, false) {
            self.settings.vote_display = VoteDisplay::Overlay;
        }
        ui.add_space(14.0);
        ui.checkbox(&mut self.settings.vote_popup, RichText::new(format!("{}  {}", ph::BELL, tr.w_vote_q)).size(17.0));
    }

    fn wz_pad(&mut self, ui: &mut egui::Ui, test: &mut bool) {
        let tr = self.tr();
        Self::wz_header(ui, ph::GAME_CONTROLLER, tr.w_pad_title, GREEN);
        match self.pad_status {
            Some(k) => {
                let name = if k == PadKind::PlayStation { "PlayStation" } else { "Xbox" };
                Self::wz_status(ui, true, &format!("{} : {name}", tr.tip_pad));
            }
            None => {
                Self::wz_status(ui, false, tr.w_pad_none);
            }
        }
        ui.label(RichText::new(tr.s_pads_info).small().color(DIM));
        ui.add_space(16.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr.w_pad_hold).size(17.0));
            egui::ComboBox::from_id_salt("wz_modifier").selected_text(self.settings.modifier.label()).show_ui(ui, |ui| {
                for m in Modifier::ALL {
                    ui.selectable_value(&mut self.settings.modifier, m, m.label());
                }
            });
            w::info(ui, tr.tip_hold);
        });
        ui.add_space(8.0);
        // Rappel des boutons, avec les vrais symboles de la manette.
        let kind = self.pad_status.unwrap_or(self.pad_kind);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            for (i, b) in self.settings.modifier.buttons().iter().enumerate() {
                if i > 0 {
                    ui.label(RichText::new("+").color(DIM));
                }
                w::pad_glyph(ui, *b, kind);
            }
            if self.settings.modifier != Modifier::None {
                ui.label(RichText::new("+").color(DIM));
                ui.add_space(6.0);
            }
            w::dpad_glyph(ui, false);
            ui.label(RichText::new(tr.h_select).color(DIM));
            ui.add_space(8.0);
            w::dpad_glyph(ui, true);
            ui.label(RichText::new(tr.h_rate).color(DIM));
            ui.add_space(8.0);
            w::pad_glyph(ui, Btn::X, kind);
            ui.label(RichText::new(tr.h_confirm).color(DIM));
            ui.add_space(8.0);
            w::pad_glyph(ui, Btn::B, kind);
            ui.label(RichText::new(tr.h_nobody).color(DIM));
        });
        ui.add_space(18.0);
        let b = egui::Button::new(RichText::new(format!("{}  {}", ph::PLAY, tr.w_pad_test)).size(17.0)).min_size(egui::vec2(180.0, 34.0));
        if ui.add(b).clicked() {
            *test = true;
        }
    }

    fn wz_share(&mut self, ui: &mut egui::Ui) {
        let tr = self.tr();
        Self::wz_header(ui, ph::GLOBE, tr.w_share_title, BLUE);
        ui.add(egui::Label::new(RichText::new(tr.w_share_sub).size(16.0).color(DIM)).wrap());
        ui.add_space(12.0);
        let on = self.settings.share;
        if Self::wz_choice(ui, tr, on, ph::GLOBE, tr.w_share_yes, tr.s_share_what, false) {
            self.settings.share = true;
        }
        ui.add_space(8.0);
        if Self::wz_choice(ui, tr, !on, ph::LOCK_SIMPLE, tr.w_share_no, tr.w_share_no_sub, false) {
            self.settings.share = false;
        }
    }

    fn wz_background(&mut self, ui: &mut egui::Ui, autostart: &mut bool) {
        let tr = self.tr();
        Self::wz_header(ui, ph::TRAY, tr.s_background, ORANGE);
        ui.label(RichText::new(tr.w_bg_sub).size(16.0).color(DIM));
        ui.add_space(16.0);
        let row = |ui: &mut egui::Ui, value: &mut bool, enabled: bool, icon: &str, label: &str, tip: Option<&str>| {
            ui.add_enabled(enabled, egui::Checkbox::new(value, RichText::new(format!("{icon}  {label}")).size(18.0)));
            if let Some(tip) = tip {
                ui.indent(label, |ui| {
                    ui.add(egui::Label::new(RichText::new(tip).color(DIM)).wrap());
                });
            }
            ui.add_space(10.0);
        };
        row(ui, autostart, true, ph::POWER, tr.s_autostart, None);
        row(ui, &mut self.settings.autostart_hidden, *autostart, ph::EYE_SLASH, tr.s_start_hidden, Some(tr.tip_start_hidden));
        row(ui, &mut self.settings.close_to_tray, true, ph::X_SQUARE, tr.s_close_tray, Some(tr.tip_close_tray));
    }

    fn wz_done(&mut self, ui: &mut egui::Ui, autostart: bool) {
        let tr = self.tr();
        ui.vertical_centered(|ui| {
            ui.label(RichText::new(ph::CHECK_CIRCLE).size(64.0).color(GREEN));
            ui.label(RichText::new(tr.w_done_title).strong().size(28.0).color(TEXT));
            ui.add_space(4.0);
            ui.add(egui::Label::new(RichText::new(tr.w_done_sub).size(16.0).color(DIM)).wrap());
        });
        ui.add_space(18.0);
        let s = &self.settings;
        let mut lines: Vec<(&str, String)> = vec![];
        lines.push(if s.vote_display == VoteDisplay::InApp {
            (ph::APP_WINDOW, tr.w_two.to_string())
        } else {
            (ph::PICTURE_IN_PICTURE, tr.w_one.to_string())
        });
        lines.push((ph::GAME_CONTROLLER, format!("{} {}", tr.w_pad_hold, s.modifier.label())));
        lines.push(if s.share { (ph::GLOBE, tr.w_done_share.to_string()) } else { (ph::LOCK_SIMPLE, tr.w_done_local.to_string()) });
        if autostart {
            let mut l = tr.s_autostart.to_string();
            if s.autostart_hidden {
                l.push_str(&format!(" · {}", tr.s_start_hidden));
            }
            lines.push((ph::POWER, l));
        }
        if s.close_to_tray {
            lines.push((ph::TRAY, tr.w_done_tray.to_string()));
        }
        w::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            for (icon, text) in lines {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(icon).size(19.0).color(GREEN));
                    ui.label(RichText::new(text).size(16.0));
                });
                ui.add_space(3.0);
            }
        });
    }

    // ------------------------------------------------------------------
    // Infos
    // ------------------------------------------------------------------

    /// Bandeau « nouvelle version » sous la barre du haut, jusqu'à « Plus tard ».
    fn update_bar(&mut self, ctx: &egui::Context) {
        if !self.settings.check_updates {
            return;
        }
        let Some(r) = self.update.lock().unwrap().newer.clone() else { return };
        if self.settings.skipped_update == r.version {
            return;
        }
        let tr = self.tr();
        egui::TopBottomPanel::top("update_bar")
            .frame(egui::Frame::new().fill(Color32::from_rgb(44, 36, 22)).inner_margin(egui::Margin::symmetric(16, 8)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(ph::ARROW_CIRCLE_UP).size(18.0).color(ORANGE));
                    ui.label(RichText::new(fmt(tr.upd_new_fmt, &[("v", &r.version)])).strong().color(TEXT));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button(tr.upd_later).clicked() {
                            self.settings.skipped_update = r.version.clone();
                            self.settings.save();
                        }
                        let dl = egui::Button::new(RichText::new(format!("{}  {}", ph::DOWNLOAD_SIMPLE, tr.upd_download)).color(Color32::WHITE))
                            .fill(Color32::from_rgb(150, 45, 55));
                        if ui.add(dl).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            ctx.open_url(egui::OpenUrl::new_tab(&r.url));
                        }
                    });
                });
            });
    }

    fn about_tab(&mut self, ui: &mut egui::Ui) {
        let tr = self.tr();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.add_space(24.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(ph::SKULL).size(64.0).color(RED));
                ui.label(RichText::new(APP_NAME).strong().size(34.0).color(TEXT));
                ui.label(RichText::new(format!("v{}", env!("CARGO_PKG_VERSION"))).color(DIM));
                let (newer, checked) = {
                    let u = self.update.lock().unwrap();
                    (u.newer.clone(), u.checked)
                };
                if let Some(r) = newer.filter(|_| self.settings.check_updates) {
                    let text = format!("{}  {}", ph::ARROW_CIRCLE_UP, fmt(tr.upd_new_fmt, &[("v", &r.version)]));
                    ui.hyperlink_to(RichText::new(text).color(ORANGE), r.url);
                } else if checked && self.settings.check_updates {
                    ui.label(RichText::new(format!("{}  {}", ph::CHECK_CIRCLE, tr.upd_ok)).color(GREEN));
                }
                ui.add_space(8.0);
                ui.label(RichText::new(tr.about_tagline).size(17.0));
                ui.add_space(10.0);
                ui.label(RichText::new(format!("{}  {}", ph::HEART, tr.about_made_by)).strong().size(19.0).color(RED));
                ui.add_space(22.0);
                ui.allocate_ui(egui::vec2(ui.available_width().min(560.0), 0.0), |ui| {
                    w::card().show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        for (icon, text) in [
                            (ph::LINK, tr.about_f1),
                            (ph::IDENTIFICATION_CARD, tr.about_f2),
                            (ph::GAME_CONTROLLER, tr.about_f3),
                            (ph::SHIELD_CHECK, tr.about_f4),
                        ] {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(icon).size(20.0).color(GREEN));
                                ui.label(RichText::new(text).size(16.0));
                            });
                            ui.add_space(4.0);
                        }
                    });
                });
                ui.add_space(14.0);
                ui.label(RichText::new(format!("{}  {}", ph::SCALES, tr.about_license)).color(DIM));
                ui.hyperlink_to(format!("{}  GitHub", ph::GITHUB_LOGO), env!("CARGO_PKG_REPOSITORY"));
                ui.add_space(6.0);
                ui.label(RichText::new(tr.about_disclaimer).small().color(DIM));
            });
        });
    }
}

// ----------------------------------------------------------------------
// Vote : rendu commun (dans l'app ou en overlay)
// ----------------------------------------------------------------------

fn apply_vote_input(v: &mut VoteSession, b: Btn) -> Option<VoteAction> {
    let n = v.entries.len();
    if n == 0 {
        return None;
    }
    v.deadline = v.deadline.max(Instant::now() + Duration::from_secs(10));
    match b {
        Btn::Up => v.cursor = (v.cursor + n - 1) % n,
        Btn::Down => v.cursor = (v.cursor + 1) % n,
        Btn::Left => v.entries[v.cursor].rep = (v.entries[v.cursor].rep - 1).max(-1),
        Btn::Right => v.entries[v.cursor].rep = (v.entries[v.cursor].rep + 1).min(1),
        Btn::X => return Some(VoteAction::Confirm),
        Btn::B => return Some(VoteAction::Nobody),
        _ => {}
    }
    None
}

fn vote_keys(ctx: &egui::Context, v: &mut VoteSession) -> Option<VoteAction> {
    let keys = ctx.input(|i| {
        [
            (i.key_pressed(egui::Key::ArrowUp), Btn::Up),
            (i.key_pressed(egui::Key::ArrowDown), Btn::Down),
            (i.key_pressed(egui::Key::ArrowLeft), Btn::Left),
            (i.key_pressed(egui::Key::ArrowRight), Btn::Right),
            (i.key_pressed(egui::Key::Enter), Btn::X),
        ]
    });
    let mut action = None;
    for (pressed, b) in keys {
        if pressed {
            action = action.or(apply_vote_input(v, b));
        }
    }
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        action = Some(VoteAction::Later);
    }
    action
}

/// Renvoie l'action choisie et si l'utilisateur a commencé à déplacer la fenêtre.
fn vote_card(ui: &mut egui::Ui, v: &mut VoteSession, tr: &T, modifier: Modifier, kind: PadKind) -> (Option<VoteAction>, bool) {
    let mut action = None;
    let mut dragged = false;
    let left = v.deadline.saturating_duration_since(Instant::now());

    // Titre (sert aussi de poignée pour déplacer l'overlay) + temps restant.
    ui.horizontal(|ui| {
        let title = ui.add(
            egui::Label::new(RichText::new(format!("{}  {}", ph::SKULL, tr.vote_title.to_uppercase())).size(20.0).color(Color32::WHITE))
                .sense(egui::Sense::click_and_drag()),
        );
        if title.drag_started() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
            dragged = true;
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(RichText::new(format!("{}s", left.as_secs())).size(14.0).color(DIM));
        });
    });
    ui.add_space(4.0);
    let (bar, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 3.0), egui::Sense::hover());
    let frac = (left.as_secs_f32() / v.total_secs.max(1.0)).clamp(0.0, 1.0);
    ui.painter().rect_filled(bar, CornerRadius::ZERO, Color32::from_rgb(40, 42, 54));
    ui.painter().rect_filled(egui::Rect::from_min_size(bar.min, egui::vec2(bar.width() * frac, bar.height())), CornerRadius::ZERO, RED);
    ui.add_space(12.0);

    let mut section: Option<Relation> = None;
    for i in 0..v.entries.len() {
        let selected = i == v.cursor;
        let e = &mut v.entries[i];
        if section != Some(e.relation) {
            section = Some(e.relation);
            let label = match e.relation {
                Relation::Against => tr.vote_opponents,
                Relation::With => tr.vote_mates,
                Relation::Unknown => tr.vote_players,
            };
            if i > 0 {
                ui.add_space(6.0);
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.label(RichText::new(label).size(12.5).color(DIM));
            });
            ui.add_space(2.0);
        }

        let (row, row_resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 44.0), egui::Sense::click());
        let base = if e.team == 0 { Color32::from_rgb(30, 105, 235) } else { Color32::from_rgb(235, 115, 25) };
        let p = ui.painter();
        skew_bar(p, row, scale_color(base, if selected { 0.8 } else { 0.42 }), scale_color(base, 0.1), 8.0);
        if selected {
            let pts = vec![
                egui::pos2(row.left() + 8.0, row.top()),
                egui::pos2(row.right(), row.top()),
                egui::pos2(row.right() - 8.0, row.bottom()),
                egui::pos2(row.left(), row.bottom()),
            ];
            p.add(egui::Shape::closed_line(pts, egui::Stroke::new(1.5_f32, Color32::from_white_alpha(220))));
        }
        let cy = row.center().y;
        let name_rect = p.text(egui::pos2(row.left() + 20.0, cy), egui::Align2::LEFT_CENTER, &e.name, egui::FontId::proportional(18.0), Color32::WHITE);
        // Tes votes précédents sur ce joueur.
        let mut x = name_rect.right() + 12.0;
        let mut known = egui::Rect::NOTHING;
        for (n, icon, col) in [(e.known_neg, ph::THUMBS_DOWN, Color32::from_rgb(255, 110, 110)), (e.known_pos, ph::THUMBS_UP, Color32::from_rgb(120, 220, 150))] {
            if n > 0 {
                let r = p.text(egui::pos2(x, cy), egui::Align2::LEFT_CENTER, format!("{icon} {n}"), egui::FontId::proportional(15.0), col);
                known = known.union(r);
                x = r.right() + 10.0;
            }
        }
        if known.is_positive() {
            ui.interact(known, ui.id().with(("known", i)), egui::Sense::hover())
                .tip(fmt(tr.tip_known_fmt, &[("neg", &e.known_neg), ("pos", &e.known_pos)]));
        }

        // Note −1 / 0 / +1 à droite, points de la partie juste avant.
        let pill = egui::Rect::from_min_size(egui::pos2(row.right() - 20.0 - 138.0, cy - 14.0), egui::vec2(138.0, 28.0));
        let clicked_rep = rep_switch(ui, pill, e.rep, tr, ui.id().with(("rep", i)));
        let score = p.text(
            egui::pos2(pill.left() - 16.0, cy),
            egui::Align2::RIGHT_CENTER,
            format!("{} {}", ph::STAR, e.score),
            egui::FontId::proportional(15.0),
            Color32::from_rgb(205, 208, 220),
        );
        ui.interact(score, ui.id().with(("score", i)), egui::Sense::hover()).tip(tr.tip_score);
        if let Some(r) = clicked_rep {
            e.rep = r;
            v.cursor = i;
        } else if row_resp.clicked() {
            v.cursor = i;
        }
        ui.add_space(4.0);
    }

    // Aide manette, discrète.
    ui.add_space(10.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        let hint = |ui: &mut egui::Ui, s: &str| {
            ui.label(RichText::new(s).size(13.5).color(DIM));
        };
        if modifier != Modifier::None {
            for (i, b) in modifier.buttons().iter().enumerate() {
                if i > 0 {
                    hint(ui, "+");
                }
                w::pad_glyph(ui, *b, kind);
            }
            hint(ui, "+");
            ui.add_space(6.0);
        }
        w::dpad_glyph(ui, false);
        hint(ui, tr.h_select);
        ui.add_space(8.0);
        w::dpad_glyph(ui, true);
        hint(ui, tr.h_rate);
        ui.add_space(8.0);
        w::pad_glyph(ui, Btn::X, kind);
        hint(ui, tr.h_confirm);
        ui.add_space(8.0);
        w::pad_glyph(ui, Btn::B, kind);
        hint(ui, tr.h_nobody);
    });
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        let main = egui::Button::new(RichText::new(format!("{}  {}", ph::CHECK, tr.vote_confirm.to_uppercase())).size(15.5).color(Color32::WHITE))
            .fill(Color32::from_rgb(35, 120, 70))
            .min_size(egui::vec2(140.0, 34.0));
        if ui.add(main).clicked() {
            action = Some(VoteAction::Confirm);
        }
        ui.add_space(6.0);
        let flat = |s: &str| egui::Button::new(RichText::new(s.to_uppercase()).size(14.5).color(Color32::from_rgb(190, 194, 210))).frame(false).min_size(egui::vec2(0.0, 34.0));
        if ui.add(flat(tr.vote_nobody)).clicked() {
            action = Some(VoteAction::Nobody);
        }
        ui.add_space(6.0);
        if ui.add(flat(tr.vote_later)).clicked() {
            action = Some(VoteAction::Later);
        }
    });
    (action, dragged)
}

// ----------------------------------------------------------------------
// Onglet Direct : tableau des scores façon Rocket League
// ----------------------------------------------------------------------

fn scale_color(c: Color32, f: f32) -> Color32 {
    let s = |v: u8| (v as f32 * f).clamp(0.0, 255.0) as u8;
    Color32::from_rgb(s(c.r()), s(c.g()), s(c.b()))
}

fn mix_white(c: Color32, t: f32) -> Color32 {
    let m = |v: u8| (v as f32 + (255.0 - v as f32) * t) as u8;
    Color32::from_rgb(m(c.r()), m(c.g()), m(c.b()))
}

/// Couleur de l'équipe : celle envoyée par le jeu (clubs), sinon bleu / orange.
fn team_base_color(m: &LiveView, team: i64) -> Color32 {
    match m.teams.iter().find(|t| t.num == team).and_then(|t| t.color) {
        Some([r, g, b]) => Color32::from_rgb(r, g, b),
        None if team == 0 => Color32::from_rgb(30, 105, 235),
        None => Color32::from_rgb(235, 115, 25),
    }
}

fn team_display_name(m: &LiveView, team: i64, tr: &T) -> String {
    let name = m.teams.iter().find(|t| t.num == team).map(|t| t.name.trim()).unwrap_or("");
    let default = if team == 0 { tr.team_blue } else { tr.team_orange };
    if name.is_empty() || name.eq_ignore_ascii_case("blue") || name.eq_ignore_ascii_case("orange") {
        default.to_uppercase()
    } else {
        name.to_uppercase()
    }
}

/// Barre en biais avec dégradé horizontal, comme les lignes du tableau du jeu.
fn skew_bar(painter: &egui::Painter, rect: egui::Rect, left: Color32, right: Color32, skew: f32) {
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(egui::pos2(rect.left() + skew, rect.top()), left);
    mesh.colored_vertex(egui::pos2(rect.right(), rect.top()), right);
    mesh.colored_vertex(egui::pos2(rect.right() - skew, rect.bottom()), right);
    mesh.colored_vertex(egui::pos2(rect.left(), rect.bottom()), left);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(egui::Shape::mesh(mesh));
}

/// Bandeau du haut : score bleu | chrono | score orange.
fn scoreboard_hud(ui: &mut egui::Ui, m: &LiveView, tr: &T, s0: i64, s1: i64) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(320.0, 50.0), egui::Sense::hover());
    let p = ui.painter();
    let side = 92.0;
    let left = egui::Rect::from_min_size(rect.min, egui::vec2(side, rect.height()));
    let right = egui::Rect::from_min_size(egui::pos2(rect.right() - side, rect.top()), egui::vec2(side, rect.height()));
    let mid = egui::Rect::from_min_max(egui::pos2(left.right(), rect.top() + 4.0), egui::pos2(right.left(), rect.bottom() - 4.0));
    let (c0, c1) = (team_base_color(m, 0), team_base_color(m, 1));
    skew_bar(p, left, scale_color(c0, 0.7), c0, 0.0);
    skew_bar(p, right, c1, scale_color(c1, 0.7), 0.0);
    p.rect_filled(mid, CornerRadius::ZERO, Color32::from_rgb(18, 19, 26));
    let big = egui::FontId::proportional(32.0);
    p.text(left.center(), egui::Align2::CENTER_CENTER, s0.to_string(), big.clone(), Color32::WHITE);
    p.text(right.center(), egui::Align2::CENTER_CENTER, s1.to_string(), big, Color32::WHITE);
    let clock = if m.ended {
        tr.live_over.to_uppercase()
    } else {
        match m.time_seconds {
            Some(t) => format!("{}{}:{:02}", if m.overtime { "+" } else { "" }, t.max(0) / 60, t.max(0) % 60),
            None => "--:--".into(),
        }
    };
    let clock_col = if m.overtime && !m.ended { Color32::from_rgb(255, 200, 80) } else { Color32::WHITE };
    p.text(mid.center(), egui::Align2::CENTER_CENTER, clock, egui::FontId::proportional(24.0), clock_col);
}

/// Une équipe : en-tête (buts + nom + colonnes) puis une barre par joueur.
fn team_board(ui: &mut egui::Ui, m: &LiveView, team: i64, team_score: i64, tr: &T, rv: &RepView) {
    let base = team_base_color(m, team);
    let name_col = mix_white(base, 0.35);
    let width = ui.available_width();
    // Stats du jeu : secondaires, elles disparaissent en premier si la place manque.
    let all: [(&str, fn(&ApiPlayer) -> i64); 5] = [
        (tr.col_score, |p| p.score),
        (tr.col_goals, |p| p.goals),
        (tr.col_assists, |p| p.assists),
        (tr.col_saves, |p| p.saves),
        (tr.col_shots, |p| p.shots),
    ];
    let shown: Vec<usize> = if width >= 1060.0 {
        vec![0, 1, 2, 3, 4]
    } else if width >= 880.0 {
        vec![0, 1, 3]
    } else if width >= 720.0 {
        vec![0]
    } else {
        vec![]
    };
    let col_w = if width >= 1220.0 { 80.0 } else { 64.0 };
    let rep_w = if width >= 700.0 { 112.0 } else { 86.0 };
    let pad = 12.0;
    // De droite à gauche : stats du jeu, puis le bloc réputation
    // (CROISÉ | TES VOTES | RÉPUTATION commune).
    let stats_x0 = |r: egui::Rect| r.right() - pad - col_w * shown.len() as f32;
    let col_center = |r: egui::Rect, j: usize| stats_x0(r) + col_w * (j as f32 + 0.5);
    let rep_x0 = |r: egui::Rect| stats_x0(r) - 10.0 - rep_w * 3.0;
    let met_c = |r: egui::Rect| rep_x0(r) + rep_w * 0.5;
    let tox_c = |r: egui::Rect| rep_x0(r) + rep_w * 1.5;
    let com_c = |r: egui::Rect| rep_x0(r) + rep_w * 2.5;
    let dim_head = Color32::from_rgb(170, 175, 192);

    // En-tête.
    let (head, _) = ui.allocate_exact_size(egui::vec2(width, 56.0), egui::Sense::hover());
    let p = ui.painter();
    let won = m.ended && m.winner == Some(team);
    let score_rect = p.text(egui::pos2(head.left() + 6.0, head.center().y + 4.0), egui::Align2::LEFT_CENTER, team_score.to_string(), egui::FontId::proportional(40.0), name_col);
    let name_x = score_rect.right() + 14.0;
    p.text(egui::pos2(name_x, head.center().y + 6.0), egui::Align2::LEFT_CENTER, team_display_name(m, team, tr), egui::FontId::proportional(28.0), name_col);
    if won {
        p.text(egui::pos2(name_x, head.top() + 6.0), egui::Align2::LEFT_TOP, tr.winner, egui::FontId::proportional(14.0), Color32::from_rgb(255, 196, 70));
    }
    let hy = head.bottom() - 6.0;
    let strong_head = egui::FontId::proportional(15.0);
    p.text(egui::pos2(met_c(head), hy), egui::Align2::CENTER_BOTTOM, format!("{} {}", ph::USERS, tr.col_met), strong_head.clone(), Color32::WHITE);
    p.text(egui::pos2(tox_c(head), hy), egui::Align2::CENTER_BOTTOM, tr.col_mine, strong_head.clone(), Color32::WHITE);
    p.text(egui::pos2(com_c(head), hy), egui::Align2::CENTER_BOTTOM, format!("{} {}", ph::GLOBE, tr.col_rep), strong_head, Color32::WHITE);
    for (j, &c) in shown.iter().enumerate() {
        p.text(egui::pos2(col_center(head, j), hy), egui::Align2::CENTER_BOTTOM, all[c].0, egui::FontId::proportional(12.0), dim_head);
    }
    ui.add_space(2.0);

    // MVP : meilleur score de l'équipe gagnante.
    let players: Vec<&LivePlayer> = m.players.iter().filter(|lp| lp.p.team == team).collect();
    let mvp = if won { players.iter().max_by_key(|lp| lp.p.score).map(|lp| lp.p.primary_id.clone()) } else { None };

    for lp in players {
        let pl = &lp.p;
        let (row, _) = ui.allocate_exact_size(egui::vec2(width, 54.0), egui::Sense::hover());
        let stats = lp.stats.as_ref().filter(|s| s.matches > 0 && !lp.is_me);
        let (neg, pos) = stats.map(|s| (s.neg, s.pos)).unwrap_or((0, 0));
        let shared = rv.rep.get(&pl.primary_id).filter(|_| rv.share).map(|r| r.label.as_str());
        let p = ui.painter();
        let quad = |r: egui::Rect, skew: f32| {
            vec![
                egui::pos2(r.left() + skew, r.top()),
                egui::pos2(r.right(), r.top()),
                egui::pos2(r.right() - skew, r.bottom()),
                egui::pos2(r.left(), r.bottom()),
            ]
        };
        skew_bar(p, row, scale_color(base, 0.9), scale_color(base, 0.32), 10.0);
        // Bloc réputation : bande sombre qui le détache du reste.
        let rep = egui::Rect::from_min_max(egui::pos2(rep_x0(row), row.top()), egui::pos2(rep_x0(row) + rep_w * 3.0, row.bottom()));
        p.add(egui::Shape::convex_polygon(quad(rep, 8.0), Color32::from_black_alpha(110), egui::Stroke::NONE));
        // Liseré : tes votes d'abord, sinon la réputation commune.
        let bad = neg > pos || (neg == pos && !lp.is_me && shared == Some("toxic"));
        let good = pos > neg || (neg == pos && !lp.is_me && shared == Some("fairplay"));
        if bad {
            // Mauvaise réputation : liseré rouge bien visible.
            let stripe = egui::Rect::from_min_size(row.min, egui::vec2(16.0, row.height()));
            p.add(egui::Shape::convex_polygon(quad(stripe, 10.0), Color32::from_rgb(225, 40, 50), egui::Stroke::NONE));
            p.add(egui::Shape::closed_line(quad(row, 10.0), egui::Stroke::new(2.0_f32, Color32::from_rgb(235, 60, 65))));
        } else if good {
            // Bonne réputation : liseré vert, plus discret.
            let stripe = egui::Rect::from_min_size(row.min, egui::vec2(16.0, row.height()));
            p.add(egui::Shape::convex_polygon(quad(stripe, 10.0), Color32::from_rgb(45, 170, 90), egui::Stroke::NONE));
        } else if lp.is_me {
            p.add(egui::Shape::closed_line(quad(row, 10.0), egui::Stroke::new(1.5_f32, Color32::from_white_alpha(200))));
        }

        // CROISÉ : nombre de rencontres, détail contre / avec en dessous.
        let cy = row.center().y;
        match stats {
            Some(s) => {
                p.text(egui::pos2(met_c(row), cy - 7.0), egui::Align2::CENTER_CENTER, format!("{}×", s.matches), egui::FontId::proportional(23.0), Color32::WHITE);
                p.text(
                    egui::pos2(met_c(row), cy + 14.0),
                    egui::Align2::CENTER_CENTER,
                    format!("{} {}   {} {}", ph::SWORD, s.against, ph::HANDSHAKE, s.with),
                    egui::FontId::proportional(12.0),
                    Color32::from_rgb(215, 218, 230),
                );
            }
            None if lp.is_me => {
                p.text(egui::pos2(met_c(row), cy), egui::Align2::CENTER_CENTER, tr.you.to_uppercase(), egui::FontId::proportional(15.0), Color32::from_rgb(215, 218, 230));
            }
            None => {
                let pill = egui::Rect::from_center_size(egui::pos2(met_c(row), cy), egui::vec2(rep_w - 14.0, 26.0));
                p.rect_filled(pill, CornerRadius::same(13), Color32::from_rgb(255, 196, 70));
                p.text(pill.center(), egui::Align2::CENTER_CENTER, tr.new_player.to_uppercase(), egui::FontId::proportional(14.0), Color32::from_rgb(40, 30, 10));
            }
        }
        // RÉPUTATION : pastille rouge (plus de −1), verte (plus de +1) ou grise (égalité).
        if neg + pos > 0 {
            let pill = egui::Rect::from_center_size(egui::pos2(tox_c(row), cy), egui::vec2(rep_w - 18.0, 32.0));
            let fill = match neg.cmp(&pos) {
                std::cmp::Ordering::Greater => Color32::from_rgb(215, 35, 45),
                std::cmp::Ordering::Less => Color32::from_rgb(35, 150, 80),
                std::cmp::Ordering::Equal => Color32::from_rgb(80, 84, 100),
            };
            p.rect_filled(pill, CornerRadius::same(16), fill);
            let (text, size) = match (neg, pos) {
                (n, 0) => (format!("{} {n}", ph::THUMBS_DOWN), 21.0),
                (0, n) => (format!("{} {n}", ph::THUMBS_UP), 21.0),
                (n, m) => (format!("{} {n}  {} {m}", ph::THUMBS_DOWN, ph::THUMBS_UP), 15.0),
            };
            p.text(pill.center(), egui::Align2::CENTER_CENTER, text, egui::FontId::proportional(size), Color32::WHITE);
        } else {
            p.text(egui::pos2(tox_c(row), cy), egui::Align2::CENTER_CENTER, "—", egui::FontId::proportional(18.0), Color32::from_white_alpha(120));
        }
        if let Some(s) = stats {
            let tip = if neg + pos > 0 {
                fmt(tr.tip_rep_fmt, &[("neg", &neg), ("pos", &pos), ("m", &s.matches)])
            } else {
                fmt(tr.tip_met_fmt, &[("n", &s.matches), ("a", &s.against), ("w", &s.with)])
            };
            let local = egui::Rect::from_min_max(rep.min, egui::pos2(rep.left() + rep_w * 2.0, rep.bottom()));
            ui.interact(local, ui.id().with(("rep", &pl.primary_id)), egui::Sense::hover()).tip(tip);
        }
        // RÉPUTATION commune (serveur).
        let com = egui::Rect::from_center_size(egui::pos2(com_c(row), cy), egui::vec2(rep_w - 14.0, 30.0));
        let tip = shared_rep_cell(ui.painter(), com, rv, shared, tr);
        let voters = rv.rep.get(&pl.primary_id).map(|r| r.voters).unwrap_or(0);
        let tip = tip.replace("{n}", &voters.to_string());
        ui.interact(com, ui.id().with(("com", &pl.primary_id)), egui::Sense::hover()).tip(tip);

        // Stats du jeu, plus discrètes.
        for (j, &c) in shown.iter().enumerate() {
            let v = all[c].1(pl);
            p_text(ui.painter(), egui::pos2(col_center(row, j), cy), v.to_string(), if c == 0 { 18.0 } else { 16.0 }, Color32::from_rgb(228, 230, 240));
        }
        if mvp.as_deref() == Some(pl.primary_id.as_str()) {
            ui.painter().text(egui::pos2(rep_x0(row) - 8.0, cy), egui::Align2::RIGHT_CENTER, ph::STAR, egui::FontId::proportional(22.0), Color32::from_rgb(255, 205, 60));
        }

        // Plateforme (case fixe, comme l'avatar du jeu) + pseudo.
        let slot = egui::Rect::from_min_size(egui::pos2(row.left() + 18.0, row.top()), egui::vec2(80.0, row.height()));
        ui.scope_builder(egui::UiBuilder::new().max_rect(slot).layout(egui::Layout::centered_and_justified(egui::Direction::LeftToRight)), |ui| {
            w::platform_badge(ui, rl_paths::platform_of(&pl.primary_id));
        });
        // Pseudo centré verticalement (avec l'ancien pseudo dessous s'il a changé).
        let old_name = stats.filter(|s| s.name != pl.name);
        let lines_h = if old_name.is_some() { 40.0 } else { 23.0 };
        let area = egui::Rect::from_min_max(egui::pos2(slot.right() + 8.0, cy - lines_h / 2.0), egui::pos2(rep_x0(row) - 32.0, cy + lines_h / 2.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(area).layout(egui::Layout::top_down(egui::Align::Min)), |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.add(egui::Label::new(RichText::new(&pl.name).strong().size(18.0).color(Color32::WHITE)).truncate());
            if let Some(s) = old_name {
                ui.add(egui::Label::new(RichText::new(format!("{} {}", ph::CLOCK_COUNTER_CLOCKWISE, s.name)).size(12.5).italics().color(Color32::from_rgb(230, 230, 240))).truncate())
                    .tip(tr.tip_old_name);
            }
        });
        // Le bloc du pseudo peut être moins haut que la ligne : on repart bien sous la ligne.
        ui.advance_cursor_after_rect(row);
        ui.add_space(4.0);
    }
}

/// Case « réputation commune » d'un joueur. Renvoie l'infobulle.
fn shared_rep_cell(p: &egui::Painter, rect: egui::Rect, rv: &RepView, label: Option<&str>, tr: &T) -> String {
    let dim = Color32::from_white_alpha(120);
    let center = |text: &str, size: f32, col: Color32| {
        p.text(rect.center(), egui::Align2::CENTER_CENTER, text, egui::FontId::proportional(size), col);
    };
    if !rv.share {
        center(ph::LOCK_SIMPLE, 18.0, dim);
        return tr.tip_rep_locked.to_string();
    }
    let pill = |icon: &str, text: &str, fill: Color32| {
        p.rect_filled(rect, CornerRadius::same(15), fill);
        // Trop étroit pour le texte : l'icône seule (le texte est dans l'infobulle).
        let s = if rect.width() >= 96.0 { format!("{icon} {text}") } else { icon.to_string() };
        let size = if rect.width() >= 96.0 { 13.5 } else { 19.0 };
        center(&s, size, Color32::WHITE);
        fmt(tr.tip_shared_fmt, &[("l", &text)])
    };
    match label {
        Some("toxic") => pill(ph::SKULL, tr.rep_toxic, Color32::from_rgb(215, 35, 45)),
        Some("warning") => pill(ph::WARNING, tr.rep_warning, Color32::from_rgb(214, 120, 24)),
        Some("fairplay") => pill(ph::SEAL_CHECK, tr.rep_fair, Color32::from_rgb(35, 150, 80)),
        Some("neutral") => pill(ph::MINUS, tr.rep_neutral, Color32::from_rgb(80, 84, 100)),
        Some("none") => {
            center(tr.rep_few, 11.5, Color32::from_rgb(190, 194, 210));
            tr.tip_rep_few.to_string()
        }
        Some("hidden") => {
            center(&format!("{} {}", ph::EYE_SLASH, tr.rep_hidden), 12.5, dim);
            tr.tip_rep_hidden.to_string()
        }
        // Pas encore de réponse (ou match pas encore connu du serveur).
        _ if rv.offline => {
            center(ph::CLOUD_SLASH, 18.0, dim);
            tr.tip_rep_offline.to_string()
        }
        _ => {
            center("…", 18.0, dim);
            tr.tip_rep_wait.to_string()
        }
    }
}

fn p_text(p: &egui::Painter, pos: egui::Pos2, text: String, size: f32, color: Color32) {
    p.text(pos, egui::Align2::CENTER_CENTER, text, egui::FontId::proportional(size), color);
}

fn result_icon(ui: &mut egui::Ui, tr: &T, won: Option<bool>, abandoned: bool) {
    match won {
        Some(true) => ui.label(RichText::new(ph::TROPHY).color(GREEN)).tip(tr.res_win),
        Some(false) => ui.label(RichText::new(ph::X_CIRCLE).color(RED)).tip(tr.res_loss),
        None => ui.label(RichText::new(ph::MINUS).color(DIM)),
    };
    if abandoned {
        ui.label(RichText::new(ph::SIGN_OUT).color(DIM)).tip(tr.abandoned);
    }
}

/// −1 / Neutre / +1 / À voter. Renvoie le nouveau vote si changé.
fn vote_selector(ui: &mut egui::Ui, tr: &T, cur: Option<i64>) -> Option<Option<i64>> {
    let mut out = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        // Chaque choix a sa couleur quand il est actif : rouge, gris, vert, orange.
        let opts = [
            (Some(-1), ph::THUMBS_DOWN.to_string(), tr.vote_neg, Color32::from_rgb(205, 35, 45)),
            (Some(0), ph::MINUS.to_string(), tr.vote_neutral, Color32::from_rgb(78, 82, 98)),
            (Some(1), ph::THUMBS_UP.to_string(), tr.vote_pos, Color32::from_rgb(35, 140, 75)),
            (None, format!("{} {}", ph::HOURGLASS, tr.vote_pending), tr.vote_pending, Color32::from_rgb(170, 105, 20)),
        ];
        for (val, label, tip, fill) in opts {
            let on = cur == val;
            let text = RichText::new(label).color(if on { Color32::WHITE } else { DIM });
            let b = egui::Button::new(text).fill(if on { fill } else { Color32::TRANSPARENT }).stroke(egui::Stroke::NONE).min_size(egui::vec2(34.0, 0.0));
            if ui.add(b).tip(tip).clicked() && !on {
                out = Some(val);
            }
        }
    });
    out
}

/// Votes négatifs et positifs, ou « — » s'il n'y en a pas.
fn rep_labels(ui: &mut egui::Ui, neg: i64, pos: i64, size: f32) {
    ui.horizontal(|ui| {
        if neg + pos == 0 {
            ui.label(RichText::new("—").color(DIM));
            return;
        }
        if neg > 0 {
            ui.label(RichText::new(format!("{} {neg}", ph::THUMBS_DOWN)).strong().size(size).color(RED));
        }
        if pos > 0 {
            ui.label(RichText::new(format!("{} {pos}", ph::THUMBS_UP)).strong().size(size).color(GREEN));
        }
    });
}

/// Interrupteur à trois cases (−1 / 0 / +1) dessiné dans `rect`.
/// Renvoie la valeur cliquée, s'il y en a une.
fn rep_switch(ui: &egui::Ui, rect: egui::Rect, cur: i64, tr: &T, id: egui::Id) -> Option<i64> {
    let opts = [
        (-1, ph::THUMBS_DOWN, tr.vote_neg, Color32::from_rgb(205, 35, 45)),
        (0, ph::MINUS, tr.vote_neutral, Color32::from_rgb(78, 82, 98)),
        (1, ph::THUMBS_UP, tr.vote_pos, Color32::from_rgb(35, 140, 75)),
    ];
    let seg_w = rect.width() / 3.0;
    let mut out = None;
    ui.painter().rect_stroke(rect, CornerRadius::same(14), egui::Stroke::new(1.0_f32, Color32::from_white_alpha(60)), egui::StrokeKind::Inside);
    for (k, (val, icon, tip, fill)) in opts.into_iter().enumerate() {
        let seg = egui::Rect::from_min_size(egui::pos2(rect.left() + seg_w * k as f32, rect.top()), egui::vec2(seg_w, rect.height()));
        let resp = ui.interact(seg, id.with(k), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).tip(tip);
        let on = cur == val;
        if on {
            let r = CornerRadius {
                nw: if k == 0 { 14 } else { 0 },
                sw: if k == 0 { 14 } else { 0 },
                ne: if k == 2 { 14 } else { 0 },
                se: if k == 2 { 14 } else { 0 },
            };
            ui.painter().rect_filled(seg, r, fill);
        }
        let col = if on { Color32::WHITE } else if resp.hovered() { Color32::from_rgb(220, 222, 232) } else { Color32::from_white_alpha(110) };
        p_text(ui.painter(), seg.center(), icon.to_string(), 17.0, col);
        if resp.clicked() {
            out = Some(val);
        }
    }
    out
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.frames += 1;
        // eframe affiche toujours la fenêtre après la 1re image : pour un
        // démarrage caché (lancement avec Windows), on la cache juste après.
        if self.start_hidden {
            if self.frames >= 2 {
                system::hide_main_window();
                self.start_hidden = false;
            } else {
                ctx.request_repaint();
            }
        }
        // La croix cache l'app dans la zone de notification.
        if ctx.input(|i| i.viewport().close_requested()) && self.settings.close_to_tray && self.tray.is_some() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            system::hide_main_window();
        }
        if self.settings.lang != self.tray_lang {
            self.tray_lang = self.settings.lang;
            if let Some(tray) = &self.tray {
                let tr = self.tr();
                tray.set_labels(tr.tray_open, tr.tray_quit);
            }
        }

        self.pump(ctx);
        self.check_vote_timeout();

        // On applique la taille une fois le curseur relâché (sinon le slider « saute »).
        if (ctx.zoom_factor() - self.settings.ui_scale).abs() > 0.001 && !ctx.input(|i| i.pointer.any_down()) {
            ctx.set_zoom_factor(self.settings.ui_scale);
        }

        if self.wizard.is_none() {
            self.top_bar(ctx);
            if self.vote.is_none() {
                self.update_bar(ctx);
            }
        }

        if let Some((msg, at)) = &self.toast {
            if at.elapsed() < Duration::from_secs(5) {
                let msg = msg.clone();
                egui::TopBottomPanel::bottom("toast")
                    .frame(egui::Frame::new().fill(w::PANEL).inner_margin(egui::Margin::symmetric(14, 8)))
                    .show(ctx, |ui| {
                        ui.label(RichText::new(msg).color(GREEN));
                    });
            } else {
                self.toast = None;
            }
        }

        let central = egui::Frame::new().fill(w::BG).inner_margin(egui::Margin::same(16));
        let in_app_vote = self.vote.is_some() && self.settings.vote_display == VoteDisplay::InApp;
        if in_app_vote {
            let tr = self.tr();
            let (modifier, kind) = (self.settings.modifier, self.pad_kind);
            let mut action = None;
            if let Some(v) = self.vote.as_mut() {
                action = vote_keys(ctx, v);
            }
            egui::CentralPanel::default().frame(central).show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.vertical_centered(|ui| {
                        ui.allocate_ui(egui::vec2(ui.available_width().min(680.0), 0.0), |ui| {
                            w::card().fill(Color32::from_rgb(16, 17, 23)).stroke(egui::Stroke::new(1.0_f32, Color32::from_white_alpha(18))).inner_margin(egui::Margin::same(20)).show(ui, |ui| {
                                if let Some(v) = self.vote.as_mut() {
                                    let (a, _) = vote_card(ui, v, tr, modifier, kind);
                                    action = action.or(a);
                                }
                            });
                        });
                    });
                });
            });
            if let Some(a) = action {
                self.close_vote(a);
            }
        } else if self.wizard.is_some() {
            egui::CentralPanel::default().frame(central).show(ctx, |ui| self.wizard_tab(ui, ctx));
        } else {
            if self.tab == Tab::Players && self.detail.is_some() {
                self.detail_panel(ctx);
            }
            egui::CentralPanel::default().frame(central).show(ctx, |ui| match self.tab {
                Tab::Live => self.live_tab(ui),
                Tab::Players => self.players_tab(ui),
                Tab::Matches => self.matches_tab(ui),
                Tab::Settings => self.settings_tab(ui, ctx),
                Tab::About => self.about_tab(ui),
            });
        }

        if self.vote.is_some() && self.settings.vote_display == VoteDisplay::Overlay {
            self.overlay_window(ctx);
        }
        ctx.request_repaint_after(Duration::from_millis(if self.vote.is_some() { 250 } else { 500 }));
    }
}
