//! Détection des fichiers de Rocket League : `Launch.log` (pour connaître ton
//! propre ID et le dossier d'installation) et `DefaultStatsAPI.ini`.

use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default)]
pub struct Detected {
    pub log_path: Option<PathBuf>,
    pub my_id: Option<String>,
    pub my_name: Option<String>,
    pub install_dir: Option<PathBuf>,
}

#[derive(Clone, Debug)]
pub struct StatsIni {
    pub path: PathBuf,
    pub packet_rate: Option<f64>,
    pub port: Option<u16>,
}

#[cfg(windows)]
pub fn documents_dir() -> Option<PathBuf> {
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::{FOLDERID_Documents, SHGetKnownFolderPath};
    unsafe {
        let mut p: *mut u16 = std::ptr::null_mut();
        let hr = SHGetKnownFolderPath(&FOLDERID_Documents, 0, std::ptr::null_mut(), &mut p);
        if hr != 0 || p.is_null() {
            return None;
        }
        let mut len = 0;
        while *p.add(len) != 0 {
            len += 1;
        }
        let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, len));
        CoTaskMemFree(p as *const _);
        Some(PathBuf::from(s))
    }
}

#[cfg(not(windows))]
pub fn documents_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Documents"))
}

pub fn default_log_path() -> Option<PathBuf> {
    let rel = Path::new("My Games").join("Rocket League").join("TAGame").join("Logs").join("Launch.log");
    let mut candidates = vec![];
    if let Some(d) = documents_dir() {
        candidates.push(d.join(&rel));
    }
    if let Some(home) = std::env::var_os("USERPROFILE") {
        let home = PathBuf::from(home);
        candidates.push(home.join("Documents").join(&rel));
        candidates.push(home.join("OneDrive").join("Documents").join(&rel));
    }
    candidates.iter().find(|p| p.exists()).cloned().or_else(|| candidates.into_iter().next())
}

fn quoted_after<'a>(line: &'a str, marker: &str) -> Option<&'a str> {
    let start = line.find(marker)? + marker.len();
    let rest = &line[start..];
    Some(&rest[..rest.find('\'')?])
}

fn field<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let start = line.find(key)? + key.len();
    let rest = &line[start..];
    Some(rest.split_whitespace().next().unwrap_or(""))
}

/// Analyse le contenu de Launch.log.
pub fn parse_log(text: &str, out: &mut Detected) {
    for line in text.lines() {
        if let Some(id) = quoted_after(line, "Primary player ID? '") {
            if id.contains('|') {
                out.my_id = Some(id.to_string());
            }
        }
        if line.contains("HandleLocalPlayerLoginStatusChanged") && line.contains("IsPrimary=True") {
            if let Some(name) = field(line, "PlayerName=") {
                out.my_name = Some(name.to_string());
            }
            if let Some(id) = field(line, "PlayerID=") {
                if id.contains('|') {
                    out.my_id = Some(id.to_string());
                }
            }
        }
        if let Some(idx) = line.find("Init: Base directory: ") {
            let p = PathBuf::from(line[idx + "Init: Base directory: ".len()..].trim());
            // ...\rocketleague\Binaries\Win64\  ->  ...\rocketleague
            if let Some(root) = p.parent().and_then(Path::parent) {
                out.install_dir = Some(root.to_path_buf());
            }
        }
    }
}

pub fn detect(log_override: &str) -> Detected {
    let log_path = if log_override.trim().is_empty() {
        default_log_path()
    } else {
        Some(PathBuf::from(log_override.trim()))
    };
    let mut d = Detected { log_path: log_path.clone(), ..Default::default() };
    if let Some(p) = &log_path {
        if let Ok(bytes) = fs::read(p) {
            parse_log(&String::from_utf8_lossy(&bytes), &mut d);
        }
    }
    if d.install_dir.is_none() {
        let guesses = [
            r"C:\Program Files\Epic Games\rocketleague",
            r"C:\Program Files (x86)\Steam\steamapps\common\rocketleague",
            r"D:\Epic Games\rocketleague",
            r"D:\SteamLibrary\steamapps\common\rocketleague",
            r"E:\Epic Games\rocketleague",
        ];
        d.install_dir = guesses.iter().map(PathBuf::from).find(|p| p.join("TAGame").exists());
    }
    d
}

