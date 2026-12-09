<div align="center">

<img src="assets/icon.png" width="96" alt="RL_Reputation logo">

# RL_Reputation

**Remember every Rocket League player you meet, rate them 👍 or 👎, and see who is known to be toxic.**
**Garde en mémoire chaque joueur croisé sur Rocket League, note-les 👍 ou 👎, et vois qui est connu pour être toxique.**

[🇬🇧 English](#-english) · [🇫🇷 Français](#-français) · [⬇️ Download / Télécharger](https://github.com/rxmii6z/RL_Reputation/releases) · [🌐 Website / Site](https://rl-reputation.remihost.fr) · [🔒 Privacy / Confidentialité](PRIVACY.md) · [✍️ Code signing policy](#code-signing-policy)

![GPL v3](https://img.shields.io/badge/license-GPL%20v3-blue) ![Windows 10/11](https://img.shields.io/badge/Windows-10%20%7C%2011-0078d4) ![EAC friendly](https://img.shields.io/badge/EAC-friendly-2ea44f)

<img src="docs/en/vote.png" width="720" alt="End-of-match vote">

</div>

---

## 🇬🇧 English

RL_Reputation is a small Windows app that runs next to Rocket League. It keeps a history of every player you play with or against, and at the end of each match it asks you to rate each player **with your controller**: 👍, neutral or 👎. Next time you meet them, you'll know.

If you turn on **sharing**, you also see the **shared reputation** of the players in your match, built from everyone's votes: ☠️ toxic, ⚠️ caution, ✅ fair play.

### Features

- 👥 **Permanent player ID**: players are tracked by their platform ID (Epic, Steam, PlayStation, Xbox, Switch). Changing their name doesn't hide them, and you can see their old names.
- ⚔️ Number of matches **against** and 🤝 **with** each player, plus 🏆 your win-loss record against them.
- 👍 **End-of-match rating** with your controller: +1, neutral or −1 for each player.
- 📡 **Live** tab: a scoreboard like the game's, showing for each player **how many times you've met them**, **your votes** (👍 and 👎) and their **shared reputation**.
- 🌐 **Shared reputation** (optional): see whether a player is known to be toxic or fair, and how many players are online.
- 🎮 **Xbox, PS5 and PS4** controllers (USB or Bluetooth).
- 🫥 Runs **in the background** (hidden tray icons) and can **start with Windows**.
- 🌍 English and French, adjustable text size.
- 🔔 Tells you when a **new version** is out (a banner with a download link; nothing installs by itself).
- 🔒 **Private by default**: without sharing, your data stays on your PC. The only other request is the once-a-day update check, which asks GitHub for the latest version number (can be turned off in **Settings → General**).

<img src="docs/en/live.png" width="720" alt="Live scoreboard">

### Install

1. Download **`RL_Reputation_Setup_x.y.z.exe`** from the [Releases page](https://github.com/rxmii6z/RL_Reputation/releases).
2. Run it. **No administrator rights needed.**
   > Windows may show *"Windows protected your PC"* because the app is not code-signed (signing certificates are expensive). Click **More info → Run anyway**.
3. On first launch, a **1-minute setup** guides you: language, Rocket League detection, Stats API, screens, controller, shared reputation and background mode.
4. If Rocket League was running, **restart it** so it enables the Stats API.
5. Play! At the end of each match, the vote appears.

<img src="docs/en/setup.png" width="600" alt="First launch setup">

### Shared reputation (optional)

Sharing is **off by default**. Turn it on during setup or in **Settings → Shared reputation**.

- In the **Live** tab, the **REPUTATION** column shows what everyone thinks of each player: ☠️ **toxic**, ⚠️ **caution**, ✅ **fair play**, neutral, or *few votes* when there aren't enough opinions yet.
- At the top right: how many players are **online** right now.
- **Give to get**: the shared reputation is the sum of shared votes. To see it, your app sends the report of your matches. Everything else works the same without sharing.

| Sent | Never sent |
|---|---|
| The platform IDs of the players in your matches | Your name, e-mail or Epic/Steam password |
| Team, score, goals, assists, saves and shots of each player | Your IP address (it is never stored) |
| Your +1 / −1 votes | Your notes, your local history |
| An anonymous fingerprint of your PC (hashed) | |

- **Delete my data from the server**: erases your identity on the server (key, PC fingerprint, Rocket League ID) and turns sharing off. The votes you gave stay, but anonymous.
- **Anti-cheat**: each install signs its requests with its own key (kept encrypted on your PC). The server checks that you really played the match: match duration, identical stats sent by other players, rate limits. Votes from new or suspicious installs count less, and a single player only ever has one voice about another.
- The **[website](https://rl-reputation.remihost.fr)** only shows global stats (toxic players per match, by hour, by mode…), never a specific player.

<img src="docs/en/share.png" width="460" alt="Shared reputation settings">

#### How the shared reputation is calculated

The goal: one salty player can't label anyone, and rage votes weigh less than real reports.

- **One voice per player.** If you met someone 10 times, your votes about them are averaged into one opinion.
- **No badge without enough people.** A badge only shows once **at least 3 different players** have rated someone and their combined weight is high enough. Before that: *few votes*.
- **Trust is earned.** A new install weighs 0.1. Each match confirmed by other players adds 0.05, up to 1. During the first week it can't go above 0.3.
- **Rage after a loss counts less.** A 👎 given right after losing weighs ×0.7, whether it targets an opponent or a teammate who made a mistake. A 👎 from a teammate on the **winning** team weighs ×1.2: they have no reason to be salty.
- **You must really have played.** The server measures the match length: under 2 minutes the vote is ignored, under 4 minutes it counts half. A match that no other player confirmed counts half.
- **Strange behavior lowers your weight** (over the last 90 days): 👎 to more than 30% of the players you meet → ×0.5, more than 50% → ×0.2; most of your 👎 on the same person → ×0.5.
- **Votes fade.** A vote loses half its weight every 6 months and is deleted after 1 year.
- **Confidence, not just a percentage.** The score is the share of 👎 the server is 95% sure of ([Wilson lower bound](https://en.wikipedia.org/wiki/Binomial_proportion_confidence_interval#Wilson_score_interval)). Few votes means low certainty, so a low score. ☠️ toxic from 50%, ⚠️ caution from 30%, ✅ fair play from 60% of 👍.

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
In `%APPDATA%\RL_Reputation\` (`rl_reputation.db`, `settings.json`, and `identity.bin` if you turned on sharing). When you uninstall, you can choose to keep or delete it.

**The REPUTATION column shows a lock 🔒.**
Sharing is off. Turn it on in **Settings → Shared reputation**.

**Can I remove my votes or my reputation from the server?**
**Settings → Shared reputation → Delete my data from the server** erases your identity there. The 👍/👎 *you received* are not deleted on request, otherwise a toxic player could simply start over.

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

Si tu actives le **partage**, tu vois aussi la **réputation commune** des joueurs de ta partie, construite avec les votes de tous : ☠️ toxique, ⚠️ attention, ✅ fair-play.

### Fonctions

- 👥 **ID permanent** : chaque joueur est suivi par son ID de plateforme (Epic, Steam, PlayStation, Xbox, Switch). Changer de pseudo ne le cache pas, et tu vois ses anciens pseudos.
- ⚔️ Nombre de matchs **contre** et 🤝 **avec** chaque joueur, et 🏆 ton bilan victoires-défaites contre lui.
- 👍 **Note de fin de match** à la manette : +1, neutre ou −1 pour chaque joueur.
- 📡 Onglet **Direct** : un tableau des scores comme dans le jeu, avec pour chaque joueur **combien de fois tu l'as croisé**, **tes votes** (👍 et 👎) et sa **réputation commune**.
- 🌐 **Réputation partagée** (au choix) : vois si un joueur est connu pour être toxique ou fair-play, et combien de joueurs sont en ligne.
- 🎮 Manettes **Xbox, PS5 et PS4** (USB ou Bluetooth).
- 🫥 Tourne **en arrière-plan** (icônes cachées) et peut **se lancer avec Windows**.
- 🌍 Français et anglais, taille du texte réglable.
- 🔔 Te prévient quand une **nouvelle version** sort (un bandeau avec un lien de téléchargement ; rien ne s'installe tout seul).
- 🔒 **Privé par défaut** : sans partage, tes données restent sur ton PC. La seule autre requête est la vérification de mise à jour, une fois par jour, qui demande à GitHub le numéro de la dernière version (désactivable dans **Réglages → Général**).

<img src="docs/fr/live.png" width="720" alt="Tableau des scores en direct">

### Installation

1. Télécharge **`RL_Reputation_Setup_x.y.z.exe`** sur la [page Releases](https://github.com/rxmii6z/RL_Reputation/releases).
2. Lance-le. **Pas besoin de droits administrateur.**
   > Windows peut afficher *« Windows a protégé votre ordinateur »* car l'app n'est pas signée (les certificats coûtent cher). Clique sur **Informations complémentaires → Exécuter quand même**.
3. Au premier lancement, une **introduction d'1 minute** te guide : langue, détection de Rocket League, Stats API, écrans, manette, réputation partagée et arrière-plan.
4. Si Rocket League était ouvert, **redémarre-le** pour qu'il active la Stats API.
5. Joue ! À la fin de chaque match, le vote apparaît.

<img src="docs/fr/setup.png" width="600" alt="Introduction au premier lancement">

### Réputation partagée (au choix)

Le partage est **désactivé par défaut**. Active-le pendant l'introduction ou dans **Réglages → Réputation partagée**.

- Dans l'onglet **Direct**, la colonne **RÉPUTATION** montre l'avis de tous sur chaque joueur : ☠️ **toxique**, ⚠️ **attention**, ✅ **fair-play**, neutre, ou *peu d'avis* s'il n'y en a pas encore assez.
- En haut à droite : le nombre de joueurs **en ligne** en ce moment.
- **Donnant-donnant** : la réputation commune, c'est la somme des votes partagés. Pour la voir, ton app envoie le rapport de tes matchs. Tout le reste marche pareil sans partage.

| Envoyé | Jamais envoyé |
|---|---|
| Les ID de plateforme des joueurs de tes matchs | Ton pseudo, ton e-mail, ton mot de passe Epic/Steam |
| Équipe, score, buts, passes, arrêts et tirs de chaque joueur | Ton adresse IP (jamais enregistrée) |
| Tes votes +1 / −1 | Tes notes, ton historique local |
| Une empreinte anonyme de ton PC (hachée) | |

- **Supprimer mes données du serveur** : efface ton identité sur le serveur (clé, empreinte du PC, ID Rocket League) et désactive le partage. Les votes que tu as donnés restent, mais anonymes.
- **Anti-triche** : chaque installation signe ses requêtes avec sa propre clé (gardée chiffrée sur ton PC). Le serveur vérifie que tu as vraiment joué le match : durée du match, stats identiques envoyées par d'autres joueurs, limites de débit. Les votes des installations neuves ou suspectes comptent moins, et un joueur n'a jamais qu'une seule voix sur un autre.
- Le **[site](https://rl-reputation.remihost.fr)** ne montre que des stats globales (toxiques par match, par heure, par mode…), jamais un joueur précis.

<img src="docs/fr/share.png" width="460" alt="Réglages de la réputation partagée">

#### Comment la réputation partagée est calculée

Le but : un rageux seul ne peut coller d'étiquette à personne, et les votes de rage pèsent moins que les vrais signalements.

- **Une seule voix par joueur.** Si tu as croisé quelqu'un 10 fois, tes votes sur lui sont moyennés en un seul avis.
- **Pas d'étiquette sans assez de monde.** Une étiquette n'apparaît que si **au moins 3 joueurs différents** ont noté quelqu'un et que leur poids cumulé est suffisant. Avant ça : *peu d'avis*.
- **La confiance se gagne.** Une nouvelle installation pèse 0,1. Chaque match confirmé par d'autres joueurs ajoute 0,05, jusqu'à 1. La première semaine, impossible de dépasser 0,3.
- **La rage après une défaite compte moins.** Un 👎 donné juste après une défaite pèse ×0,7, qu'il vise un adversaire ou un coéquipier qui a raté. Un 👎 d'un coéquipier dans l'équipe **gagnante** pèse ×1,2 : il n'a pas de raison d'être aigri.
- **Il faut avoir vraiment joué.** Le serveur mesure la durée du match : moins de 2 minutes, le vote est ignoré ; moins de 4 minutes, il compte à moitié. Un match qu'aucun autre joueur n'a confirmé compte à moitié.
- **Un comportement bizarre baisse ton poids** (sur les 90 derniers jours) : 👎 à plus de 30 % des joueurs croisés → ×0,5, plus de 50 % → ×0,2 ; la plupart de tes 👎 sur la même personne → ×0,5.
- **Les votes vieillissent.** Un vote perd la moitié de son poids tous les 6 mois et il est supprimé au bout d'un an.
- **Une certitude, pas juste un pourcentage.** Le score, c'est la part de 👎 dont le serveur est sûr à 95 % ([borne basse de Wilson](https://en.wikipedia.org/wiki/Binomial_proportion_confidence_interval#Wilson_score_interval)). Peu de votes = peu de certitude = score bas. ☠️ toxique à partir de 50 %, ⚠️ attention à partir de 30 %, ✅ fair-play à partir de 60 % de 👍.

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
Dans `%APPDATA%\RL_Reputation\` (`rl_reputation.db`, `settings.json`, et `identity.bin` si tu as activé le partage). À la désinstallation, tu choisis de les garder ou de les supprimer.

**La colonne RÉPUTATION affiche un cadenas 🔒.**
Le partage est désactivé. Active-le dans **Réglages → Réputation partagée**.

**Puis-je retirer mes votes ou ma réputation du serveur ?**
**Réglages → Réputation partagée → Supprimer mes données du serveur** efface ton identité là-bas. Les 👍/👎 *que tu as reçus* ne sont pas supprimés à la demande, sinon un toxique pourrait simplement repartir à zéro.

**Comment désinstaller ?**
Paramètres Windows → Applications → Applications installées → **RL_Reputation** → Désinstaller.

### Compiler soi-même

Il faut [Rust](https://rustup.rs) (et [Inno Setup 6](https://jrsoftware.org/isinfo.php) pour l'installeur). Les commandes sont dans la partie anglaise ci-dessus.

---

## Code signing policy

Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org) *(application in progress: until it is approved, release files are not signed yet)*.

- **Builds:** every release file is built by [GitHub Actions](.github/workflows/build.yml) on GitHub-hosted runners, from the public source code of this repository. The `SHA256SUMS.txt` file of each release lists the checksums.
- **Committers and reviewers:** [rxmii6z](https://github.com/rxmii6z). Changes from other people (pull requests) are reviewed before being merged.
- **Approvers:** [rxmii6z](https://github.com/rxmii6z). Each signing request is approved by hand.
- **Privacy:** see the [privacy policy](PRIVACY.md), also shown during installation. The app connects to GitHub to check for updates (can be turned off) and, only if you turn sharing on, to the RL_Reputation server.

*Politique de signature : les fichiers des versions sont construits par GitHub Actions à partir du code public, puis signés via SignPath Foundation (demande en cours). Confidentialité : voir [PRIVACY.md](PRIVACY.md).*

---

## License / Licence

RL_Reputation is free software, released under the **GNU General Public License v3.0**. See [LICENSE](LICENSE).
RL_Reputation est un logiciel libre, sous licence **GNU GPL v3.0**. Voir [LICENSE](LICENSE).

Made by **remi_bsod** with Claude. / Fait par **remi_bsod** avec Claude.

*Not affiliated with Psyonix or Epic Games. Rocket League is a trademark of Psyonix, LLC.*
*Non affilié à Psyonix ni à Epic Games. Rocket League est une marque de Psyonix, LLC.*
