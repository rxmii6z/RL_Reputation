//! Réputation partagée : connexion au serveur.
//!
//! Tout passe par un thread à part : l'interface ne gèle jamais, même si le
//! serveur est lent ou injoignable. Les envois attendent dans la table `outbox`
//! de la base locale : rien n'est perdu hors ligne.
//!
//! Rien n'est envoyé tant que le partage n'est pas activé, pas même un ping.

use crate::core::SharedRef;
use crate::db::Db;
use crate::settings;
use base64::Engine;
use ed25519_dalek::{Signer, SigningKey};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const DEFAULT_SERVER: &str = "https://rl-reputation.remihost.fr";
/// Délai avant de retenter l'inscription après un refus (ban, trop d'installations sur ce PC).
const BLOCKED_RETRY: Duration = Duration::from_secs(3600);

const PING_EVERY: Duration = Duration::from_secs(60);
/// Réputation gardée en cache 1 h.
const REP_TTL: Duration = Duration::from_secs(3600);
/// Joueurs pas encore connus du serveur (« match commencé » en route) : on redemande.
const REP_RETRY: Duration = Duration::from_secs(30);
const REP_MIN_GAP: Duration = Duration::from_secs(3);
const MAX_BACKOFF: i64 = 3600;
/// Un « match commencé » trop vieux ne sert plus à rien.
const START_MAX_AGE: i64 = 600;
const ITEM_MAX_AGE: i64 = 3 * 86400;

pub const KIND_START: &str = "match_start";
pub const KIND_REPORT: &str = "match_report";
pub const KIND_VOTES: &str = "votes";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Online {
    pub online: i64,
    pub in_match: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Status {
    /// Partage désactivé.
    #[default]
    Off,
    Connecting,
    Online,
    /// Serveur injoignable (raison).
    Offline(String),
    Banned,
    TooManyInstalls,
}

/// Réputation commune d'un joueur : `toxic`, `warning`, `fairplay`, `neutral`,
/// `none` (pas assez d'avis), `hidden` (profil masqué) ou `unknown_match`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rep {
    pub label: String,
    pub voters: i64,
}

/// État partagé entre le thread réseau et l'interface.
#[derive(Default)]
pub struct NetState {
    // Configuration poussée par l'interface.
    pub share: bool,
    pub server: String,
    pub my_id: Option<String>,
    /// Demande de l'interface : supprimer mes données du serveur.
    pub forget: bool,
    // Résultats.
    pub status: Status,
    pub online: Option<Online>,
    pub rep: HashMap<String, Rep>,
    pub queued: i64,
    pub forget_result: Option<Result<(), String>>,
}

pub type NetRef = Arc<Mutex<NetState>>;

