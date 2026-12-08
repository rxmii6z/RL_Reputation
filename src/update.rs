//! Recherche de mise à jour : demande à GitHub le numéro de la dernière version
//! publiée, au démarrage puis une fois par jour. Rien n'est envoyé à part la
//! requête elle-même ; rien n'est téléchargé ni installé automatiquement.

use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const REPO: &str = env!("CARGO_PKG_REPOSITORY");
const CHECK_EVERY: Duration = Duration::from_secs(24 * 3600);
const RETRY_AFTER_ERROR: Duration = Duration::from_secs(3600);
/// Laisse l'app démarrer tranquillement avant la première vérification.
const FIRST_DELAY: Duration = Duration::from_secs(8);

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    pub url: String,
}

#[derive(Default)]
pub struct UpdateState {
    /// Réglage « Vérifier les mises à jour ».
    pub enabled: bool,
    /// Dernière version publiée, si elle est plus récente que celle-ci.
    pub newer: Option<Release>,
    /// Une vérification a abouti (pour afficher « à jour »).
    pub checked: bool,
}

pub type UpdateRef = Arc<Mutex<UpdateState>>;

/// Page des versions sur GitHub (lien de secours).
pub fn releases_page() -> String {
    format!("{REPO}/releases/latest")
}

fn api_url() -> String {
    if let Ok(u) = std::env::var("RL_REPUTATION_UPDATE_URL") {
        return u; // tests
    }
    format!("{}/releases/latest", REPO.replacen("https://github.com/", "https://api.github.com/repos/", 1))
}

/// `v1.2.3` / `1.2.3-beta` → [1, 2, 3].
fn parse_version(s: &str) -> Option<Vec<u64>> {
    let s = s.trim().trim_start_matches(['v', 'V']);
    let s = s.split(['-', '+']).next()?;
    let v: Option<Vec<u64>> = s.split('.').map(|p| p.parse().ok()).collect();
    v.filter(|v| !v.is_empty())
}

fn is_newer(latest: &str, current: &str) -> bool {
    match (parse_version(latest), parse_version(current)) {
        (Some(mut a), Some(mut b)) => {
            let n = a.len().max(b.len());
            a.resize(n, 0);
            b.resize(n, 0);
            a > b
        }
        _ => false,
    }
}

fn check() -> Result<Option<Release>, String> {
    let tls = native_tls::TlsConnector::new().map_err(|e| e.to_string())?;
    let agent = ureq::AgentBuilder::new()
        .tls_connector(Arc::new(tls))
        .timeout_connect(Duration::from_secs(5))
        .timeout(Duration::from_secs(10))
        .user_agent(concat!("RL_Reputation/", env!("CARGO_PKG_VERSION")))
        .build();
    let v: serde_json::Value = agent
        .get(&api_url())
        .set("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| e.to_string())?
        .into_string()
        .map_err(|e| e.to_string())
        .and_then(|t| serde_json::from_str(&t).map_err(|e| e.to_string()))?;
    if v["draft"].as_bool() == Some(true) || v["prerelease"].as_bool() == Some(true) {
        return Ok(None);
    }
    let tag = v["tag_name"].as_str().ok_or("tag_name")?;
    if !is_newer(tag, env!("CARGO_PKG_VERSION")) {
        return Ok(None);
    }
    // On n'ouvre que des pages du dépôt officiel.
    let url = v["html_url"]
        .as_str()
        .filter(|u| u.starts_with(&format!("{REPO}/releases/")))
        .map(str::to_string)
        .unwrap_or_else(releases_page);
    Ok(Some(Release { version: tag.trim_start_matches(['v', 'V']).to_string(), url }))
}

pub fn spawn(state: UpdateRef, repaint: Arc<dyn Fn() + Send + Sync>) {
    thread::Builder::new()
        .name("update".into())
        .spawn(move || {
            thread::sleep(FIRST_DELAY);
            let mut next = Instant::now();
            loop {
                let enabled = state.lock().unwrap().enabled;
                if enabled && Instant::now() >= next {
                    match check() {
                        Ok(newer) => {
                            let mut s = state.lock().unwrap();
                            s.newer = newer;
                            s.checked = true;
                            drop(s);
                            next = Instant::now() + CHECK_EVERY;
                            repaint();
                        }
                        Err(_) => next = Instant::now() + RETRY_AFTER_ERROR,
                    }
                }
                thread::sleep(Duration::from_secs(30));
            }
        })
        .ok();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert!(is_newer("v1.0.1", "1.0.0"));
        assert!(is_newer("1.1", "1.0.9"));
        assert!(is_newer("v2.0.0", "1.9.9"));
        assert!(!is_newer("v1.0.0", "1.0.0"));
        assert!(!is_newer("1.0", "1.0.0"));
        assert!(!is_newer("v0.9.9", "1.0.0"));
        assert!(!is_newer("nimportequoi", "1.0.0"));
        assert!(is_newer("v1.0.1-beta", "1.0.0"));
    }

    #[test]
    fn api_from_repo() {
        if std::env::var("RL_REPUTATION_UPDATE_URL").is_err() {
            assert!(api_url().starts_with("https://api.github.com/repos/"));
            assert!(api_url().ends_with("/releases/latest"));
        }
    }
}
