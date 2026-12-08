//! Stockage SQLite : joueurs (par ID de plateforme), historique des pseudos,
//! matchs et votes de réputation (−1 / 0 / +1).

use rusqlite::{params, Connection, OptionalExtension, Row};
use std::path::Path;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Relation {
    With,
    Against,
    Unknown,
}

impl Relation {
    pub fn as_str(self) -> &'static str {
        match self {
            Relation::With => "with",
            Relation::Against => "against",
            Relation::Unknown => "unknown",
        }
    }
    pub fn parse(s: &str) -> Self {
        match s {
            "with" => Relation::With,
            "against" => Relation::Against,
            _ => Relation::Unknown,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct PlayerStats {
    pub id: String,
    pub name: String,
    pub platform: String,
    pub first_seen: i64,
    pub last_seen: i64,
    pub notes: String,
    pub against: i64,
    pub with: i64,
    pub matches: i64,
    /// Votes négatifs (−1) et positifs (+1) donnés à ce joueur.
    pub neg: i64,
    pub pos: i64,
    pub wins_against: i64,
    pub losses_against: i64,
    pub names_count: i64,
}

pub struct NewMatchPlayer {
    pub id: String,
    pub name: String,
    pub team: i64,
    pub relation: Relation,
    pub score: i64,
    pub goals: i64,
    pub assists: i64,
    pub saves: i64,
    pub shots: i64,
}

pub struct NewMatch {
    pub guid: String,
    pub ended_at: i64,
    pub arena: String,
    pub my_team: Option<i64>,
    pub winner_team: Option<i64>,
    pub abandoned: bool,
    pub players: Vec<NewMatchPlayer>,
}

#[derive(Clone, Debug)]
pub struct MatchPlayerRow {
    pub player_id: String,
    pub name: String,
    pub team: i64,
    pub relation: Relation,
    /// −1, 0 ou +1 ; None = pas encore voté.
    pub rep: Option<i64>,
    pub score: i64,
    pub goals: i64,
}

#[derive(Clone, Debug)]
pub struct MatchRow {
    pub guid: String,
    pub ended_at: i64,
    pub arena: String,
    pub my_team: Option<i64>,
    pub winner_team: Option<i64>,
    pub abandoned: bool,
    pub players: Vec<MatchPlayerRow>,
}

pub fn won(my_team: Option<i64>, winner: Option<i64>) -> Option<bool> {
    match (my_team, winner) {
        (Some(m), Some(w)) if w >= 0 => Some(m == w),
        _ => None,
    }
}

#[derive(Clone, Debug)]
pub struct NameRow {
    pub name: String,
    pub first_seen: i64,
    pub last_seen: i64,
}

#[derive(Clone, Debug)]
pub struct PlayerMatchRow {
    pub guid: String,
    pub ended_at: i64,
    pub arena: String,
    pub relation: Relation,
    pub rep: Option<i64>,
    pub name: String,
    pub won: Option<bool>,
    pub abandoned: bool,
}

pub struct Db {
    conn: Connection,
}

/// Un envoi en attente vers le serveur.
#[derive(Clone, Debug)]
pub struct OutboxItem {
    pub id: i64,
    pub kind: String,
    pub body: String,
    pub created_at: i64,
    pub attempts: i64,
    pub next_try: i64,
}

/// Taille maximale de la boîte d'envoi (les plus anciens partent en premier).
const OUTBOX_MAX: i64 = 500;

const SCHEMA: &str = r#"
PRAGMA journal_mode = WAL;
PRAGMA foreign_keys = ON;
CREATE TABLE IF NOT EXISTS players(
    id          TEXT PRIMARY KEY,
    platform    TEXT NOT NULL,
    name        TEXT NOT NULL,
    first_seen  INTEGER NOT NULL,
    last_seen   INTEGER NOT NULL,
    notes       TEXT NOT NULL DEFAULT ''
);
CREATE TABLE IF NOT EXISTS player_names(
    player_id   TEXT NOT NULL REFERENCES players(id) ON DELETE CASCADE,
    name        TEXT NOT NULL,
    first_seen  INTEGER NOT NULL,
    last_seen   INTEGER NOT NULL,
    PRIMARY KEY(player_id, name)
);
CREATE TABLE IF NOT EXISTS matches(
    guid        TEXT PRIMARY KEY,
    ended_at    INTEGER NOT NULL,
    arena       TEXT NOT NULL,
    my_team     INTEGER,
    winner_team INTEGER,
    abandoned   INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS match_players(
    match_guid  TEXT NOT NULL REFERENCES matches(guid) ON DELETE CASCADE,
    player_id   TEXT NOT NULL REFERENCES players(id) ON DELETE CASCADE,
    name        TEXT NOT NULL,
    team        INTEGER NOT NULL,
    relation    TEXT NOT NULL,
    score       INTEGER NOT NULL DEFAULT 0,
    goals       INTEGER NOT NULL DEFAULT 0,
    assists     INTEGER NOT NULL DEFAULT 0,
    saves       INTEGER NOT NULL DEFAULT 0,
    shots       INTEGER NOT NULL DEFAULT 0,
    rep         INTEGER,
    PRIMARY KEY(match_guid, player_id)
);
CREATE INDEX IF NOT EXISTS idx_mp_player ON match_players(player_id);
CREATE INDEX IF NOT EXISTS idx_matches_ended ON matches(ended_at);
-- Boîte d'envoi vers le serveur (réputation partagée) : rien n'est perdu hors ligne.
CREATE TABLE IF NOT EXISTS outbox(
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    kind        TEXT NOT NULL,
    key         TEXT NOT NULL DEFAULT '',
    body        TEXT NOT NULL,
    created_at  INTEGER NOT NULL,
    attempts    INTEGER NOT NULL DEFAULT 0,
    next_try    INTEGER NOT NULL DEFAULT 0
);
"#;

const STATS_SQL: &str = r#"
SELECT p.id, p.name, p.platform, p.first_seen, p.last_seen, p.notes,
  COALESCE(SUM(mp.relation = 'against'), 0),
  COALESCE(SUM(mp.relation = 'with'), 0),
  COUNT(mp.player_id),
  COALESCE(SUM(mp.rep = -1), 0),
  COALESCE(SUM(mp.rep = 1), 0),
  COALESCE(SUM(mp.relation = 'against' AND m.my_team IS NOT NULL AND m.winner_team >= 0 AND m.my_team = m.winner_team), 0),
  COALESCE(SUM(mp.relation = 'against' AND m.my_team IS NOT NULL AND m.winner_team >= 0 AND m.my_team <> m.winner_team), 0),
  (SELECT COUNT(*) FROM player_names n WHERE n.player_id = p.id)
FROM players p
LEFT JOIN match_players mp ON mp.player_id = p.id
LEFT JOIN matches m ON m.guid = mp.match_guid
"#;

fn map_stats(r: &Row) -> rusqlite::Result<PlayerStats> {
    Ok(PlayerStats {
        id: r.get(0)?,
        name: r.get(1)?,
        platform: r.get(2)?,
        first_seen: r.get(3)?,
        last_seen: r.get(4)?,
        notes: r.get(5)?,
        against: r.get(6)?,
        with: r.get(7)?,
        matches: r.get(8)?,
        neg: r.get(9)?,
        pos: r.get(10)?,
        wins_against: r.get(11)?,
        losses_against: r.get(12)?,
        names_count: r.get(13)?,
    })
}

/// Les bases d'avant la v1.1 n'ont que `toxic` (1 = toxique, 0 = OK) :
/// on ajoute `rep` et on reprend les anciens votes (toxique → −1, OK → 0).
fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    let cols: Vec<String> = conn
        .prepare("SELECT name FROM pragma_table_info('match_players')")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    if !cols.iter().any(|c| c == "rep") {
        conn.execute_batch(
            "BEGIN;
             ALTER TABLE match_players ADD COLUMN rep INTEGER;
             UPDATE match_players SET rep = CASE toxic WHEN 1 THEN -1 WHEN 0 THEN 0 END;
             COMMIT;",
        )?;
    }
    Ok(())
}

impl Db {
    pub fn open(path: &Path) -> rusqlite::Result<Self> {
        let conn = Connection::open(path)?;
        // Deux connexions (enregistreur + interface) : on attend au lieu d'échouer.
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.execute_batch(SCHEMA)?;
        migrate(&conn)?;
        Ok(Db { conn })
    }

    #[cfg(test)]
    pub fn memory() -> Self {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(SCHEMA).unwrap();
        Db { conn }
    }

    /// Enregistre un match. Renvoie `false` s'il existait déjà (même GUID).
    pub fn insert_match(&mut self, m: &NewMatch) -> rusqlite::Result<bool> {
        let tx = self.conn.transaction()?;
        let inserted = tx.execute(
            "INSERT OR IGNORE INTO matches(guid, ended_at, arena, my_team, winner_team, abandoned) VALUES (?1,?2,?3,?4,?5,?6)",
            params![m.guid, m.ended_at, m.arena, m.my_team, m.winner_team, m.abandoned as i64],
        )?;
        if inserted == 0 {
            return Ok(false);
        }
        for p in &m.players {
            let platform = crate::rl_paths::platform_of(&p.id).to_string();
            tx.execute(
                "INSERT INTO players(id, platform, name, first_seen, last_seen) VALUES (?1,?2,?3,?4,?4)
                 ON CONFLICT(id) DO UPDATE SET name = excluded.name, last_seen = excluded.last_seen",
                params![p.id, platform, p.name, m.ended_at],
            )?;
            tx.execute(
                "INSERT INTO player_names(player_id, name, first_seen, last_seen) VALUES (?1,?2,?3,?3)
                 ON CONFLICT(player_id, name) DO UPDATE SET last_seen = excluded.last_seen",
                params![p.id, p.name, m.ended_at],
            )?;
            tx.execute(
                "INSERT OR REPLACE INTO match_players(match_guid, player_id, name, team, relation, score, goals, assists, saves, shots, rep)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,NULL)",
                params![m.guid, p.id, p.name, p.team, p.relation.as_str(), p.score, p.goals, p.assists, p.saves, p.shots],
            )?;
        }
        tx.commit()?;
        Ok(true)
    }

    /// `rep` : −1, 0 ou +1 ; None remet le vote « à faire ».
    pub fn set_vote(&self, match_guid: &str, player_id: &str, rep: Option<i64>) -> rusqlite::Result<()> {
        self.conn.execute(
            "UPDATE match_players SET rep = ?3 WHERE match_guid = ?1 AND player_id = ?2",
            params![match_guid, player_id, rep.map(|v| v.clamp(-1, 1))],
        )?;
        Ok(())
    }

    /// Ajoute un envoi. `replace` : remplace l'envoi du même type et de même clé
    /// encore en attente (« match commencé » renvoyé avec plus de joueurs).
    pub fn outbox_push(&self, kind: &str, key: &str, body: &str, now: i64, replace: bool) -> rusqlite::Result<()> {
        if replace {
            self.conn.execute("DELETE FROM outbox WHERE kind = ?1 AND key = ?2", params![kind, key])?;
        }
        self.conn.execute(
            "INSERT INTO outbox(kind, key, body, created_at) VALUES (?1,?2,?3,?4)",
            params![kind, key, body, now],
        )?;
        self.conn.execute(
            "DELETE FROM outbox WHERE id <= (SELECT MAX(id) FROM outbox) - ?1",
            params![OUTBOX_MAX],
        )?;
        Ok(())
    }

    /// Les premiers envois, dans l'ordre (un rapport de match passe avant ses votes).
    pub fn outbox_head(&self, limit: i64) -> rusqlite::Result<Vec<OutboxItem>> {
        let mut st = self.conn.prepare(
            "SELECT id, kind, body, created_at, attempts, next_try FROM outbox ORDER BY id LIMIT ?1",
        )?;
        let rows = st.query_map([limit], |r| {
            Ok(OutboxItem {
                id: r.get(0)?,
                kind: r.get(1)?,
                body: r.get(2)?,
                created_at: r.get(3)?,
                attempts: r.get(4)?,
                next_try: r.get(5)?,
            })
        })?;
        rows.collect()
    }

    pub fn outbox_done(&self, id: i64) -> rusqlite::Result<()> {
        self.conn.execute("DELETE FROM outbox WHERE id = ?1", [id])?;
        Ok(())
    }

    pub fn outbox_retry(&self, id: i64, next_try: i64) -> rusqlite::Result<()> {
        self.conn.execute(
            "UPDATE outbox SET attempts = attempts + 1, next_try = ?2 WHERE id = ?1",
            params![id, next_try],
        )?;
        Ok(())
    }

    pub fn outbox_clear(&self) -> rusqlite::Result<()> {
        self.conn.execute("DELETE FROM outbox", [])?;
        Ok(())
    }

    pub fn outbox_len(&self) -> i64 {
        self.conn.query_row("SELECT COUNT(*) FROM outbox", [], |r| r.get(0)).unwrap_or(0)
    }

    pub fn set_notes(&self, player_id: &str, notes: &str) -> rusqlite::Result<()> {
        self.conn
            .execute("UPDATE players SET notes = ?2 WHERE id = ?1", params![player_id, notes])?;
        Ok(())
    }

    pub fn all_stats(&self) -> rusqlite::Result<Vec<PlayerStats>> {
        let mut st = self.conn.prepare(&format!("{STATS_SQL} GROUP BY p.id"))?;
        let rows = st.query_map([], map_stats)?;
        rows.collect()
    }

    pub fn stats(&self, id: &str) -> rusqlite::Result<Option<PlayerStats>> {
        self.conn
            .query_row(&format!("{STATS_SQL} WHERE p.id = ?1 GROUP BY p.id"), [id], map_stats)
            .optional()
    }

    pub fn names(&self, id: &str) -> rusqlite::Result<Vec<NameRow>> {
        let mut st = self.conn.prepare(
            "SELECT name, first_seen, last_seen FROM player_names WHERE player_id = ?1 ORDER BY last_seen DESC",
        )?;
        let rows = st.query_map([id], |r| Ok(NameRow { name: r.get(0)?, first_seen: r.get(1)?, last_seen: r.get(2)? }))?;
        rows.collect()
    }

    pub fn player_matches(&self, id: &str) -> rusqlite::Result<Vec<PlayerMatchRow>> {
        let mut st = self.conn.prepare(
            "SELECT m.guid, m.ended_at, m.arena, mp.relation, mp.rep, mp.name, m.my_team, m.winner_team, m.abandoned
             FROM match_players mp JOIN matches m ON m.guid = mp.match_guid
             WHERE mp.player_id = ?1 ORDER BY m.ended_at DESC",
        )?;
        let rows = st.query_map([id], |r| {
            Ok(PlayerMatchRow {
                guid: r.get(0)?,
                ended_at: r.get(1)?,
                arena: r.get(2)?,
                relation: Relation::parse(&r.get::<_, String>(3)?),
                rep: r.get(4)?,
                name: r.get(5)?,
                won: won(r.get(6)?, r.get(7)?),
                abandoned: r.get::<_, i64>(8)? != 0,
            })
        })?;
        rows.collect()
    }

    pub fn matches(&self, limit: usize, only_pending: bool) -> rusqlite::Result<Vec<MatchRow>> {
        let filter = if only_pending {
            "WHERE EXISTS (SELECT 1 FROM match_players x WHERE x.match_guid = m.guid AND x.rep IS NULL)"
        } else {
            ""
        };
        let mut st = self.conn.prepare(&format!(
            "SELECT guid, ended_at, arena, my_team, winner_team, abandoned FROM matches m {filter} ORDER BY ended_at DESC LIMIT ?1"
        ))?;
        let mut out: Vec<MatchRow> = st
            .query_map([limit as i64], |r| {
                Ok(MatchRow {
                    guid: r.get(0)?,
                    ended_at: r.get(1)?,
                    arena: r.get(2)?,
                    my_team: r.get(3)?,
                    winner_team: r.get(4)?,
                    abandoned: r.get::<_, i64>(5)? != 0,
                    players: vec![],
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        let mut pst = self.conn.prepare(
            "SELECT player_id, name, team, relation, rep, score, goals FROM match_players
             WHERE match_guid = ?1 ORDER BY (relation = 'against') DESC, team, score DESC",
        )?;
        for m in &mut out {
            m.players = pst
                .query_map([&m.guid], |r| {
                    Ok(MatchPlayerRow {
                        player_id: r.get(0)?,
                        name: r.get(1)?,
                        team: r.get(2)?,
                        relation: Relation::parse(&r.get::<_, String>(3)?),
                        rep: r.get(4)?,
                        score: r.get(5)?,
                        goals: r.get(6)?,
                    })
                })?
                .collect::<rusqlite::Result<_>>()?;
        }
        Ok(out)
    }

    pub fn pending_votes(&self) -> i64 {
        self.conn
            .query_row("SELECT COUNT(*) FROM match_players WHERE rep IS NULL", [], |r| r.get(0))
            .unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(id: &str, name: &str, team: i64, rel: Relation) -> NewMatchPlayer {
        NewMatchPlayer { id: id.into(), name: name.into(), team, relation: rel, score: 100, goals: 1, assists: 0, saves: 0, shots: 2 }
    }

    #[test]
    fn tracks_players_across_renames() {
        let mut db = Db::memory();
        let m1 = NewMatch {
            guid: "G1".into(), ended_at: 100, arena: "Stadium_P".into(), my_team: Some(0), winner_team: Some(0), abandoned: false,
            players: vec![p("Epic|x|0", "Toxic", 1, Relation::Against), p("Epic|y|0", "Mate", 0, Relation::With)],
        };
        assert!(db.insert_match(&m1).unwrap());
        assert!(!db.insert_match(&m1).unwrap(), "doublon ignoré");
        db.set_vote("G1", "Epic|x|0", Some(-1)).unwrap();

        let m2 = NewMatch {
            guid: "G2".into(), ended_at: 200, arena: "Park_P".into(), my_team: Some(1), winner_team: Some(0), abandoned: false,
            players: vec![p("Epic|x|0", "NouveauPseudo", 0, Relation::Against)],
        };
        db.insert_match(&m2).unwrap();

        let s = db.stats("Epic|x|0").unwrap().unwrap();
        assert_eq!(s.name, "NouveauPseudo");
        assert_eq!(s.against, 2);
        assert_eq!(s.neg, 1);
        assert_eq!(s.pos, 0);
        assert_eq!(s.wins_against, 1);
        assert_eq!(s.losses_against, 1);
        assert_eq!(s.names_count, 2);
        assert_eq!(db.pending_votes(), 2);
        assert_eq!(db.matches(10, true).unwrap().len(), 2);
        assert_eq!(db.all_stats().unwrap().len(), 2);
    }

    #[test]
    fn migrates_old_toxic_votes() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE match_players(match_guid TEXT, player_id TEXT, name TEXT, team INTEGER, relation TEXT,
               score INTEGER, goals INTEGER, assists INTEGER, saves INTEGER, shots INTEGER, toxic INTEGER);
             INSERT INTO match_players VALUES ('G','a','A',0,'against',0,0,0,0,0,1),
                                              ('G','b','B',0,'against',0,0,0,0,0,0),
                                              ('G','c','C',0,'against',0,0,0,0,0,NULL);",
        )
        .unwrap();
        migrate(&conn).unwrap();
        migrate(&conn).unwrap(); // sans effet la 2e fois
        let reps: Vec<Option<i64>> = conn
            .prepare("SELECT rep FROM match_players ORDER BY player_id")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(reps, vec![Some(-1), Some(0), None]);
    }
}