fn now_ts() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn b64url(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

/// Même règle que le serveur : `Plateforme|id|n`.
pub fn valid_id(id: &str) -> bool {
    let mut parts = id.split('|');
    let (Some(p), Some(u), Some(n), None) = (parts.next(), parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    (2..=16).contains(&p.len())
        && p.bytes().all(|c| c.is_ascii_alphanumeric())
        && (1..=80).contains(&u.len())
        && u.bytes().all(|c| c.is_ascii_alphanumeric() || b"_.:-".contains(&c))
        && (1..=3).contains(&n.len())
        && n.bytes().all(|c| c.is_ascii_digit())
}

/// ID de match du jeu (jamais les « offline-… » créés localement).
pub fn valid_guid(g: &str) -> bool {
    (8..=64).contains(&g.len()) && g.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-') && !g.starts_with("offline-")
}

// ----------------------------------------------------------------------
// Identité de l'installation
// ----------------------------------------------------------------------

fn identity_path() -> PathBuf {
    settings::data_dir().join("identity.bin")
}

/// Une identité existe (le partage a déjà été activé sur ce PC).
pub fn has_identity() -> bool {
    identity_path().exists()
}

struct Identity {
    key: SigningKey,
    public: String,
}

impl Identity {
    fn from_seed(seed: &[u8; 32]) -> Self {
        let key = SigningKey::from_bytes(seed);
        let public = b64url(key.verifying_key().as_bytes());
        Identity { key, public }
    }

    /// Clé privée Ed25519 créée au premier partage, chiffrée par Windows (DPAPI) :
    /// elle ne quitte jamais le PC et ne se lit que depuis cette session Windows.
    fn load_or_create() -> Result<Self, String> {
        let path = identity_path();
        if let Ok(blob) = std::fs::read(&path) {
            if let Some(seed) = unprotect(&blob).and_then(|s| <[u8; 32]>::try_from(s.as_slice()).ok()) {
                return Ok(Identity::from_seed(&seed));
            }
            // Illisible (autre compte Windows, fichier abîmé) : on en refait une.
        }
        let mut seed = [0u8; 32];
        getrandom::getrandom(&mut seed).map_err(|e| e.to_string())?;
        let blob = protect(&seed).ok_or("DPAPI")?;
        let _ = std::fs::create_dir_all(settings::data_dir());
        std::fs::write(&path, blob).map_err(|e| e.to_string())?;
        Ok(Identity::from_seed(&seed))
    }

    /// Signature de `MÉTHODE\nCHEMIN?REQUÊTE\nHEURE\nsha256(corps)`.
    fn sign(&self, method: &str, path: &str, time: i64, body: &[u8]) -> String {
        let msg = format!("{method}\n{path}\n{time}\n{}", hex(&Sha256::digest(body)));
        b64url(&self.key.sign(msg.as_bytes()).to_bytes())
    }
}

#[cfg(windows)]
fn dpapi(data: &[u8], encrypt: bool) -> Option<Vec<u8>> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };
    let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
    let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
    use std::ptr::{null, null_mut};
    let ok = unsafe {
        if encrypt {
            CryptProtectData(&input, null(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out)
        } else {
            CryptUnprotectData(&input, null_mut(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out)
        }
    };
    if ok == 0 || out.pbData.is_null() {
        return None;
    }
    let v = unsafe { std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec() };
    unsafe { LocalFree(out.pbData as _) };
    Some(v)
}

#[cfg(windows)]
fn protect(d: &[u8]) -> Option<Vec<u8>> {
    dpapi(d, true)
}
#[cfg(windows)]
fn unprotect(d: &[u8]) -> Option<Vec<u8>> {
    dpapi(d, false)
}
#[cfg(not(windows))]
fn protect(d: &[u8]) -> Option<Vec<u8>> {
    Some(d.to_vec())
}
#[cfg(not(windows))]
fn unprotect(d: &[u8]) -> Option<Vec<u8>> {
    Some(d.to_vec())
}

// ----------------------------------------------------------------------
// Empreinte du PC (hachée : rien de lisible ne sort du PC)
// ----------------------------------------------------------------------

#[cfg(windows)]
fn reg_string(path: &str, name: &str) -> Option<String> {
    use winreg::enums::HKEY_LOCAL_MACHINE;
    winreg::RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(path).ok()?.get_value::<String, _>(name).ok()
}

/// UUID SMBIOS de la carte mère (le même que `Win32_ComputerSystemProduct.UUID`).
#[cfg(windows)]
fn board_uuid() -> Option<String> {
    let v = reg_string(r"SYSTEM\HardwareConfig", "LastConfig")?;
    let v = v.trim().trim_matches(|c| c == '{' || c == '}').to_ascii_uppercase();
    // Valeurs bidon de certaines cartes mères bon marché.
    let junk = v.chars().all(|c| c == '0' || c == '-')
        || v.chars().all(|c| c == 'F' || c == '-')
        || v == "03000200-0400-0500-0006-000700080009";
    (!v.is_empty() && !junk).then_some(v)
}

/// N° de série du disque système (sans droits administrateur).
#[cfg(windows)]
fn disk_serial() -> Option<String> {
    use std::mem::size_of;
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING};
    use windows_sys::Win32::System::Ioctl::{
        PropertyStandardQuery, StorageDeviceProperty, IOCTL_STORAGE_QUERY_PROPERTY, STORAGE_DEVICE_DESCRIPTOR,
        STORAGE_PROPERTY_QUERY,
    };
    use windows_sys::Win32::System::IO::DeviceIoControl;

    let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
    for path in [format!(r"\\.\{drive}"), r"\\.\PhysicalDrive0".to_string()] {
        let wide: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
        let h = unsafe {
            CreateFileW(wide.as_ptr(), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, std::ptr::null(), OPEN_EXISTING, 0, std::ptr::null_mut())
        };
        if h == INVALID_HANDLE_VALUE || h.is_null() {
            continue;
        }
        let query = STORAGE_PROPERTY_QUERY {
            PropertyId: StorageDeviceProperty,
            QueryType: PropertyStandardQuery,
            AdditionalParameters: [0],
        };
        let mut buf = vec![0u8; 1024];
        let mut got = 0u32;
        let ok = unsafe {
            DeviceIoControl(
                h,
                IOCTL_STORAGE_QUERY_PROPERTY,
                &query as *const _ as *const _,
                size_of::<STORAGE_PROPERTY_QUERY>() as u32,
                buf.as_mut_ptr() as *mut _,
                buf.len() as u32,
                &mut got,
                std::ptr::null_mut(),
            )
        };
        unsafe { CloseHandle(h) };
        let got = (got as usize).min(buf.len());
        if ok == 0 || got < size_of::<STORAGE_DEVICE_DESCRIPTOR>() {
            continue;
        }
        let desc: STORAGE_DEVICE_DESCRIPTOR = unsafe { std::ptr::read_unaligned(buf.as_ptr() as *const _) };
        let off = desc.SerialNumberOffset as usize;
        if off == 0 || off >= got {
            continue;
        }
        let end = buf[off..got].iter().position(|b| *b == 0).map_or(got, |p| off + p);
        let s = String::from_utf8_lossy(&buf[off..end]).trim().to_string();
        if !s.is_empty() {
            return Some(s);
        }
    }
    None
}

/// `SHA-256("rl_reputation|" + UUID carte mère + "|" + n° de série du disque)` :
/// survit à une réinstallation de Windows. Repli : l'ID d'installation de Windows.
pub fn hw_hash() -> String {
    #[cfg(windows)]
    let src = {
        let (uuid, disk) = (board_uuid().unwrap_or_default(), disk_serial().unwrap_or_default());
        if uuid.is_empty() && disk.is_empty() {
            reg_string(r"SOFTWARE\Microsoft\Cryptography", "MachineGuid").unwrap_or_default()
        } else {
            format!("{uuid}|{disk}")
        }
    };
    #[cfg(not(windows))]
    let src = std::fs::read_to_string("/etc/machine-id").unwrap_or_default();
    hex(&Sha256::digest(format!("rl_reputation|{src}").as_bytes()))
}

// ----------------------------------------------------------------------
// Client HTTP signé
// ----------------------------------------------------------------------

enum Reply {
    Ok(Value),
    /// Réponse d'erreur du serveur : statut HTTP + code (`{"error": "..."}`).
    Http(u16, String),
    /// Pas de réponse (hors ligne, DNS, délai dépassé…).
    Net(String),
}

struct Client {
    agent: ureq::Agent,
    base: String,
    id: Identity,
    /// Écart entre l'horloge du serveur et celle du PC (PC mal réglé).
    clock_offset: i64,
}

impl Client {
    fn new(server: &str) -> Result<Self, String> {
        let id = Identity::load_or_create()?;
        let tls = native_tls::TlsConnector::new().map_err(|e| e.to_string())?;
        let agent = ureq::AgentBuilder::new()
            .tls_connector(Arc::new(tls))
            .timeout_connect(Duration::from_secs(5))
            .timeout(Duration::from_secs(10))
            .user_agent(concat!("RL_Reputation/", env!("CARGO_PKG_VERSION")))
            .build();
        Ok(Client { agent, base: server.trim().trim_end_matches('/').to_string(), id, clock_offset: 0 })
    }

    fn call(&mut self, method: &str, path: &str, body: Option<&Value>) -> Reply {
        let mut retried = false;
        loop {
            let r = self.call_once(method, path, body);
            match &r {
                // Horloge du PC décalée : on se cale sur celle du serveur et on recommence.
                (Reply::Http(401, code), Some(date)) if code == "clock_skew" && !retried => {
                    if let Ok(d) = chrono::DateTime::parse_from_rfc2822(date) {
                        self.clock_offset = d.timestamp() - now_ts();
                    }
                }
                // Même requête dans la même seconde (signature identique) : on attend un peu.
                (Reply::Http(401, code), _) if code == "replay" && !retried => thread::sleep(Duration::from_millis(1100)),
                _ => return r.0,
            }
            retried = true;
        }
    }

    fn call_once(&self, method: &str, path: &str, body: Option<&Value>) -> (Reply, Option<String>) {
        let bytes = body.map(|b| serde_json::to_vec(b).unwrap_or_default()).unwrap_or_default();
        let time = now_ts() + self.clock_offset;
        let req = self
            .agent
            .request(method, &format!("{}{path}", self.base))
            .set("X-RLR-Key", &self.id.public)
            .set("X-RLR-Time", &time.to_string())
            .set("X-RLR-Sig", &self.id.sign(method, path, time, &bytes));
        let res = if method == "GET" { req.call() } else { req.set("Content-Type", "application/json").send_bytes(&bytes) };
        match res {
            Ok(r) => {
                let v = r.into_string().ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null);
                (Reply::Ok(v), None)
            }
            Err(ureq::Error::Status(code, r)) => {
                let date = r.header("Date").map(str::to_string);
                let err = r
                    .into_string()
                    .ok()
                    .and_then(|s| serde_json::from_str::<Value>(&s).ok())
                    .and_then(|v| v["error"].as_str().map(str::to_string))
                    .unwrap_or_default();
                (Reply::Http(code, err), date)
            }
            Err(e) => (Reply::Net(e.to_string()), None),
        }
    }
}

