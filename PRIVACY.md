# Privacy policy / Politique de confidentialité

[English](#english) · [Français](#français)

## English

RL_Reputation keeps your history (players met, matches, votes, notes) **on your PC only**, in `%APPDATA%\RL_Reputation`. It reads the match data from the official Rocket League Stats API on your own computer (`localhost`). It makes only the two network connections below, and you can turn both off.

### 1. Update check (on by default)

- **What:** at startup and then once a day, the app asks GitHub for the number of the latest RL_Reputation release (`api.github.com`).
- **Sent:** a standard web request with the app version in its User-Agent. GitHub sees your IP address, as with any website. No other data is sent.
- **Turn it off:** **Settings → General → Check for updates**.
- GitHub's privacy statement: <https://docs.github.com/site-policy/privacy-policies/github-general-privacy-statement>

### 2. Shared reputation (off by default)

- **What:** if you turn it on (during setup or in **Settings → Shared reputation**), the app sends your match reports and votes to the RL_Reputation server (`rl-reputation.remihost.fr`) and shows the shared reputation of the players in your match.
- **Sent:** the platform IDs of the players in your matches (yours included), their team, score, goals, assists, saves and shots, your +1 / −1 votes, the app version, and an anonymous hashed fingerprint of your PC (used against multiple accounts). Requests are signed with a key that is created on your PC and stays there, encrypted by Windows.
- **Never sent:** your name, e-mail or passwords, your notes, your local history.
- **On the server:** your IP address is never stored (only a short-lived hash for rate limits). Match reports are deleted after 90 days and votes after 1 year. The website only shows global averages, never a specific player.
- **Turn it off / delete:** untick **Settings → Shared reputation → Share**. **Delete my data from the server** erases your identity there (key, PC fingerprint, Rocket League ID); the votes you gave stay, anonymous.

### Contact

Questions or removal requests: open an issue on <https://github.com/rxmii6z/RL_Reputation/issues>.

## Français

RL_Reputation garde ton historique (joueurs croisés, matchs, votes, notes) **uniquement sur ton PC**, dans `%APPDATA%\RL_Reputation`. Elle lit les données des matchs depuis la Stats API officielle de Rocket League, sur ton propre ordinateur (`localhost`). Elle ne fait que les deux connexions réseau ci-dessous, et tu peux couper les deux.

### 1. Vérification des mises à jour (activée par défaut)

- **Quoi :** au démarrage puis une fois par jour, l'app demande à GitHub le numéro de la dernière version de RL_Reputation (`api.github.com`).
- **Envoyé :** une requête web classique, avec la version de l'app dans son User-Agent. GitHub voit ton adresse IP, comme pour n'importe quel site. Rien d'autre n'est envoyé.
- **Couper :** **Réglages → Général → Vérifier les mises à jour**.
- Politique de confidentialité de GitHub : <https://docs.github.com/site-policy/privacy-policies/github-general-privacy-statement>

### 2. Réputation partagée (désactivée par défaut)

- **Quoi :** si tu l'actives (pendant l'introduction ou dans **Réglages → Réputation partagée**), l'app envoie les rapports de tes matchs et tes votes au serveur RL_Reputation (`rl-reputation.remihost.fr`) et affiche la réputation commune des joueurs de ta partie.
- **Envoyé :** les ID de plateforme des joueurs de tes matchs (le tien compris), leur équipe, score, buts, passes, arrêts et tirs, tes votes +1 / −1, la version de l'app, et une empreinte anonyme et hachée de ton PC (contre les comptes multiples). Les requêtes sont signées avec une clé créée sur ton PC, qui y reste, chiffrée par Windows.
- **Jamais envoyé :** ton pseudo, ton e-mail ou tes mots de passe, tes notes, ton historique local.
- **Sur le serveur :** ton adresse IP n'est jamais enregistrée (seulement une empreinte de courte durée pour les limites de débit). Les rapports de match sont effacés après 90 jours et les votes après 1 an. Le site ne montre que des moyennes globales, jamais un joueur précis.
- **Couper / supprimer :** décoche **Réglages → Réputation partagée → Partager**. **Supprimer mes données du serveur** y efface ton identité (clé, empreinte du PC, ID Rocket League) ; les votes que tu as donnés restent, anonymes.

### Contact

Questions ou demandes de retrait : ouvre une issue sur <https://github.com/rxmii6z/RL_Reputation/issues>.
