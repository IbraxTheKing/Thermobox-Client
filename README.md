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
* **Serveur** (administrateurs) : réglages, alertes, mises à jour, journal,
  ressources ;
* **Préférences**, **Mon profil**, **À propos**, guide de démarrage,
  notifications de consigne, raccourcis clavier, français / anglais.

## Lancer

```sh
cargo run --release
# directement une page : --open room/12, --open management/1, --open server
```

NativeUI vient de la branche `feature/thermobox-widgets` de son dépôt
(voir `Cargo.toml`). Sous Windows, l'application a besoin du Windows App
Runtime 2.7 : s'il manque, Windows propose de l'installer au premier
lancement.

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