fn reply_text(r: &Reply) -> String {
    match r {
        Reply::Ok(_) => String::new(),
        Reply::Http(code, e) if e.is_empty() => format!("HTTP {code}"),
        Reply::Http(code, e) => format!("HTTP {code} ({e})"),
        Reply::Net(e) => e.clone(),
    }
}

// ----------------------------------------------------------------------
// Boîte d'envoi (appelée par l'enregistreur et l'interface)
// ----------------------------------------------------------------------

/// Met un envoi en attente. `replace` : remplace celui de même clé (même match).
pub fn enqueue(db: &Db, kind: &str, key: &str, body: &Value, replace: bool) {
    let _ = db.outbox_push(kind, key, &body.to_string(), now_ts(), replace);
}

/// Votes d'un match (−1 / 0 / +1 ; 0 retire un vote déjà envoyé).
pub fn enqueue_votes(db: &Db, guid: &str, votes: &[(String, i64)]) {
    if !valid_guid(guid) {
        return;
    }
    let list: Vec<Value> = votes
        .iter()
        .filter(|(id, _)| valid_id(id))
        .map(|(id, v)| json!({ "id": id, "value": v.clamp(&-1, &1) }))
        .collect();
    for chunk in list.chunks(8) {
        enqueue(db, KIND_VOTES, guid, &json!({ "guid": guid, "votes": chunk }), false);
    }
}

