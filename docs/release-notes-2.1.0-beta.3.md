# Sion 2.1.0-beta.3

Troisième beta de la 2.1 : le client ordinateur gagne une connexion et une
inscription guidées, un assistant d'accueil, des Paramètres et une
Administration en fenêtres, et rejoint n'importe quel annuaire Matrix.

## Téléchargements

| Système | Fichier | Installation |
|---|---|---|
| Windows x64 | `Sion.Client_2.1.0-beta.3_x64-setup.exe` | installeur, sans droits administrateur |
| Linux x86_64 | `Sion_Client-2.1.0-beta.3-x86_64.AppImage` | rendre exécutable, puis lancer |
| Android arm64 | `.apk` | s'installe par-dessus la 2.0 et les betas 2.1 |

Sion propose cette version dans sa bannière de mise à jour et dans
Paramètres → Mises à jour (« Installer et relancer »), si « Recevoir les
mises à jour expérimentales » est activé. Rien ne s'installe sans ce clic.

## Client ordinateur

### Connexion et inscription

- **Connexion en écran partagé** : le serveur s'affiche avec son état
  (joignable, logiciel) et se change d'un clic.
- **Inscription en trois étapes** : le serveur est testé pendant la frappe,
  le token d'invitation n'est demandé que si le serveur l'exige et il est
  vérifié avant la suite ; l'identifiant montre l'adresse Matrix en direct.
  Un serveur fermé, injoignable ou qui exige un e-mail le dit clairement.
- **Compte en attente de validation** : un écran d'attente, revérifié
  chaque minute, s'affiche après l'inscription comme à la reconnexion.
- **Assistant d'accueil** après l'inscription : clé de récupération, profil
  avec bannière et aperçu en direct, puis trois façons de rejoindre des
  salons. Le nom choisi à l'inscription pré-remplit le profil.

### Salons et Espaces

- **Rejoindre par lien ou par identifiant**, parcourir l'annuaire de
  n'importe quel serveur Matrix et demander l'accès à un salon fermé. Les
  demandes en cours s'affichent avec un badge.
- Une invitation à un Espace s'affiche en carte compacte.

### Paramètres et profil

- **Paramètres dans une fenêtre**, avec la liste des rubriques et une
  recherche.
- **Panneau du compte et menu d'un membre en cartes de profil**, avec les
  actions rapides.
- Bannière de profil recadrée en 3:1 avant l'envoi ; le recadrage peut
  dézoomer jusqu'à l'image entière et garde la transparence des avatars,
  logos et bannières.
- Connexion du téléphone : le QR code et les étapes côte à côte.

### Administration (Continuwuity)

- **Fenêtre Administration** : vue d'ensemble du serveur, inscriptions en
  attente et tokens d'invitation, comptes et rôles (recherche, filtres
  Admins et Suspendus, promouvoir, suspendre, réactiver), salons et Espaces.
- Un admin peut retirer un autre admin d'un salon vocal ; expulser et
  bannir passent par une confirmation courte.

### Discussion

- **Code** : les blocs affichent leur langage et confirment la copie ; le
  code en ligne s'affiche en Sion Mono avec un fond entier.
- **Notes de version dans l'application** au lieu d'ouvrir GitHub.
- L'historique arrête de charger quand le serveur n'a rien de plus ancien.
- Débloquer quelqu'un met la liste à jour aussitôt.

### Voix et partage

- **Micro et casque retrouvés par leur nom** quand Windows change leur
  identifiant (pilote mis à jour, autre port USB, Bluetooth réappairé).
- Sous Windows, les pointeurs des spectateurs se placent sur le bon écran
  partagé.

### Interface

- Coins arrondis corrigés sur les fenêtres Paramètres et Administration et
  sur les cartes de thème.
- Une zone qui tient entière ne défile plus pour rien ; le menu utilisateur
  se place d'après sa taille réelle.

## Client ordinateur et Android

- **Aperçus de liens et médias partagés tenus hors du réseau local** : un
  lien ne peut plus faire interroger une adresse privée par Sion.
- La liste des personnes ignorées est lue localement au lieu d'être
  redemandée au serveur.
- Boards : une carte se supprime même quand l'analyse du board échoue, et
  ses fichiers ne sont supprimés que si son auteur les a envoyés.
- Le marqueur de départ d'un appel est borné par l'heure de son serveur.

## Limites connues

- Un compte validé après un redémarrage de Sion ne rouvre pas l'assistant
  d'accueil (clé de récupération) : elle reste à créer dans les Paramètres.
- Le nombre d'utilisateurs connectés n'est pas publié par Continuwuity : la
  tuile de l'Administration affiche « — ».
- Les essais vocaux à plusieurs sur le nouveau client restent à élargir.
- Pas de version macOS.
