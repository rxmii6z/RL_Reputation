//! Enregistreur en arrière-plan : reçoit la Stats API, suit le match en cours
//! et écrit en base. Tourne dans son propre thread pour continuer à
//! enregistrer même quand la fenêtre est cachée dans la barre des tâches.

use crate::db::{Db, NewMatch, NewMatchPlayer, PlayerStats, Relation};
use crate::net;
use crate::rl_paths;
use crate::stats_api::{ApiMsg, ApiPlayer, ApiTeam, UpdateState};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[derive(Clone)]
pub struct LivePlayer {
    pub p: ApiPlayer,
    pub stats: Option<PlayerStats>,
    pub is_me: bool,
}

#[derive(Clone)]
pub struct LiveView {
    pub arena: String,
    pub ended: bool,
    pub players: Vec<LivePlayer>,
    pub teams: Vec<ApiTeam>,
    pub time_seconds: Option<i64>,
    pub overtime: bool,
    /// Équipe gagnante, connue à la fin du match.
    pub winner: Option<i64>,
}

#[derive(Clone)]
pub struct VoteEntryData {
    pub player_id: String,
    pub name: String,
    pub relation: Relation,
    pub team: i64,
    /// Points de la partie : seulement affichés pour reconnaître les joueurs
    /// (pseudos anonymisés), comme sur le tableau des scores.
    pub score: i64,
    /// Tes votes précédents sur ce joueur : négatifs et positifs.
    pub known_neg: i64,
    pub known_pos: i64,
}

pub struct VoteRequest {
    pub guid: String,
    pub entries: Vec<VoteEntryData>,
    pub at: Instant,
}

/// État partagé entre l'enregistreur et l'interface.
#[derive(Default)]
pub struct Shared {
    pub api_connected: bool,
    pub live: Option<LiveView>,
    /// Matchs enregistrés en attente d'affichage du vote.
    pub votes: Vec<VoteRequest>,
    /// Incrémenté à chaque écriture en base.
    pub db_version: u64,
    pub error: Option<String>,
    /// Demande de l'interface : recharger les stats des joueurs en direct.
    pub refresh_stats: bool,
    /// La fenêtre était cachée et a été ré-affichée pour un vote.
    pub woke_for_vote: bool,
    // Configuration poussée par l'interface.
    pub my_id: Option<String>,
    pub record_offline: bool,
    pub vote_popup: bool,
    pub overlay: bool,
    /// Réputation partagée activée : on envoie les matchs au serveur.
    pub share: bool,
}

pub type SharedRef = Arc<Mutex<Shared>>;

fn now_ts() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

struct LiveMatch {
    guid: Option<String>,
    arena: String,
    players: BTreeMap<String, ApiPlayer>,
    saw_live_play: bool,
    history_replay: bool,
    finalized: bool,
    ended: bool,
    teams: Vec<ApiTeam>,
    time_seconds: Option<i64>,
    overtime: bool,
    winner: Option<i64>,
    /// Nombre de joueurs du dernier « match commencé » mis en attente d'envoi.
    start_sent: usize,
}

impl LiveMatch {
    fn new(guid: Option<String>) -> Self {
        LiveMatch {
            guid,
            arena: String::new(),
            players: BTreeMap::new(),
            saw_live_play: false,
            history_replay: false,
            finalized: false,
            ended: false,
            teams: vec![],
            time_seconds: None,
            overtime: false,
            winner: None,
            start_sent: 0,
        }
    }
}

struct Core {
    db: Option<Db>,
    shared: SharedRef,
    live: Option<LiveMatch>,
    stats: HashMap<String, PlayerStats>,
    my_id: Option<String>,
    record_offline: bool,
    share: bool,
    net_kick: Sender<()>,
}

fn same_player(a: &str, b: &str) -> bool {
    rl_paths::id_key(a).eq_ignore_ascii_case(rl_paths::id_key(b))
}

impl Core {
    fn is_me(&self, id: &str) -> bool {
        self.my_id.as_deref().is_some_and(|me| same_player(me, id))
    }

    fn refresh_stats(&mut self) {
        self.stats.clear();
        let (Some(db), Some(m)) = (&self.db, &self.live) else { return };
        for id in m.players.keys() {
            if let Ok(Some(s)) = db.stats(id) {
                self.stats.insert(id.clone(), s);
            }
        }
    }

