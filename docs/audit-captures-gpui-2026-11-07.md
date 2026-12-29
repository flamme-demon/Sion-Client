# Audit des captures Tauri / GPUI du 7 novembre 2026

Répertoire fourni : `/home/flamme/Téléchargements/diffsiontaurivssiongpui/`.
16 fichiers inspectés. Les montages montrent GPUI à gauche, Tauri à droite ;
184133 est une capture Tauri seule, 184143 son pendant GPUI.
Les heures ci-dessous désignent le suffixe du fichier
`Capture d'écran_20261107_HHMMSS.png`.

État : constats et ordre de reprise, **corrections de ce nouvel audit non
encore réalisées**. Ces captures montrent la release du lot réglages et
commandes vocales, dont la construction optimisée s’est terminée en 34 min
27 s. La comparaison ne constitue pas une validation du comportement audio.

## 183330 — vue générale

- Le bandeau Membres indique six personnes mais les personnes/groupes ne
  sont pas visibles. Recherche sur une seconde ligne sur toute la largeur,
  au lieu de la recherche intégrée à l’en-tête et des groupes compacts.
- Rail : salon occupé représenté par un amas d’avatars ; Tauri garde
  l’icône du salon avec les petits avatars en dessous. Commande `#` du
  haut différente, bouton paramètres du bas mal placé/partiellement coupé.
- Titres Soundboard/Memeboard tronqués, compteurs et commandes de panneau
  répartis différemment. Icône de disposition en bas à droite différente.
- Bandeau des messages épinglés absent au-dessus du fil. Les liens restent
  du texte sans leurs aperçus enrichis. Images rendues en cartes de fichier.
- Accusés de lecture en noms et texte à gauche, contre petits avatars à
  droite sous le message. Séparateur de date différent.
- Fond animé et accent turquoise visibles côté Tauri, fond uni et bleu côté
  GPUI. Vérifier aussi la reprise des préférences : le Top des sons et le
  volume de memeboard ne sont pas identiques dans ces états (20/40 %).

## 183630 — avatars, image et menu de message

- Alignements avatar/nom/bulle et espacements différents ; double carte
  autour de l’image, grandes bandes vides et métadonnées permanentes.
- Menu GPUI étroit, entrées texte sans les icônes de la référence ; ordre,
  séparations, marges et couleur de suppression différents.
- « Sélectionner » et « Signaler aux administrateurs » ne figurent pas
  dans ce menu GPUI. Répondre/Réagir/Copier y sont proposés à leur place.
- Le lien en amont n’a pas sa carte d’aperçu et l’accusé reste textuel.

## 183720 — création d’un sondage

- Formulaire générique : une question, une zone Réponses multilignes et
  une option de votes masqués. La référence a une entrée par réponse,
  ajout d’option, sélecteurs d’emoji, réponses multiples et fin automatique.
- « Masquer les votes » ne remplace pas « Autoriser plusieurs réponses » :
  ce sont des fonctions différentes. Durée/échéance et choix multiple
  manquent au parcours GPUI montré.
- Espaces vides, bordures/fonds des champs, fermeture, boutons et texte
  Confirmer/Créer ne correspondent pas.

## 183748 — édition d’un son

- Labels Nom affiché et Emoji optionnel absents ; emoji dans une entrée
  texte au lieu du sélecteur avec suppression. Catégorie à compléter par
  les choix existants.
- Bouton Tester absent. Titre, libellé Volume du son, espaces entre
  contrôles et placement des actions différents.
- Bleu contre turquoise : distinguer le choix d’accent de la structure de
  l’éditeur. Les deux volumes affichent bien 100 % sur cette capture.

## 183831 — messages épinglés

- Titre Épinglés au lieu de Messages épinglés ; compteur et actions ne
  reprennent pas la même présentation.
- Dates absentes, noms sans la couleur de la référence, vignettes de média
  absentes. Extraits bruts avec marqueurs Markdown au lieu d’extraits
  lisibles bornés en hauteur.
- Marges, densité des lignes et emplacement du menu à trois points
  diffèrent. Prévoir le même clic pour retrouver le message.

Reprise du 9 novembre en dev : titre/compteur, dates FR/EN, auteur coloré,
vignettes serveur, marges et extraits sans balises repris d'après les sources
Tauri. Listes verticales et horizontales virtualisées ; 512 épinglés pour
11 lignes créées dans le profil fictif. Clic vers le message chargé avec
surlignage, ou lecture directe annulable et aperçu natif pour un événement
ancien. Markdown long défilant, images/galerie, vidéo, réponse et édition
de son propre message vérifiés par gestes privés. Les captures ont révélé
puis permis de corriger les paragraphes comprimés et un menu de message
sous-jacent recevant le clic droit. Les vidéos sans miniature serveur gardent
un emplacement avec triangle : extraction d'affiche encore à porter. La
comparaison sur le thème et les épinglés réels de l'utilisateur reste ouverte.

## 183938 — choix des salons d’un espace

