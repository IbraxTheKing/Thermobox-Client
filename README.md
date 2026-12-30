# ThermoBox — client natif

Les clients de bureau de ThermoBox (Windows, macOS, Linux) refaits avec
[NativeUI](https://github.com/IbraxTheKing/nativeui) : plus de WebView, les
contrôles du système eux-mêmes.

| Système | Interface                                  |
|---------|--------------------------------------------|
| Windows | WinUI 3 (Windows App SDK) : `NavigationView`, Mica, `ContentDialog`, `InfoBar`… |
| Linux   | GTK 4 / libadwaita                         |
| macOS   | AppKit                                     |

Même découpage et mêmes fonctionnalités que les clients Tauri
(`Thermobox-Ng-Client`, `src/app/pages/`), sur l'API v2 du serveur
(ThermoBox 26.12) :

* **Connexion** : comptes et serveurs mémorisés, création de compte, mot de
  passe provisoire à changer, certificats auto-signés à approuver ;
* **Maison** (aperçu) : tuiles par salle, favoris, saisons, bandeaux (mise
  à jour du serveur, boîtiers non rattachés), style panneau de configuration ;
* **Salle** : cadran de consigne, courbe, photo, boîtiers ;
* **Historique** : courbes de plusieurs salles, statistiques, export CSV ;
* **Pièces** : arborescence (glisser-déposer pour ranger), détail ;
* **Gérer** : salles en tableau, consignes en lot, utilisateurs, groupes,
  accès, import Excel/CSV ;
* **Serveur** (administrateurs) : réglages, alertes, mises à jour, journal, plugins,
  ressources ;
* **Préférences**, **Mon profil**, **À propos**, guide de démarrage,
  notifications de consigne, raccourcis clavier, français / anglais.

**Sur téléphone** : une version Android en bêta, sur le même code — [mobile/README.md](mobile/README.md).

## Lancer

```sh
cargo run --release
# directement une page : --open room/12, --open management/1, --open server
```

NativeUI est pris à sa version publiée (tag `1.0.0-rc.1`) dans son dépôt
(voir `Cargo.toml`). Sous Windows, l'application a besoin du Windows App
Runtime 2.7 : s'il manque, Windows propose de l'installer au premier
lancement.

## Pourquoi un client natif : les mesures

Même serveur, même compte, Aperçu affiché puis une minute sans rien faire.
Linux x86-64, sans carte graphique, toutes les pages de mémoire partagées
comptées une fois (PSS) :

| | Client Angular (Tauri) | Client natif |
|---|---|---|
| Mémoire | 256 à 285 Mo, 3 processus | **66 Mo**, 1 processus |
| Processeur au repos | 0,6 % d'un cœur | **0,25 %** |
| Processeur pour s'ouvrir | 1,1 à 3,1 s | **0,4 s** |
| Exécutable | 10,1 Mo, plus WebKit | **7,1 Mo**, plus GTK |

À refaire chez vous : `scripts/measure.py 60 target/release/thermobox`. Les
chiffres de Windows, de macOS et du téléphone restent à mesurer.

Sous Linux, l'application se dessine sans OpenGL : avec, elle prenait 230 Mo sur
cette machine. Pour l'accélération graphique : `GSK_RENDERER=ngl thermobox`.

## Versions, releases et mises à jour

Même logique que le client Angular et le serveur : une *rolling release*
`YY.MM.PATCH` (`scripts/next-version.sh` : 26.12.0 → 26.12.1 dans le même mois,
27.01.0 le mois suivant), avec des préversions `-alpha.N`, `-beta.N`, `-rc.N` et
`-nightly.N`. La version est écrite dans l'application à la compilation
(`THERMOBOX_VERSION`, `build.rs`) ; Cargo.toml n'a pas à être modifié.

| Workflow           | Quand                                   | Publie                               |
|--------------------|-----------------------------------------|--------------------------------------|
| `ci.yml`           | chaque push / PR sur `main` et `dev`    | compilation Windows, macOS, Linux ; tests |
| `release.yml`      | à la main (Actions › Stable)            | la stable suivante, depuis `main`    |
| `prerelease.yml`   | à la main (Actions › Alpha / Beta / RC) | une alpha, bêta ou RC, depuis `dev`  |
| `nightly.yml`      | chaque nuit (02:00 UTC), ou à la main   | `-nightly.N` si `dev` a changé       |
| `desktop.yml`      | appelé par les trois précédents, ou une release publiée à la main | les applications et `latest.json` |

Fichiers de chaque version : `-windows-x64-setup.exe` (Inno Setup, pour
l'utilisateur courant, avec sa partie de WinUI 3 : rien d'autre à installer), `-macos-universal.dmg` et
`.app.zip` (Apple silicon et Intel), `-linux-x86_64.tar.gz` et `-linux-amd64.deb`
(GTK 4 / libadwaita), et `latest.json` (fichier, taille, SHA-256 et signature de
chaque système).

**Depuis l'application** (`src/update.rs`) : au démarrage puis une fois par
jour, la version la plus récente du canal choisi (Préférences › Mises à jour :
Stable, Bêta, Alpha, Nightly) est proposée sur l'aperçu, dans À propos et dans
les Préférences : « Installer et redémarrer » télécharge le fichier, le vérifie,
l'installe (installateur silencieux, `.app` remplacé, exécutable remplacé ou
`.deb` via `pkexec`) et relance ThermoBox.

