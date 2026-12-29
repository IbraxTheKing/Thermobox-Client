# ThermoBox pour téléphone, en composants natifs (bêta)

La même application que le client d'ordinateur de ce dépôt, avec des écrans de
téléphone : [NativeUI](https://github.com/IbraxTheKing/nativeui) y crée les
vrais composants d'Android, sans WebView. L'application officielle reste celle
de `Thermobox-Ng-Client` (Capacitor) ; les deux s'installent côte à côte.

Android 11 ou plus récent, arm64 ; iPhone et iPad, iOS 17 ou plus récent.

| Onglet | Contenu |
|---|---|
| Aperçu | Les salles en tuiles et leur courbe, favoris, recherche, tri, filtres, taille ; une salle : cadran de consigne, courbe, photo, boîtiers, historique, qui la voit |
| Mesures | Jusqu'à 6 salles sur 24 h, 7 j, 30 j, 1 an, et leurs moyennes |
| Gérer (gestionnaires) | Salles, boîtiers, comptes, groupes ; plusieurs à la fois par un appui long ; accès, mots de passe provisoires, import Excel ou CSV |
| Plus | Profil, comptes de l'appareil, préférences, à propos ; pour les administrateurs, le serveur : alertes, mises à jour, journal, ressources, réglages |

Sur Android, l'application suit Material 3 Expressive (couleurs du téléphone,
mouvements, formes). Sur iPhone et iPad (`src/glass.rs`), les photos des salles
passent sous le verre du système : barre d'onglets, boutons, cadran. Liquid Glass
demande iOS 26 ; avant, c'est le flou d'iOS. Ailleurs, le style du système.

Pas encore là : les plugins universels.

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

iPhone et iPad, sur un Mac avec Xcode 26 :

```sh
rustup target add aarch64-apple-ios-sim aarch64-apple-ios
mobile/ios/assembler.sh aarch64-apple-ios-sim sortie/    # sortie/ThermoBox.app, pour le simulateur
xcrun simctl install booted sortie/ThermoBox.app
```

Actions › *iOS app (beta)* donne les captures du simulateur et un `.ipa` **non
signé** : pour l'installer sur un appareil, il faut le signer avec un compte Apple
(Xcode, Sideloadly…). Les serveurs du réseau local ne sont pas listés sur iOS :
Apple réserve la recherche par multicast aux applications qui en ont
l'autorisation. L'adresse se tape.

## Code

`src/lib.rs` prend dans `../src` tout ce qui n'est pas un écran (API,
certificats, couleurs, courbes, textes, réglages) : pas de copie. Une salle est
**un** widget qui se dessine, les longues listes sont celles du système, et
l'application ne demande plus rien au serveur en arrière-plan.