// ----------------------------------------------------------------------
// Thread réseau
// ----------------------------------------------------------------------

struct Worker {
    db: Option<Db>,
    net: NetRef,
    shared: SharedRef,
    client: Option<Client>,
    hw: Option<String>,
    /// Configuration avec laquelle l'installation est enregistrée.
    registered: Option<(String, Option<String>)>,
    /// Refus définitif du serveur (ban, trop d'installations) pour cette configuration.
    blocked: Option<(Status, (String, Option<String>))>,
    /// Le refus peut être levé côté serveur (ban expiré, installation libérée) : on retente de temps en temps.
    blocked_retry: Instant,
    next_register: Instant,
    register_fails: u32,
    last_ping: Option<Instant>,
    online: Option<Online>,
    status: Status,
    rep: HashMap<String, (Rep, Instant)>,
    last_rep_fetch: Option<Instant>,
    /// Données supprimées : plus rien ne part tant que l'interface n'a pas
    /// désactivé le partage (sinon une nouvelle identité serait recréée aussitôt).
    forgotten: bool,
}

impl Worker {
    fn set_offline(&mut self, r: &Reply) {
        self.status = Status::Offline(reply_text(r));
        self.online = None;
    }

    fn reset(&mut self) {
        self.client = None;
        self.registered = None;
        self.blocked = None;
        self.last_ping = None;
        self.online = None;
        self.rep.clear();
        self.register_fails = 0;
        self.next_register = Instant::now();
    }

