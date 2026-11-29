//! Client de la Stats API officielle de Rocket League.
//!
//! Le jeu ouvre un socket TCP local (port 49123 par défaut, réglé dans
//! `TAGame\Config\DefaultStatsAPI.ini`) et y envoie des objets JSON concaténés :
//! `{"Event": "UpdateState", "Data": {...}}`. `Data` peut être un objet ou une
//! chaîne JSON échappée selon les versions du jeu : on gère les deux.
//! Aucune lecture mémoire : compatible Easy Anti-Cheat.

use serde_json::Value;
use std::io::{ErrorKind, Read};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ApiPlayer {
    pub name: String,
    pub primary_id: String,
    pub team: i64,
    pub score: i64,
    pub goals: i64,
    pub shots: i64,
    pub assists: i64,
    pub saves: i64,
    /// Champs « SPECTATOR » (Boost, bHasCar…) présents : le jeu ne les envoie
    /// que pour l'équipe du joueur local (ou en mode spectateur).
    pub has_private_fields: bool,
}

/// Équipe telle qu'affichée par le jeu (nom de club éventuel, couleur, buts).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ApiTeam {
    pub num: i64,
    pub name: String,
    pub score: i64,
    /// `ColorPrimary` (hex « RRGGBB »), si le jeu l'envoie.
    pub color: Option<[u8; 3]>,
}

#[derive(Clone, Debug, Default)]
pub struct UpdateState {
    pub guid: Option<String>,
    pub arena: String,
    pub replay: bool,
    pub players: Vec<ApiPlayer>,
    pub teams: Vec<ApiTeam>,
    /// Temps restant (ou écoulé en prolongation), en secondes.
    pub time_seconds: Option<i64>,
    pub overtime: bool,
}

fn hex_color(s: &str) -> Option<[u8; 3]> {
    let s = s.trim().trim_start_matches('#');
    if s.len() < 6 {
        return None;
    }
    let c = |i: usize| u8::from_str_radix(s.get(i..i + 2)?, 16).ok();
    Some([c(0)?, c(2)?, c(4)?])
}

#[derive(Debug)]
pub enum ApiMsg {
    Connected,
    Disconnected,
    Update(UpdateState),
    MatchCreated(Option<String>),
    MatchEnded { guid: Option<String>, winner: i64 },
    MatchDestroyed,
    /// Replay chargé depuis l'historique des matchs : à ne jamais enregistrer.
    HistoryReplay,
}

fn guid_of(d: &Value) -> Option<String> {
    d.get("MatchGuid")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
}

fn int(v: &Value, key: &str) -> i64 {
    v.get(key)
        .and_then(|x| x.as_i64().or_else(|| x.as_f64().map(|f| f as i64)))
        .unwrap_or(0)
}

fn parse_update(data: &Value) -> UpdateState {
    let game = data.get("Game").cloned().unwrap_or(Value::Null);
    let players = data
        .get("Players")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .map(|p| ApiPlayer {
                    name: p.get("Name").and_then(Value::as_str).unwrap_or("").to_string(),
                    primary_id: p
                        .get("PrimaryId")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    team: int(p, "TeamNum"),
                    score: int(p, "Score"),
                    goals: int(p, "Goals"),
                    shots: int(p, "Shots"),
                    assists: int(p, "Assists"),
                    saves: int(p, "Saves"),
                    has_private_fields: p.get("Boost").is_some() || p.get("bHasCar").is_some(),
                })
                .collect()
        })
        .unwrap_or_default();
    let teams = game
        .get("Teams")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .map(|t| ApiTeam {
                    num: int(t, "TeamNum"),
                    name: t.get("Name").and_then(Value::as_str).unwrap_or("").to_string(),
                    score: int(t, "Score"),
                    color: t.get("ColorPrimary").and_then(Value::as_str).and_then(hex_color),
                })
                .collect()
        })
        .unwrap_or_default();
    UpdateState {
        guid: guid_of(data),
        arena: game.get("Arena").and_then(Value::as_str).unwrap_or("").to_string(),
        replay: game.get("bReplay").and_then(Value::as_bool).unwrap_or(false),
        players,
        teams,
        time_seconds: game.get("TimeSeconds").map(|_| int(&game, "TimeSeconds")),
        overtime: game.get("bOvertime").and_then(Value::as_bool).unwrap_or(false),
    }
}

/// Transforme une enveloppe `{"Event", "Data"}` en message pour l'application.
pub fn parse_message(v: &Value) -> Option<ApiMsg> {
    let event = v.get("Event").or_else(|| v.get("event"))?.as_str()?;
    let raw = v.get("Data").or_else(|| v.get("data")).cloned().unwrap_or(Value::Null);
    let data = match raw {
        Value::String(s) => serde_json::from_str(&s).unwrap_or(Value::Null),
        other => other,
    };
    match event {
        "UpdateState" => Some(ApiMsg::Update(parse_update(&data))),
        "MatchCreated" | "MatchInitialized" => Some(ApiMsg::MatchCreated(guid_of(&data))),
        "MatchEnded" => Some(ApiMsg::MatchEnded {
            guid: guid_of(&data),
            winner: data
                .get("WinnerTeamNum")
                .and_then(Value::as_i64)
                .unwrap_or(-1),
        }),
        "MatchDestroyed" => Some(ApiMsg::MatchDestroyed),
        "ReplayCreated" => Some(ApiMsg::HistoryReplay),
        _ => None,
    }
}