pub fn stats_ini_path(install: &Path) -> PathBuf {
    install.join("TAGame").join("Config").join("DefaultStatsAPI.ini")
}

fn ini_value<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.lines().find_map(|l| {
        let l = l.trim();
        if l.starts_with(';') {
            return None;
        }
        let (k, v) = l.split_once('=')?;
        (k.trim().eq_ignore_ascii_case(key)).then(|| v.trim())
    })
}

pub fn read_stats_ini(install: &Path) -> Option<StatsIni> {
    let path = stats_ini_path(install);
    let text = fs::read_to_string(&path).ok()?;
    Some(StatsIni {
        packet_rate: ini_value(&text, "PacketSendRate").and_then(|v| v.parse().ok()),
        port: ini_value(&text, "Port").and_then(|v| v.parse().ok()),
        path,
    })
}

/// Écrit `PacketSendRate=<rate>` dans DefaultStatsAPI.ini (crée la ligne si besoin).
pub fn set_packet_rate(path: &Path, rate: u32) -> std::io::Result<()> {
    let text = fs::read_to_string(path).unwrap_or_else(|_| "[TAGame.MatchStatsExporter_TA]\r\n".into());
    let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut found = false;
    let mut lines: Vec<String> = text
        .lines()
        .map(|l| {
            let t = l.trim_start();
            if !t.starts_with(';')
                && t.split_once('=').is_some_and(|(k, _)| k.trim().eq_ignore_ascii_case("PacketSendRate"))
            {
                found = true;
                format!("PacketSendRate={rate}")
            } else {
                l.to_string()
            }
        })
        .collect();
    if !found {
        lines.push(format!("PacketSendRate={rate}"));
    }
    let mut out = lines.join(nl);
    out.push_str(nl);
    fs::write(path, out)
}

/// "Epic|abc|0" -> "Epic|abc" (on ignore l'index d'écran partagé).
pub fn id_key(id: &str) -> &str {
    match id.rfind('|') {
        Some(i) if id[..i].contains('|') => &id[..i],
        _ => id,
    }
}

pub fn platform_of(id: &str) -> &str {
    id.split('|').next().unwrap_or("")
}

/// Les bots et joueurs invalides n'ont pas d'identifiant exploitable.
pub fn is_real_player(id: &str) -> bool {
    let mut parts = id.split('|');
    let platform = parts.next().unwrap_or("");
    let uid = parts.next().unwrap_or("");
    !platform.is_empty() && !platform.eq_ignore_ascii_case("unknown") && !uid.is_empty() && uid != "0"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_log() {
        let log = "Init: Base directory: E:\\Games\\rocketleague\\Binaries\\Win64\\\n\
[0016.07] AuthPsyNetCritical: Primary player ID? 'Epic|abc123|0' Logging In PlayerID 'abc123'\n\
[0016.07] Party: HandleLocalPlayerLoginStatusChanged PlayerName=Moi PlayerID=Epic|abc123|0 LoginStatus=LS_LoggedIn IsPrimary=True IsInParty=False\n";
        let mut d = Detected::default();
        parse_log(log, &mut d);
        assert_eq!(d.my_id.as_deref(), Some("Epic|abc123|0"));
        assert_eq!(d.my_name.as_deref(), Some("Moi"));
        assert_eq!(d.install_dir, Some(PathBuf::from(r"E:\Games\rocketleague")));
    }

    #[test]
    fn ids() {
        assert_eq!(id_key("Steam|765|0"), "Steam|765");
        assert!(is_real_player("Epic|abc|0"));
        assert!(!is_real_player("Unknown|0|0"));
        assert!(!is_real_player(""));
    }

    #[test]
    fn rewrites_ini() {
        let dir = std::env::temp_dir().join(format!("rlenemy_ini_{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let p = dir.join("DefaultStatsAPI.ini");
        fs::write(&p, "[TAGame.MatchStatsExporter_TA]\r\n; PacketSendRate comment\r\nPort=49123\r\nPacketSendRate=0\r\n").unwrap();
        set_packet_rate(&p, 30).unwrap();
        let t = fs::read_to_string(&p).unwrap();
        assert!(t.contains("PacketSendRate=30\r\n"));
        assert!(t.contains("; PacketSendRate comment"));
        let _ = fs::remove_dir_all(&dir);
    }
}
