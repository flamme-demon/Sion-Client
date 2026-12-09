# Sion 2.1.0-beta.5

Cinquième beta de la 2.1 : le client ordinateur ouvre les liens
d'invitation, rend visibles les invitations à un Espace, et la gestion des
Espaces affiche tout de suite ce qu'on vient de changer.

## Téléchargements

| Système | Fichier | Installation |
|---|---|---|
| Windows x64 | `Sion.Client_2.1.0-beta.5_x64-setup.exe` | installeur, sans droits administrateur |
| Linux x86_64 | `Sion_Client-2.1.0-beta.5-x86_64.AppImage` | rendre exécutable, puis lancer |
| Android arm64 | `.apk` | s'installe par-dessus la 2.0 et les betas 2.1 |

Sion propose cette version dans sa bulle de mise à jour et dans
Paramètres → Mises à jour (« Installer et relancer »), si « Recevoir les
mises à jour expérimentales » est activé. Rien ne s'installe sans ce clic.

## Client ordinateur

### Liens d'invitation

- **Sion ouvre les liens `matrix:`, `sion:`, matrix.to et
  `https://join.sionchat.fr`.** Un salon ou un Espace déjà rejoint s'ouvre
  directement. Sinon, Découvrir s'ouvre avec le lien déjà rempli, et
  rejoindre demande toujours un clic.
- Un lien cliqué alors que Sion est ouvert arrive dans la fenêtre
  ouverte, sans lancer un second Sion.
- Un lien reçu avant la connexion, l'inscription ou la validation du
  compte attend jusqu'à sept jours, avec un avis sous le formulaire de
  connexion.
- Un lien vers une adresse de salon (`#salon:serveur`) est vérifié auprès du
  serveur, y compris quand c'est lui qui lance Sion. Un lien vers une
  bibliothèque de sons ouvre l'Espace qui la porte.
- L'installeur Windows enregistre `sion:`, et `matrix:` seulement si
  aucune autre application ne le gère déjà. L'AppImage déclare les deux.
- **Les liens de partage mènent à join.sionchat.fr** : la page montre un
  aperçu du salon, propose d'ouvrir Sion ou de le télécharger, puis les
  autres applications Matrix.

### Invitations à un Espace

- **Une invitation en attente se voit dans la barre des Espaces** : un
  anneau de couleur et une étiquette « Invitation » entourent l'Espace.
  L'icône saute avec une onde quand une invitation arrive et à chaque
  retour sur la fenêtre de Sion.
- **Un clic sur l'Espace ouvre la carte de l'invitation** : qui invite,
  la description, Accepter ou Refuser. Le clic droit propose « Voir
  l'invitation » au lieu de « Gérer l'Espace », et l'erreur qui
  s'affichait sous « Accepter » a disparu.
- Au survol, Sion nomme l'Espace et indique qu'une invitation attend.
- Chaque invitation est annoncée une seule fois par une notification
  système, qu'elle soit arrivée Sion ouvert ou fermé (Linux, voir les
  limites). Un clic sur la notification ouvre la carte.

### Gérer l'Espace

- Un Espace tout juste créé s'ouvre dans « Gérer l'Espace » sans rester
  sur « Opération en cours… » ni afficher l'erreur « InsufficientData ».
- Après une modification (bibliothèque de sons et de memes, rôles, nom…),
  la page montre le nouvel état sans qu'on ait à la rafraîchir.
- **« Inviter dans l'Espace » propose les personnes déjà rencontrées** :
  messages privés d'abord, puis salons et Espaces en commun, filtrés
  pendant la saisie. L'annuaire du serveur suit, et un identifiant Matrix
  complet s'invite tel quel.
- Les boutons de recherche de membres, dans l'Espace comme dans un salon,
  lancent bien la recherche.

### Mises à jour

- **Une nouvelle version s'annonce dans une bulle** à côté du bouton
  Téléchargements : version, canal, Installer, Nouveautés. Elle reste
  jusqu'à un choix, puis revient au lancement suivant, ou tout de suite
  pour une version plus récente.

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
- Les essais vocaux à plusieurs sur le nouveau client restent à élargir.
- Pas de version macOS.