    fn handle(&mut self, msg: ApiMsg) {
        match msg {
            ApiMsg::Connected => self.shared.lock().unwrap().api_connected = true,
            ApiMsg::Disconnected => {
                self.shared.lock().unwrap().api_connected = false;
                self.finalize(None, true);
                self.live = None;
            }
            ApiMsg::MatchCreated(guid) => {
                let same = self.live.as_ref().is_some_and(|m| m.guid == guid || (m.guid.is_none() && !m.finalized));
                if !same {
                    self.finalize(None, true);
                    self.live = Some(LiveMatch::new(guid));
                } else if let Some(m) = &mut self.live {
                    if m.guid.is_none() {
                        m.guid = guid;
                    }
                }
            }
            ApiMsg::HistoryReplay => {
                self.finalize(None, true);
                let mut m = LiveMatch::new(None);
                m.history_replay = true;
                self.live = Some(m);
            }
            ApiMsg::Update(u) => self.on_update(u),
            ApiMsg::MatchEnded { guid, winner } => {
                if let Some(m) = &self.live {
                    if guid.is_some() && m.guid.is_some() && m.guid != guid {
                        return;
                    }
                }
                let winner = Some(winner).filter(|w| *w >= 0);
                if let Some(m) = &mut self.live {
                    m.winner = winner;
                }
                self.finalize(winner, false);
            }
            ApiMsg::MatchDestroyed => {
                self.finalize(None, true);
                self.live = None;
                self.stats.clear();
            }
        }
    }

    fn on_update(&mut self, u: UpdateState) {
        let new_match = match &self.live {
            None => true,
            Some(m) => u.guid.is_some() && m.guid.is_some() && m.guid != u.guid,
        };
        if new_match {
            self.finalize(None, true);
            self.live = Some(LiveMatch::new(u.guid.clone()));
        }
        let mut new_ids = false;
        if let Some(m) = &mut self.live {
            if m.guid.is_none() {
                m.guid = u.guid.clone();
            }
            if !u.arena.is_empty() {
                m.arena = u.arena.clone();
            }
            if !u.replay {
                m.saw_live_play = true;
            }
            if !u.teams.is_empty() {
                m.teams = u.teams.clone();
            }
            if u.time_seconds.is_some() {
                m.time_seconds = u.time_seconds;
            }
            m.overtime = u.overtime;
            for p in u.players {
                if !rl_paths::is_real_player(&p.primary_id) {
                    continue;
                }
                if !m.players.contains_key(&p.primary_id) {
                    if m.finalized {
                        continue;
                    }
                    new_ids = true;
                }
                m.players.insert(p.primary_id.clone(), p);
            }
        }
        if new_ids {
            self.refresh_stats();
        }
        self.send_start();
    }

    /// « Match commencé » : le serveur note l'heure de début et les joueurs, ce
    /// qui donne accès à leur réputation commune. Renvoyé si d'autres arrivent.
    fn send_start(&mut self) {
        if !self.share {
            return;
        }
        let (Some(m), Some(db)) = (&mut self.live, &self.db) else { return };
        let Some(guid) = m.guid.clone().filter(|g| net::valid_guid(g)) else { return };
        if m.finalized || m.history_replay || !m.saw_live_play || m.players.len() == m.start_sent {
            return;
        }
        m.start_sent = m.players.len();
        let ids: Vec<&String> = m.players.keys().filter(|id| net::valid_id(id)).take(8).collect();
        if ids.is_empty() {
            return;
        }
        net::enqueue(db, net::KIND_START, &guid, &serde_json::json!({ "guid": guid, "players": ids }), true);
        net::kick(&self.net_kick);
    }

    /// Équipe du joueur local : par son ID, sinon par les champs « privés »
    /// que le jeu n'envoie que pour sa propre équipe.
    fn my_team(&self, players: &BTreeMap<String, ApiPlayer>) -> Option<i64> {
        if let Some(p) = players.values().find(|p| self.is_me(&p.primary_id)) {
            return Some(p.team);
        }
        let private: Vec<i64> = players.values().filter(|p| p.has_private_fields).map(|p| p.team).collect();
        if private.is_empty() || private.len() == players.len() {
            return None;
        }
        let first = private[0];
        private.iter().all(|t| *t == first).then_some(first)
    }

