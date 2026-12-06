<div align="center">

<img src="assets/icon.png" width="96" alt="RL_Reputation logo">

# RL_Reputation

**Remember every Rocket League player you meet, and rate them: 👍 or 👎.**
**Garde en mémoire chaque joueur croisé sur Rocket League, et note-les : 👍 ou 👎.**

[🇬🇧 English](#-english) · [🇫🇷 Français](#-français) · [⬇️ Download / Télécharger](https://github.com/rxmii6z/RL_Reputation/releases)

![GPL v3](https://img.shields.io/badge/license-GPL%20v3-blue) ![Windows 10/11](https://img.shields.io/badge/Windows-10%20%7C%2011-0078d4) ![EAC friendly](https://img.shields.io/badge/EAC-friendly-2ea44f)

<img src="docs/en/vote.png" width="720" alt="End-of-match vote">

</div>

---

## 🇬🇧 English

RL_Reputation is a small Windows app that runs next to Rocket League. It keeps a history of every player you play with or against, and at the end of each match it asks you to rate each player **with your controller**: 👍, neutral or 👎. Next time you meet them, you'll know.

### Features

- 👥 **Permanent player ID**: players are tracked by their platform ID (Epic, Steam, PlayStation, Xbox, Switch). Changing their name doesn't hide them, and you can see their old names.
- ⚔️ Number of matches **against** and 🤝 **with** each player, plus 🏆 your win-loss record against them.
- 👍 **End-of-match rating** with your controller: +1, neutral or −1 for each player.
- 📡 **Live** tab: a scoreboard like the game's, showing for each player **how many times you've met them** and **their reputation** (your 👍 and 👎).
- 🎮 **Xbox, PS5 and PS4** controllers (USB or Bluetooth).
- 🫥 Runs **in the background** (hidden tray icons) and can **start with Windows**.
- 🌍 English and French, adjustable text size.
- 🔒 Everything stays **on your PC**. Nothing is sent anywhere.

<img src="docs/en/live.png" width="720" alt="Live scoreboard">

### Install

1. Download **`RL_Reputation_Setup_x.y.z.exe`** from the [Releases page](https://github.com/rxmii6z/RL_Reputation/releases).
2. Run it. **No administrator rights needed.**
   > Windows may show *"Windows protected your PC"* because the app is not code-signed (signing certificates are expensive). Click **More info → Run anyway**.
3. On first launch, a **1-minute setup** guides you: language, Rocket League detection, Stats API, screens, controller and background mode.
4. If Rocket League was running, **restart it** so it enables the Stats API.
5. Play! At the end of each match, the vote appears.

<img src="docs/en/setup.png" width="600" alt="First launch setup">

### Where does the vote appear?

| Mode | For whom |
|---|---|
| 🪟 **In the app** (default) | You put the app on a **second screen**. The game stays in fullscreen: no lag. |
| 🖼️ **Overlay** | One screen only. A small window shows over the game, but only in *borderless window* mode, which can cause lag. |

### Vote controls

Hold **View / Create** (can be changed in Settings), then:

| Xbox | PlayStation | Action |
|---|---|---|
| D-pad ↑↓ | D-pad ↑↓ | select a player |
| D-pad ←→ | D-pad ←→ | rate: −1 / neutral / +1 |
| X | □ | confirm |
| B | ○ | all neutral |

Keyboard: ↑↓ to select, ←→ to rate, Enter to confirm, Esc to vote later.
Holding the button avoids accidental inputs: the game also receives your presses.

### Background mode

- The **✕ button hides** the app in the hidden tray icons (next to the clock). It **keeps recording**.
- Click the ☠ icon to open it. **Right-click → Quit** to stop it.
- With **Start with Windows**, the app starts hidden and records without bothering you.
- When a match ends, the window comes back **without stealing focus** from the game, then hides again after the vote.

<img src="docs/en/players.png" width="720" alt="Players tab">

### FAQ

**Is it safe with Easy Anti-Cheat?**
Yes. The app doesn't read or touch the game's memory. It only uses Rocket League's **official Stats API** (a local connection on `127.0.0.1:49123`) and reads the game's log file to find your own ID. Controllers are read only, the game still receives them normally.

**The app doesn't see my matches.**
The Stats API must be enabled. In the app: **Settings → Stats API → Enable**, then restart Rocket League. If it fails (for example if the game is installed in `C:\Program Files`), open `<Rocket League folder>\TAGame\Config\DefaultStatsAPI.ini` and set `PacketSendRate=30`.

**Where is my data?**
In `%APPDATA%\RL_Reputation\` (`rl_reputation.db` and `settings.json`). When you uninstall, you can choose to keep or delete it.

**How do I uninstall?**
Windows Settings → Apps → Installed apps → **RL_Reputation** → Uninstall.

### Build from source

Requires [Rust](https://rustup.rs) (and [Inno Setup 6](https://jrsoftware.org/isinfo.php) for the installer).

```powershell
cargo build --release
```

```powershell
cargo test
```

```powershell
& "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe" installer\rl_reputation.iss
```

Test without Rocket League with the fake Stats API server (then set port 49200 in Settings → Stats API → Advanced):

```powershell
cargo run --release --example mock_rl -- --port 49200 --matches 3
```

---

## 🇫🇷 Français

RL_Reputation est une petite app Windows qui tourne à côté de Rocket League. Elle garde l'historique de tous les joueurs avec qui et contre qui tu joues, et à la fin de chaque match elle te demande **à la manette** de noter chaque joueur : 👍, neutre ou 👎. La prochaine fois que tu le croises, tu le sais.

### Fonctions

- 👥 **ID permanent** : chaque joueur est suivi par son ID de plateforme (Epic, Steam, PlayStation, Xbox, Switch). Changer de pseudo ne le cache pas, et tu vois ses anciens pseudos.
- ⚔️ Nombre de matchs **contre** et 🤝 **avec** chaque joueur, et 🏆 ton bilan victoires-défaites contre lui.
- 👍 **Note de fin de match** à la manette : +1, neutre ou −1 pour chaque joueur.
- 📡 Onglet **Direct** : un tableau des scores comme dans le jeu, avec pour chaque joueur **combien de fois tu l'as croisé** et **sa réputation** (tes 👍 et 👎).
- 🎮 Manettes **Xbox, PS5 et PS4** (USB ou Bluetooth).
- 🫥 Tourne **en arrière-plan** (icônes cachées) et peut **se lancer avec Windows**.
- 🌍 Français et anglais, taille du texte réglable.
- 🔒 Tout reste **sur ton PC**. Rien n'est envoyé nulle part.

<img src="docs/fr/live.png" width="720" alt="Tableau des scores en direct">

### Installation

1. Télécharge **`RL_Reputation_Setup_x.y.z.exe`** sur la [page Releases](https://github.com/rxmii6z/RL_Reputation/releases).
2. Lance-le. **Pas besoin de droits administrateur.**
   > Windows peut afficher *« Windows a protégé votre ordinateur »* car l'app n'est pas signée (les certificats coûtent cher). Clique sur **Informations complémentaires → Exécuter quand même**.
3. Au premier lancement, une **introduction d'1 minute** te guide : langue, détection de Rocket League, Stats API, écrans, manette et arrière-plan.
4. Si Rocket League était ouvert, **redémarre-le** pour qu'il active la Stats API.
5. Joue ! À la fin de chaque match, le vote apparaît.

<img src="docs/fr/setup.png" width="600" alt="Introduction au premier lancement">

### Où s'affiche le vote ?

| Mode | Pour qui |
|---|---|
| 🪟 **Dans l'app** (par défaut) | Tu mets l'app sur un **2e écran**. Le jeu reste en plein écran : aucun lag. |
| 🖼️ **Overlay** | Un seul écran. Une petite fenêtre s'affiche par-dessus le jeu, mais seulement en mode *plein écran fenêtré*, qui peut causer des lags. |

### Commandes du vote

Maintiens **View / Create** (modifiable dans Réglages), puis :

| Xbox | PlayStation | Action |
|---|---|---|
| Croix ↑↓ | Croix ↑↓ | choisir un joueur |
| Croix ←→ | Croix ←→ | noter : −1 / neutre / +1 |
| X | □ | valider |
| B | ○ | tout neutre |

Au clavier : ↑↓ pour choisir, ←→ pour noter, Entrée pour valider, Échap pour voter plus tard.
Maintenir le bouton évite les fausses manips : le jeu reçoit aussi tes appuis.

<img src="docs/fr/vote.png" width="600" alt="Vote de fin de match">

### Arrière-plan

- La **croix cache** l'app dans les icônes cachées (à côté de l'horloge). Elle **continue d'enregistrer**.
- Clique sur l'icône ☠ pour l'ouvrir. **Clic droit → Quitter** pour l'arrêter.
- Avec **Lancer avec Windows**, l'app démarre cachée et enregistre sans te déranger.
- À la fin d'un match, la fenêtre réapparaît **sans voler le focus** du jeu, puis se recache après le vote.

<img src="docs/fr/players.png" width="720" alt="Onglet Joueurs">

### Questions fréquentes

**Est-ce sans risque avec Easy Anti-Cheat ?**
Oui. L'app ne lit pas et ne modifie pas la mémoire du jeu. Elle utilise seulement la **Stats API officielle** de Rocket League (une connexion locale sur `127.0.0.1:49123`) et lit le fichier de log du jeu pour trouver ton ID. Les manettes sont lues sans les bloquer : le jeu les reçoit normalement.

**L'app ne voit pas mes matchs.**
La Stats API doit être activée. Dans l'app : **Réglages → Stats API → Activer**, puis redémarre Rocket League. Si ça échoue (par exemple si le jeu est installé dans `C:\Program Files`), ouvre `<dossier de Rocket League>\TAGame\Config\DefaultStatsAPI.ini` et mets `PacketSendRate=30`.

**Où sont mes données ?**
Dans `%APPDATA%\RL_Reputation\` (`rl_reputation.db` et `settings.json`). À la désinstallation, tu choisis de les garder ou de les supprimer.

**Comment désinstaller ?**
Paramètres Windows → Applications → Applications installées → **RL_Reputation** → Désinstaller.

### Compiler soi-même

Il faut [Rust](https://rustup.rs) (et [Inno Setup 6](https://jrsoftware.org/isinfo.php) pour l'installeur). Les commandes sont dans la partie anglaise ci-dessus.

---

## License / Licence

RL_Reputation is free software, released under the **GNU General Public License v3.0**. See [LICENSE](LICENSE).
RL_Reputation est un logiciel libre, sous licence **GNU GPL v3.0**. Voir [LICENSE](LICENSE).

Made by **remi_bsod** with Claude. / Fait par **remi_bsod** avec Claude.

*Not affiliated with Psyonix or Epic Games. Rocket League is a trademark of Psyonix, LLC.*
*Non affilié à Psyonix ni à Epic Games. Rocket League est une marque de Psyonix, LLC.*
