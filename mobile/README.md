# ThermoBox pour téléphone, en composants natifs (bêta)

La même application que le client d'ordinateur de ce dépôt, avec des écrans de
téléphone : [NativeUI](https://github.com/IbraxTheKing/nativeui) y crée les
vrais composants d'Android, sans WebView. L'application officielle reste celle
de `Thermobox-Ng-Client` (Capacitor) ; les deux s'installent côte à côte.

Android 11 ou plus récent, arm64. iOS viendra ensuite.

| Onglet | Contenu |
|---|---|
| Aperçu | Les salles en tuiles, favoris d'abord, recherche ; une salle : température, consigne, courbe, contenu |
| Mesures | Courbe et chiffres d'un élément sur 24 h, 7 j, 30 j, 1 an |
| Gérer (gestionnaires) | Bâtiments, étages, salles ; utilisateurs, mots de passe provisoires |
| Serveur (administrateurs) | Ressources, mises à jour disponibles, journal, PluginEngine et plugins serveur, style |
| Compte | Autres comptes, mot de passe, thème, unité, langue |

Pas encore là : notifications, alertes, droits d'accès et groupes, imports,
photos des salles, plugins universels, installation des mises à jour du serveur.

## Essayer

```sh
cargo run -p thermobox-mobile              # aperçu dans une fenêtre d'ordinateur
```

L'APK : Actions › *Android app (beta)*, ou les fichiers d'une version. Sur
votre machine (SDK 35, NDK 27.2, JDK 17+, Gradle 8.11+) :

```sh
rustup target add aarch64-linux-android
cd mobile/android && gradle installDebug    # -Pabis=x86_64 pour un émulateur
adb logcat -s NativeUI                      # messages et paniques Rust
```

## Code

`src/lib.rs` prend dans `../src` tout ce qui n'est pas un écran (API,
certificats, couleurs, courbes, textes, réglages) : pas de copie. Une salle est
**un** widget qui se dessine, les longues listes sont celles du système, et
l'application ne demande plus rien au serveur en arrière-plan.