    fn client(&mut self, server: &str) -> Result<&mut Client, String> {
        let base = server.trim().trim_end_matches('/');
        if self.client.as_ref().is_some_and(|c| c.base != base) {
            self.reset();
        }
        if self.client.is_none() {
            self.client = Some(Client::new(server)?);
        }
        Ok(self.client.as_mut().unwrap())
    }

    fn register(&mut self, cfg: &(String, Option<String>)) -> bool {
        let hw = self.hw.get_or_insert_with(hw_hash).clone();
        let rl_id = cfg.1.clone().filter(|id| valid_id(id));
        let body = json!({ "hw_hash": hw, "rl_id": rl_id, "app_version": env!("CARGO_PKG_VERSION") });
        let client = match self.client(&cfg.0) {
            Ok(c) => c,
            Err(e) => {
                self.status = Status::Offline(e);
                return false;
            }
        };
        let r = client.call("POST", "/v1/register", Some(&body));
        match &r {
            Reply::Ok(_) => {
                self.registered = Some(cfg.clone());
                self.register_fails = 0;
                self.status = Status::Online;
                self.last_ping = None;
                true
            }
            Reply::Http(403, code) if code == "banned" || code == "too_many_installs" => {
                let st = if code == "banned" { Status::Banned } else { Status::TooManyInstalls };
                self.status = st.clone();
                self.blocked = Some((st, cfg.clone()));
                self.blocked_retry = Instant::now() + BLOCKED_RETRY;
                false
            }
            _ => {
                self.set_offline(&r);
                self.register_fails += 1;
                let wait = (15u64 << self.register_fails.min(8)).min(MAX_BACKOFF as u64);
                self.next_register = Instant::now() + Duration::from_secs(wait);
                false
            }
        }
    }

    /// Envoie la boîte d'envoi dans l'ordre. S'arrête au premier échec passager
    /// (un rapport de match doit arriver avant ses votes).
    fn flush_outbox(&mut self, server: &str) {
        let Some(db) = self.db.take() else { return };
        let now = now_ts();
        let items = db.outbox_head(20).unwrap_or_default();
        for it in items {
            if it.next_try > now {
                break;
            }
            let age = now - it.created_at;
            let path = match it.kind.as_str() {
                KIND_START => "/v1/matches/start",
                KIND_REPORT => "/v1/matches",
                KIND_VOTES => "/v1/votes",
                _ => "",
            };
            if path.is_empty() || age > ITEM_MAX_AGE || (it.kind == KIND_START && age > START_MAX_AGE) {
                let _ = db.outbox_done(it.id);
                continue;
            }
            let Ok(body) = serde_json::from_str::<Value>(&it.body) else {
                let _ = db.outbox_done(it.id);
                continue;
            };
            let Ok(client) = self.client(server) else { break };
            let r = client.call("POST", path, Some(&body));
            let backoff = |attempts: i64| now + (15i64 << attempts.clamp(0, 8)).min(MAX_BACKOFF);
            match &r {
                Reply::Ok(_) => {
                    let _ = db.outbox_done(it.id);
                    self.status = Status::Online;
                }
                Reply::Http(401, code) if code == "not_registered" => {
                    self.registered = None;
                    break;
                }
                Reply::Http(403, code) if code == "banned" => {
                    self.status = Status::Banned;
                    self.blocked = self.registered.clone().map(|c| (Status::Banned, c));
                    self.blocked_retry = Instant::now() + BLOCKED_RETRY;
                    self.registered = None;
                    break;
                }
                Reply::Http(429, _) => {
                    let _ = db.outbox_retry(it.id, now + 600);
                    break;
                }
                // Serveur en panne, pas à jour (404) ou signature refusée : on réessaie plus tard.
                Reply::Http(code, _) if *code >= 500 || *code == 404 || *code == 401 => {
                    let _ = db.outbox_retry(it.id, backoff(it.attempts));
                    self.set_offline(&r);
                    break;
                }
                // Refus définitif (match trop vieux, données invalides…) : on abandonne cet envoi.
                Reply::Http(_, _) => {
                    let _ = db.outbox_done(it.id);
                }
                Reply::Net(_) => {
                    let _ = db.outbox_retry(it.id, backoff(it.attempts));
                    self.set_offline(&r);
                    break;
                }
            }
        }
        self.db = Some(db);
    }

