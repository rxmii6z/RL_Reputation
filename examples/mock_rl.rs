//! Faux serveur « Stats API » pour tester RL_Reputation sans lancer Rocket League.
//!
//!   cargo run --example mock_rl -- --port 49123 --me "Epic|ton_id|0" --matches 3
//!
//! Simule des matchs 3v3 avec des joueurs récurrents (dont un qui change de pseudo),
//! envoie les messages en morceaux de taille aléatoire et alterne `Data` objet / chaîne.

use serde_json::{json, Value};
use std::io::Write;
use std::net::{TcpListener, TcpStream};
use std::thread::sleep;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        self.0 >> 33
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

fn arg(name: &str, default: &str) -> String {
    let args: Vec<String> = std::env::args().collect();
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1).cloned())
        .unwrap_or_else(|| default.to_string())
}

fn send(stream: &mut TcpStream, rng: &mut Rng, event: &str, data: Value) -> std::io::Result<()> {
    // Une fois sur trois, Data est une chaîne JSON échappée (comme certaines versions du jeu).
    let data = if rng.below(3) == 0 { Value::String(data.to_string()) } else { data };
    let bytes = json!({ "Event": event, "Data": data }).to_string().into_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let n = (1 + rng.below(700) as usize).min(bytes.len() - i);
        stream.write_all(&bytes[i..i + n])?;
        i += n;
    }
    stream.flush()
}

fn main() -> std::io::Result<()> {
    let port: u16 = arg("--port", "49123").parse().unwrap();
    let me = arg("--me", "Epic|mock_local_player|0");
    let matches: u32 = arg("--matches", "3").parse().unwrap();
    let tick_ms: u64 = arg("--tick", "100").parse().unwrap();
    let seed = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos() as u64;
    let mut rng = Rng(seed);

    let pool: Vec<(&str, &str)> = vec![
        ("Epic|a1b2c3d4e5f60718293a4b5c6d7e8f90|0", "ToxicTom"),
        ("Steam|76561198000000001|0", "Gentil_Paul"),
        ("PS4|5544332211|0", "xX_Sniper_Xx"),
        ("XboxOne|2535400000000001|0", "FlipReset"),
        ("Epic|ffeeddccbbaa99887766554433221100|0", "Kaktus"),
        ("Switch|1234567890abcdef|0", "Nintendo_Kid"),
        ("Steam|76561198000000002|0", "AirDribbler"),
    ];

    let listener = TcpListener::bind(("127.0.0.1", port))?;
    println!("Mock Stats API sur 127.0.0.1:{port} — en attente de RL_Reputation…");
    let (mut stream, addr) = listener.accept()?;
    println!("Connecté : {addr}");

    for m in 0..matches {
        let guid = format!("{:016X}{:016X}", rng.next(), rng.next());
        // Toi + 2 coéquipiers + 3 adversaires ; ToxicTom est toujours en face.
        let mut picks: Vec<usize> = vec![0];
        while picks.len() < 5 {
            let i = rng.below(pool.len() as u64) as usize;
            if !picks.contains(&i) {
                picks.push(i);
            }
        }
        let mut players = vec![(me.clone(), "Moi".to_string(), 0)];
        for (k, &i) in picks.iter().enumerate() {
            let (id, name) = pool[i];
            // ToxicTom change de pseudo au 2e match : même ID, nouveau nom.
            let name = if i == 0 && m >= 1 { "TomLeRenomme".to_string() } else { name.to_string() };
            let team = if k < 3 { 1 } else { 0 };
            players.push((id.to_string(), name, team));
        }
        players.sort_by_key(|p| p.2 == 0); // on mélange un peu l'ordre
        let arena = ["Stadium_P", "Park_P", "cs_day_p", "Street_P"][rng.below(4) as usize];

        println!("Match {} : {guid} sur {arena}", m + 1);
        send(&mut stream, &mut rng, "MatchCreated", json!({ "MatchGuid": guid }))?;
        send(&mut stream, &mut rng, "CountdownBegin", json!({ "MatchGuid": guid }))?;
        let (mut s0, mut s1) = (0, 0);
        for tick in 0..30 {
            if tick == 12 {
                s0 += 1;
                send(&mut stream, &mut rng, "GoalScored", json!({ "MatchGuid": guid, "Scorer": { "Name": "Moi", "Shortcut": 1, "TeamNum": 0 } }))?;
            }
            if tick == 20 && rng.below(2) == 0 {
                s1 += 2;
            }
            let ps: Vec<Value> = players
                .iter()
                .enumerate()
                .map(|(i, (id, name, team))| {
                    let mut p = json!({
                        "Name": name, "PrimaryId": id, "Shortcut": i + 1, "TeamNum": team,
                        "Score": tick * 10 + i * 7 + (i % 3) * 40, "Goals": (tick / 12) * (i % 2), "Shots": 1 + tick / 8 + i % 3,
                        "Assists": (tick / 20) * ((i + 1) % 2), "Saves": (tick / 9 + i) % 4,
                        "Touches": tick, "CarTouches": 0, "Demos": 0
                    });
                    if *team == 0 {
                        p["bHasCar"] = json!(true);
                        p["Boost"] = json!(rng.below(101));
                        p["Speed"] = json!(1200.0);
                    }
                    p
                })
                .collect();
            send(
                &mut stream,
                &mut rng,
                "UpdateState",
                json!({
                    "MatchGuid": guid,
                    "Players": ps,
                    "Game": {
                        "Teams": [{ "Name": "Blue", "TeamNum": 0, "Score": s0 }, { "Name": "Orange", "TeamNum": 1, "Score": s1 }],
                        "TimeSeconds": 300 - tick * 10, "bOvertime": false, "Ball": { "Speed": 0.0, "TeamNum": 255 },
                        "bReplay": tick >= 13 && tick <= 15, "bHasWinner": false, "Winner": "", "Arena": arena, "bHasTarget": false
                    }
                }),
            )?;
            sleep(Duration::from_millis(tick_ms));
        }
        let winner = if s0 > s1 { 0 } else { 1 };
        println!("  fin : {s0}-{s1}, gagnant équipe {winner}");
        send(&mut stream, &mut rng, "MatchEnded", json!({ "MatchGuid": guid, "WinnerTeamNum": winner }))?;
        send(&mut stream, &mut rng, "PodiumStart", json!({ "MatchGuid": guid }))?;
        sleep(Duration::from_millis(arg("--between", "4000").parse().unwrap()));
        send(&mut stream, &mut rng, "MatchDestroyed", json!({ "MatchGuid": guid }))?;
        sleep(Duration::from_millis(500));
    }
    println!("Terminé. (Ctrl+C pour quitter)");
    sleep(Duration::from_secs(arg("--linger", "3600").parse().unwrap()));
    Ok(())
}
