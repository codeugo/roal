<p align="center">
  <img src="assets/banner-readme.png" alt="Mirage : une illusion fidèle pour vos trackers" width="100%">
</p>

<p align="center">
  <a href="https://github.com/codeugo/mirage/actions/workflows/ci.yml"><img src="https://github.com/codeugo/mirage/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI"></a>
  <a href="https://github.com/codeugo/mirage/actions/workflows/release.yml"><img src="https://github.com/codeugo/mirage/actions/workflows/release.yml/badge.svg" alt="Release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-blue.svg" alt="Licence : Apache-2.0"></a>
</p>

<p align="center"><a href="README.md">English</a> · <b>Français</b></p>

Mirage imite de vrais clients BitTorrent auprès des trackers. Il annonce vos torrents exactement
comme le font qBittorrent, Deluge, Transmission, µTorrent et d'autres, et déclare un envoi crédible
qui suit chaque essaim, **sans jamais transférer la moindre donnée**. C'est une réécriture complète
en Rust de [JOAL](https://github.com/anthonyraymond/joal) : un binaire autonome, pas de JVM, le même
dossier de données `joal-conf`, et trois façons de l'utiliser : sans interface, avec une interface
web, ou en application de bureau.

> [!IMPORTANT]
> **Avertissement.** Mirage n'est pas conçu pour vous aider ou vous inciter à télécharger du
> contenu illégal. Vous devez respecter la loi applicable dans votre pays et les règles des
> trackers que vous utilisez. Les auteurs ne sauraient être tenus responsables d'activités
> illégales réalisées avec Mirage.

## Sommaire

- [Fonctionnalités](#fonctionnalités)
- [Captures d'écran](#captures-décran)
- [Installation](#installation)
- [Démarrage rapide](#démarrage-rapide)
- [Dossier de données](#dossier-de-données)
- [Configuration](#configuration)
- [Référence de la ligne de commande](#référence-de-la-ligne-de-commande)
- [Exposer l'interface web en sécurité](#exposer-linterface-web-en-sécurité)
- [Migrer depuis JOAL](#migrer-depuis-joal)
- [Clients pris en charge](#clients-pris-en-charge)
- [Compiler depuis les sources](#compiler-depuis-les-sources)
- [Organisation du dépôt](#organisation-du-dépôt)
- [Licence et remerciements](#licence-et-remerciements)

Documentation complémentaire (en anglais) : [API HTTP et WebSocket](docs/api.md) ·
[Architecture](docs/architecture.md) · [Journal des modifications](CHANGELOG.md)

## Fonctionnalités

**Par rapport à JOAL**

- **Un seul binaire autonome.** Le moteur, l'interface web et les 96 profils de clients fournis
  sont compilés dans un unique exécutable `mirage` (lié statiquement sous Linux). Pas de Java,
  aucun fichier à décompresser.
- **Annonces à l'octet près.** Les requêtes HTTP sont écrites telles quelles : la ligne de
  requête, `Host`, puis exactement les en-têtes du profil, dans son ordre et sa casse. Les URL
  d'annonce ne sont jamais normalisées : les passkeys du chemin ou de la requête arrivent au
  tracker octet pour octet.
- **Trackers UDP** ([BEP 15](https://www.bittorrent.org/beps/bep_0015.html), avec les données d'URL
  de la BEP 41) en plus de HTTP et HTTPS. JOAL n'utilise que les trackers HTTP(S).
- **Proxy intégré.** Une clé `proxy` dans `config.json` fait passer tout le trafic vers les
  trackers et la découverte de l'IP externe par un proxy HTTP, HTTPS ou SOCKS5, avec
  identifiants facultatifs. Les trackers UDP sont refusés tant qu'un proxy est défini, pour ne
  pas divulguer votre adresse.
- **Trois interfaces.** Un démon sans interface (`mirage run`), l'interface web (`mirage serve`) et
  une application de bureau native (wxWidgets : barre de menus, barre d'outils, liste des
  torrents, icône de zone de notification, notifications, glisser-déposer, association des
  fichiers `.torrent`, lancement à l'ouverture de session).
- **Pilotage complet en ligne de commande.** `status` (avec une vue en direct `--watch`), `start`,
  `stop`, `torrents`, `config` et `clients` agissent sur l'instance en cours, sur une instance
  distante (`--url`), ou directement sur le dossier de données quand rien ne tourne. Sortie
  `--json` pour les scripts.
- **Configuration à chaud.** Débits, nombre de torrents simultanés, objectif de ratio et règle des
  essaims sans leecher s'appliquent immédiatement, qu'ils soient modifiés depuis l'interface, la
  CLI ou en éditant `config.json` ; seul un changement de client ou de proxy attend le prochain
  démarrage.

**Et aussi**

- Dossier de données et format de profil `.client` compatibles avec JOAL ; vos propres profils
  dans `clients/` remplacent ceux fournis.
- Un vrai port pair : un port TCP en écoute (entre 49152 et 65534, choisi une fois et conservé
  d'un démarrage à l'autre dans `state.json`, ou fixé avec `--peer-port`) qui accepte puis ferme
  les connexions, comme un client actif.
- Arrêt propre : les annonces `stopped` sont envoyées quand le partage s'arrête ou que le
  programme se termine.
- Des interfaces volontairement sobres, à l'image du système qui les exécute : l'application de
  bureau utilise les contrôles natifs, l'interface web ceux du navigateur ; toutes deux suivent le
  mode clair ou sombre du système et existent en anglais et en français. L'interface web se met à
  jour en direct par WebSocket et s'utilise aussi sur téléphone.
- Sécurité de l'interface web : jeton aléatoire de 256 bits par défaut, frein contre la force
  brute (qui ne bloque jamais le bon jeton), protection contre le DNS rebinding, préfixe de chemin
  secret facultatif, Content Security Policy stricte (aucun script ni style en ligne), cadres
  interdits, fichiers de données réservés au propriétaire sous Unix.
- Image conteneur multi-architecture (amd64, arm64) sur `scratch`, exécutée par un utilisateur
  non privilégié.
- Les nouvelles versions de qBittorrent reçoivent automatiquement un profil (workflow planifié).

## Captures d'écran

**Application de bureau** (Windows, mode sombre, système en français)

| Fenêtre principale | Paramètres |
|---|---|
| ![Application de bureau : barre de menus, barre d'outils, liste des torrents et barre d'état](docs/screenshots/desktop-windows.png) | ![Application de bureau : fenêtre des paramètres](docs/screenshots/desktop-settings.png) |

**Interface web**

| Clair | Sombre |
|---|---|
| ![Interface web en mode clair : barre d'outils, liste triable des torrents, barre d'état](docs/screenshots/web-light.png) | ![Interface web en mode sombre](docs/screenshots/web-dark.png) |

| Paramètres | Téléphone |
|---|---|
| ![Interface web : fenêtre des paramètres](docs/screenshots/web-settings.png) | <img src="docs/screenshots/web-mobile.png" alt="Interface web sur téléphone" width="260"> |

## Installation

Chaque [version publiée](https://github.com/codeugo/mirage/releases) fournit :

| Quoi | Fichiers |
|---|---|
| CLI, Linux x86_64 / arm64 (statique) | `mirage-<version>-x86_64-unknown-linux-musl.tar.gz`, `mirage-<version>-aarch64-unknown-linux-musl.tar.gz` |
| CLI, macOS Apple Silicon / Intel | `mirage-<version>-aarch64-apple-darwin.tar.gz`, `mirage-<version>-x86_64-apple-darwin.tar.gz` |
| CLI, Windows x64 | `mirage-<version>-x86_64-pc-windows-msvc.zip` |
| Application de bureau, Windows x64 | `mirage-desktop-<version>-windows-x64-setup.exe` (installation par utilisateur, en anglais et en français), `mirage-desktop-<version>-windows-x64.msi` |
| Application de bureau, macOS 11+ (universelle) | `mirage-desktop-<version>-macos-universal.dmg` |
| Application de bureau, Linux | `mirage-desktop-<version>-linux-amd64.deb`, `…-linux-x86_64.rpm`, `…-linux-amd64.AppImage` |
| Image conteneur | `ghcr.io/codeugo/mirage:<version>` et `:latest` (linux/amd64, linux/arm64) |
| Sommes de contrôle | `SHA256SUMS` |

> [!NOTE]
> Les binaires et installeurs **ne sont pas signés**. Windows SmartScreen avertit d'un éditeur
> inconnu (« Informations complémentaires » › « Exécuter quand même »). Sous macOS, après avoir
> copié Mirage.app dans Applications, retirez une fois l'attribut de quarantaine :
> `xattr -dr com.apple.quarantine /Applications/Mirage.app` (de même pour le binaire `mirage` si
> Gatekeeper le bloque).

> [!WARNING]
> L'application de bureau n'a été testée à la main que sous Windows. Les paquets macOS et Linux de
> l'application de bureau sont produits par le workflow de publication mais n'ont pas encore été
> essayés sur une vraie machine : signalez tout problème.

### CLI

Décompressez l'archive et placez `mirage` (ou `mirage.exe`) dans un dossier de votre `PATH` :

```sh
tar -xzf mirage-<version>-x86_64-unknown-linux-musl.tar.gz
sudo install mirage-<version>-x86_64-unknown-linux-musl/mirage /usr/local/bin/
mirage --version
```

Complétion du shell : `mirage completions <bash|zsh|fish|powershell|elvish>`, par exemple
`mirage completions bash | sudo tee /etc/bash_completion.d/mirage`.

### Application de bureau

Lancez l'installeur correspondant à votre système : le `setup.exe` de Windows installe pour
l'utilisateur courant, sans droits d'administrateur ; sous macOS, ouvrez le `.dmg` et copiez
Mirage.app dans Applications ; sous Linux, installez le `.deb`
(`sudo apt install ./mirage-desktop-<version>-linux-amd64.deb`) ou le `.rpm`, ou rendez
l'AppImage exécutable et lancez-la. Les installeurs et paquets (pas l'AppImage) déclarent Mirage
comme application pour les fichiers `.torrent`.

L'application de bureau est un unique exécutable natif (wxWidgets, lié statiquement) qui contient
le moteur : elle n'a besoin ni de navigateur web, ni d'environnement d'exécution web, ni d'aucun
autre programme Mirage. Sous Linux, elle utilise GTK 3, et son icône de zone de notification a
besoin de la bibliothèque AppIndicator (`libayatana-appindicator3-1` sous Debian/Ubuntu, une
dépendance du `.deb`). Les paquets Linux sont compilés sous Ubuntu 24.04 et liés à sa glibc
(2.39) : des distributions plus anciennes risquent de ne pas pouvoir les exécuter.

### Docker

Tant que le dépôt est privé, connectez-vous d'abord au registre avec un jeton d'accès personnel
disposant de la portée `read:packages` : `docker login ghcr.io -u <utilisateur>`.

```sh
MIRAGE_TOKEN=$(openssl rand -hex 32); echo "jeton : $MIRAGE_TOKEN"   # conservez-le
docker run -d --name mirage \
  -p 127.0.0.1:8080:8080 \
  -p 51413:51413 -p 51413:51413/udp \
  -v mirage-data:/data \
  -e MIRAGE_TOKEN="$MIRAGE_TOKEN" \
  -e MIRAGE_PEER_PORT=51413 \
  --stop-timeout 30 --restart unless-stopped \
  ghcr.io/codeugo/mirage:latest
```

Ouvrez ensuite `http://localhost:8080/` et connectez-vous avec le jeton (choisissez votre propre
port pair plutôt que 51413). Avec Compose, copiez [`docker-compose.yml`](docker-compose.yml) et
[`.env.example`](.env.example) (sous le nom `.env`, rempli : Compose refuse de démarrer sans jeton
ni port pair) ; le fichier Compose montre aussi une variante qui fait passer tout le trafic vers
les trackers par un conteneur VPN (Gluetun), et comment fournir le jeton sous forme de secret
Compose (`MIRAGE_TOKEN_FILE`).

À propos de l'image :

- Base `scratch` : uniquement le binaire statique `mirage`, `/etc/passwd` et `/data`. Elle
  s'exécute avec l'uid/gid **65532**, avec `MIRAGE_DATA_DIR=/data` (un volume) et l'interface web
  sur le port **8080**. La commande par défaut est `serve --bind 0.0.0.0:8080` ; n'importe quels
  arguments de `mirage` peuvent la remplacer. Cette adresse n'étant pas la boucle locale, tout
  `Host` est accepté, sauf si `MIRAGE_ALLOWED_HOSTS` liste les noms qu'utilise votre proxy inverse
  (voir [Exposer l'interface web en sécurité](#exposer-linterface-web-en-sécurité)).
- Un **volume nommé** est initialisé avec le bon propriétaire. Un **montage de dossier** garde le
  propriétaire de l'hôte : `sudo chown -R 65532:65532 /chemin/vers/donnees`, ou lancez le
  conteneur avec `--user <uid>:<gid>` du propriétaire du dossier. Un dossier `joal-conf` existant
  peut être monté tel quel.
- Le `HEALTHCHECK` exécute `mirage status`, qui interroge l'instance en cours avec le jeton
  enregistré dans `/data/instance.json`.
- Pilotez-la avec la CLI à l'intérieur du conteneur : `docker exec mirage mirage status`,
  `docker exec mirage mirage config set max-upload-rate=200`.
- Lors d'un `docker stop`, Mirage envoie les annonces `stopped` avant de se terminer ;
  `--stop-timeout 30` (Compose : `stop_grace_period: 30s`) lui en laisse le temps.
- `docker build -t mirage .` construit l'image depuis les sources pour l'architecture de l'hôte.

### Depuis les sources

Voir [Compiler depuis les sources](#compiler-depuis-les-sources).

## Démarrage rapide

### Sans interface (CLI)

```sh
mirage init                                  # crée le dossier de données et un config.json par défaut
mirage torrents add ~/Downloads/*.torrent    # ou déposez les .torrent dans <dossier>/torrents/
mirage run                                   # partage au premier plan jusqu'à Ctrl-C / SIGTERM
```

`mirage run` commence à partager immédiatement (sauf avec `--paused`) et ouvre un point de
contrôle local (boucle locale, port et jeton aléatoires, inscrits dans
`<dossier>/instance.json`). Les débits s'affichent en kB/s et MB/s (1 ko = 1000 octets, l'unité
des débits configurés). Depuis un autre terminal :

```sh
mirage status --watch                        # vue en direct
mirage config set max-upload-rate=200        # appliqué à chaud
mirage torrents rm ubuntu                    # préfixe unique d'un nom ou d'un info hash
mirage stop                                  # met le partage en pause (envoie les annonces `stopped`)
mirage start
```

Pour l'utiliser comme service, lancez `mirage run` depuis systemd (ou tout autre superviseur),
avec `--log-format json` si votre collecteur préfère des journaux structurés. Il se termine avec
un code non nul si le moteur s'arrête de façon inattendue, ce qui permet au superviseur de le
relancer.

### Interface web

```sh
mirage serve
```

La bannière affiche l'URL à ouvrir, `http://127.0.0.1:8080/#token=…` : le fragment connecte le
navigateur puis disparaît de la barre d'adresse. Sans `--token` (ni `MIRAGE_TOKEN`), un nouveau
jeton aléatoire est généré à chaque démarrage.

La page est une simple liste, mise en forme par le navigateur et suivant le mode clair ou sombre
du système : une barre d'outils (**Démarrer le partage** / **Arrêter le partage**, **Ajouter…**,
**Supprimer**, **Paramètres…**), la liste des torrents (Nom, État, Vitesse, Envoyé, Pairs ; un clic
sur un en-tête trie, Ctrl/Maj-clic ou le clavier sélectionnent, clic droit ou Suppr pour
supprimer) et une barre d'état (débit d'envoi, envoi de la session, client imité, nombre de
torrents). On peut aussi déposer des fichiers `.torrent` n'importe où sur la page.
**Paramètres…** ouvre une fenêtre avec la configuration, la langue (langue du navigateur, anglais
ou français) et **Se déconnecter**. Le jeton, la langue et l'ordre de tri sont conservés dans le
stockage local du navigateur. Le débit d'envoi de la barre d'état est la somme des débits des
torrents : la plage de débit configurée est un budget global réparti entre les torrents actifs,
pas un débit par torrent.

`mirage serve` équivaut à `mirage run --web` : le même démon, avec l'interface servie sur son point
d'accès (127.0.0.1:8080 par défaut ; `--bind` pour le changer). Lisez
[Exposer l'interface web en sécurité](#exposer-linterface-web-en-sécurité) avant d'écouter sur
autre chose que la boucle locale.

### Application de bureau

Lancez Mirage depuis le menu des applications. C'est une fenêtre native ordinaire, en français ou
en anglais selon la langue du système, claire ou sombre comme le système, sans jeton ni port : le
moteur tourne dans l'application.

- **Barre de menus :** Fichier (Ajouter des torrents… Ctrl+O, Démarrer le partage, Arrêter le
  partage, Ouvrir le dossier de données, Fermer la fenêtre Ctrl+W, Quitter Ctrl+Q), Édition
  (Retirer Suppr, Tout sélectionner Ctrl+A, Paramètres… Ctrl+,), Aide (À propos de Mirage). Sous
  macOS, Quitter, Paramètres… et À propos de Mirage se trouvent dans le menu de l'application, avec
  les raccourcis Cmd.
- **Barre d'outils :** Démarrer, Arrêter, Ajouter…, Retirer, Paramètres….
- **Liste des torrents :** Nom, État, Vitesse, Envoyé, Pairs ; un clic sur un en-tête trie (l'ordre
  est mémorisé), le clic droit propose Retirer et Ouvrir le dossier de données. Déposez des
  fichiers `.torrent` sur la liste, ou ouvrez-les avec Mirage depuis votre gestionnaire de
  fichiers.
- **Barre d'état :** débit d'envoi (ou « Partage arrêté »), envoi de la session, client imité,
  nombre de torrents.
- **Paramètres… :** une fenêtre standard avec la configuration (plage de débit d'envoi, torrents
  partagés simultanément, client imité, objectif de ratio, règle des essaims sans leecher, proxy)
  et trois options propres au bureau : lancer Mirage à l'ouverture de session, démarrer réduit dans
  la zone de notification (la barre des menus sous macOS), démarrer le partage au lancement.
- **Icône de zone de notification :** son info-bulle indique l'état et le débit du partage ; son
  menu affiche ou masque la fenêtre, démarre ou arrête le partage, ouvre le dossier de données et
  quitte. Sous Windows et Linux, un clic sur l'icône affiche ou masque la fenêtre.

Fermer la fenêtre laisse Mirage partager depuis la zone de notification (une notification le
rappelle la première fois) ; **Quitter** envoie les annonces `stopped`, puis ferme l'application.
Les avertissements et erreurs du moteur s'affichent en notifications du bureau. Une seule copie
tourne par session utilisateur : relancer Mirage, ou ouvrir un fichier `.torrent` avec lui,
transmet les fichiers à la copie en cours, qui affiche sa fenêtre.

L'exécutable de bureau (`mirage-desktop`) accepte quelques arguments, pour les scripts et les
raccourcis :

```text
mirage-desktop [--data-dir <DOSSIER>] [--quit] [FICHIER.torrent | file:///…/FICHIER.torrent]...
```

`--data-dir` prime sur `MIRAGE_DATA_DIR` et l'emplacement par défaut (seule la première copie en
tient compte) ; `--quit` demande à la copie en cours de quitter proprement.

L'application de bureau et la CLI partagent par défaut le même dossier de données (voir
[Dossier de données](#dossier-de-données)) ; les préférences du bureau (position et taille de la
fenêtre, ordre de tri, options de démarrage) y sont enregistrées dans `desktop.json`. Les fichiers
propres à l'application de bureau sont ailleurs, sous son identifiant `app.mirage.desktop` :

| | Windows | macOS | Linux |
|---|---|---|---|
| Journaux (un fichier par jour, 7 conservés) | `%LOCALAPPDATA%\app.mirage.desktop\logs` | `~/Library/Logs/app.mirage.desktop` | `~/.local/share/app.mirage.desktop/logs` |
| Verrou d'instance unique et point d'accès | `%LOCALAPPDATA%\app.mirage.desktop` | `~/Library/Application Support/app.mirage.desktop` | `~/.local/share/app.mirage.desktop` |

(Sous Linux, `~/.local/share` est `$XDG_DATA_HOME` quand cette variable est définie.)
`MIRAGE_LOG` (ou `RUST_LOG`) règle le filtre des journaux, `info` par défaut. Le programme de
désinstallation du `setup.exe` de Windows propose de supprimer ces fichiers (case décochée par
défaut) ; aucun programme de désinstallation ne supprime le dossier de données.

Un seul moteur peut utiliser un dossier de données à la fois, ce qu'impose un verrou : tant que l'application de bureau tourne, `mirage run` se termine avec le code 4, et
l'application de bureau lancée sur un dossier qu'utilise `mirage run` affiche une fenêtre « déjà
en cours d'exécution » et se ferme. Tant que l'application de bureau détient le dossier,
`mirage status`, `start` et `stop` se terminent avec le code 3 en l'expliquant (l'application de
bureau n'a pas de point de contrôle), mais `mirage torrents add/remove` et `mirage config set`
agissent toujours sur les fichiers, et l'application de bureau prend les changements en compte à
chaud.

## Dossier de données

Emplacement par défaut (commun à la CLI et à l'application de bureau) :

| Système | Chemin |
|---|---|
| Linux | `$XDG_CONFIG_HOME/mirage`, soit `~/.config/mirage` par défaut |
| macOS | `~/Library/Application Support/mirage` |
| Windows | `%APPDATA%\mirage`, par exemple `C:\Users\<vous>\AppData\Roaming\mirage` |

Changez-le avec `--data-dir <DOSSIER>` ou la variable d'environnement `MIRAGE_DATA_DIR` (pour la
CLI comme pour l'application de bureau). L'organisation est celle de JOAL, plus quelques fichiers
propres à Mirage :

```text
<dossier>/
├─ config.json        configuration (voir ci-dessous)
├─ clients/           vos propres profils .client ; remplacent les profils fournis de même nom
├─ torrents/          surveillé : déposez-y des .torrent, ils sont pris en compte en quelques secondes
│  └─ archived/       les torrents retirés, terminés ou en échec y sont déplacés
├─ state.json         état du moteur conservé entre les démarrages (le port pair)
├─ instance.lock      verrouillé par le moteur en cours (un moteur par dossier de données)
├─ instance.json      écrit par `mirage run`/`serve` : URL de contrôle et jeton (supprimé à l'arrêt)
└─ desktop.json       préférences de l'application de bureau (fenêtre, tri, options de démarrage)
```

**Droits d'accès.** `instance.json` contient le jeton de l'API, et les fichiers torrent vos
passkeys. Sous Unix, Mirage crée le dossier de données avec les droits `0700` et écrit
`config.json`, `state.json`, `instance.json`, `desktop.json` et les torrents ajoutés avec les droits
`0600` ; il ne modifie pas les droits d'un dossier qui existe déjà (vérifiez les vôtres avec
`ls -ld <dossier>`, et faites-en un `chmod 700` si besoin).

Sous Windows, l'emplacement par défaut (`%APPDATA%\mirage`, dans votre profil) n'est lisible que
par vous, les administrateurs et le système. Un dossier de données **hors de votre profil**, par
exemple `C:\joal-conf`, hérite des droits de son parent, qui permettent en général à tous les
utilisateurs locaux de le lire. Réservez-le à votre compte (ainsi qu'au système et aux
administrateurs) avec :

```bat
icacls C:\joal-conf /inheritance:r /grant:r "%USERNAME%:(OI)(CI)F" "SYSTEM:(OI)(CI)F" "Administrators:(OI)(CI)F"
```

## Configuration

`config.json` reprend les clés et la sémantique de JOAL. Mirage l'écrit indenté et conserve les
clés qu'il ne connaît pas. Modifiez-le depuis l'interface web ou l'application de bureau, avec
`mirage config set`, via l'API, ou à la main : un moteur en cours remarque le fichier modifié et l'applique comme tout autre
changement (un fichier invalide est signalé et ignoré, la configuration en vigueur est conservée).

```json
{
  "minUploadRate": 30,
  "maxUploadRate": 160,
  "simultaneousSeed": 5,
  "client": "qbittorrent-5.3.0.client",
  "keepTorrentWithZeroLeechers": true,
  "uploadRatioTarget": -1.0,
  "proxy": null
}
```

| Clé | Type | Défaut | Signification | Validation |
|---|---|---|---|---|
| `minUploadRate` | entier, ko/s | `30` | Borne basse du débit d'envoi global. 1 ko = 1000 octets. | ≥ 0 |
| `maxUploadRate` | entier, ko/s | `160` | Borne haute du débit d'envoi global. | ≥ `minUploadRate` |
| `simultaneousSeed` | entier | `5` | Nombre de torrents annoncés en même temps ; les autres attendent leur tour. | ≥ 1 |
| `client` | chaîne | profil qBittorrent fourni le plus récent | Nom du fichier de profil du client imité, cherché dans `<dossier>/clients/`, puis parmi les profils fournis. | un nom de fichier `.client` ; doit exister au démarrage du partage |
| `keepTorrentWithZeroLeechers` | booléen | `true` | Continuer à partager (à 0 o/s) les torrents dont l'essaim n'a aucun leecher ou aucun autre seeder. Avec `false`, ces torrents sont archivés. | |
| `uploadRatioTarget` | nombre | `-1.0` | Archiver un torrent dès qu'il a envoyé ce multiple de sa taille pendant la session en cours. `-1` désactive la limite. | ≥ 0, ou `-1` |
| `proxy` | chaîne ou `null` | `null` | Proxy sortant pour le trafic vers les trackers et la découverte d'IP (ajout de Mirage, voir ci-dessous). | URL `http://`, `https://`, `socks5://` ou `socks5h://` |

Simulation de l'envoi : au début d'une session, puis toutes les 20 minutes, Mirage tire un débit
global uniformément entre `minUploadRate` et `maxUploadRate`. Ce débit est réparti entre les
torrents actifs en proportion de la demande de leur essaim (beaucoup de leechers par rapport aux
seeders pèse plus) ; un torrent dont l'essaim n'a aucun leecher, ou aucun autre seeder, ne reçoit
rien. L'envoi déclaré à chaque tracker est l'intégrale de ce débit dans le temps. Les débits
affichés par l'interface et par `mirage status` sont ces parts par torrent et leur somme.

Un torrent est aussi archivé (déplacé dans `torrents/archived/`) après 5 annonces échouées
d'affilée.

**Application des changements.** Tout s'applique à chaud à une session en cours, sauf `client` et
`proxy` : la session en cours garde son client et son transport jusqu'au prochain démarrage, et
l'état indique `restartRequired: true` d'ici là (`mirage stop` puis `mirage start`, ou les boutons
de l'interface).

**Proxy.** Exemples : `http://proxy.lan:3128`, `https://utilisateur:motdepasse@proxy.example.org`,
`socks5://127.0.0.1:1080`. Les identifiants sont décodés (encodage pourcent). Ports par défaut :
80, 443 et 1080. Avec un proxy HTTP, les trackers `http://` sont interrogés via le proxy et les
trackers `https://` via un tunnel `CONNECT` ; avec SOCKS5, les noms d'hôte sont résolus par le
proxy (`socks5` et `socks5h` se comportent de la même façon). Les trackers UDP ne peuvent pas
passer par un proxy : leurs annonces échouent au lieu de le contourner.

**Profils personnalisés.** `mirage clients export [NOM...]` écrit des profils fournis dans
`<dossier>/clients/` (ou `--dir`) pour que vous les modifiiez ; un fichier présent là remplace le
profil fourni de même nom. `mirage clients show <nom>` affiche ce qu'un profil envoie. Le format
est celui de JOAL.

## Référence de la ligne de commande

```text
mirage [OPTIONS GLOBALES] <COMMANDE>
```

| Commande | Description |
|---|---|
| `init` | Crée le dossier de données (`config.json` par défaut, `torrents/`, `clients/`). Sans effet s'il existe déjà. |
| `run` | Exécute le moteur au premier plan jusqu'à Ctrl-C / SIGTERM. |
| `serve` | Exécute avec l'interface web (alias de `run --web`). |
| `status [--json] [-w, --watch]` | Affiche l'état de l'instance en cours ; `--watch` rafraîchit à chaque changement (`--json --watch` : un événement JSON par ligne). |
| `start` / `stop` | Démarre (reprend) ou arrête (met en pause) le partage de l'instance en cours ; l'arrêt envoie les annonces `stopped`. |
| `torrents list [--json]` (`ls`) | Liste les torrents. |
| `torrents add <FICHIER>...` | Ajoute des fichiers `.torrent`. |
| `torrents remove <TORRENT>...` (`rm`) | Retire des torrents (déplacés dans `torrents/archived/`) : info hash, ou préfixe unique d'un nom ou d'un info hash. |
| `config show [--json]` | Affiche la configuration. |
| `config get <CLÉ>` | Affiche une valeur. |
| `config set <CLÉ=VALEUR>...` | Modifie des valeurs ; validées ensemble, appliquées à chaud si une instance tourne. |
| `config path` | Affiche le chemin de `config.json`. |
| `clients list [--json]` (`ls`) | Liste les profils disponibles (fournis et personnels). |
| `clients show <NOM> [--json]` | Montre ce qu'un profil envoie aux trackers (`.client` peut être omis). |
| `clients export [NOM...] [--dir DOSSIER] [--force]` | Écrit des profils fournis dans un dossier (par défaut `<dossier>/clients`). |
| `completions <SHELL>` | Affiche un script de complétion (bash, elvish, fish, powershell, zsh). |

Les commandes de gestion (`status`, `start`, `stop`, `torrents`, `config`) s'adressent à l'instance
qui tourne sur le dossier de données s'il y en a une (trouvée grâce à `instance.json`, une fois que
le verrou du dossier de données a confirmé que son moteur tourne toujours : un fichier périmé
laissé par un plantage est supprimé sans contacter l'adresse qu'il indique), et agissent sinon
directement sur le dossier de données (`start`, `stop` et `status` exigent une instance en cours
dotée d'un point de contrôle). Avec `--url <URL>` et `--token-file <CHEMIN>` (ou
`--token <JETON>`, ou `MIRAGE_TOKEN`), elles pilotent plutôt une instance distante, par exemple
`mirage status --url https://seedbox.example.org/s3cret/ --token-file ~/.config/mirage-token`. En
`http://` simple vers une autre machine, le jeton circule en clair : Mirage le signale, utilisez
`https://`.

`config set` accepte les clés sous toutes leurs graphies (`maxUploadRate`, `max-upload-rate`,
`max_upload_rate`), les booléens sous la forme `true/false/yes/no/on/off/1/0`, `none` pour `proxy`
et pour `uploadRatioTarget` (= `-1`), et les noms de profil avec ou sans `.client` :
`mirage config set client=deluge-2.1.1 proxy=none`.

**Options globales**

| Option | Environnement | Description |
|---|---|---|
| `--data-dir <DOSSIER>` | `MIRAGE_DATA_DIR` | Dossier de données (par défaut : voir [Dossier de données](#dossier-de-données)). |
| `-v`, `-vv` | | Journaux de débogage, de trace. |
| `-q`, `--quiet` | | N'afficher que les erreurs. |
| `--log-format <text\|json>` | `MIRAGE_LOG_FORMAT` | Format des journaux (`text` par défaut). Les journaux vont sur la sortie d'erreur. |
| `--color <auto\|always\|never>` | `NO_COLOR` (en mode `auto`) | Couleurs. |
| | `MIRAGE_LOG` | Filtre de journalisation prioritaire sur `-v`/`-q`, par exemple `debug` ou `mirage_core=trace,info`. |

**Options de `run` / `serve`**

| Option | Environnement | Description |
|---|---|---|
| `--web` (`run` uniquement) | | Servir aussi l'interface web. |
| `--paused` | | Ne pas démarrer le partage au lancement. |
| `--bind <ADRESSE[:PORT]>` | | Adresse d'écoute. Par défaut `127.0.0.1:8080` avec l'interface, `127.0.0.1:<aléatoire>` sinon. Une adresse seule utilise le port 8080, par exemple `--bind 0.0.0.0`. |
| `--token <JETON>` | `MIRAGE_TOKEN` | Jeton de l'API : 1 à 512 caractères ASCII imprimables, sans espace. Par défaut : un jeton aléatoire de 256 bits, affiché au démarrage. Un jeton passé sur la ligne de commande est visible des autres utilisateurs locaux : préférez la variable d'environnement ou `--token-file`. |
| `--token-file <CHEMIN>` | `MIRAGE_TOKEN_FILE` | Lire le jeton dans ce fichier (espaces de début et de fin ignorés). Exclut `--token` et `MIRAGE_TOKEN`. |
| `--path-prefix <PRÉFIXE>` | `MIRAGE_PATH_PREFIX` | Tout servir sous `/<PRÉFIXE>/` (1 à 128 caractères parmi `A-Z a-z 0-9 - _`) ; tout autre chemin reçoit une 404 vide. |
| `--allowed-host <HÔTE>` | `MIRAGE_ALLOWED_HOSTS` (séparés par des virgules) | Répondre aussi à ce nom d'hôte, `nom` ou `nom:port` (répétable). `localhost` et les adresses IP sont toujours acceptés ; les requêtes pour d'autres noms reçoivent une 404 vide. Sans cette option : seulement ceux-là avec un `--bind` en boucle locale, tout hôte sinon. |
| `--allow-iframe` | | Autoriser l'intégration de l'interface dans des cadres (interdite par défaut). |
| `--peer-port <PORT>` | `MIRAGE_PEER_PORT` | Port annoncé aux trackers (TCP, et port source des annonces UDP). Par défaut : le port de l'exécution précédente, conservé dans `state.json`, sinon un port aléatoire. |
| `--no-control` (`run` uniquement) | | Aucun point de contrôle : l'instance ne peut pas être pilotée. |

**Options de pilotage à distance** (`status`, `start`, `stop`, `torrents`, `config`)

| Option | Environnement | Description |
|---|---|---|
| `--url <URL>` | `MIRAGE_URL` | URL de base de l'instance (racine de son interface, préfixe compris). |
| `--token <JETON>` | `MIRAGE_TOKEN` | Son jeton. |
| `--token-file <CHEMIN>` | `MIRAGE_TOKEN_FILE` | Lire son jeton dans ce fichier. Exclut `--token` et `MIRAGE_TOKEN`. |

**Codes de sortie :** `0` succès, `1` échec, `2` utilisation ou entrée invalide (arguments
incorrects, configuration ou torrent invalide, nom inconnu), `3` aucune instance en cours ou
instance injoignable, `4` une autre instance tourne déjà sur ce dossier de données.

## Exposer l'interface web en sécurité

Par défaut, l'interface n'écoute que sur la boucle locale. Avant de l'exposer :

1. **Choisissez un jeton solide** (`--token-file`, `MIRAGE_TOKEN` ou `--token`, au moins 16
   caractères aléatoires ; Mirage signale les jetons plus courts sur une adresse non locale), ou
   gardez celui qui est généré. Chaque appel à l'API doit le fournir sous la forme
   `Authorization: Bearer <jeton>` ; l'interface le conserve dans le stockage local du navigateur.
   Après 10 jetons erronés en une minute, les jetons erronés suivants d'un client (une adresse
   IPv4 ou un /64 IPv6) reçoivent une réponse lente, `429`, jusqu'à la fin de cette minute ; le bon
   jeton est toujours accepté, personne ne peut donc vous bloquer.
2. **Définissez un préfixe de chemin** (`--path-prefix`/`MIRAGE_PATH_PREFIX`). Tout est alors servi
   sous `/<préfixe>/` et tout autre chemin reçoit une 404 vide : un balayage de ports ne révèle
   pas Mirage.
3. **Listez vos noms d'hôte** (`--allowed-host`/`MIRAGE_ALLOWED_HOSTS`, par exemple
   `--allowed-host seedbox.example.org`). Les requêtes qui nomment un autre hôte reçoivent la même
   404 vide. Cela empêche le DNS rebinding, où une page web que vous visitez fait pointer un nom
   qui lui appartient vers l'adresse de Mirage pour lui parler depuis votre navigateur. Avec un
   `--bind` en boucle locale, cette protection est active par défaut (seuls `localhost` et les
   adresses IP sont acceptés).
4. **Terminez le TLS dans un proxy inverse.** Mirage ne parle que HTTP en clair. Gardez-le sur la
   boucle locale (ou un réseau privé) et placez Caddy, nginx, Traefik… devant. Le proxy doit
   transmettre l'en-tête `Host` d'origine (les noms d'hôte autorisés sont vérifiés sur lui, et le
   WebSocket du flux d'événements exige que son `Origin` soit la même origine : schéma, hôte et
   port) et prendre en charge les mises à niveau WebSocket.

Caddy (transmet `Host` et les WebSockets par défaut) :

```caddyfile
seedbox.example.org {
	reverse_proxy /s3cret/* 127.0.0.1:8080
}
```

nginx :

```nginx
location /s3cret/ {
    proxy_pass http://127.0.0.1:8080;          # sans partie URI : le chemin est transmis tel quel
    proxy_http_version 1.1;
    proxy_set_header Host $http_host;          # tel qu'envoyé par le navigateur, port compris
    proxy_set_header Upgrade $http_upgrade;
    proxy_set_header Connection "upgrade";
    proxy_read_timeout 1h;                     # flux d'événements de longue durée
}
```

avec `mirage serve --bind 127.0.0.1:8080 --path-prefix s3cret --allowed-host seedbox.example.org`.
Derrière un proxy, toutes les requêtes semblent venir du proxy : le frein contre la force brute et
la limite de connexions par client (64 connexions) s'appliquent alors à tous les clients
ensemble ; le bon jeton passe toujours.

D'autres protections sont toujours actives : une Content Security Policy stricte,
`X-Frame-Options: DENY` et `frame-ancestors 'none'` (sauf avec `--allow-iframe`),
`Referrer-Policy: no-referrer`, `nosniff`, COOP/CORP same-origin, `Cache-Control: no-store` sur les
réponses de l'API, des limites de taille et de durée des requêtes, des limites de connexions (256
au total, 64 par client ; un WebSocket n'occupe l'une des 64 places du flux d'événements qu'une
fois authentifié, et doit s'authentifier en 5 secondes), et pas d'en-tête `Allow` dans les
réponses 405 aux clients sans jeton.

## Migrer depuis JOAL

Indiquez à Mirage votre dossier `joal-conf` existant ; rien n'est à convertir :

```sh
mirage --data-dir /chemin/vers/joal-conf serve
```

- `config.json`, `torrents/` et `torrents/archived/` sont utilisés tels quels. Mirage ajoute une
  clé `proxy` quand il réécrit `config.json` (JOAL ignore les clés inconnues : vous pouvez
  revenir en arrière) et crée `state.json`, `instance.lock` et `instance.json` à côté.
- Le dossier `clients/` d'une version de JOAL contient des copies des profils que Mirage fournit.
  Un fichier présent là remplace le profil fourni de même nom : vous pouvez supprimer les copies
  que vous n'avez pas modifiées pour profiter des mises à jour des profils fournis.
- Les options de JOAL correspondent à celles de Mirage comme suit :

| JOAL | Mirage |
|---|---|
| `--joal-conf=CHEMIN` | `--data-dir CHEMIN` ou `MIRAGE_DATA_DIR` |
| `--spring.main.web-environment=true --server.port=PORT` | `serve --bind 0.0.0.0:PORT` |
| `--joal.ui.path.prefix=PRÉFIXE` | `--path-prefix PRÉFIXE` ou `MIRAGE_PATH_PREFIX` |
| `--joal.ui.secret-token=JETON` | `--token-file CHEMIN`, `MIRAGE_TOKEN` ou `--token JETON` |
| `--joal.iframe.enabled=true` | `--allow-iframe` |
| `JAVA_TOOL_OPTIONS=-Dhttp.proxyHost=…` | `"proxy": "http://hôte:port"` dans `config.json` |
| Interface sur `http://hôte:PORT/PRÉFIXE/ui/` | Interface sur `http://hôte:PORT/PRÉFIXE/` |

Avec Docker, remplacez l'image de JOAL et ses arguments par l'image de Mirage et ses variables
d'environnement, en gardant le même volume sur `/data` (et un `chown` en 65532 s'il s'agit d'un
montage de dossier). L'application de bureau de JOAL est remplacée par celle de Mirage.

## Clients pris en charge

96 profils sont fournis (`mirage clients list`), repris de JOAL :

| Client | Profils | Versions |
|---|---|---|
| qBittorrent | 72 | 3.3.1 – 5.3.0 |
| µTorrent | 8 | 3.2.2 – 3.5.4 |
| Deluge | 5 | 1.3.13 – 2.1.1 |
| Transmission | 5 | 2.82 – 3.00 |
| BitTorrent | 3 | 7.10.1 – 7.10.3 |
| rTorrent | 1 | 0.9.6 (libtorrent 0.13.6) |
| Vuze | 1 | 5.7.5.0 |
| Vuze Leap | 1 | 2.6.0.1 |

Un workflow planifié ouvre une pull request quand une nouvelle version de qBittorrent n'a pas
encore de profil. BitComet ne peut pas être imité (comme avec JOAL). N'importe quel client peut
être ajouté sous forme de fichier `.client` dans `<dossier>/clients/`.

## Compiler depuis les sources

### CLI et interface web

Prérequis :

- [Rust](https://rustup.rs/) stable (sélectionné par `rust-toolchain.toml`) ; le minimum déclaré
  (`rust-version`) est 1.89.
- [Node.js](https://nodejs.org/) 22.12 ou plus récent (24 LTS recommandé), pour l'interface web.

La CLI n'a besoin ni d'OpenSSL ni d'aucune autre bibliothèque système : le TLS est assuré par
rustls avec ring.

```sh
# 1. L'interface web (intégrée au binaire `mirage` à la compilation)
npm ci --prefix web
npm --prefix web run build

# 2. La CLI : target/release/mirage
cargo build --release
```

Un simple `cargo build` / `cargo test` couvre le cœur, le serveur et la CLI : l'application de
bureau ne fait pas partie des membres par défaut du workspace. Si `web/dist` n'existe pas au
moment de `cargo build`, le binaire intègre une page provisoire qui explique comment compiler
l'interface (l'API fonctionne quand même). `MIRAGE_WEB_DIST=<dossier>` fait intégrer un autre
dossier.

### Application de bureau

L'application de bureau n'utilise ni l'interface web ni Node.js. Sa compilation construit
wxWidgets depuis les sources (via la crate `wxdragon`) : la première compilation télécharge les
sources de wxWidgets 3.3.4 depuis GitHub et prend plusieurs minutes. Prérequis, en plus de Rust :

- **Windows :** Visual Studio ou ses Build Tools avec « Développement Desktop en C++ » et le
  composant « Outils CMake C++ pour Windows » (CMake et Ninja ; tous deux doivent être dans le
  `PATH`), et LLVM pour libclang (`winget install LLVM.LLVM` ; définissez `LIBCLANG_PATH` sur le
  dossier qui contient `libclang.dll` s'il n'est pas trouvé). Compilez depuis une invite
  « Developer PowerShell » / « x64 Native Tools », pour que le compilateur MSVC soit dans le
  `PATH`.
- **macOS :** les Xcode Command Line Tools (`xcode-select --install`, qui fournissent aussi
  libclang), CMake et Ninja (`brew install cmake ninja`).
- **Debian/Ubuntu :**
  `sudo apt install build-essential cmake ninja-build pkg-config clang libclang-dev libgtk-3-dev libayatana-appindicator3-dev libxtst-dev libsm-dev libxkbcommon-dev libwayland-dev libgl-dev libegl-dev libpng-dev libjpeg-dev libtiff-dev libexpat1-dev zlib1g-dev`

```sh
cargo run -p mirage-desktop                         # compilation de débogage, lancée aussitôt
cargo build --release --locked -p mirage-desktop    # target/release/mirage-desktop
```

Les installeurs sont produits à partir de ce binaire de publication avec
[cargo-packager](https://github.com/crabnebula-dev/cargo-packager) (0.11.8 dans le workflow de
publication) et, pour le RPM, [cargo-generate-rpm](https://github.com/cat-in-136/cargo-generate-rpm)
(0.21.1) ; ils arrivent dans `target/packages/` (RPM : `target/[<triple>/]generate-rpm/`) :

```sh
# Linux (après `cargo build --release --locked -p mirage-desktop`)
cargo packager --release -p mirage-desktop -f deb,appimage
cargo generate-rpm -p crates/mirage-desktop
```

```powershell
# Windows : setup.exe et .msi, sans les DLL du runtime Visual C++ (comme le workflow de publication)
$env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS = "-C target-feature=+crt-static"
cargo build --release --locked -p mirage-desktop --target x86_64-pc-windows-msvc
cargo packager --release -p mirage-desktop --target x86_64-pc-windows-msvc -f nsis,wix
```

Sous macOS, le workflow de publication compile les deux architectures, les réunit avec `lipo` dans
`target/universal-apple-darwin/release/mirage-desktop`, puis lance
`cargo packager --release -p mirage-desktop --target universal-apple-darwin -f app,dmg` ; voir les
commentaires de [`crates/mirage-desktop/Cargo.toml`](crates/mirage-desktop/Cargo.toml) et
[`release.yml`](.github/workflows/release.yml).

### Développement

`cargo test` (cœur, serveur, CLI), `cargo test -p mirage-desktop` (demande les prérequis de
l'application de bureau), `npm --prefix web run dev` (serveur de développement Vite, relayé vers
un Mirage tournant sur 127.0.0.1:8080, ou `VITE_API_TARGET` ; `npm --prefix web run dev:mock`
lance l'interface sur des données fictives), `npm --prefix web run check`,
`npm --prefix web run lint`, `npm --prefix web test`.

## Organisation du dépôt

```text
crates/
├─ mirage-core/       bibliothèque moteur : torrents, profils, trackers (HTTP/UDP), proxy, acteur
├─ mirage-server/     API REST + WebSocket (axum) et interface web intégrée
├─ mirage-cli/        le binaire `mirage`
└─ mirage-desktop/    l'application de bureau native, wxWidgets via wxdragon (hors des membres par défaut du workspace)
web/                  application monopage Svelte 5 + TypeScript (l'interface web), intégrée par mirage-server
resources/clients/    profils d'émulation fournis (intégrés à la compilation)
scripts/client-update-detector/   générateurs de profils (repris de JOAL)
assets/               logo, icônes, bannières
docs/                 référence de l'API, notes d'architecture, captures d'écran
.github/              workflows de CI, de publication et de mise à jour des profils
```

## Licence et remerciements

Mirage est distribué sous [licence Apache 2.0](LICENSE).

Mirage est une réimplémentation indépendante inspirée de
[JOAL](https://github.com/anthonyraymond/joal), d'Anthony Raymond et ses contributeurs, également
sous licence Apache 2.0. Les profils de clients de `resources/clients/` et les scripts de
génération de `scripts/client-update-detector/` proviennent de JOAL ; voir [NOTICE](NOTICE). Merci
au projet JOAL pour des années de travail sur l'émulation de clients.
