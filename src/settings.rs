use crate::gamepad::Modifier;
use crate::i18n::Lang;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const APP_NAME: &str = "RL_Reputation";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum TimeoutAction {
    #[default]
    KeepPending,
    NotToxic,
}

/// Où s'affiche le vote de fin de match.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum VoteDisplay {
    /// Dans la fenêtre de l'app (sur un 2e écran) : le jeu reste en plein écran.
    #[default]
    InApp,
    /// Petite fenêtre toujours au premier plan : nécessite le mode plein écran fenêtré.
    Overlay,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub lang: Lang,
    pub ui_scale: f32,
    pub host: String,
    pub port: u16,
    pub modifier: Modifier,
    pub vote_popup: bool,
    pub vote_display: VoteDisplay,
    pub vote_timeout_secs: u32,
    pub timeout_action: TimeoutAction,
    pub sound: bool,
    pub record_offline: bool,
    pub my_id_override: String,
    pub log_path_override: String,
    pub popup_pos: [f32; 2],
    /// Introduction déjà faite.
    pub onboarded: bool,
    /// La croix cache l'app dans la zone de notification au lieu de quitter.
    pub close_to_tray: bool,
    /// Lancée par Windows : démarrer directement cachée.
    pub autostart_hidden: bool,
    /// Réputation partagée : envoi des matchs et votes au serveur (désactivé par défaut).
    pub share: bool,
    /// Adresse du serveur (réglage avancé, pour tester avec un serveur local).
    pub server_url: String,
    /// Vérifier sur GitHub s'il existe une version plus récente.
    pub check_updates: bool,
    /// Version dont l'utilisateur a fermé le bandeau (« Plus tard »).
    pub skipped_update: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            lang: Lang::system(),
            ui_scale: 1.2,
            host: "127.0.0.1".into(),
            port: 49123,
            modifier: Modifier::default(),
            vote_popup: true,
            vote_display: VoteDisplay::default(),
            vote_timeout_secs: 60,
            timeout_action: TimeoutAction::default(),
            sound: true,
            record_offline: false,
            my_id_override: String::new(),
            log_path_override: String::new(),
            popup_pos: [40.0, 40.0],
            onboarded: false,
            close_to_tray: true,
            autostart_hidden: true,
            share: false,
            server_url: crate::net::DEFAULT_SERVER.into(),
            check_updates: true,
            skipped_update: String::new(),
        }
    }
}

/// `%APPDATA%\RL_Reputation` (ou `RL_REPUTATION_DATA_DIR` pour les tests).
pub fn data_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("RL_REPUTATION_DATA_DIR") {
        return PathBuf::from(d);
    }
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    let dir = base.join(APP_NAME);
    // Reprise des données de l'ancien nom (RL Enemy).
    let old = base.join("RL Enemy");
    if !dir.exists() && old.exists() && std::fs::rename(&old, &dir).is_ok() {
        let _ = std::fs::rename(dir.join("rl_enemy.db"), dir.join("rl_reputation.db"));
    }
    dir
}

pub fn db_path() -> PathBuf {
    data_dir().join("rl_reputation.db")
}

fn settings_path() -> PathBuf {
    data_dir().join("settings.json")
}

impl Settings {
    pub fn load() -> Self {
        std::fs::read_to_string(settings_path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let _ = std::fs::create_dir_all(data_dir());
        if let Ok(s) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(settings_path(), s);
        }
    }
}
