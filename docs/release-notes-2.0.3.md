# Sion Client 2.0.3

## Entrée en vocal sur NVIDIA

- Un échec d'initialisation CUDA, notamment par manque de mémoire, est traité
  comme un échec. Le moteur ne poursuit plus l'initialisation vidéo avec un
  contexte invalide pris à tort pour un succès.

## Plein écran vidéo

- Les vidéos restent en plein écran lorsque leur résolution s'adapte à
  l'affichage, y compris depuis le mini-lecteur.
- Le retour du mini-lecteur dans la discussion attend la sortie du plein
  écran demandée par l'utilisateur.

## Notifications Android

- Les messages privés et les pokes reçus en privé ne sont plus perdus en
  modes « Mentions » et « Minimal » lorsque les conversations se chargent
  après la connexion.
- Les noms des conversations, leur statut privé et les réglages de
  notifications restent à jour dans le service en arrière-plan.

## Mise à jour sur mobile

- Le bandeau de mise à jour respecte la zone de sécurité de l'écran : ses
  boutons restent accessibles sous l'encoche de la caméra et en paysage.