    fn finalize(&mut self, winner: Option<i64>, abandoned: bool) {
        let Some(m) = &mut self.live else { return };
        if m.finalized {
            return;
        }
        m.finalized = true;
        m.ended = !abandoned;
        if !m.saw_live_play || m.history_replay || m.players.is_empty() {
            return;
        }
        let guid = match m.guid.clone() {
            Some(g) => g,
            None if self.record_offline => format!("offline-{}", now_ts()),
            None => return,
        };
        let arena = m.arena.clone();
        let players = m.players.clone();
        let overtime = m.overtime;
        let real_guid = m.guid.as_deref().is_some_and(net::valid_guid);
        let my_team = self.my_team(&players);

        let mut np = vec![];
        for p in players.values() {
            if self.is_me(&p.primary_id) {
                continue;
            }
            let relation = match my_team {
                Some(t) if t == p.team => Relation::With,
                Some(_) => Relation::Against,
                None => Relation::Unknown,
            };
            np.push(NewMatchPlayer {
                id: p.primary_id.clone(),
                name: p.name.clone(),
                team: p.team,
                relation,
                score: p.score,
                goals: p.goals,
                assists: p.assists,
                saves: p.saves,
                shots: p.shots,
            });
        }
        if np.is_empty() {
            return;
        }
        let nm = NewMatch { guid: guid.clone(), ended_at: now_ts(), arena, my_team, winner_team: winner, abandoned, players: np };
        let Some(db) = &mut self.db else { return };
        match db.insert_match(&nm) {
            Ok(true) => {}
            Ok(false) => return,
            Err(e) => {
                self.shared.lock().unwrap().error = Some(e.to_string());
                return;
            }
        }
        // Rapport de fin de match, même sans vote (y compris si tu as quitté avant la fin).
        if self.share && real_guid {
            let list: Vec<serde_json::Value> = players
                .values()
                .filter(|p| net::valid_id(&p.primary_id) && (0..=1).contains(&p.team))
                .map(|p| {
                    serde_json::json!({
                        "id": p.primary_id, "team": p.team, "score": p.score.max(0), "goals": p.goals.max(0),
                        "assists": p.assists.max(0), "saves": p.saves.max(0), "shots": p.shots.max(0),
                    })
                })
                .collect();
            if (2..=8).contains(&list.len()) {
                let body = serde_json::json!({
                    "guid": guid, "overtime": overtime, "my_team": my_team, "winner_team": winner, "players": list,
                });
                net::enqueue(db, net::KIND_REPORT, &guid, &body, false);
                net::kick(&self.net_kick);
            }
        }
        let mut entries: Vec<VoteEntryData> = nm
            .players
            .iter()
            .map(|p| VoteEntryData {
                player_id: p.id.clone(),
                name: p.name.clone(),
                relation: p.relation,
                team: p.team,
                score: p.score,
                known_neg: self.stats.get(&p.id).map(|s| s.neg).unwrap_or(0),
                known_pos: self.stats.get(&p.id).map(|s| s.pos).unwrap_or(0),
            })
            .collect();
        // Même ordre que le tableau des scores : par équipe, meilleur score en haut.
        entries.sort_by_key(|e| (e.relation != Relation::Against, e.team, std::cmp::Reverse(e.score)));
        self.refresh_stats();
        let mut s = self.shared.lock().unwrap();
        s.db_version += 1;
        s.votes.push(VoteRequest { guid, entries, at: Instant::now() });
        let len = s.votes.len();
        if len > 5 {
            s.votes.drain(..len - 5);
        }
        // L'interface ne tourne pas quand la fenêtre est cachée : on la réveille.
        if s.vote_popup && crate::system::wake_for_vote(s.overlay) {
            s.woke_for_vote = true;
        }
    }

    /// Publie la vue « en direct » pour l'interface.
    fn publish(&mut self) {
        let view = self.live.as_ref().filter(|m| !m.history_replay).map(|m| {
            let mut players: Vec<LivePlayer> = m
                .players
                .values()
                .map(|p| LivePlayer {
                    p: p.clone(),
                    stats: self.stats.get(&p.primary_id).cloned(),
                    is_me: self.is_me(&p.primary_id),
                })
                .collect();
            players.sort_by_key(|lp| (lp.p.team, std::cmp::Reverse(lp.p.score)));
            LiveView {
                arena: m.arena.clone(),
                ended: m.ended,
                players,
                teams: m.teams.clone(),
                time_seconds: m.time_seconds,
                overtime: m.overtime,
                winner: m.winner,
            }
        });
        self.shared.lock().unwrap().live = view;
    }
}

pub fn spawn(db_path: PathBuf, rx: Receiver<ApiMsg>, shared: SharedRef, net_kick: Sender<()>, repaint: Arc<dyn Fn() + Send + Sync>) {
    thread::Builder::new()
        .name("recorder".into())
        .spawn(move || {
            let db = match Db::open(&db_path) {
                Ok(db) => Some(db),
                Err(e) => {
                    shared.lock().unwrap().error = Some(e.to_string());
                    None
                }
            };
            let mut core = Core {
                db,
                shared: shared.clone(),
                live: None,
                stats: HashMap::new(),
                my_id: None,
                record_offline: false,
                share: false,
                net_kick,
            };
            loop {
                let first = match rx.recv_timeout(Duration::from_millis(300)) {
                    Ok(m) => Some(m),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return,
                };
                // Configuration à jour + demandes de l'interface.
                let refresh = {
                    let mut s = shared.lock().unwrap();
                    core.my_id = s.my_id.clone();
                    core.record_offline = s.record_offline;
                    core.share = s.share;
                    std::mem::take(&mut s.refresh_stats)
                };
                if refresh {
                    core.refresh_stats();
                }
                let had_msg = first.is_some();
                if let Some(m) = first {
                    core.handle(m);
                    while let Ok(m) = rx.try_recv() {
                        core.handle(m);
                    }
                }
                if had_msg || refresh {
                    core.publish();
                    repaint();
                }
            }
        })
        .expect("thread recorder");
}
