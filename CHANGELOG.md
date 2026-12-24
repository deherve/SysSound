# Historique des versions

Le numéro de version suit [SemVer](https://semver.org/lang/fr/). Chaque version publiée a un tag Git `vX.Y.Z` et une release avec son installateur.

Numérotation : on avance de 0.0.1 en 0.0.1 (0.1.1, 0.1.2 … 0.1.9), puis on repart sur 0.2.0 (0.2.1 … 0.2.9, puis 0.3.0, etc.). À chaque version : mettre à jour `version` dans `Cargo.toml` et `AppVer` dans `installer/SysSound.iss`, ajouter une entrée ici, tag `vX.Y.Z`, release GitHub avec l'installateur.

## 0.2.1

- Égaliseur : le son ne se coupe plus avec une sortie à 8, 16 ou 24 kHz (casque Bluetooth en mode mains libres).
- « Couper tout le son » : l'appareil coupé est toujours celui qui est rétabli, même après un changement de sortie, un plantage ou une fermeture forcée.
- « Verrouiller la sortie » désactivé : couper ou allumer le moteur change bien la sortie de Windows (plus de silence).
- Moteur audio en erreur : le son revient sur la vraie sortie après quelques secondes, avec un message ; SysSound continue d'essayer.
- Une application lancée pendant un boost ou un ducking garde son volume (elle montait jusqu'à 150 %).
- Quitter ou désactiver SysSound pendant un boost rend leur volume aux autres applications ; le boost revient à la réactivation.
- Fuite de mémoire corrigée.
- Aperçu rapide : il ne se ferme plus dès que la souris en sort après quelques secondes d'utilisation.
- L'installateur et la désinstallation demandent de quitter SysSound s'il est ouvert.

## 0.2.0

- L'aperçu rapide s'ouvre maintenant par un clic sur l'icône (un 2e clic le ferme), plus au simple survol. Double-clic : ouvre la fenêtre.

## 0.1.9

- L'icône est maintenant dans le fichier de l'application : les barres des tâches et docks de remplacement (PearUI…) l'affichent au lieu d'une icône vide.
- Nouveau réglage « Bureau de remplacement » (désactivé par défaut) : un élément « 🔊 64% » apparaît dans la barre du haut de PearUI (si « Show status items from other programs » est activé dans PearUI) ; un clic ouvre l'aperçu rapide à côté du pointeur. Il utilise un lien `syssound://flyout`, enregistré pour l'utilisateur seulement quand le réglage est actif.

- Le premier affichage démarre environ 25 ms plus vite (le balayage des applications attend la première image).
- PearUI : si l'icône reste générique dans le Dock, vider `%LOCALAPPDATA%\PearUI\icons2` et relancer PearUI (cache d'icônes de PearUI).

## 0.1.8

- Mini-fenêtre au survol de l'icône avec les barres des tâches de remplacement (WinRust…), qui ne signalent pas le survol : SysSound le détecte lui-même. Sans effet sur la barre des tâches de Windows.
- La mini-fenêtre s'ouvre sous l'icône quand la barre est en haut de l'écran.

## 0.1.7

- La mini-fenêtre au survol de l'icône se ferme toujours : si l'événement « souris partie » est perdu (souris pilotée par un outil, déplacement très rapide), elle se ferme après 4 s sans mouvement au lieu de rester au premier plan et de bloquer les clics des autres applications.

## 0.1.6

- Nettoyage des textes et commentaires.
- Périphériques virtuels reconnus : VB-Cable, Voicemeeter et noms contenant « virtual ».

## 0.1.5

- La mini-fenêtre au survol de l'icône s'ajuste à son contenu : elle rétrécit quand il y a moins d'applications et ne laisse plus de vide en bas.

## 0.1.4

Nettoyage et optimisation après audit.

- SysSound n'apparaît plus dans sa propre liste d'applications (il ne peut plus être baissé ni coupé par le ducking ou le mixeur).
- Les réglages n'enregistrent plus les processus sans nom (« PID 123 ») ni les copies de développement ; les anciennes entrées disparaissent au prochain enregistrement.
- Lecture des réglages plus stricte (liste de la mauvaise taille, texte ou valeur invalide : ignorée au lieu de fausser les curseurs).
- Requête des niveaux sonores du ducking environ 33 % plus rapide (4,1 ms au lieu de 6,1 ms par appel).
- Code : réglage `eq_enabled` inutile supprimé, deux fonctionnalités Windows inutilisées retirées, mode capture d'écran et variables de test sortis de la version publiée (option de compilation `shots`), remarques Clippy corrigées. 3 nouveaux tests (calcul des volumes et du boost, lecture des réglages, applications mémorisées).

## 0.1.3

- Mises à jour : si la première vérification échoue (réseau pas encore prêt au démarrage, GitHub injoignable), elle est refaite toutes les 2 minutes au lieu d'attendre 6 heures ; ensuite une vérification par heure. Un bouton « Rechercher » dans Paramètres lance une vérification immédiate et affiche le résultat.

## 0.1.2

Audit d'accessibilité et d'adaptation de l'interface.

- Contraste : le texte blanc sur le rose passe de 3,86:1 à 4,56:1 (onglet actif, pastilles d'application, boutons) ; le texte rose sur fond sombre est plus clair (6:1).
- Clavier : les curseurs, l'égaliseur (points et molettes de largeur) se règlent avec les flèches, un anneau blanc montre le contrôle actif ; les contrôles ont un nom pour les lecteurs d'écran.
- Fenêtre : minimum abaissé à 900 x 600, la page défile si la fenêtre est plus petite que le contenu, les deux panneaux s'empilent sous 980 px de large.
- Cibles de clic d'au moins 24 px (curseurs, interrupteurs, boutons de test) ; les boutons de test sont dessinés au lieu d'utiliser un caractère.
- Les pages Paramètres et À propos reprennent le style en verre ; « Rétablir » demande une seconde confirmation.
- Les noms de périphériques tronqués ont une info-bulle avec le nom complet ; l'interrupteur éteint est plus lisible ; plus de texte de 10 px.
- Couleurs d'état (ok, avertissement, danger) ajoutées à la palette ; l'icône de l'application reprend le rose de l'interface.

## 0.1.1

- Détection des mises à jour : 20 s après le démarrage puis toutes les 6 h, SysSound lit le dernier tag publié sur GitHub (via `curl.exe` de Windows, aucune donnée envoyée). Si une version plus récente existe, une notification apparaît et un bouton « Mise à jour disponible » s'affiche dans la barre latérale ; il ouvre la page de téléchargement (l'installation reste manuelle).
- Les noms de périphériques audio trop longs sont raccourcis dans les sélecteurs (ils déformaient la mise en page).
- La version affichée dans Paramètres et À propos vient maintenant de `Cargo.toml`.

## 0.1.0

Première version publiée.

- Mélangeur de volume par application (regroupement par nom d'application), boost jusqu'à 150 % via un périphérique virtuel.
- Égaliseur 10 bandes avec Q par bande, 26 préconfigurations, effets (Clarté, Ambiance, Surround, Boost dynamique, Basses, Limiteur) avec écoute de test.
- Équilibre, mono, ducking automatique des applications « Voix », détection de Discord et autres applications vocales.
- Icône de la zone de notification : mini-fenêtre au survol, coupure globale du son, activation/désactivation, relance.
- Interface en verre (barre latérale, panneaux Son et Applications, barre du bas), français/anglais.
- Instance unique, garde-fou qui remet la sortie audio si l'application plante, rééchantillonnage, bascule automatique vers un nouvel appareil.
- Installateur Windows avec démarrage automatique optionnel.