    fn ping(&mut self, server: &str, in_match: bool) {
        let Ok(client) = self.client(server) else { return };
        let r = client.call("POST", "/v1/ping", Some(&json!({ "in_match": in_match })));
        self.last_ping = Some(Instant::now());
        match &r {
            Reply::Ok(v) => {
                self.online = Some(Online { online: v["online"].as_i64().unwrap_or(0), in_match: v["in_match"].as_i64().unwrap_or(0) });
                self.status = Status::Online;
            }
            Reply::Http(401, code) if code == "not_registered" => self.registered = None,
            _ => self.set_offline(&r),
        }
    }

    /// Réputation commune des joueurs de la partie en cours (en cache).
    fn fetch_rep(&mut self, server: &str, ids: &[String]) {
        if self.last_rep_fetch.is_some_and(|t| t.elapsed() < REP_MIN_GAP) {
            return;
        }
        let missing = ids.iter().any(|id| !self.rep.contains_key(id));
        let stale = ids.iter().any(|id| {
            self.rep.get(id).is_some_and(|(r, at)| at.elapsed() > if r.label == "unknown_match" { REP_RETRY } else { REP_TTL })
        });
        if !missing && !(stale && self.last_rep_fetch.is_none_or(|t| t.elapsed() >= REP_RETRY)) {
            return;
        }
        // Le séparateur `|` est encodé : le chemin signé est exactement celui envoyé.
        let list: Vec<String> = ids.iter().take(8).map(|id| id.replace('|', "%7C")).collect();
        let path = format!("/v1/reputation?ids={}", list.join(","));
        let Ok(client) = self.client(server) else { return };
        let r = client.call("GET", &path, None);
        self.last_rep_fetch = Some(Instant::now());
        match &r {
            Reply::Ok(v) => {
                for p in v["players"].as_array().into_iter().flatten() {
                    let (Some(id), Some(label)) = (p["id"].as_str(), p["label"].as_str()) else { continue };
                    let rep = Rep { label: label.to_string(), voters: p["voters"].as_i64().unwrap_or(0) };
                    self.rep.insert(id.to_string(), (rep, Instant::now()));
                }
                self.status = Status::Online;
            }
            Reply::Http(401, code) if code == "not_registered" => self.registered = None,
            Reply::Http(429, _) => {}
            _ => self.set_offline(&r),
        }
    }

    fn forget(&mut self, server: &str) -> Result<(), String> {
        if has_identity() {
            let client = self.client(server)?;
            let r = client.call("POST", "/v1/forget", Some(&json!({})));
            match &r {
                // Déjà inconnue du serveur : rien à supprimer là-bas.
                Reply::Ok(_) => {}
                Reply::Http(401, code) if code == "not_registered" => {}
                _ => return Err(reply_text(&r)),
            }
            std::fs::remove_file(identity_path()).map_err(|e| e.to_string())?;
        }
        if let Some(db) = &self.db {
            let _ = db.outbox_clear();
        }
        self.reset();
        Ok(())
    }

    /// Un tour de boucle. Renvoie `true` si l'interface doit se redessiner.
    fn tick(&mut self) -> bool {
        let (share, server, my_id, forget) = {
            let mut n = self.net.lock().unwrap();
            (n.share, n.server.clone(), n.my_id.clone(), std::mem::take(&mut n.forget))
        };
        if forget {
            let res = self.forget(&server);
            self.forgotten |= res.is_ok();
            let mut n = self.net.lock().unwrap();
            if res.is_ok() {
                n.share = false;
            }
            n.forget_result = Some(res);
        }
        if !share {
            self.forgotten = false;
        }
        let share = share && !self.forgotten;
        if share {
            self.work(&server, my_id);
        } else if self.status != Status::Off || self.client.is_some() {
            self.reset();
            self.status = Status::Off;
        }
        let queued = self.db.as_ref().map(|d| d.outbox_len()).unwrap_or(0);
        let rep: HashMap<String, Rep> = self.rep.iter().map(|(k, (r, _))| (k.clone(), r.clone())).collect();
        let mut n = self.net.lock().unwrap();
        let changed = n.status != self.status || n.online != self.online || n.rep != rep || n.queued != queued || forget;
        n.status = self.status.clone();
        n.online = if share { self.online } else { None };
        n.rep = rep;
        n.queued = queued;
        changed
    }

