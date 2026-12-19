# Sion 3.0.0-beta.1

Première beta de la 3.0. Le nouveau client ordinateur, essayé pendant les
betas 2.1, devient Sion 3.0 : moteur et interface refaits, deux fois moins
de mémoire, et l'ancienne application de bureau est retirée. Cette beta
ajoute les invitations à créer un compte, sur ordinateur et sur Android.

## Téléchargements

| Système | Fichier | Installation |
|---|---|---|
| Windows x64 | `Sion.Client_3.0.0-beta.1_x64-setup.exe` | installeur, sans droits administrateur |
| Linux x86_64 | `Sion_Client-3.0.0-beta.1-x86_64.AppImage` | rendre exécutable, puis lancer |
| Android arm64 | `.apk` | s'installe par-dessus la 2.0 et les betas 2.1 |

Sion propose cette version dans sa bulle de mise à jour et dans
Paramètres → Mises à jour (« Installer et relancer »), si « Recevoir les
mises à jour expérimentales » est activé. Rien ne s'installe sans ce clic.
Depuis la 2.0, l'installeur remplace l'ancienne application et Sion
reprend la session au premier lancement.

## Invitations à créer un compte

Sur sionchat.fr, un compte ne se crée plus sans token d'inscription : Sion
les fabrique.

- **« Inviter quelqu'un sans compte »** crée un token à usage unique, dans
  un lien join.sionchat.fr et un QR code, à copier ou à envoyer par mail.
  Passé l'échéance choisie, Sion retire le token s'il n'a pas servi.
- **Depuis le menu d'un Espace**, le lien mène aussi à cet Espace : la
  personne invitée le rejoint une fois son compte validé. Le menu propose
  « Copier le lien de l'espace » (« Partager » sur Android) et « Inviter
  quelqu'un sans compte ».
- **Tout membre peut inviter** : « Pas encore de compte ? » crée le lien
  pour un admin du serveur, et envoie une demande aux admins pour les
  autres. Les demandes s'affichent dans Administration › Inscriptions,
  avec « Créer le lien » ou « Refuser ».
- **Sur Android, le lien ouvre Sion** s'il est installé. Ailleurs, la page
  join.sionchat.fr propose d'ouvrir Sion ou de le télécharger. Le
  formulaire d'inscription s'ouvre avec le serveur et le token remplis. Le
  QR code se scanne depuis l'écran de connexion d'Android.

### Inscription plus sûre

- Le nom est vérifié avant le token : un nom pris ou mal écrit ne
  consomme plus l'invitation. Il passe en minuscules, et le clavier du
  téléphone n'ajoute plus de majuscule.
- Les refus du serveur deviennent des phrases (nom déjà pris, nom
  invalide, invitation qui ne vaut plus) au lieu de codes comme « No flows
  include the supplied stage ».
- Sur Android, serveur, nom et token restent remplis après un refus.

## Client ordinateur

### Mémoire et processeur

- **Environ 250 Mo une fois la session ouverte, contre 508** : polices,
  base Matrix, partage d'écran sous Wayland et début d'appel allégés.
  Pas de croissance mesurée sur une nuit.
- **Le fond animé se met en pause** quand la fenêtre est réduite, sur un
  autre bureau virtuel, ou quand l'écran est verrouillé ou éteint. Une
  fenêtre visible sans le focus continue de s'animer.

### Appels

- Un micro déjà coupé en entrant dans un appel s'affiche coupé chez les
  autres tout de suite.
- En fermant Sion pendant un appel, le départ de l'appel est attendu :
  sous Windows, on restait affiché dans l'appel jusqu'au lancement
  suivant.
- Les mèmes et les sons ne restent plus muets quand l'audio de l'appel
  arrive par salves (Linux, PulseAudio et PipeWire).
- Sous Windows, le partage d'écran passe avant le jeu pour la carte
  graphique, pour moins d'images perdues en partageant un jeu.

### Mèmes

- Le découpeur remplace les champs Début et Fin à l'import d'une vidéo par
  lien : la vidéo se lit, et le début et la fin se choisissent dessus.

## Limites connues

- Sous Windows, le client ordinateur n'affiche pas encore de notifications
  système (messages, invitations) : la barre des Espaces reste le seul
  signal d'une invitation.
- join.sionchat.fr ne peut pas montrer l'aperçu d'un salon réservé aux
  membres : la page l'indique et propose de l'ouvrir dans Sion.
- Les fils, leurs résumés et leurs non-lus ne portent que sur les messages
  chargés du salon ; leurs repères de lecture restent sur l'ordinateur.
- Le client Android n'affiche pas encore les fils : il voit les réponses
  dans le salon, avec une citation.
- Un compte validé après un redémarrage de Sion ne rouvre pas l'assistant
  d'accueil (clé de récupération) : elle reste à créer dans les Paramètres.
- Le nombre d'utilisateurs connectés n'est pas publié par Continuwuity : la
  tuile de l'Administration affiche « — ».
- Pas de version macOS.
