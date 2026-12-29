# Sion 2.1.0-beta.1

Première beta de la 2.1. Sur ordinateur, Sion Client passe à un **nouveau
client natif**, écrit en Rust avec GPUI, sans navigateur intégré. Il garde les
moteurs Matrix, voix et vidéo de la 2.0. Android continue avec son
application, qui reçoit les corrections de la 2.0.3.

Cette beta sert à trouver ce qui casse encore avant la version finale.

## Téléchargements

| Système | Fichier | Installation |
|---|---|---|
| Windows x64 | `Sion.Client_2.1.0-beta.1_x64-setup.exe` | installeur, sans droits administrateur |
| Linux x86_64 | `Sion_Client-2.1.0-beta.1-x86_64.AppImage` | rendre exécutable, puis lancer |
| Android arm64 | `.apk` | s'installe par-dessus la 2.0 |

L'installeur Windows place Sion Client dans `%LOCALAPPDATA%\Programs\Sion Client`,
avec un raccourci dans le menu Démarrer et sur le bureau. **Il remplace la
2.0** : elle est désinstallée, ses données gardées, et la 2.1 reprend sa
session au premier lancement. Il se désinstalle depuis « Applications
installées » ; les données et la session restent. Il n'est pas signé :
SmartScreen peut demander une confirmation (« Informations complémentaires »
puis « Exécuter quand même »).

L'AppImage se range où l'on veut, dans un dossier où l'on peut écrire
(`~/Applications` par exemple) : c'est ce fichier que les mises à jour
remplacent. L'AppImage 2.0 peut être supprimée une fois la 2.1 lancée : la
session y a été reprise.

**Mises à jour depuis l'application** : à partir de cette beta, Sion cherche
les nouvelles versions au démarrage puis toutes les heures, et propose
« Installer et relancer » dans une bannière et dans Paramètres → Avancé →
Mises à jour. Le paquet est vérifié (signature de la clé des mises à jour
Sion) avant de remplacer quoi que ce soit, puis Sion se relance : l'AppImage
se remplace elle-même, et sous Windows le nouvel installeur s'exécute en
silence avant de rouvrir Sion. Les bêtas suivent l'option « Recevoir les
mises à jour expérimentales », activée par défaut sur une bêta et reprise du
client 2.0 si elle y était réglée.

Le client 2.0 (Tauri) n'est plus construit pour ordinateur. En canal bêta,
il propose cette version : « Installer » la met en place à sa place
(l'AppImage est remplacée ; sous Windows, l'installeur 2.1 s'exécute) et la
2.1 reprend la session au premier lancement.

## Nouveau client ordinateur

- **Même disposition que la 2.0** : espaces, salons, discussion, appels
  vocaux et vidéo, partage d'écran, mèmes, boards, transcription et
  administration.
- **Reprise du profil 2.0** : session, réglages, fonds de panneaux et de
  caméra, modèles de transcription. La session est **déplacée**, pas copiée :
  deux clients sur la même base de chiffrement la casseraient. Après la
  reprise, le client 2.0 demande une nouvelle connexion.
- **Vidéo intégrée** : FFmpeg 9.0.2 est embarqué dans le module vidéo. Aucun
  programme `ffmpeg` n'est à installer, sous Linux comme sous Windows.
- **Transcription des appels** : une session partagée par appel, même quand
  plusieurs participants la démarrent en même temps. L'interrupteur « Ma
  voix » choisit si sa propre voix est transcrite. « Terminer » demande une
  confirmation sur place. Le résumé s'ouvre dans une vraie fenêtre, avec
  Copier et Exporter.
- **Sobriété** : mémoire stable sur plusieurs jours d'ouverture, environ
  130 Mo de mémoire vidéo.

## Android

- Les messages privés et les pokes reçus en privé ne sont plus perdus en
  modes « Mentions » et « Minimal » quand les conversations se chargent
  après la connexion.
- Les noms des conversations, leur statut privé et les réglages de
  notifications restent à jour dans le service en arrière-plan.
- Le bandeau de mise à jour respecte la zone de sécurité de l'écran (encoche,
  paysage).

## Limites connues

- Les essais vocaux à plusieurs sur le nouveau client restent à élargir :
  signalez tout écart de son, de partage ou de transcription.
- Pas de version macOS.