NativeUI est un dépôt privé : la CI le lit avec le secret `NATIVEUI_TOKEN`
(jeton *fine-grained* avec *Contents : Read-only* sur `IbraxTheKing/nativeui`).

Signature des mises à jour (recommandé) : une clé Ed25519.

```sh
openssl genpkey -algorithm ed25519 -out thermobox-update.pem
openssl pkey -in thermobox-update.pem -pubout -outform DER | tail -c 32 | base64
```

* secret `THERMOBOX_SIGNING_KEY` : le contenu de `thermobox-update.pem` ;
* variable `THERMOBOX_UPDATER_PUBKEY` : la clé publique affichée par la 2ᵉ commande.

Avec la clé publique, l'application refuse tout fichier non signé ; sans elle,
elle vérifie seulement le SHA-256. Signature macOS facultative : secrets
`APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD`, `APPLE_SIGNING_IDENTITY`
(et `APPLE_ID`, `APPLE_PASSWORD`, `APPLE_TEAM_ID` pour la notarisation).

## Plugins

Le client natif fait tourner les mêmes plugins que le client Angular (`.tbplugin`), dès qu'ils sont
**universels** : leurs vues sont des composants déclaratifs (`view.show([...])`, dessinés ici avec
les widgets du système), et ils ne demandent rien que le client Angular est seul à avoir (thème,
HTML, mode Pro / Maison, onglets). Rien n'est à réécrire pour ce client.

- Leur JavaScript tourne dans **QuickJS** (embarqué, sur un fil par plugin) : rien que le langage et
  `thermobox`, aucun réseau ni fichier ; 32 Mo, 5 s de calcul d'affilée au plus.
- Chaque appel est vérifié contre les permissions du plugin, et les composants avec les mêmes règles
  que le client Angular (`src/plugins/components.rs`, `plugin-components.ts` là-bas).
- **Plugins** dans la navigation : installer une archive, activer, retirer ; « Accepter les plugins
  du serveur » (ThermoBox 27.1) pour les parties client des plugins du serveur connecté.
- Sur l'appareil : `plugins/` du dossier des réglages (archives, `state.json`, `data/<id>.json`).

La documentation des plugins (API, composants) est celle du client Angular : `docs/plugins.md`.

## Organisation

| Fichier            | Rôle                                                         |
|--------------------|--------------------------------------------------------------|
| `src/app.rs`       | session, navigation, historique, rafraîchissement            |
| `src/api/`         | client HTTP de l'API v2 (ureq + rustls), modèles             |
| `src/pages/`       | une page par écran du client Angular                         |
| `src/chart.rs`     | courbes (dessin vectoriel du `Canvas` NativeUI)              |
| `src/theme.rs`     | thème, accent, saisons                                       |
| `src/guide.rs`     | guide de démarrage selon le rôle                             |
| `src/notify.rs`    | notifications de consigne                                    |
| `src/i18n.rs`      | textes en français, traduits depuis `assets/en.json`         |
| `src/store.rs`     | comptes, préférences, certificats (dossier de configuration) |
| `src/update.rs`    | mises à jour du client depuis l'application                  |
| `packaging/`       | installateur Windows, bundle macOS, archive et .deb Linux    |
