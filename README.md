# SysSound

Gestionnaire de sons pour Windows : mélangeur de volume par application, égaliseur, effets audio et boost au-dessus de 100 %, dans un exécutable léger écrit en Rust.

![Fenêtre principale](docs/main.png)

## Fonctions

- **Volume par application** : un curseur par programme (Firefox, Discord, Spotify…), muet individuel, boost jusqu'à 150 %.
- **Égaliseur 10 bandes** avec largeur de bande réglable par bande, 26 préconfigurations (dont 12 genres musicaux) et préconfigurations personnelles.
- **Effets** : Clarté, Ambiance (réverbération), Son surround, Boost dynamique, Amplification des basses, Limiteur, chacun avec un bouton d'écoute de test.
- **Équilibre gauche/droite** et **mono**.
- **Ducking automatique** : quand une application « Voix » (Discord, Teams, Zoom…) parle, les autres baissent puis reviennent.
- **Icône de la zone de notification** : mini-fenêtre au survol, coupure globale du son (menu ou clic milieu), activation/désactivation, relance.
- **Analyseur de spectre** en temps réel.
- **Utilisable au clavier** : flèches sur les curseurs et l'égaliseur, anneau de focus, contrôles nommés pour les lecteurs d'écran.
- **Mises à jour** : SysSound signale une nouvelle version publiée sur GitHub (bouton dans la barre latérale, « Rechercher » dans Paramètres).
- Interface en verre (barre latérale, panneaux Son et Applications), fenêtre redimensionnable (900 x 600 minimum, la page défile ou s'empile si elle est plus petite).
- Français et anglais, instance unique, démarrage réduit avec Windows (option de l'installateur).

| Applications et ducking | Mini-fenêtre au survol de l'icône |
|---|---|
| ![Applications](docs/apps.png) | ![Mini-fenêtre](docs/flyout.png) |

![Paramètres](docs/settings.png)

## Installation

1. Installer [VB-CABLE](https://vb-audio.com/Cable/) (périphérique audio virtuel gratuit, **non fourni** dans ce dépôt). Il est nécessaire à l'égaliseur, aux effets et au boost : SysSound y dirige le son des applications, le traite, puis l'envoie vers votre vraie sortie.
2. Télécharger `SysSound-Setup-x.y.z.exe` dans les [Releases](https://github.com/deherve/SysSound/releases) et l'exécuter (installation par utilisateur, sans droits administrateur).
3. Sans VB-CABLE, le mélangeur de volume par application et l'icône de la zone de notification fonctionnent, mais sans boost, égaliseur ni effets.

## Comment ça marche

```
applications → périphérique virtuel (CABLE Input)
            → capture « loopback » → DSP (égaliseur, effets, gain, limiteur)
            → votre sortie réelle (haut-parleurs, casque…)
```

Le gain global au-dessus de 100 % est appliqué par le moteur ; chaque application reçoit son volume relatif. À la fermeture, la sortie par défaut de Windows est remise sur le vrai périphérique, et un processus « garde-fou » le fait aussi si SysSound plante.

## Compiler

Prérequis : Rust stable (Windows).

```powershell
cargo build --release
cargo test
```

Pour régénérer les captures d'écran du dépôt, une version spéciale est nécessaire (le mode capture n'est pas dans la version publiée) :

```powershell
cargo build --release --features shots --target-dir target-shots
target-shotselease\syssound.exe --screenshot docs/main.png
```

Variables de test : `SYSSOUND_PAGE` (0, 1, 2), `SYSSOUND_PANEL` (settings, about), `SYSSOUND_SIZE` (ex. 900x600), `SYSSOUND_FAKE_UPDATE` (ex. 0.9.9).

L'installateur est décrit dans `installer/SysSound.iss` (Inno Setup 6).

## État du projet

Version 0.1.x (dernière : 0.1.4), usage personnel en cours de test. Mesuré sur un PC : environ 27 Mo de RAM (working set) et 35 ms de latence ajoutée. Pas encore validés en conditions réelles : le ducking pendant un vrai appel vocal, le comportement avec plusieurs fréquences d'échantillonnage.

Mises à jour : SysSound vérifie tout seul s'il existe une version plus récente sur GitHub et vous le signale (installation manuelle depuis les [Releases](https://github.com/deherve/SysSound/releases)). Numérotation : 0.1.1, 0.1.2 … 0.1.9, puis 0.2.0, et ainsi de suite. Historique : [CHANGELOG.md](CHANGELOG.md).

## Technique

Rust, [eframe/egui](https://github.com/emilk/egui) 0.28, [cpal](https://github.com/RustAudio/cpal), crate `windows` (WASAPI), `tray-icon`.