    fn work(&mut self, server: &str, my_id: Option<String>) {
        let cfg = (server.trim().trim_end_matches('/').to_string(), my_id);
        if let Some((st, c)) = &self.blocked {
            if *c == cfg && Instant::now() < self.blocked_retry {
                self.status = st.clone();
                return;
            }
            self.blocked = None;
        }
        if self.registered.as_ref() != Some(&cfg) {
            if self.status == Status::Off {
                self.status = Status::Connecting;
            }
            if Instant::now() < self.next_register || !self.register(&cfg) {
                return;
            }
        }
        self.flush_outbox(server);

        // Partie en cours : pour le ping et la réputation des joueurs.
        let (in_match, ids) = {
            let s = self.shared.lock().unwrap();
            match &s.live {
                Some(l) => (!l.ended, l.players.iter().map(|p| p.p.primary_id.clone()).filter(|id| valid_id(id)).collect()),
                None => (false, vec![]),
            }
        };
        if self.registered.is_some() && self.last_ping.is_none_or(|t| t.elapsed() >= PING_EVERY) {
            self.ping(server, in_match);
        }
        if self.registered.is_some() && !ids.is_empty() {
            self.fetch_rep(server, &ids);
        }
        // Le cache ne garde que les joueurs encore utiles.
        self.rep.retain(|id, (_, at)| at.elapsed() < REP_TTL || ids.contains(id));
    }
}

/// Lance le thread réseau. `kick` le réveille dès qu'un envoi est en attente.
pub fn spawn(db_path: PathBuf, net: NetRef, shared: SharedRef, kick: Receiver<()>, repaint: Arc<dyn Fn() + Send + Sync>) {
    thread::Builder::new()
        .name("net".into())
        .spawn(move || {
            let mut w = Worker {
                db: Db::open(&db_path).ok(),
                net,
                shared,
                client: None,
                hw: None,
                registered: None,
                blocked: None,
                blocked_retry: Instant::now(),
                next_register: Instant::now(),
                register_fails: 0,
                last_ping: None,
                online: None,
                status: Status::Off,
                rep: HashMap::new(),
                last_rep_fetch: None,
                forgotten: false,
            };
            loop {
                match kick.recv_timeout(Duration::from_secs(2)) {
                    Ok(()) | Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => return,
                }
                while kick.try_recv().is_ok() {}
                if w.tick() {
                    repaint();
                }
            }
        })
        .expect("thread net");
}

/// Réveille le thread réseau (sans effet s'il est arrêté).
pub fn kick(tx: &Sender<()>) {
    let _ = tx.send(());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids() {
        assert!(valid_id("Epic|0123456789abcdef0123456789abcdef|0"));
        assert!(valid_id("Steam|76561198000000000|0"));
        assert!(valid_id("PS4|1234567890123456789|0"));
        assert!(!valid_id("Epic|abc"));
        assert!(!valid_id("Epic|a b|0"));
        assert!(!valid_id("Epic|…|0"));
        assert!(valid_guid("C8A4D6E94F2B11EEB0A1"));
        assert!(!valid_guid("offline-1700000000"));
        assert!(!valid_guid("abc"));
    }

    #[test]
    fn signature_matches_server_format() {
        let id = Identity::from_seed(&[7u8; 32]);
        let sig = id.sign("POST", "/v1/ping", 1_700_000_000, b"{}");
        let raw = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(&sig).unwrap();
        assert_eq!(raw.len(), 64);
        let msg = format!("POST\n/v1/ping\n1700000000\n{}", hex(&Sha256::digest(b"{}")));
        let s = ed25519_dalek::Signature::from_slice(&raw).unwrap();
        assert!(id.key.verifying_key().verify_strict(msg.as_bytes(), &s).is_ok());
        assert_eq!(base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(&id.public).unwrap().len(), 32);
    }

    #[cfg(windows)]
    #[test]
    fn dpapi_roundtrip() {
        let blob = protect(b"secret seed").unwrap();
        assert_ne!(blob, b"secret seed");
        assert_eq!(unprotect(&blob).unwrap(), b"secret seed");
    }

    #[test]
    fn hw_hash_is_stable() {
        let a = hw_hash();
        assert_eq!(a.len(), 64);
        assert_eq!(a, hw_hash());
    }
}