/// Décode autant d'objets JSON complets que possible depuis `buf`.
/// Renvoie le nombre d'octets consommés (le reste est un objet incomplet).
pub fn drain_messages(buf: &[u8], mut f: impl FnMut(Value)) -> usize {
    let mut offset = 0;
    loop {
        while offset < buf.len() && (buf[offset].is_ascii_whitespace() || buf[offset] == 0) {
            offset += 1;
        }
        if offset >= buf.len() {
            return offset;
        }
        let mut it = serde_json::Deserializer::from_slice(&buf[offset..]).into_iter::<Value>();
        match it.next() {
            Some(Ok(v)) => {
                offset += it.byte_offset();
                f(v);
            }
            Some(Err(e)) if e.is_eof() => return offset,
            Some(Err(_)) => {
                // Données corrompues : on se resynchronise sur la prochaine accolade.
                match buf[offset + 1..].iter().position(|&b| b == b'{') {
                    Some(p) => offset += 1 + p,
                    None => return buf.len(),
                }
            }
            None => return offset,
        }
    }
}

fn read_loop(
    stream: &mut TcpStream,
    tx: &Sender<ApiMsg>,
    repaint: &(dyn Fn() + Send + Sync),
    reconnect: &AtomicBool,
) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_millis(500)))?;
    let mut buf: Vec<u8> = Vec::with_capacity(1 << 16);
    let mut chunk = vec![0u8; 1 << 16];
    loop {
        if reconnect.swap(false, Ordering::SeqCst) {
            return Ok(());
        }
        match stream.read(&mut chunk) {
            Ok(0) => return Ok(()),
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => continue,
            Err(e) => return Err(e),
        }
        let mut sent = false;
        let consumed = drain_messages(&buf, |v| {
            if let Some(m) = parse_message(&v) {
                let _ = tx.send(m);
                sent = true;
            }
        });
        buf.drain(..consumed);
        if buf.len() > 16 * 1024 * 1024 {
            buf.clear();
        }
        if sent {
            repaint();
        }
    }
}

/// Lance le thread qui se connecte (et se reconnecte) au jeu.
pub fn spawn(
    target: Arc<Mutex<(String, u16)>>,
    reconnect: Arc<AtomicBool>,
    tx: Sender<ApiMsg>,
    repaint: Arc<dyn Fn() + Send + Sync>,
) {
    thread::Builder::new()
        .name("stats-api".into())
        .spawn(move || loop {
            let (host, port) = target.lock().map(|t| t.clone()).unwrap_or(("127.0.0.1".into(), 49123));
            reconnect.store(false, Ordering::SeqCst);
            let addr = (host.as_str(), port).to_socket_addrs().ok().and_then(|mut a| a.next());
            if let Some(addr) = addr {
                if let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_secs(2)) {
                    let _ = tx.send(ApiMsg::Connected);
                    repaint();
                    let _ = read_loop(&mut stream, &tx, repaint.as_ref(), &reconnect);
                    let _ = tx.send(ApiMsg::Disconnected);
                    repaint();
                }
            }
            // Attente avant nouvel essai (interrompue si les réglages changent).
            for _ in 0..30 {
                if reconnect.load(Ordering::SeqCst) {
                    break;
                }
                thread::sleep(Duration::from_millis(100));
            }
        })
        .expect("thread stats-api");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_concatenated_and_string_data() {
        let s = br#"{"Event":"UpdateState","Data":{"MatchGuid":"G1","Players":[{"Name":"A","PrimaryId":"Epic|abc|0","TeamNum":1,"Boost":33}],"Game":{"Arena":"Stadium_P","bReplay":false,"TimeSeconds":125,"Teams":[{"Name":"Blue","TeamNum":0,"Score":2,"ColorPrimary":"1873FF"}]}}}{"Event":"MatchEnded","Data":"{\"MatchGuid\":\"G1\",\"WinnerTeamNum\":1}"}{"Event":"Upd"#;
        let mut msgs = vec![];
        let used = drain_messages(s, |v| msgs.push(parse_message(&v)));
        assert_eq!(msgs.len(), 2);
        assert!(used < s.len());
        match &msgs[0] {
            Some(ApiMsg::Update(u)) => {
                assert_eq!(u.guid.as_deref(), Some("G1"));
                assert_eq!(u.players[0].primary_id, "Epic|abc|0");
                assert!(u.players[0].has_private_fields);
                assert_eq!(u.time_seconds, Some(125));
                assert_eq!(u.teams[0].score, 2);
                assert_eq!(u.teams[0].color, Some([0x18, 0x73, 0xFF]));
            }
            other => panic!("{other:?}"),
        }
        match &msgs[1] {
            Some(ApiMsg::MatchEnded { guid, winner }) => {
                assert_eq!(guid.as_deref(), Some("G1"));
                assert_eq!(*winner, 1);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn resyncs_after_garbage() {
        let s = br#"xx}{"Event":"MatchDestroyed","Data":{"MatchGuid":"Z"}}"#;
        let mut n = 0;
        drain_messages(s, |v| {
            if parse_message(&v).is_some() {
                n += 1
            }
        });
        assert_eq!(n, 1);
    }
}