- GPUI affiche Gérer l’espace ; Tauri affiche Choisir des salons. Ce sont
  deux parcours différents et le contenu du dialogue doit être séparé.
- Recherche, icône/description du salon, cases et état Déjà rejoint,
  compteur de sélection et actions Terminer/Rejoindre la sélection absents.
- GPUI propose Rejoindre pour toutes les lignes et inclut l’espace racine
  dans la liste ; cinq entrées à gauche, quatre salons à droite.
- Les actions d’administration de l’espace sont mélangées à ce parcours.
  Dimensions, hiérarchie et pied de dialogue différents.

## 184007 — vidéo, liens et image dans le fil

- Vidéo réduite à une carte de fichier et bouton Lire ; la référence a une
  zone vidéo avec aperçu, commande de lecture et légende/téléchargement.
- Liens YouTube sans miniature, titre ni auteur.
- Image trop grande, encadrée avec nom/MIME/taille/boutons ; la référence
  montre une vignette plus compacte directement dans la bulle.
- Arrondis, tailles de bulles et distances entre contenus différents. La
  capture ne permet pas de conclure sur la lecture ou la qualité du son.

## 184033 — deux images envoyées ensemble

- Deux messages/cartes distincts et métadonnées répétées dans GPUI, contre
  une mosaïque avec deux images et un horaire dans la référence.
- Regroupement des pièces jointes, rapports d’aspect et calcul des tailles
  à reprendre ; la solution ne consiste pas seulement à réduire la bulle.
- Contours imbriqués, hauteur totale, espace avatar/nom et rendu du message
  envoyé diffèrent ; accent bleu/turquoise et fond différents aussi.

## 184133 — référence du menu d’un participant

- Tauri montre nom/avatar/rôle, version et plateforme du client, latence,
  volume individuel, coupure locale du son, poke, salons communs et Ignorer.
- Sections de modération : kick, bannissement, rôles et administration du
  compte. Séparateurs, couleurs et disponibilité selon les droits sont à
  reprendre avec les fonctions correspondantes.
- Le survol vocal distingue visuellement sourdine/AFK et les participants.

## 184143 — menu obtenu dans GPUI au même endroit

- Le menu affiché contient Répondre, Réagir, Copier, Épingler, Modifier,
  Supprimer : il s’agit du menu d’un message, pas du participant visé.
- Le code de la carte de survol n’installe actuellement pas de menu de
  participant sur ses lignes. Reproduire le clic droit et empêcher qu’il
  ouvre le menu de la conversation située derrière la carte.
- Le problème concerne donc aussi la cible de l’interaction. Aucun des
  contrôles du menu participant de 184133 n’est montré ici.

## 184216 — emoji d’une réaction

- Grande modale centrée et fond assombri, contre petite fenêtre ancrée
  près du message dans Tauri.
- Emoji minuscules ; beaucoup de variantes monochromes/de remplacement.
  Catégories en boutons génériques, densité, recherche et récents différents.
- Réutiliser le rendu couleur déjà présent pour les réactions, en taille
  adaptée et avec une liste bornée/virtualisée.

## 184235 — emoji/GIF de la saisie

- Même grande modale générique côté GPUI ; la référence ouvre un panneau
  près de la saisie sans masquer tout le fil.
- Onglets Emoji/GIF, raccourcis récents et organisation des catégories de
  la référence non reproduits. Le parcours GIF manque dans ce sélecteur.
- Bouton d’ouverture et état actif sans le même fond ni la même taille.
  Distinguer insertion dans la saisie et réaction à un message.

## 184355 — transcription

- Onglets Direct/Historique absents sous cette forme. GPUI empile des
  commandes génériques modèle, compte-rendu et copie.
- L’action principale est étroite/grisée avec un autre libellé ; Tauri
  montre un bouton large coloré et l’explication du démarrage à deux.
- Hauteurs, marges, hiérarchie et organisation des sessions à reprendre.
  L’état désactivé ne prouve pas à lui seul une panne du moteur : modèle,
  connexion et état de transcription restent à vérifier.

## 185039 — Markdown et tableau

- Code en ligne sans les pastilles et la typographie monospace de la
  référence ; retour à la ligne et rythme des paragraphes différents.
- En-têtes de tableau : casse/poids/padding et bordures différents.
  Largeur des colonnes et retours des cellules non équivalents.
- Bandeau du message épinglé et bouton de retour aux derniers messages
  visibles seulement dans Tauri. Le bandeau des membres reste vide.

## 185156 — largeur du message long et défilement

- Le bloc occupe presque toute la largeur GPUI, alors que la référence
  conserve une bulle plus étroite avec une large zone de fond sur le côté.
- Limites de largeur des messages, du code et des tableaux à aligner ;
  revoir coupures et débordements sans réintroduire les superpositions.
- Bouton de retour aux derniers messages absent dans l’état GPUI montré.
  Fond, bandeau d’épinglé et membres restent différents.

## 185311 — légende du mème au-dessus des fenêtres

- GPUI affiche le nom flamme suivi d’un caractère mal rendu ; Tauri montre
  une identité Matrix plus longue/tronquée. Source du nom, police/gras et
  couverture des caractères diffèrent.
- Le mème apparaît bien comme fenêtre séparée dans les deux captures.
  Sa position peut différer normalement : le moteur la choisit au hasard.
  La capture ne permet pas de valider les clics traversants ni la synchro.

## Ordre de reprise

1. Mauvaise cible du clic droit vocal et membres invisibles en bandeau.
2. Sélecteurs emoji, éditeurs et menus de participants/messages.
3. Pièces jointes compactes, vidéo, mosaïques, aperçus de liens et accusés.
4. Épinglés, choix de salons, sondages et transcription.
5. Largeurs/Markdown, rail/commandes de disposition et légende du mème.

Conserver la virtualisation des membres/messages, le cache d’images borné
et les tests d’absence de superposition. Reproduire ces états dans les
fixtures avant de déclarer chaque capture corrigée. Vérifier séparément
l’alignement des préférences de thème, fonds, favoris et volumes.

## Corrections vérifiées depuis ce relevé

- **183330, 185039 — bandeau Membres :** recherche dans l’en-tête et cartes
  compactes virtualisées. Trois contrôles graphiques passent : bandes de
  100 px en haut et en bas, puis 1 500 membres avec recherche du dernier.
  Ces essais ne valident pas encore toutes les couleurs/dimensions des
  profils et n’effacent pas les autres écarts des deux captures.
- **184143 — cible du clic droit :** menu dédié au participant dans le
  survol vocal, les membres et la liste vocale. Les contrôles avec et sans
  droits confirment la bonne identité/le bon salon et l’absence du menu
  du message derrière.
- **184133 — menu participant, partiellement porté :** MP, poke privé,
  salons communs, blocage, volume individuel/coupure, rôles et modération
  raccordés. Persistance et gestes vérifiés. L’écoute réelle entre deux
  personnes, la vue de latence et les derniers détails visuels restent à
  confirmer/terminer.
- **Ajout utilisateur — Paramètres :** le bouton est désormais conservé
  après Sourdine pendant un appel. Ouverture vérifiée dans le rail connecté.
- **Ajout utilisateur — langue :** choix Système/Français/English,
  persistance, mise à jour immédiate, catalogues Tauri partagés et compléments
  natifs. 600 clés référencées contrôlées en FR/EN ; fenêtres anglaises
  inspectées et trois choix actionnés dans le menu réel. Les données des
  conversations ne sont pas traduites.

Les autres points des 16 captures restent ouverts. Ces corrections sont
en source sur `feat/gpui-interface` ; le paquet optimisé précédent reste
celui de `0bbc909` tant qu’une nouvelle construction n’a pas été livrée.

### Mise à jour du 9 novembre — images et menus

- **183630, 184007 — images seules :** grande carte de fichier et métadonnées
  permanentes retirées, vignette directe bornée à 300×200 avec les arrondis
  16 px Tauri. Petits originaux non agrandis, dimensions réservées avant
  décodage ; légendes sous le média. Ouverture de l'image depuis le clic droit
  raccordée à la visionneuse. Cinq formats/métadonnées à deux tailles de
  fenêtre et arrivée différée sans changement de hauteur passent sur fixtures.
- **183630 — menu, partiellement repris :** largeur native, icônes,
  séparateurs et suppression colorée pour les commandes déjà disponibles.
  Le menu sur image garde la bonne pièce jointe et son événement sans popup
  supplémentaire derrière. La sélection multiple et le signalement restent
  ouverts ; ce contrôle ne valide donc pas l'ensemble du menu Tauri.
- **184033 — mosaïque, suite du 9 novembre :** événements proches du même
  auteur regroupés selon les règles Tauri, par albums de dix au maximum.
  Rangées jointives de une à trois images, légende unique, arrondis externes,
  réactions/actions/lecteurs par image. Galerie ouverte à l'image cliquée,
  boutons/flèches, limites, zoom et fermeture raccordés. Chaque ID Matrix
  reste intact pour le menu, la réaction et l'accès depuis une réponse.
  Trois tailles de fenêtre, ajout/édition/suppression et ancrage après
  pagination vérifiés sur fixture ; la comparaison du vrai profil reste à faire.

Les essais de ce lot ont aussi corrigé le clic traversant d'un bouton/réaction
vers l'image placée dessous. Une galerie avec originaux HTTP locaux confirme
l'annulation au changement/à la fermeture et l'absence de remplacement par
une réponse périmée. Le décodage agrandissait les petits originaux jusqu'à la
limite du visualiseur (450×800 → 2304×4096) ; il conserve maintenant leurs
dimensions et ne réduit que les grandes images. Rapports et captures :
`sion-gpui/artifacts/albums-nov9`.

Preuves : `sion-gpui/artifacts/chat-images-nov9` et contrôles de régression
du chat. Le rendu complet sur le vrai compte/thème reste à comparer. Le
paquet release actuel est celui de `d6198e5`, reconstruit le 9 novembre
après-midi ; ces nouvelles modifications du chat sont en dev optimisé.
