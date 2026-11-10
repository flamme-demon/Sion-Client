# Suivi du portage GPUI

Mis à jour le 10 novembre 2026. Branche : `feat/gpui-interface`.

**Consigne de ressources actuelle : 4 cœurs maximum, 4 tâches Cargo**,
à la demande explicite de l'utilisateur après le redémarrage. Priorité
`nice 15`, mémoire `MemoryHigh=6G` / `MemoryMax=12G`, E/S `IOWeight=10`
conservées. Cette consigne remplace la limite d'un cœur des points historiques.

## Objectif demandé

Retrouver **le même design et la même modularité que le client Tauri** dans
une interface Rust GPUI, en conservant les moteurs Matrix, voix et médias.
Les modifications 2.0.3/Android présentes avant le chantier restent séparées
des commits GPUI. La production installée n'est pas remplacée.

Ce fichier est mis à jour à chaque étape importante, avec un point dans la
conversation. Une fonction écrite est distinguée d'une fonction compilée,
testée automatiquement ou essayée sur le compte réel.

## Où j'en suis

**Arrêt au terme du lot vidéo, demandé le 10 novembre.** Pièces jointes
avant envoi, collage/dépôt et import vidéo par URL sont raccordés en dev.
**22 parcours graphiques passés par groupes ; 103 tests GPUI réussis et
3 ignorés, 28 tests du moteur de processus réussis et 1 ignoré, 819 clés
FR/EN contrôlées.** Le cœur Matrix avait passé ses 171 tests au lot précédent.
Le binaire dev est à jour ; aucune nouvelle release. Aucun de mes builds ou
contrôles ne reste actif. L’application réelle de l’utilisateur n’est pas
arrêtée ou relancée.

Prochaine tâche à reprendre : panneau visuel du dépôt, puis sondages et
leurs résultats. Reste détaillé dans [parite-gpui.md](parite-gpui.md).
Les essais serveur/sites, Windows/Wayland et GPU réels restent distincts de
ces validations privées. Détail des lots et commandes ci-dessous.

**Lot pièces jointes vérifié en dev le 10 novembre après `a8313ba`.**
Consigne initiale : poursuivre sans s’arrêter, l’utilisateur relançant lui-même
son dev ; remplacée ensuite par l’arrêt au terme du lot vidéo ci-dessus. Ne pas démarrer sa fenêtre réelle. Références Tauri `ChatInput`,
`FilePreview`, `DropZone`, gestion des fichiers et préparation vidéo relues.
File par salon et utilisateur, métadonnées/chemins persistés, aperçu image
borné, retrait, vérification après modification du fichier, légende sur le
premier fichier et reprise après erreur raccordés en source. Les octets ne
sont lus qu'au moment de l'envoi, un fichier à la fois ; transaction Matrix
stable par fichier pour éviter les doublons lors d'une reprise. Préparation
des métadonnées hors du fil UI et limitée à deux tâches. Cache de 40 petites
miniatures au maximum ; octets d'image collée stockés avant toute attente de
réseau/décodage. Déconnexion/fermeture annulent les lots en attente ; chaque
envoi vérifie le compte, l'original et sa taille sur le descripteur ouvert.

Compilation dev réussie ; les deux parcours graphiques FR/EN
passent. Sélection sans envoi, légende, reprises partielles, nouveaux textes/
fichiers saisis pendant l'attente, réponses périmées, source manquante,
dossier/taille, collage image et texte, trois MIME de fichiers KDE/GNOME
depuis une source X11 externe, dépôt via le vrai chemin d'événement GPUI,
lecture seule/fenêtre modale, changements de salon/compte, relecture des
brouillons persistés et 20 fichiers à 950/800 px contrôlés. Captures :
`sion-gpui/artifacts/composer-nov10`. Un débordement de la miniature sur le
nom a été corrigé après inspection. Windows CF_HDROP conserve maintenant
les chemins séparément dans les métadonnées, à vérifier sur Windows réel ;
la branche Wayland compile mais n'a pas été essayée sur le bureau réel.
Contrôle commun : **20 scénarios graphiques réussis, 92 tests Rust réussis
et 2 ignorés, 791 clés FR/EN vérifiées ; 171 tests du cœur Matrix réussis.**
Les métadonnées et l’affiche d’une vidéo locale sont aussi contrôlées. Le
test d’annulation a révélé une course à l’acquisition du créneau de lecture
d’un ancien message : contrôle ajouté avant l’I/O et avant publication,
test renforcé à 100 annulations. Dernier collage de 21 fichiers vérifié :
20 conservés, surplus signalé, aucun collage accidentel de leurs URI.
Limites actuelles : 20 fichiers par salon/utilisateur, 512 Mio maximum par
fichier (ou limite serveur si inférieure), pas de pourcentage d’envoi. Le
dépôt est signalé par le contour ; le grand panneau de dépôt Tauri reste à
reprendre. Aucun envoi réel ni essai Windows/Wayland réel effectué.
Quatre CPU et limites mémoire conservés. Binaire dev à jour, aucune release.
**Import vidéo par URL raccordé en dev le 10 novembre, après `c652f2f`.**
Fenêtre de 500 px au style `ExternalVideoImport`, résolutions/codecs/tailles,
qualité sélectionnée selon la limite, tailles inconnues conservées comme
inconnues, extrait exigé au-delà de cinq minutes et bornes vérifiées dans la
source. Aucun plafond de 10/20 secondes des boards appliqué. Le résultat
rejoint le brouillon avec une affiche native ; aucun envoi automatique.
Fichier conservé sans conversion s’il tient réellement ; sinon budget de
débit tiré de sa durée réelle et candidats d’encodage Tauri partagés. Essais
matériels bornés/annulables, repli logiciel à quatre travailleurs. Matériel
systématiquement exclu des tests privés. Téléchargement/conversion à délai
borné ; travail temporaire privé nettoyé même si le résultat arrive trop tard.
Une fermeture, nouvelle URL, perte de droits, changement de salon/compte ou
déconnexion écarte le résultat ; les opérations médias sont annulées avec
leurs descendants. Le petit contrôle de version est séparé du créneau
média et limité à cinq secondes. Installer yt-dlp utilise l’installeur privé
existant, sans modifier le binaire du système.

Les deux parcours FR/EN passent : trois tailles de fenêtre, résolution,
extrait de 35 secondes, erreur/reprise, changement d’URL pendant analyse,
fermeture pendant téléchargement, changement de salon/compte, descendants
arrêtés, fichiers supprimés et absence d’envoi. Octets d’une vidéo qui tient
comparés à l’original ; affiche native/dimensions vérifiées. Test réel de
compression d’une vidéo synthétique : fichier sous la limite, lisible, même
durée et mêmes dimensions. **103 tests GPUI réussis, 3 ignorés ; 28 tests du
moteur de processus réussis, 1 ignoré.** Captures/rapports :
`sion-gpui/artifacts/video-import-nov10`. **Les 22 parcours du contrôle
commun passent par groupes après correction du harnais ; les 103 tests GPUI
et les 819 clés FR/EN passent sur le code final.** Les dix premiers parcours
(images, albums, épinglés et composition) ont passé avant le dernier ajustement
de géométrie du test vidéo ; ses deux parcours ont été relancés avec succès,
puis les dix restants (historique/Markdown, lecteur, vocal simulé, visionneuse
et réactions). Les journaux et `verification-summary.json` conservent cette
séquence, y compris le premier échec du harnais. Commande commune :
`bash build-scripts/verify-gpui-chat-appearance.sh` ; variante
`--video-import-only` pour les deux nouveaux parcours seulement.
Le harnais graphique a été corrigé : attente de la géométrie publiée après
redessin ; contrôle des lignes effectivement peintes dans la zone visible
pour les épinglés, au lieu de supposer qu’un indice AST désigne un paragraphe.
Les captures des fenêtres vidéo et des épinglés longs ont été inspectées.

[Options yt-dlp officielles](https://github.com/yt-dlp/yt-dlp) consultées pour
les modèles de progression et les arguments FFmpeg du téléchargeur et des
post-traitements. Limites locales : téléchargement source plafonné à 2 Go ;
délais d’analyse 60 s, téléchargement et tentative d’encodage 30 min chacun.
Les sites réels, leur authentification, l’encodeur du GPU réel, l’installation
GitHub depuis cette fenêtre et Windows/Wayland réels restent à essayer.
Ne pas présenter les tests hors ligne comme une validation de ces parcours.

**Point de reprise demandé par l’utilisateur : finir ce lot, noter, puis
s’arrêter.** Ne pas commencer un autre lot. Prochain travail : panneau de
dépôt visuel Tauri (pointillés, arrondis et textes) ; les dépôts eux-mêmes
fonctionnent déjà. Ensuite sondages (2–12 réponses, emoji, choix multiples,
échéance et résultats), sélection/signalement, autres écarts de menus/édition
et comparaison sur le vrai thème. Pour les sondages, le rendu GPUI actuel
compte à tort `votes[answer_id]` alors que le cœur indexe les votes par
utilisateur ; il faudra corriger le calcul, la rétractation et les sélections
multiples avec le formulaire. Tous les autres points restent suivis dans
`docs/parite-gpui.md`. Binaire dev à jour ; aucune nouvelle release.

**Lot épinglés vérifié en dev le 9 novembre, après `d5c1411`.** Références
Tauri `PinnedListPanel`, `TextPanel.css`, `plainPreview`, `ApercuMessage` et
`allerAuMessage` relues. Dates FR/EN, auteur coloré, vignettes serveur,
extraits lisibles sur deux lignes et listes verticales/horizontales
virtualisées repris. Le Markdown de l'extrait est analysé une seule fois,
à la première apparition de la carte, sur une entrée bornée. La fixture de
512 épinglés crée 11 lignes à l'ouverture ; molette horizontale vérifiée.
Le clic retrouve le message chargé avec un surlignage temporaire, ou lit
directement l'ancien événement avec le cœur Matrix, sans remonter le fil.
Requêtes annulables et réponses filtrées par requête/salon/événement.
L'aperçu partage le rendu du chat : Markdown, images/galerie, vidéo intégrée,
réponse et édition de son propre message. Hauteur naturelle pour un texte
court, défilement pour un texte long, commandes accessibles. Les captures
ont révélé puis permis de corriger les paragraphes comprimés et le clic
droit reçu aussi par le menu d'un message sous-jacent. La citation conserve
un extrait lisible même si le message reste hors du fil chargé.

**Contrôle commun réussi : 18 scénarios graphiques privés, 87 tests Rust
réussis et 2 ignorés, 784 clés FR/EN contrôlées.** Les nouveaux parcours
contrôlent les noms longs, deux orientations, trois tailles de fenêtre,
erreur/reprise, absence d'événement, fermeture/changement de salon et
réponses tardives, citation/édition et arrêt du lecteur à la fermeture.
Un contrôle des pixels complète la géométrie pour les paragraphes longs.
Les tests backend confirment l'annulation avant lecture et le regroupement
de 100 actualisations en deux lectures, sans perdre une modification reçue
pendant la première. Régressions des images, albums, galerie asynchrone,
Markdown/fichiers, historique, lecteur, vocal simulé et réactions réussies.
Toujours 0 rendu pour 100 mises à jour d'un autre salon dans ce contrôle.

Captures et rapports : `sion-gpui/artifacts/pins-nov9`. Commande commune :
`bash build-scripts/verify-gpui-chat-appearance.sh` ; variante `--pins-only`
pour les cinq parcours d'épinglés seuls. Profil fictif, Vulkan logiciel,
aucun compte réel ni audio réel. Quatre CPU et limites mémoire conservés.
**Binaire dev à jour ; aucune nouvelle release.** Restent les affiches vidéo
quand le serveur n'a pas fourni de miniature et la comparaison sur le profil
réel. Ne pas annoncer la parité complète de la migration.

**Reprise après changement des permissions :** accès complet et politique
`never` effectifs dans la nouvelle session ; les commandes ne nécessitent
plus d'approbation manuelle. Le lot images/menus ci-dessous est enregistré
dans `aeb783c`, toujours sur `feat/gpui-interface`.

**Lot mosaïques et galerie vérifié en dev le 9 novembre.** Règles Tauri reprises : même auteur,
écarts de temps bornés, séparation des légendes/réponses/éditions/jours et
limite de dix images. Le fil garde chaque événement Matrix ; la liste native
utilise des rangées d'albums avec accès à un événement intérieur et ancrage
par identité. Disposition de une à trois images par rangée, actions/réactions
par image, galerie boutons/flèches avec limites et zoom raccordés.
Le contrôle commun complet réussit : **13 scénarios graphiques privés,
83 tests Rust réussis, 2 ignorés, 777 clés FR/EN vérifiées**. Les trois tests
de regroupement/disposition couvrent notamment 1 500 images. Les parcours
réels de l'interface contrôlent 1440×900, 950×650 et 800×650, la bonne cible du
menu/réaction, les limites et le zoom de la galerie, les ajouts/éditions/retraits,
la fermeture d'une image supprimée et l'ancrage après pagination.
Les essais ont corrigé un clic traversant des commandes de réaction vers
l'image sans bloquer la molette. Le test des vrais originaux a révélé que `thumbnail`
agrandissait une image 450×800 en 2304×4096 au décodage : correction dans
`media::decode_image` pour conserver les petits originaux et réduire seulement
les grandes images, avec un test PNG réussi. Dans ce cas le tampon de pixels
passe d'environ 36 Mio à 1,37 Mio ; le gain global du client réel reste à mesurer.
Un serveur HTTP local confirme le vrai décodage de l'original 450×800, le
changement pendant le chargement, le refus d'une réponse périmée et la fermeture
sans réouverture. Les originaux voisins ne sont pas préchargés par la galerie.
Régressions réussies : images différées, fichiers/Markdown, historique
(0 rendu pour 100 mises à jour d'un autre salon), vidéo intégrée, débordements,
participants vocaux simulés, trois formats de visionneuse et réaction ancrée.

Captures/rapports : `sion-gpui/artifacts/albums-nov9`. Commande de vérification :
`bash build-scripts/verify-gpui-chat-appearance.sh` (inclut les tests Rust),
ou `--albums-only` pour les deux parcours d'albums seuls. Une fermeture
inattendue d'une fixture historique avant dessin n'a produit ni coredump ni
dépassement de mémoire ; elle n'a pas été reproduite seule ou en série. Le
harnais affiche désormais le code de sortie et relâche Ctrl+Q sur son seul
Xvfb après fermeture ; la séquence complète finale passe. Cause initiale non
confirmée. Limites quatre CPU et priorité réduite conservées. Tous ces essais
utilisent un profil fictif et Vulkan logiciel, sans compte serveur réel ni
audio réel. **Binaire dev à jour ; pas de nouvelle release pour ce lot.**

**Lot images et menus du chat repris le 9 novembre après l'administration.**
Les images quittent les grandes cartes de fichier : vignettes directes bornées
à 300×200, petits originaux non agrandis, proportions déclarées conservées,
boîte stable si les dimensions Matrix manquent ou sont invalides. Arrondis
16 px et légendes sous le média. Le clic droit garde un seul menu, l'identité
du message et la pièce jointe exacte ; ouvrir/enregistrer l'image restent
accessibles. Les commandes existantes ont leurs icônes, séparateurs et une
suppression teintée d'erreur. Sélection multiple et signalement restent à
porter ; aucune entrée factice ne les remplace. Les albums et la galerie
ont depuis été repris dans le lot présenté en tête.

Compilation dev optimisée réussie (42,40 s pour la fixture ajoutée). Parcours
graphique privé réussi pour cinq cas (paysage, portrait, petit original,
dimensions absentes et invalides) à 1440×900 et 950×650 : dimensions,
non-chevauchement, légende et ouverture depuis le vrai menu contrôlés.
Régressions réussies : arrivée différée des images sans changement de hauteur,
défilement et entrée vocale simulée, fichiers/Markdown/réaction couleur,
ancrage d'historique et vidéo intégrée. Pour 100 mises à jour d'un autre salon,
0 rendu principal observé. 775 clés FR/EN vérifiées. Ce sont des profils
fictifs sous Xvfb/Vulkan logiciel, sans compte serveur ni audio réel.
Captures : `sion-gpui/artifacts/chat-images-nov9`. Contrôle reproductible :
`bash build-scripts/verify-gpui-chat-appearance.sh` ; variante `--images-only`
pour les seuls détails de rendu. Dernier ajustement des arrondis recompilé et
revérifié, captures du menu après son premier dessin et du rendu inspectées ;
pas de nouvelle release pour ce lot.

**Point de reprise :** administration enregistrée dans `2912944` sur
`feat/gpui-interface`, images/menus dans `aeb783c`, mosaïques/galerie dans
`d5c1411`, puis le lot épinglés vérifié ci-dessus. Les modifications Tauri/Android et les brouillons d'autres
travaux restent séparés. Aucun build ni contrôle graphique ne tourne à la
fin de cette étape ; le binaire dev `src-tauri/target/debug/sion-gpui` est à jour.
Suite conservée : composition des pièces jointes par brouillon/salon, aperçu,
retrait et reprises après erreur, puis collage/dépôt et yt-dlp ; sélection/
signalement, affiches vidéo sans miniature, sondages, choix des salons,
éditeurs/découpe et essais réels restent ouverts dans `parite-gpui.md`.

**Lot administration vérifié le 9 novembre après reprise.** Le panneau natif
de 280 px reprend les trois actions, les admissions et les cartes de statistiques
Tauri. Boutons gris alignés à gauche, groupes de salons dans l'ordre Tauri,
couleurs des actions destructrices et formulaires ajustés au contenu. Les choix
texte/vocal, public/invitation et clair/chiffré sont explicites et contrastés ;
le panneau reste sous les dialogues. Les réponses d'administration sont des
textes/statistiques lisibles et les chargements restent indépendants.

**79 tests GPUI réussis, 2 ignorés ; 774 clés FR/EN vérifiées.** Deux parcours
graphiques privés passent : 8 comptes et **1 512 comptes avec 9 lignes rendues**.
Création serveur (sans hériter du salon/espace), permission, recherche, MP
protégés, confirmation/annulation de blocage, redimensionnement, échec/reprise,
réponse périmée d'un espace et révocation des droits contrôlés. Régressions des
accès admin/non-admin, mode réduit et lecteur vidéo intégrés réussies aussi.
Captures et rapports : `sion-gpui/artifacts/admin-nov9`. Script commun :
`bash build-scripts/verify-gpui-admin.sh`, avec les mêmes limites de ressources.
Seuls des profils fictifs et du Vulkan logiciel sont utilisés ; aucun compte
réel ni mutation du serveur n'est employé pour ces contrôles. Les droits,
comptes/statistiques et actions du serveur réel restent à essayer.
**Disponible en dev optimisé, pas encore reconstruit en release pour ce lot.**

**Liste de l'utilisateur conservée :** le lot admin ne ferme pas le reste de
`parite-gpui.md` et des 16 comparaisons. Suite : présentation des médias et
menus du chat, composition des pièces jointes puis collage/dépôt et yt-dlp ;
édition/découpe des sons et mèmes, raccourcis individuels, sondages, épinglés,
choix des salons, modularité et essais réels vocal/performance restent ouverts.

**Reprise du 9 novembre après validation du dev : administration et suite de la migration.**
L'utilisateur indique que l'autre agent n'intervient plus sur l'administration ;
je reprends ce périmètre. Référence relue : `AdminPanel`, `AdminActions`,
`PendingUsers`, `AdminStats`, `GestionSalonsServeur` et leurs traductions Tauri.
Objectif du lot : panneau latéral 280 px, trois actions Sion, admissions et
statistiques lisibles ; dialogues création/permissions/gestion des salons,
recherche et listes virtualisées. Chargements indépendants, annulation des
lectures périmées et actualisation du bon espace. Le brouillon incompatible
est copié dans `/tmp/sion-admin-menu-other-agent-draft.rs` avant réécriture.
Le lot a depuis été vérifié en dev optimisé, voir le bilan en tête. Il n'est
pas reconstruit en release. Voir aussi le point de reprise détaillé dans
[reprise-admin-gpui-2026-11-09.md](reprise-admin-gpui-2026-11-09.md).
Pièces jointes,
collage/dépôt, yt-dlp et les autres écarts du tableau restent ensuite ouverts.

**Release demandée le 9 novembre vers 15 h 35 locale : reconstruite et vérifiée.**
Le lot applicatif `d6198e5` était compilé en développement, mais le binaire
optimisé et l'archive du dossier indiqué à l'utilisateur dataient encore de
la matinée. Construction `--release --build-only` réussie en **10 min 14**
sous quatre cœurs, sans ouvrir ni arrêter son application. Binaire mis à jour
vers **15 h 45 locale** : `sion-gpui/target-release/release/sion-gpui`.
Archive `dist/gpui/sion-gpui-linux-x86_64.tar.gz` régénérée vers **15 h 49** ;
empreinte, dépendances, ABI et démarrage/fermeture sur profil vide déplacé
réussis sous Xvfb/Vulkan logiciel. Même batterie codecs/pixels/PCM réussie
avec le module optimisé, y compris recherches à la dernière milliseconde.
Rapports dans `artifacts/release` et `artifacts/inline-video-nov9/release-module`.
L'utilisateur peut tester immédiatement le binaire de développement à jour :
`src-tauri/target/debug/sion-gpui`. Lui communiquer les deux chemins : le dev
sert aux retours fonctionnels rapides, la release aux mesures de fluidité et
mémoire. Aucune fermeture n'est nécessaire pendant la compilation ; fermer
puis relancer est nécessaire pour basculer l'instance vers le nouveau binaire.

**Mode dev utilisable demandé pendant cette compilation :** profil ajusté dans
`sion-gpui/Cargo.toml` : Sion au niveau d'optimisation 1 avec compilation
incrémentale, dépendances au niveau 2, audio natif conservé au niveau 3,
LTO explicitement désactivée (`"off"`). Le lanceur et le chemin dev
restent les mêmes. **Première construction réussie en 17 min 41**, après la
release et ses contrôles pour ne pas cumuler deux tâches lourdes. **Petite
reconstruction réelle réussie en 7,59 s** après ajout d'une ligne « mode
développement » au journal de démarrage, uniquement dans ce profil. Ce temps
couvre cette petite retouche, pas toutes les modifications possibles de
l'interface. **75 tests réussis, 2 ignorés**, binaire de test construit en
1 min 37 avec les dépendances en cache. Deux parcours graphiques isolés du
lecteur réussis à nouveau, moteur intégré et repli externe, sur le binaire
dev optimisé. Sa fluidité réelle sur le bureau de l'utilisateur reste à
confirmer. Logs de construction/validation :
`/tmp/sion-gpui-dev-optimized-build.log`, `/tmp/sion-gpui-dev-warm-build.log`,
`/tmp/sion-gpui-dev-optimized-validation.log`.

**Suite du 9 novembre : lecteur directement dans le message vérifié en développement.**
Vidéo réservée dans la bulle avant téléchargement, texture réutilisée, session
indépendante du popup, annulation du chargement et arrêt au changement de salon
ou retrait du fichier. Pause, déplacement validé à la fin du glissement,
aperçu silencieux au survol, volume/sourdine persistants, plein écran et
mini-lecteur 320×280 raccordés. Commandes compactes reprises sur la géométrie
du lecteur natif Tauri ; espaces et lettres restent disponibles dans la saisie.

Deux parcours Xvfb/Lavapipe passent, moteur intégré et repli externe : images
animées, hauteur fixe, absence de chevauchement, recherche en pause jusqu'à
la dernière image, fin/relecture, aperçu, volume, plein écran/Échap, petite
fenêtre/panneau étroit, mini et arrêt. Erreurs de chargement/décodage et réponses
tardives après fermeture vérifiées. Un lecteur périmé reste initialement
en pause et est libéré ; le volume initial est appliqué avant toute sortie.
**75 tests GPUI réussis, 2 ignorés**, et compilation sans fonctionnalités par
défaut réussie. Course entre annulation et réveil du cache corrigée en donnant
priorité à l'annulation. Comparaisons codecs/PCM conservées ; deux contrôles
supplémentaires couvrent la dernière milliseconde H.264 et une vidéo à 1 image/s.
Rapports/captures : `artifacts/inline-video-nov9` et `artifacts/video-native`.
Régressions après le changement de largeur du chat : documents/code/réactions,
ancre d'historique, messages longs aux trois tailles et participants du vocal
réussis. Le test de redimensionnement attend maintenant une mesure complète
et stable, plutôt qu'une pause fixe qui pouvait lire le prépaint intermédiaire.
L'atlas reste borné après trois nouvelles séries de 2 000 images : un transfert
de 3,52 Mio, puis zéro après suppression.
**Reconstruit en release `d6198e5` après ces contrôles**, voir le point de
reprise en tête. Son réel en appel et plein écran
Wayland/KDE restent à essayer. Les pièces jointes préparées et l'import
yt-dlp restent les lots suivants.

**Coédition admin :** à la demande de l'utilisateur, `navigation.rs` est réparé
après l'intégration partielle d'un autre agent. Les appels `AdminMenu` cassés
sont retirés ; le contrôle admin existant est restauré et la compilation passe.
Le brouillon `admin_menu.rs` de cet agent est préservé, sans raccordement :
il emploie encore des API absentes de GPUI 0.2.2 (`ViewContext`, `h3`, etc.).
Cela ne constituait pas la livraison du nouveau menu. L'utilisateur a depuis
retiré ce périmètre à l'autre agent ; la reprise est décrite en tête.

**Incident prioritaire du 9 novembre, 9 h 45 locale :** après presque douze
heures de release, Sion signale une perte du périphérique Vulkan ; le noyau
AMD indique un manque de mémoire pour soumettre des commandes et KWin perd
également son contexte graphique. Les avertissements Cargo ne sont pas la
cause. Un défaut d'accumulation des transferts vidéo est identifié dans notre
extension d'atlas : chaque mise à jour réserve du staging GPU immédiatement,
même si aucun dessin ne vient vider la file (fenêtre masquée/minimisée).
**Défaut reproduit, correction graphique vérifiée sur Xvfb/Vulkan logiciel :**
ancien atlas, 64 images sans dessin → 64 tampons / **225 Mio** ; corrigé,
trois séquences de 2 000 images → **un tampon / 3,52 Mio** chacune, puis zéro
transfert en attente après suppression. Nombre de textures et de clés constant,
derniers pixels affichés et reprise/fermeture normales contrôlés. Aucun client
réel relancé ni réglage KDE modifié. Le lien causal exclusif avec l'incident
nocturne n'est pas établi faute de mesures mémoire avant la panne, mais Sion
reste le suspect principal et cette accumulation est bien un bug de Sion.
Relevé RSS et compteurs DRM propres au processus ajouté chaque minute au fichier
privé rotatif, sans flot de console ; valeurs globales des cartes séparées.
**73 tests GPUI réussis, 2 ignorés**, dont l'analyse des compteurs mémoire.
**Release applicative `006e599` reconstruite en 12 min 38**, sous quatre cœurs.
Module optimisé : mêmes contrôles pixels/PCM, cadence originale et GIF variable
réussis dans l'hôte GPUI/LiveKit. Archive déplacée, dépendances/ABI/empreinte
vérifiées, ouverture/fermeture sur profil vide réussies en rendu logiciel privé.
Paquet `dist/gpui/sion-gpui-linux-x86_64.tar.gz` : **81,9 Mio**, sans dépendance
WebView ; module et entrée de cadence des mèmes présents. L'archive est préparée
avec son rapport d'incident. L'essai nocturne sur AMD réel reste à confirmer.
Voir [le rapport d'incident](incident-gpu-gpui-2026-11-09.md).
**Mèmes raccordés au moteur intégré et contrôlés en développement.** Quatre
cas X11 privés passent : vidéo avec PCM compté, annulation à 1,2 s, GIF transparent
et GIF lent (600/800 ms), cadre et clics traversants, animation/fondus/fermeture.
`native: true` et aucun processus FFmpeg/ffprobe enfant pour ces quatre cas.
Même série réussie en repli externe. Redimensionnement natif fait une seule fois,
cadence originale, file d'une image, annulation et limite de trois conservées.
Bibliothèque Tauri compilée avec le cadre partagé. Aucun essai de son réel ni
de Wayland sur le bureau utilisateur. À l'issue de ce lot mèmes, le lecteur
dans le canal restait ouvert ; ses contrôles suivants sont décrits en tête.
yt-dlp, collage/dépôt et le reste de l'inventaire restent ouverts.

**Point de départ du lot lecteur, réalisé en développement ci-dessus.** Référence relue sur le tag
`v2.0.2`, sans modifier le composant React 2.0.3 de l'utilisateur. Prévoir la
vignette et sa place avant téléchargement (hauteur stable de la liste virtuelle),
un propriétaire de lecture distinct du popup avec annulation des requêtes
périmées/changement de salon, et volume initial appliqué avant toute sortie
audio. Reprendre les commandes pause/temps/déplacement/volume, aperçu de position,
plein écran et mini-lecteur 320×280 quand le message quitte la vue. La texture
doit utiliser l'atlas corrigé. Tester les gestes et la géométrie sur fixture
isolée avant de qualifier le parcours de livré. **Ce lecteur est désormais
compilé dans la release `d6198e5`** ; les gestes sont vérifiés en développement
et le paquet optimisé démarre sur profil vide, sans validation du son en appel.

**Lot du 9 novembre : accès admin, fonds et actifs IA repris.** Boutons dans
l'en-tête et le rail, état des droits chargé dès la connexion, puis actualisé
sur les événements pertinents ; salon admin gardé hors de l'espace courant,
y compris quand classé comme MP avec le robot. Les profils des autres membres
ne relisent pas l'administration, et l'abonnement est arrêté/attendu avant la
libération des magasins SDK. **171 tests Matrix réussis.**

La carte des sept fonds actifs conserve ses grilles 3×3 et sa hauteur réelle,
sans compresser les lignes. Les vues Canal/Avancé/Modèles partagent les états
Vérification/En cours/Télécharger/Supprimer. Les chemins ASR et audio.cpp
personnalisés sont pris en compte ; la sélection du même preset ne les efface
plus. Suppression des actifs effectivement détectés ; confirmation explicite
du chemin partagé ou extérieur, et protection des cibles de liens symboliques.
Les moteurs et le modèle de résumé peuvent être supprimés séparément.

**72 tests GPUI réussis, 2 ignorés ; 740 clés référencées FR/EN vérifiées.**
Cinq parcours graphiques isolés réussis : admin/non-admin, changement d'espace
et réduit, sept fonds actifs (1440×900 et 950×650), modèles en attente et
installés, confirmation/annulation et commandes simulées. La suppression réelle
est testée seulement sur les fichiers temporaires des tests natifs, jamais sur
les modèles de l'utilisateur. Captures dans `artifacts/remainder-nov9`.
Le rendu du panneau d'administration complet reste à rapprocher de Tauri ;
ces contrôles valident ses accès, pas tous ses formulaires ni les droits sur
le serveur réel. Les tâches lourdes sont restées limitées à quatre cœurs.

**Périmètre du lot vidéo initial `962239a` :** fonds et lecteur flottant
existant uniquement. L'overlay des mèmes et le lecteur du message sont raccordés
le 9 novembre, avec contrôles isolés détaillés ci-dessus. Le lecteur du message
est inclus dans la release `d6198e5` reconstruite l'après-midi ; ne pas
présenter le lot moteur initial comme sa livraison.
Les imports yt-dlp, collage/dépôt et autres parcours restent également ouverts.

**Lecture vidéo intégrée raccordée et vérifiée en développement.** Le conflit FFmpeg/LiveKit est reproduit
dans le vrai binaire (avformat/avcodec 62 contre SDK 63, avutil 60 contre 61,
zéro protocole d'entrée). Le module `crates/sion-video`, chargé localement avec
liaison profonde des symboles, le résout sans processus de décodage séparé.
H.264, HEVC, VP9, AV1, FFV1 : pixels BGRA identiques à la référence FFmpeg ;
déplacement à 500 ms, flou, rotations 90/180/270°, boucles/arrêt du callback
réussis. Les boucles de sept images gardent les mêmes pixels et cadence que
FFmpeg continu, sans arrondi cumulatif. PCM AAC converti en stéréo 48 kHz
identique à la référence, depuis le début et après déplacement. Piste audio
décalée de 250 ms : silence initial conservé au début et après déplacement.
Ces essais n'ouvrent ni session, ni fenêtre, ni périphérique audio. Rapports dans
`sion-gpui/artifacts/video-native`. La reconstruction du 9 novembre est décrite
en tête de ce suivi ; aucune mesure de performance sur le GPU réel n'est annoncée.

Le lecteur est raccordé dans le code GPUI, avec la file audio existante et une
seule image de présentation. Le lanceur construit le module avant l'application
sous les mêmes limites de ressources ; le lecteur externe reste disponible si
le module manque/est incompatible, et via `SION_GPUI_VIDEO_BACKEND=process`.
GPUI 0.2.2 est conservé localement avec une petite extension de mise à jour des
textures Blade, afin de garder l'allocation pendant la lecture. Contrôle des
pixels affichés et du fond visible sans focus réussi sur affichage logiciel
isolé. **69 tests GPUI réussis, 2 ignorés** ; compilation minimale réussie.
Mesure finale de développement : **340,7 → 283,6 Mio PSS** pour l'arbre de
processus et **111,3 → 107,2 % CPU** (100 % = un cœur), sur une source 1080p30
réduite en fond 576p12. Deux passes donnent 56–57 Mio de moins et 4–7 % de CPU
de moins. Module optimisé compilé (541 Kio hors dépendances) et mêmes contrôles
pixels/PCM réussis dans l'hôte GPUI/LiveKit ; application complète à reconstruire
en release. Rendu logiciel, aucune mesure GPU réel/release ni essai
vocal réel : ne pas présenter ces valeurs comme celles du client au repos.
Protocole, résultats et limites détaillés dans `video-gpui.md`.

**Nouveaux retours utilisateur : inventaire encore incomplet.** Salon admin
et bouton de gestion serveur absents ; carte « Fonds des panneaux » et états
Télécharger/Supprimer à reprendre malgré les fixtures précédentes. Ajouter le
lecteur vidéo du chat, l'import vidéo externe complet par yt-dlp et le collage/
dépôt de documents/images avec préparation avant envoi. Ces huit parcours
(performance vidéo incluse) sont détaillés en tête des lots de
`parite-gpui.md`, avec état réel, références et critères de validation.

**Lot Avancé vérifié après redémarrage.** Cartes dans l'ordre Tauri, diagnostic
local temporaire/export ZIP, chemins éditables (bouton/Entrée), versions des
outils, installation yt-dlp et purge du cache de lecture raccordés. **69 tests
GPUI réussis, 2 ignorés ; 745 clés FR/EN vérifiées.** Gestes Avancé/Paramètres
et fond animé sans focus réussis sur affichage isolé ; compilation minimale
et contrôle de la bibliothèque Tauri réussis.

Le flot de traces graphiques signalé par capture est corrigé dans les sources
et le binaire de développement : le diagnostic garde les détails des modules
Sion et exclut INFO/DEBUG des bibliothèques graphiques. **Ces derniers
correctifs ne sont pas encore dans une nouvelle archive release.** Le build
release lancé par l'utilisateur après le reboot est terminé ; il précède les
corrections de cette reprise. L'archive `dist/gpui` vérifiée reste `eff3842`.

**Retour utilisateur après relance : la parité avec Tauri n'est pas atteinte.
Une part importante du portage de l'interface reste à faire.**

Lot précédent vérifié (`e990ab0`) : Paramètres réorganisés et restylés, réglages audio et
sons personnalisés raccordés, quatre modèles de transcription, sélecteurs
emoji couleur/GIF et éditeurs de boards repris. Retours du 8 novembre traités
pour les cadres, le Compte ancré, les actifs IA existants, les fonds sans
focus et le vocal/classique/réduit. **61 tests GPUI réussis, 2 ignorés ;
22 tests du moteur IA réussis, 1 ignoré ; 716 clés FR/EN contrôlées.**
Gestes Paramètres/Compte/rail/participants/raccourcis, animation vocale et
fond sans focus vérifiés sur profils fictifs. Compilation debug et sans
fonctionnalités optionnelles réussies. Appareils, F8/F9 globaux et appel
réels restent à essayer. Les détails se trouvent en bas de ce fichier.

**Dernier lot livré : imports, code `eff3842`.** Le vrai bouton
Ajouter ouvre la préparation mème/son. Conversions partagées avec Tauri,
limites, vignettes, emoji/catégorie/gain, réutilisation de l'extrait et
nettoyage contrôlés. 61 tests GPUI et 27 tests du moteur partagé réussis,
conversion audio réelle et deux parcours graphiques isolés réussis.
Compilation sans moteurs optionnels et adaptateur Tauri vérifiés.

**Dernière archive vérifiée : `eff3842`.** Compilation optimisée réussie en 39 min 20 s,
avec les limites du mode jeu. Archive extraite et vérifiée : empreinte,
bibliothèques relocalisées, absence de moteur web et connexion sur profil vide.
`dist/gpui` contient ce lot ; le binaire release peut avoir été reconstruit
par l’utilisateur depuis. Copie de l'archive dans
`sion-gpui/artifacts/releases/eff3842`, avec rapport et empreinte.
Le binaire du lot précédent reste dans `artifacts/releases/e990ab0/sion-gpui`.

Le reste à faire et les critères de validation sont détaillés dans
[parite-gpui.md](parite-gpui.md). Restent notamment Avancé complet, profils
Tauri et éditeur de sons, puis découpe visuelle des imports, albums/lecteurs,
menus de messages et vues de transcription.
Les tests précédents valident le démarrage et certains gestes du prototype.
Leur réussite ne prouve pas la fidélité demandée.

L'archive antérieure a été conservée dans
`sion-gpui/artifacts/releases/avant-imports-eff3842`. Les captures de
l'interface complète utilisent des profils fictifs.

Pour reconstruire ce nouveau code en release et le lancer, après fermeture
de l’ancienne instance :

```sh
bash build-scripts/run-gpui.sh --release
```

Archive : `dist/gpui/sion-gpui-linux-x86_64.tar.gz` et son fichier `.sha256`.
La version installée en production reste inchangée.

| Étape | État | Résultat / vérification restante |
| --- | --- | --- |
| 1. Inventaire Tauri | À approfondir | Sources consultées ; nouvel inventaire des écarts et parcours dans parite-gpui.md. |
| 2. Fondations | Compilé et testé | Couleurs Dark/Light/AMOLED, accents Material, Outfit/Roboto, modèle de disposition et migration des anciennes préférences GPUI. |
| 3. Modularité | Gestes validés sur profils fictifs | Quatre bords, ordre, fermeture isolée, repli, taille, navigation et persistance. Menu des salons à gauche/droite raccordé. |
| 4. Design des vues | Parité non atteinte, travail important restant | Composants et écrans encore simplifiés ; reprendre navigation, chat, bibliothèques, vocal et réglages selon la référence. |
| 5. Personnalisation | Compilé, premiers essais validés | Thèmes JSON, accents libres, fonds par module, voile/flou/ancrage, partage intégré/flottant. Sélecteurs natifs à essayer sur le profil réel. |
| 6. Vérifications | Automatisations réussies ; essais réels restants | 61 tests natifs et 27 du moteur partagé, vues fictives, gestes de disposition/partage/paramètres/import. Vocal réel avec Picsou non validé. |
| 7. Livraison | Prototype empaqueté ; livraison fidèle restante | Archive techniquement vérifiée. Une release de parité attend la reprise des vues et leur comparaison avec Tauri. |

## Ce qui était à reprendre dans le prototype

La première interface GPUI utilisait une palette différente, une navigation
fixe à gauche, un menu seulement affiché/masqué, une largeur commune aux
panneaux et des hauteurs fixes. Elle n'avait ni les mêmes bulles de messages
ni les réglages de fonds par module.

Références : `src/index.css`, `src/themes/{builtin,accent}.ts`, `src/fonts.css`,
`src/stores/useLayoutStore.ts`, `Sidebar.tsx`, `RailServeurs.tsx`,
`MainArea.tsx`, `PanneauLateral.tsx`, `PanelBackground.tsx`,
`apercuPlacementModule.ts` et les composants/CSS du chat et des bibliothèques.

## Changements intégrés dans cette reprise

- `sion-gpui/src/layout.rs` : trois états du menu, seuils de repli,
  tailles indépendantes, placement stable et rectangle du partage flottant.
- `config.rs` : préférences et migration, favoris persistants.
- `ui/theme.rs`, `assets/themes.json`, `assets/fonts` : couleurs existantes,
  accents calculés en Rust, polices intégrées avec licences, thèmes JSON.
- `ui/desktop.rs` : disposition, menus, poignées, aperçu sous le pointeur.
  Le survol ne modifie pas les préférences ; Échap annule le déplacement.
- `ui/chat.rs`, `navigation.rs`, `panels.rs` : rendu des vues, bulles,
  cartes et contrôles compacts ; recherches/filtres séparés sons et mèmes.
- `ui/appearance.rs`, `backgrounds.rs`, `ui/backgrounds.rs` : réglages et
  fonds image/GIF/vidéo, opacité, voile/flou et neuf ancrages. Les fonds
  animés restent silencieux, à 12 images/s, continuent sans focus et sont
  libérés lorsque le module n'est plus affiché.
- `ui/shares.rs` : partage intégré ou flottant, déplacement, taille,
  réintégration et conservation des fenêtres détachées.
- Scripts : contrôle des gestes, nouvelles vues d'aperçu, tests matériels
  successifs et licences des polices ajoutées au paquet.

## Journal de cette reprise

1. Inventaire des écarts et intégration des fondations ; comparaison des
   accents Rust aux résultats du code Tauri sur trois couleurs et deux modes.
2. Premier raccordement de la disposition et de la personnalisation.
3. Première série de 13 vues et gestes de base validés. Les captures ont
   révélé des écarts d'espacement, de taille et d'arrondis ; corrections.
4. Nouvelle série de **25 vues** ouverte puis fermée sans panique : les
   quatre positions de navigation, cinq modules simultanés, rail/masqué,
   clair/AMOLED, fonds, partage, membres, réglages et autres écrans.
5. Gestes étendus validés avec lecture des préférences enregistrées :
   repli, annulation, quatre bords, taille, favoris, navigation, ordre,
   fermeture d'un module et réduction de fenêtre. Partage flottant :
   déplacement, redimensionnement et réintégration validés.
6. **24 tests natifs réussis, 2 ignorés**. Nouveaux cas : migration des
   préférences, géométrie, accents et boucle/pause/libération d'un fond
   vidéo FFmpeg réel. Les tests audio partagent un état global : exécution
   successive avec `--test-threads=1`.
7. Compilation optimisée et packaging terminés ; archive extraite,
   bibliothèques et fenêtre de connexion vérifiées. Taille : environ
   69,7 Mio compressés / 182,6 Mio extraits, modèles et FFmpeg exclus.

## Vérifications reproductibles

```sh
bash build-scripts/run-gpui.sh --test -- --test-threads=1
python3 build-scripts/check-gpui-ui.py
python3 build-scripts/check-gpui-layout.py
python3 build-scripts/check-gpui-package.py
```

Les scripts graphiques capturent uniquement leurs propres fenêtres de test.
Les résultats sont dans `sion-gpui/artifacts/parity` et `artifacts/layout`
(ignorés par Git). La série de 25 vues utilise aussi les scénarios `nav-left`,
`nav-right`, `nav-top`, `nav-bottom`, `layout-many`, `rail`, `hidden`, `light`,
`amoled`, `background`, `share`, `share-floating`, `members` et `poll`.
Le dernier contrôle du paquet a réussi. Les résultats détaillés sont dans
`sion-gpui/artifacts/release/package.json`. Les captures complètes ne
constituent pas encore une comparaison visuelle sur le compte réel.

## À faire ensuite

1. Reprendre les lots de `parite-gpui.md`, en commençant par les composants
   visuels, la navigation et l'écran principal. Comparer chaque lot à Tauri
   avant de le déclarer terminé.
2. Avec Picsou, dans le Chihuahuatistant : émission/réception, sourdine,
   périphériques, reconnexion, écran/son, caméra et bibliothèques entre
   GPUI et le client de production.
3. Essayer les sélecteurs natifs de thèmes/fonds et les autres parcours réels
   listés dans `docs/migration-gpui.md` : QR, notifications, administration,
   imports par URL, ASR/TTS/résumé et récupération depuis un autre appareil.

## Base précédente et mesures

Commits `9ab210c`, `4696d00`, `6d45754` : client expérimental et première
archive. Matrix chiffré entre deux comptes sur serveur jetable, conversion
audio réelle, 21 tests TTS/résumé et 6 tests ASR avaient été vérifiés.
Les deux tests ignorés dans la commande actuelle (Matrix jetable et
conversion d'extrait) ne sont pas relancés pour les changements de design.

Le vocal à plusieurs a été reporté parce que Picsou était en réunion.
La session GPUI connectée a été relevée à **269 Mio PSS**, contre **592 Mio
PSS** dans la capture Tauri 2.0.2 précédente. Cela ne garantit pas une
activité identique et ne valide pas la comparaison en vocal/partage.

À chaque reprise : lire ce fichier et `git status` avant de travailler ;
conserver les modifications utilisateur 2.0.3/Android hors des commits GPUI.

Dernier retour utilisateur : « on est très loin ». Le bilan précédent était
trop optimiste sur le portage des vues. Le prototype reste utilisable pour
développer et tester ; la reproduction fidèle de Sion reste le travail actif.

## Reprise après demande de fidélité visuelle

Lot actif : écran principal, navigation et chat. Une référence reproductible
utilisant les vrais composants React existe dans `build-scripts/gpui-reference` ;
les captures sont produites par `capture-gpui-reference.mjs`, sur un profil
fictif dont le réseau externe est bloqué. Les mesures de géométrie sont
conservées avec les images. Le client natif n'utilise pas ce rendu web.

Changements en cours : icônes SVG originales de Sion, commandes natives aux
dimensions explicites, carte du compte avec profil/avatars réels, liste des
salons et navigation réorganisées, en-tête et saisie du chat repris.
## Point de reprise — 6 novembre, 23 h 39

Branche `feat/gpui-interface`, base `68d5342`. Le travail ci-dessous est
encore non commité. Le binaire optimisé livré précédemment reste inchangé :
il ne contient pas les nouvelles corrections visuelles.

### Écrit et vérifié par comparaison

- La référence locale monte les vrais composants React, avec un compte
  fictif et des requêtes externes bloquées. Elle capture sept dispositions
  et conserve leurs dimensions dans `artifacts/reference`.
- Les icônes originales, les polices statiques avec l'espacement du CSS,
  la navigation, les salons, le compte, l'en-tête, les actions de messages
  et la saisie ont été repris. Le profil Matrix réel alimente maintenant
  le nom et l'avatar du compte.
- Les captures GPUI `parity-shell` et `parity-rail` sont produites. Sur
  l'écran principal à 1440 × 900, les rectangles principaux correspondent
  à la référence, à l'inset des bordures près. Les bulles et la saisie
  sont proches ; le code reste visuellement différent.
- Le chargement de l'historique se déclenche au défilement ; un événement
  explicite termine son indicateur, y compris sans nouveaux messages.

### Écrit, contrôle encore à faire

- Le scénario masqué a révélé une panique GPUI « hover style already set ».
  Le double gestionnaire de survol est retiré ; il faut recompiler et
  relancer la série des sept dispositions.
- Une police monospace Noto avec sa licence et son dérivé natif sont
  ajoutés pour corriger les blocs de code. Capture après compilation
  encore nécessaire.
- Les préférences et commandes de volume/activation séparés pour les
  deux boards, ainsi que les deux états de curseurs, sont ajoutés.
  Le nouveau rendu et le raccordement audio restent à terminer ; ne pas
  présenter cette partie comme testée.

### Prochaine étape concrète

1. Reproduire les cartes, la recherche, les catégories et le pied de la
   soundboard, puis ses variantes verticale et horizontale. Les captures
   de référence `soundboard` et `soundboard-bottom` existent avec un vocal
   fictif. Monter le même état dans l'aperçu GPUI.
2. Terminer les volumes/activations et leur application aux lectures.
3. Reprendre les vignettes de mèmes et l'onglet Voix ; leur présentation
   est encore celle du prototype.
4. Recompiler en développement, comparer les captures et rejouer les
   gestes de déplacement/redimensionnement. Exécuter les tests natifs
   successivement avant de commiter ce lot.
5. Continuer ensuite les appels/caméras/partage et les réglages selon
   `parite-gpui.md`. La parité complète reste à atteindre.

Les compilations restent limitées à un job et un cœur. Toujours utiliser
`run-gpui.sh` ou charger `gpui-environment.sh`, sinon WebRTC se recompile.
Ne pas relancer la longue compilation optimisée à chaque retouche.

## Point de reprise — 7 novembre, 0 h 05

Ce point remplace les tâches « contrôle encore à faire » du point précédent.

- **Compilé** : nouveau rendu natif des sons/mèmes, catégories hiérarchiques,
  recherche et ajout intégré, cartes verticales/horizontales, vignettes réelles,
  onglets Sons/Voix et première galerie de voix. Les imports/édition/suppression
  restent raccordés aux commandes existantes. Les droits d’ajout viennent du
  salon Matrix de la bibliothèque.
- **Raccordé et testé unitairement** : volumes/activations sons/mèmes distincts,
  côté lecture locale et réception, conservation des choix ; le volume du
  lecteur multimédia ne modifie plus celui des bibliothèques. La génération
  depuis une voix enregistrée réutilise son extrait Matrix et sa transcription.
  Ce parcours reste à essayer avec un modèle réel ; les tests ne le valident pas.
- **Comparé** : onze vues natives ouvertes/fermées sans panique. Les sept
  dispositions `shell`, `rail`, `hidden`, `nav-left`, `nav-top`, `nav-right`,
  `sidebar-right` passent le contrôle de rectangles. Le plantage du menu
  masqué et l’écart des paragraphes simples sont corrigés. Les deux boards
  sont aussi capturés en positions droite et basse. Les couleurs des vignettes
  fictives sont corrigées pour le format BGRA attendu par GPUI.
- **Tests natifs** : 25 réussis, 0 échec, 2 ignorés (Matrix jetable et conversion
  d’extrait). Les trois scénarios de gestes ont ensuite réussi : repli complet/rail/masqué,
  annulation du déplacement, quatre bords, redimensionnement, favori par
  menu contextuel et persistance, ordre des modules, fermeture isolée,
  fenêtre étroite, déplacement/taille/réintégration du partage flottant.
  Un passage intermédiaire avait perdu X11 ; l’accès a été revérifié, les
  scénarios rejoués avec succès et le test protège désormais le journal
  contre une boucle au démarrage. Le journal complet intermédiaire est
  conservé compressé.

Comparaison reproductible :

```sh
node build-scripts/capture-gpui-reference.mjs shell rail hidden nav-left nav-top nav-right sidebar-right soundboard soundboard-bottom memeboard memeboard-bottom
python3 build-scripts/check-gpui-ui.py parity-shell parity-rail parity-hidden parity-nav-left parity-nav-top parity-nav-right parity-sidebar-right parity-soundboard parity-soundboard-bottom parity-memeboard parity-memeboard-bottom --destination sion-gpui/artifacts/matched
python3 build-scripts/compare-gpui-layouts.py
```

Les résultats incluent `geometry-comparison.json` et `comparison.html`
(superposition réglable). Ces artefacts sont ignorés par Git ; les scripts
et fixtures permettant de les reproduire font partie du code.

**À reprendre ensuite** : les vues caméras/partage et appel, puis finir le
parcours Voix, les non-lus/menus de compte et de salon, les médias du chat
et les réglages selon
`parite-gpui.md`. La coloration de certains éléments Rust dans les blocs de
code, les aperçus animés et les panneaux très bas restent à affiner.

Le binaire à jour est `src-tauri/target/debug/sion-gpui` ; lancement avec
`bash build-scripts/run-gpui.sh`. **La release et son archive n’ont pas été
reconstruites** : les relancer n’affichera pas ces changements.

## Correctifs après retour utilisateur — 7 novembre

Retour : erreur de périphérique à l’entrée en vocal, occupants absents dans
les salons vocaux, messages superposés. Priorité donnée à ces trois régressions
avant de continuer les vues caméras/partage.

- **Audio** : ADM et périphériques initialisés avant la connexion LiveKit ;
  le premier démarrage peut être repris pendant l’énumération. Les entrées
  provisoires vides sont écartées, un périphérique mémorisé absent revient
  au défaut disponible. Un changement de volume ne réinitialise plus les
  périphériques. Les erreurs indiquent l’étape et le périphérique concernés.
  Diagnostic local `--check-audio-devices` réussi : démarrage/arrêt du micro,
  trois entrées et quatre sorties, capture sortante désactivée. Cela ne
  valide pas encore une entrée réelle dans le Chihuahuatistant.
- **Occupants** : `Salon.voice_users` n’était pas rendu dans le nouveau
  menu. Les avatars, le nombre et la liste dépliable Matrix sont rétablis,
  avant même de rejoindre l’appel ; états micro/casque et parole raccordés.
  Le double-clic sur un salon vocal rejoint l’appel. Le rail montre aussi
  les mini-avatars des occupants.
- **Chat** : superposition reproduite sur une liste Markdown suivie de
  paragraphes. Le renderer de listes imbriquées de gpui-component pouvait
  réduire la hauteur sous le texte peint. Les blocs sont désormais disposés
  par GPUI ; le composant sélectionnable sert aux feuilles. Le document
  Markdown est mis en cache avec une limite et vidé à la déconnexion.
  La dépendance `markdown` existait déjà dans le verrou Cargo natif.
- **Contrôles ajoutés** : `check-gpui-chat.py`, fixtures longues/groupées et
  occupants. Le premier passage avec listes, code, paragraphes, défilement
  et trois tailles a réussi ; le passage final inclut les messages groupés.
  Les 26 tests natifs ont réussi, deux intégrations restent ignorées.

Le code nouveau est dans le binaire de développement. La fenêtre déjà ouverte
utilise l’ancien code jusqu’à sa fermeture puis une relance avec
`bash build-scripts/run-gpui.sh`. La release précédente reste inchangée.

À la prochaine reprise : lire les résultats du contrôle final, puis faire
retester l’entrée en vocal après relance. La question sur le texte exact de
l’erreur a été posée, sans réponse à ce stade. Ne pas annoncer un essai vocal
réel réussi sur la seule base du diagnostic matériel local.

## Fluidité et scintillement — 7 novembre, matin

- **Cause mesurée et corrigée** : les miniatures étaient décodées et
  redimensionnées en boucle. Le cache supprimait arbitrairement des images
  visibles, ensuite redemandées par le rendu. Le processus réel atteignait
  environ 465 % CPU, dont plusieurs workers de chargement d’images.
- **Nouveau comportement** : chargement seulement quand l’image croise la
  zone visible, dimensions adaptées à l’usage (128/256/1024), cache LRU
  borné à 32 Mio et 256 entrées, priorité aux images effectivement peintes.
  Un simple passage de rendu ne demande plus les miniatures hors écran.
- **Vérifié** : 27 tests natifs réussis, deux intégrations ignorées. Le
  scénario `check-gpui-images.py` avec 160 entrées et un serveur HTTP local
  charge 13 images distinctes, aucune deux fois, puis mesure 1 % CPU au
  repos. Capture inspectée : images présentes. Le contrôle du chat groupé,
  défilé et redimensionné a également réussi avant ce changement de cache.
- **Retour réel après relance** : l’utilisateur confirme une amélioration,
  mais l’interface reste saccadée. Les workers d’images sont maintenant au
  repos ; le fil principal utilise encore presque un cœur. Un second
  profil CPU montre du calcul de disposition Taffy. Il faut identifier
  quels éléments et quelle fréquence de mise à jour le sollicitent avant
  d’annoncer la fluidité rétablie.

**En cours** : profiler le rendu restant, corriger, puis rejouer les contrôles
du chat, des images et des dispositions. Les corrections depuis `5b0bde9`
ne sont pas encore commitées. L’essai vocal réel reste à confirmer.

Les avertissements CUDA indiquent l’absence des codecs vidéo NVIDIA dans
la dépendance WebRTC ; ils ne désactivent pas le GPU de GPUI. Les autres
messages signalent du code inutilisé de la migration et une dépendance à
adapter à une future version de Rust. La compilation réussit. Le lanceur
utilise actuellement le profil `dev`, sans optimisation ; la release et
son archive restent antérieures à ces correctifs.

## Point validé — 7 novembre, 9 h 30

### Corrections supplémentaires compilées

- Les boards verticaux construisent maintenant uniquement les rangées
  proches de la zone visible avec `gpui::list`. Les hauteurs des libellés
  restent variables, les cartes d’une rangée conservent la même hauteur,
  et les filtres ou changements de largeur invalident les mesures mises
  en cache. Les clics, menus contextuels, favoris et contrôles d’édition
  utilisent les mêmes cartes qu’avant. Le rendu horizontal reste à
  optimiser pour les très grandes bibliothèques.
- Les notifications vocales identiques ne redessinent plus toute
  l’interface : filtrage côté service et côté réception. Un test envoie
  100 fois les mêmes locuteurs puis leur arrêt et vérifie deux changements.
- Le wrapper `request_image` devenu inutile a été supprimé. Les six
  avertissements de code inutilisé restants ne bloquent pas le lancement.

### Résultats vérifiés

- **28 tests natifs réussis, 0 échec, 2 ignorés** (Matrix jetable et
  conversion réelle d’extrait). Compilation de développement terminée.
- **Images, grande bibliothèque** : scénario local étendu à **1 600 mèmes**,
  six cartes construites au départ, 13 chargements initiaux en comptant
  les avatars/logos. 21 images distinctes après défilement aller-retour,
  aucune rechargée. CPU au repos 2,0 % sur ce passage, réponse de la
  géométrie au redimensionnement en 85 ms. Le test attend désormais la fin
  des décodages avant la mesure CPU ; un passage intermédiaire mesurait
  encore ces décodages. Ces chiffres concernent une fixture X11 isolée
  en développement, pas le vocal réel sous Wayland.
- **Chat et occupants** : contrôles des blocs longs/groupés, listes,
  code, défilement et trois tailles réussis ; occupants Matrix visibles
  sans rejoindre l’appel, fermeture/réouverture du groupe réussies.
- **Design** : onze vues ouvertes et capturées, les sept dispositions
  repassent le comparateur de rectangles (tolérances inchangées).
- **Modularité** : trois scénarios de gestes réussis, incluant les
  favoris des cartes après leur passage au rendu par rangées visibles.

### Prochaine reprise

1. Faire fermer puis relancer **GPUI seulement** avec
   `bash build-scripts/run-gpui.sh`. Le processus utilisateur ouvert
   pendant ces travaux utilise encore le binaire antérieur. Confirmer
   les saccades/scintillements dans sa session réelle, puis mesurer ce
   nouveau processus si nécessaire. Ne pas annoncer la résolution
   complète sur la seule base de la fixture.
2. Confirmer l’entrée en vocal et l’audio bidirectionnel avec Picsou.
   Le diagnostic matériel local est réussi ; cet essai réel reste ouvert.
3. Continuer la parité appel/caméras/partage, Voix, menus/non-lus, médias
   du chat et réglages selon `parite-gpui.md`, puis produire une release.

Le code et les scripts de ce lot sont sauvegardés sur
`feat/gpui-interface`. Les modifications Tauri/Android 2.0.3 de l’utilisateur
restent séparées. Le binaire à essayer est
`src-tauri/target/debug/sion-gpui` ; **l’ancienne release et l’archive ne
contiennent toujours pas ces changements**.

## Retours Manjaro et hauteurs — 7 novembre, suite du matin

L’utilisateur parle de l’**espace Matrix Manjaro et de ses salons dans Sion**,
pas de son système d’exploitation. Priorités ajoutées : 1 500 membres lents,
salon sans messages et interface figée ; cartes de mèmes beaucoup trop hautes ;
images de chat superposées avant l’entrée en vocal, puis correctement disposées
après le double-clic. Les trois captures fournies ont été lues.

### Causes identifiées et changements en cours

- Le panneau des membres clonait/triait/construisait toute la liste à chaque
  rendu. Passage à des détails partagés par `Arc`, tri à réception et liste
  native ne construisant que les lignes visibles.
- Un fil déjà présent mais vide empêchait la demande initiale d’historique.
  Ce cas déclenche désormais une pagination lorsque `a_plus` est vrai.
  Les sélections en cours sont suivies ; une requête identique de détails ou
  d’historique ne se multiplie plus pour le même salon. Une erreur libère
  l’état de chargement ; les permis se libèrent aussi à l’annulation.
- Les listes contraintes par un panneau utilisent `ListSizingBehavior::Auto`
  afin d’éviter la mesure intrinsèque préliminaire sans largeur. Les titres
  de cartes sont limités à deux lignes comme dans le CSS Tauri et leur
  hauteur maximale est bornée. Les pièces jointes réservent 240 px avant
  le décodage et leurs conteneurs ne rétrécissent plus sous leur contenu.
- Le profil CPU réel montrait aussi beaucoup de déchiffrement du magasin
  et de traitement des noms sur les workers. Dans le cœur Matrix partagé :
  profils mis en cache jusqu’aux changements de membres ; notifications du
  cache regroupées avant traitement ; accusés lus par événement quand cela
  demande moins de requêtes que par membre ; calcul de placement des lecteurs
  indexé en une passe. La lecture de l’historique publie les messages avant
  d’attendre l’envoi de l’accusé au serveur.

### Contrôles préparés, résultats encore à obtenir

- `check-gpui-large-room.py` : 1 500 membres avec défilement et taille de
  fenêtre, demande d’historique sur cache vide, photos HTTP locales retenues
  puis libérées, comparaison des hauteurs avant/après, entrée vocale simulée
  sans micro/Matrix/LiveKit. Ces cas ne prouvent pas l’accès au vrai Manjaro.
- Bibliothèque de 1 600 mèmes enrichie de titres très longs et de mots sans
  espaces, contrôle de la hauteur des cartes.
- Tests des requêtes en cours et de leur annulation, du partage/invalidation
  des profils, et des lecteurs pour 1 500 membres / 20 000 événements.

**À reprendre** : terminer la compilation, exécuter ces contrôles et les tests
du cœur Matrix partagé, corriger leurs échecs, rejouer les régressions de chat
et de disposition, puis sauvegarder le lot sur la branche GPUI. Ne pas faire
relancer l’utilisateur avant d’avoir vérifié ces cas. L’ancienne release reste
inchangée ; les modifications Tauri/Android de l’utilisateur restent séparées.

## Point Manjaro vérifié — 7 novembre, 10 h 10

Ce point remplace les contrôles « encore à obtenir » ci-dessus.

- **Compilé** : le binaire de développement contient les correctifs des
  grandes listes et de l’historique vide, le regroupement des demandes et
  mises à jour, les optimisations du cœur Matrix partagé et les tailles
  bornées des cartes/pièces jointes. Les accusés du chat résument au plus
  trois noms puis le nombre restant : afficher les 1 500 noms à chaque
  message produisait un autre contenu de taille non bornée.
- **Membres/lecteurs** : fixture avec 1 500 membres et 1 500 lecteurs,
  14 lignes initiales construites. Défilement et redimensionnement réussis,
  réponse de la géométrie en 207 ms au dernier passage (167 ms au premier).
  Le résumé des lecteurs reste sur deux lignes au plus.
- **Historique** : le scénario avec fil présent mais vide affiche l’état
  de chargement et demande la pagination. L’état de sélection évite les
  relances à chaque mise à jour de la liste des salons, et une nouvelle
  tentative reste possible après erreur. Le permis de requête empêche deux
  paginations concurrentes pour le même salon et se libère à l’annulation.
- **Pièces jointes** : le premier test ne contrôlait que les cadres des
  messages et des aperçus, et laissait passer une bulle de 820 px dans un
  message mesuré à environ 403 px. L’inspection de capture a révélé l’écart.
  Le contrôle a été renforcé pour vérifier aussi chaque bulle ; son échec
  a été reproduit avant le dernier correctif. Un cadre d’image de 240 px,
  sa fiche de 314 px avec pied de deux lignes, des dimensions concrètes et
  un observateur dans le cadre borné évitent cet étirement intrinsèque.
  Le test renforcé passe avant/après le décodage HTTP volontairement retardé,
  après défilement, à deux tailles, et après double-clic d’entrée vocale
  **simulée**. La capture finale a été inspectée : bulles et messages séparés.
- **Mèmes** : 1 600 entrées, titres longs et mots sans espaces, six cartes
  initiales ; aucune hauteur supérieure à la borne du contenu. Treize
  images initiales, pas de rechargement au retour en haut, 2 % CPU au repos
  et réponse de redimensionnement en 84 ms sur la fixture. Capture inspectée.
- **Tests** : 168 tests du cœur Matrix réussis ; 29 tests GPUI réussis,
  deux intégrations ignorées. Les tests du cœur incluent le partage et
  l’invalidation des profils et le placement des lectures pour 1 500 membres
  avec 20 000 événements de signalisation. Le premier lancement des tests
  du workspace Matrix a reconstruit ses dépendances, limité à un cœur.
- **Régressions** : chat Markdown long/groupé, code, listes, défilement,
  trois tailles et occupants vocaux réussis ; sept dispositions repassent
  le comparateur de rectangles ; les trois scénarios de gestes sont réussis.

### Reprise suivante

1. Faire fermer GPUI puis relancer `bash build-scripts/run-gpui.sh`.
   Vérifier **dans le vrai espace Matrix Manjaro** l’ouverture des membres
   et les messages des salons, puis les images d’un salon vocal sans le
   rejoindre et les hauteurs des mèmes. Les scénarios locaux ne valident
   pas cette session réelle ni ses performances réseau/fédération.
2. Si les performances restent insuffisantes, profiler ce nouveau processus
   sur ce parcours. Les panneaux de membres/boards **horizontaux** restent
   à virtualiser ; les panneaux très bas restent à affiner. Le profil de
   développement conserve le coût du code non optimisé.
3. Reprendre ensuite la parité appel/caméras/partage, Voix, menus/non-lus,
   médias du chat et réglages. Confirmer aussi le vrai vocal bidirectionnel
   avec Picsou. Fabriquer une nouvelle release quand le lot est validé.

Le lot est sauvegardé sur `feat/gpui-interface`, main reste inchangé. Les
trois fichiers du cœur Matrix modifiés font partie de ce correctif ; les
changements Tauri/Android 2.0.3 préexistants de l’utilisateur restent exclus.
**Binaire à jour :** `src-tauri/target/debug/sion-gpui`.
**Release et archive :** toujours antérieures à ces corrections.

## Nouveaux retours et travaux — 7 novembre, après 10 h 20

Retours : changements de salon/espace et 1 512 membres toujours lents,
remontée d’historique lente ; capture de cartes de fichiers/code comprimées
en colonnes ; réaction emoji peu lisible ; visionneuse décentrée/coupée.
Les trois captures `101340`, `101759`, `101810` ont été inspectées.

L’overlay demandé a été clarifié : **mèmes par-dessus les autres fenêtres**,
pas curseurs du partage ni mini-fenêtre vidéo. Il manque toujours dans GPUI.
Le rendu natif Tauri existe dans `src-tauri/src/meme_pop.rs` et ses hôtes
Wayland/X11/Win32. Sa boucle `lire` et ses cadres sont indépendants de
l’interface, mais les points d’entrée utilisent AppHandle/voice_native,
les helpers ffmpeg/video_timing et la police de cursor_overlay. À extraire
ou adapter pour GPUI ; ne pas annoncer cet overlay rétabli.

### Changements compilés ou en cours de contrôle

- Une autre lecture exhaustive des profils existait dans `synchro::lire`,
  à chaque publication de la liste des salons. Pour un grand salon, le
  classement MP ne nécessite pas les adhésions complètes ; pour un petit
  salon, les identifiants/adhésions suffisent. Seuls les profils des personnes
  présentes en appel sont maintenant lus. Les règles de MP/départ restent
  couvertes par les tests du classificateur, avec un cas ajouté à 1 512 membres.
- Les fils et accusés d’un salon masqué ne notifient plus l’écran principal.
  Le fil actif remplace seulement la plage changée et sa frontière de
  regroupement, en conservant l’ancre visible et les mesures des autres
  messages. Le test local F6 prouve la réception de 20 messages antérieurs,
  F7 injecte 100 mises à jour d’un autre salon : **un seul rendu principal**
  au passage vérifié. Les premiers essais utilisaient des noms de touches
  xdotool minuscules qui n’étaient pas envoyés ; corrigé et preuve d’exécution
  ajoutée au contrôle, sans compter ce premier essai comme validé.
- `update_board` rechargeait une bibliothèque vide à chaque navigation.
  Le contexte demandé est désormais mémorisé séparément du contenu vide,
  avec possibilité de nouvelle tentative après erreur.
- La capture « Markdown » montre aussi des métadonnées `application/zip`
  réparties caractère par caractère. Les cartes **sans image** ont maintenant
  une largeur déterminée et une hauteur de 66 px ; nom et MIME restent sur
  leur ligne. Les cas mixtes avec vrais blocs de code et pièces jointes,
  alignés à gauche/droite, sont dans `check-gpui-chat-media.py`.
- Les réactions reprennent la pastille Tauri (emoji séparé du compteur).
  Forcer Noto Color Emoji dans le texte produisait encore un glyphe manquant
  sur cet hôte. Le rendu utilise donc le bitmap couleur de la police Noto
  intégrée (11 Mio, OFL copiée), après composition Unicode par rustybuzz déjà
  dans le verrou natif. Cache d’images borné à 8 Mio. Contrôle visuel/couleur
  réussi ; test ajouté pour tons de peau, ZWJ, drapeaux et VS16.
- Visionneuse : dimensions concrètes calculées pour tenir dans la fenêtre,
  proportions conservées et petites images non agrandies automatiquement ;
  zoom/retour ajusté et défilement. Le clic charge l’original via le cache
  média au lieu de réutiliser la vignette ; le nom d’origine est conservé.
  Les contrôles portrait/paysage/petite image sont en cours ; le premier
  essai a révélé un défilement en zoom à corriger. Ne pas le présenter fini.

### Prochaine étape immédiate

1. Terminer les contrôles de visionneuse et d’historique, les tests natifs
   et du cœur Matrix, puis les régressions de chat et de disposition.
2. Construire et proposer **le binaire optimisé** : les essais utilisateur
   récents utilisent toujours le profil de développement sans optimisation.
   Le profil réel `switching.data` montre surtout Taffy, gestion des éléments
   et traitement audio non optimisé. Les workers Matrix au repos de ce
   prélèvement ne justifient pas de leur attribuer toute la lenteur.
3. Mettre à jour les artefacts/notes et sauvegarder le lot ; retester ensuite
   sur le véritable espace Matrix Manjaro. La release précédente reste
   ancienne tant que sa compilation n’est pas terminée.
4. Rétablir l’overlay natif des mèmes, puis reprendre les autres lots de
   parité selon `parite-gpui.md`. Les changements Tauri/Android préexistants
   restent séparés de nos correctifs.

## Contrôles du lot fichiers/images/navigation — 7 novembre

- **32 tests GPUI réussis**, deux intégrations ignorées ; **169 tests du
  cœur Matrix réussis**. Le cas de classement de grand salon et les variantes
  d’emojis (teinte de peau, ZWJ, drapeau, VS16) sont inclus.
- `check-gpui-chat-media.py` passe les cartes ZIP et les vrais blocs de code,
  aux deux alignements, après défilement et dans deux tailles de fenêtre.
  Une vérification des pixels confirme la réaction en couleur.
- Remontée locale de 20 messages : ancre visible conservée. Cent mises à
  jour d’un autre salon : zéro rendu principal au dernier passage (un au
  premier). La mesure de 416 ms dans l’ancien JSON incluait l’attente de
  stabilisation du test : ce n’est pas une mesure réseau/pagination. Le champ
  est renommé `prepend_observation_delay_ms` pour éviter cette confusion.
- Les trois formats de visionneuse passent : portrait, paysage, petite
  image ; proportions, centrage dans le cadre, agrandissement, défilement
  et retour ajusté, y compris en fenêtre étroite. Un `ScrollHandle` conservé
  dans la vue a corrigé la perte du défilement à la reconstruction. Les
  captures de code et de visionneuse ont été inspectées.
- Les régressions Markdown long/groupé, occupants et les sept dispositions
  repassent ; le comparateur de rectangles reste dans ses tolérances.
- Les licences Noto Mono et Noto Color Emoji sont ajoutées au script de
  paquetage. Le fichier Noto Color Emoji est intégré au binaire ; aucun
  téléchargement d’emoji à l’affichage. Le cache des réactions est borné.

**Compilation optimisée en cours** : source stable, `run-gpui.sh --release
--build-only`, un cœur/un job. Les dépendances sont réutilisées ; le cœur
Matrix puis le client sont recompilés. Ne pas donner l’ancienne archive comme
version corrigée avant la fin du paquetage et de sa vérification déplacée.
Le code testé de ce lot est sauvegardé sur la branche GPUI avant la fin de
cette compilation. La prochaine action est d’attendre sa fin, fabriquer et
vérifier l’archive, puis noter l’empreinte et le résultat du lancement déplacé. Puis proposer de fermer GPUI et relancer
**avec `--release`** pour l’essai réel. L’overlay des mèmes reste à rétablir.

### Reprise concrète pour l’overlay des mèmes

1. Séparer l’adaptateur Tauri du lecteur natif `meme_pop::lire` et de ses
   cadres. Conserver les hôtes Wayland layer-shell, X11 et Win32 existants :
   une fenêtre flottante GPUI ordinaire ne garantit pas le passage au-dessus
   des jeux en plein écran sous Wayland.
2. Proposer une entrée sur fichier local déjà mis en cache, avec nom de
   l’émetteur, gain et annulation. Raccorder `VoiceEvent::Meme { path, gain }`
   au lieu d’ouvrir le lecteur intégré ; conserver limite de trois mèmes,
   durée maximale, fermeture et son synchronisé à la première image.
3. Raccorder coupure de la memeboard, sourdine et départ du vocal, en gardant
   la voie audio native utilisée pour l’annulation d’écho. Tester une vidéo
   synthétique locale avant les envois/réceptions réels dans le salon.

Ce plan est préparé ; le moteur n’est pas encore extrait ni raccordé.

## Livraison optimisée du lot — 7 novembre, 12 h 54

- Source : `c22985b`, sur `feat/gpui-interface`. La compilation optimisée
  est terminée en **29 min 07 s**, sous les limites habituelles d’un cœur.
  La fin du travail LLVM était effectivement occupée sur une seule tâche.
- Paquet reconstruit dans `dist/gpui/sion-gpui-linux-x86_64.tar.gz` :
  **79,7 Mio** compressés, **194,1 Mio** extraits, dont **163,0 Mio** pour le
  binaire dépouillé. Ces chiffres mesurent les fichiers, pas la RAM.
- SHA-256 : `983339d2e45619ca7c3d28465a80104ae6ebadcda3c084f3dcf2552a83709e3f`.
- `check-gpui-package.py` réussi : empreinte, extraction dans un autre
  dossier, bibliothèques ASR résolues depuis le paquet, aucune dépendance
  WebKit/JavaScriptCore/WRY/Tauri. Fenêtre de connexion ouverte et fermée
  normalement sur un profil temporaire vide ; capture inspectée.
  Rapport : `sion-gpui/artifacts/release/package.json` (ignoré par Git).
- Les **32 tests GPUI**, **169 tests Matrix**, cinq scénarios fichiers/
  historique/visionneuse et contrôles de chat/disposition décrits au-dessus
  restent le point de validation de cette source. Pas de redémarrage ni
  de modification du profil connecté de l’utilisateur pendant ces essais.

### Reprise après relance utilisateur

Fermer l’instance GPUI actuelle puis lancer :

```sh
bash build-scripts/run-gpui.sh --release
```

La commande sans option reste une compilation de développement non
optimisée. Vérifier sur le **véritable espace Matrix Manjaro** : ouverture
des 1 512 membres, changement d’espace/salon, remontée dans l’historique,
code/pièces jointes, réactions et ajustement/zoom des images. Les mesures
locales ne prouvent pas encore que toute la lenteur réelle a disparu.

Prochain travail de portage : overlay des mèmes au-dessus des autres
fenêtres, selon le plan précédent, puis les lots de parité et les essais
vocaux réels. L’overlay n’est pas rétabli dans cette release. `main` et les
modifications Tauri/Android préexistantes n’ont pas été intégrés à ce lot.

## Reprise migration — 7 novembre, après l’essai release

Relevés mémoire à la demande de l’utilisateur : Tauri **741,4 Mio PSS** /
**945,5 Mio RSS**, puis GPUI release **254,3 Mio PSS** / **368,1 Mio RSS**
à 14 h 21. L’exécutable GPUI a été confirmé dans `target-release/release`.
Tauri était fermé au second prélèvement ; ces états ne sont pas une mesure
à activité identique. L’utilisateur autorise la poursuite du portage.

### Lot overlay des mèmes — raccordement en cours

- Le lecteur et les cadres sont extraits de `meme_pop.rs` vers
  `src-tauri/src/meme_overlay.rs`, partagé directement par Tauri et GPUI.
  Les hôtes Wayland layer-shell, X11 et Win32 restent natifs. Le petit
  tampon GDI Win32 est partagé avec l’overlay des curseurs.
- GPUI réserve une des trois places avant de télécharger le média,
  borne le fichier accepté à 6 Mio, garde l’expéditeur et le gain et lance
  le lecteur sur son propre fil. Le fichier temporaire est libéré à la
  fermeture. Les mèmes ne passent plus par le lecteur intégré du chat.
- L’annulation invalide aussi les téléchargements en attente, notamment
  lors d’une désactivation/réactivation rapide. La sourdine, le départ,
  le changement d’appel et la désactivation de la memeboard la déclenchent.
  Le son réutilise la voie native avec référence d’annulation d’écho.
- Le délai par émetteur est aligné sur Tauri (5 s), la durée publiée sur
  10 s. L’envoi vocal n’attend plus le téléchargement local du mème.
- Un contrôle local silencieux est ajouté au binaire de développement,
  sans ouvrir de profil ni envoyer de données au salon. La compilation,
  les essais d’affichage/annulation et le contrôle du client Tauri restent
  à terminer ; **ne pas annoncer cet overlay comme validé à ce stade**.
- La résolution Cargo hors ligne échouait sur une version macOS pourtant
  déjà verrouillée ; la résolution avec accès au registre a ajouté les six
  dépendances natives nécessaires, sans mise à jour générale du verrou.

Prochaines étapes : compilation et corrections éventuelles, vidéo/GIF
synthétiques avec lecture complète et annulation, test de réservation et
des commandes vocales, vérification Tauri, puis compilation optimisée et
mise à jour du paquet. Les écarts visuels des autres lots restent ouverts.

### Premier contrôle de l’overlay

- **40 tests GPUI réussis, deux ignorés** au premier passage. Un cas prouve
  que couper le micro laisse les mèmes reçus actifs, tandis que sourdine,
  désactivation et départ les invalident immédiatement. La réactivation
  ne rend pas valable l’ancienne requête.
- Six essais locaux silencieux réussis : vidéo de 3 s, annulation à 1,2 s
  et GIF transparent, sur X11 puis Wayland sans `DISPLAY` (donc sans repli).
  Vidéo : 144 000 échantillons mono décodés ; GIF : aucune piste sonore.
  Fermeture à 1 210 ms sous X11 et 1 238 ms sous Wayland pour l’annulation.
- Les fenêtres X11 font 452×268 px (vidéo) et 352×212 px (GIF), sont en
  `override_redirect` et ont une région d’entrée vide : clic traversant
  vérifié via XShape. Captures des seules fenêtres de test inspectées.
  L’hôte Wayland est confirmé par son journal, sans repli X11 possible.
- Les essais sont dans `check-gpui-memes.py` ; rapports/captures ignorés
  sous `sion-gpui/artifacts/memes`. Le contrôle Tauri est encore en cours.
- Écart connexe repéré pour le lot imports : GPUI autorise encore 15 s /
  32 Mio dans ses formulaires et conversions, contre 10 s / 3 Mio côté
  préparation Tauri et 6 Mio acceptés à réception. Il faut aligner ce
  parcours avant de présenter les imports de mèmes comme équivalents.

### Contrôles terminés, préparation de la release overlay

- **41 tests GPUI réussis, deux ignorés** sur la source finale du lot.
  Ajout du contrôle de conversion alpha RGBA vers BGRA prémultiplié. La
  requête d’un mème est réservée avant de détacher son téléchargement ;
  une annulation antérieure à l’exécution de cette tâche reste effective.
- `cargo check --lib --locked --offline` Tauri réussi après extraction.
  Les trois avertissements temporaires d’API d’annulation inutilisée dans
  Tauri ont été éliminés en utilisant cette API dans le lecteur commun.
  Les anciens avertissements WRY/CUDA restent indépendants de ce lot.
- Dernier contrôle graphique : X11 vidéo 3 497 ms, arrêt à 1 264 ms après
  signal prévu à 1 200 ms, GIF 1 173 ms ; Wayland 3 484 / 1 260 / 1 170 ms.
  Deux captures successives X11 différentes confirment aussi l’animation.
  Le son est décodé mais volontairement non joué dans ces contrôles.
- Le microphone et le salon réel de l’utilisateur n’ont pas été utilisés.
  Émission/réception avec un autre participant, audio audible/synchronisé,
  comportement en jeu et Windows restent à tester en conditions réelles.

Le code est stable pour la compilation optimisée. La release et l’archive
du lot overlay ne doivent pas être annoncées livrées avant leur paquetage
et le contrôle d’extraction/démarrage. L’utilisateur garde son instance
release précédente ouverte pendant ce travail. Prochain lot : imports de
mèmes et poursuite de la fidélité visuelle selon ses retours prioritaires.

## Priorités précisées par l’utilisateur — 7 novembre après 14 h 49

L’utilisateur signale que les menus sont très éloignés du style Sion
(réglages et édition des boards), que le cercle de parole est en retard,
que le survol des occupants a disparu du rail, que les membres n’ont pas
la même présentation, et que sons et raccourcis manquent. Il précise que
« HS » décrit ici l’esthétique, pas un menu qui ne s’ouvre pas.

- Compilation release overlay **arrêtée volontairement** avec SIGINT dans
  notre seul scope `sion-gpui-build-180336.scope`, pour grouper ces corrections.
  Aucun processus de l’application utilisateur n’a été arrêté. L’archive
  optimisée reste celle du commit `c22985b` jusqu’au nouveau paquetage.
- Quatre références des réglages Tauri sont capturées avec des données
  fictives et les requêtes externes bloquées : Général, Audio, Canal,
  Raccourcis. Les composants correspondent au tag 2.0.2. Le panneau de 280 px
  à cinq onglets remplace la grande modale GPUI pour ces réglages.
- En cours : cartes/interrupteurs et sélection audio au style Sion,
  édition compacte mème 420 px / son 560 px, restitution du volume au lieu
  de le remettre à 100 % lors d’une édition ; groupes/recherche/avatars des
  membres avec liste toujours virtualisée ; survol du rail (140 / 240 ms).
- Parole : GPUI utilisait le signal SFU aussi pour soi. Le détecteur RMS
  commun à Tauri est extrait ; lecture du niveau du microphone existant
  toutes les 50 ms, notifications seulement aux transitions, coupure lors
  du mute. Le signal serveur reste utilisé pour les autres personnes.
- Sons : les dix ressources Sion sont préparées en PCM mono 48 kHz pour
  éviter un décodeur au clic. Raccordement en cours des confirmations et
  connexions/départs, avec réglages de silence indépendants de la board.
- Raccourcis : enregistrement des combinaisons et persistance, touches de
  la fenêtre et demandes correspondantes au portail global. Les essais
  doivent couvrir le maintien pour parler et son relâchement.

Cette seconde série est **en cours de compilation et non validée**.
Terminer les erreurs éventuelles, les contrôles de rendu/gestes, les tests
audio/commandes, puis reconstruire une seule release optimisée du lot.

### Contrôles du lot réglages, membres et commandes vocales

- Source de développement compilée ; **44 tests natifs réussis, deux
  ignorés** sur le dernier passage. Le contrôle Tauri `cargo check --lib`
  passe avec le détecteur RMS extrait. La variante GPUI sans voix ni
  inférence compile aussi (annotation explicite du sous-titre du profil).
- Éditeurs son/mème contrôlés par gestes sur profils fictifs : 560/420 px,
  pas d’envoi si inchangé, édition puis enregistrement. Un son à 35 %
  garde son gain après changement de nom. Aucun média Matrix réel modifié.
- Survol du rail : ouverture, passage de la souris dans la carte et
  fermeture vérifiés. Une fermeture prématurée venait des mouvements
  interceptés par la carte : elle maintient maintenant sa propre position
  de pointeur. L’anneau de parole se superpose sans déplacer l’avatar.
- Raccourcis : F8/F9 et combinaisons personnalisées exercés dans la fenêtre.
  Micro `Ctrl+Alt+M` et maintien `Ctrl+Alt+Espace` enregistrés/persistés ;
  relâcher Ctrl avant Espace coupe bien le micro de l’aperçu. Les conflits
  entre ces trois commandes et les commandes principales sont refusés.
  L’autorisation et les déclenchements du portail global restent à essayer.
- Liste fictive de 1 500 membres : **12 lignes construites initialement**,
  défilement, recherche du membre 1499 et redimensionnement réussis
  (248 ms observées dans ce contrôle de développement). Groupes et
  recherche conservent la virtualisation. Ce résultat ne mesure pas le
  chargement réseau du véritable espace Matrix Manjaro.
- Régressions chat : pièces jointes différées avant/après décodage,
  défilement et entrée vocale simulée sans superposition ; fichiers,
  blocs de code et emoji couleur ; ancre conservée lors de pagination et
  **zéro rendu principal pour 100 mises à jour d’un salon masqué**.
  Visionneuse portrait/paysage/petite image : centrage, zoom défilant,
  retour adapté et fenêtre étroite réussis. La marge des modales médias
  reste celle d’avant ; le test laisse GPUI traiter le déplacement de
  souris avant de cliquer pour éviter une cible de survol périmée.
- Dix sons Sion standards raccordés : micro/sourdine, connexion/départ,
  timeout, poke, expulsion de soi/d’un membre. Ressources PCM intégrées,
  règles de silence testées sans jouer de son pendant les contrôles.
  Les événements de modération reçus vérifient le salon, l’âge et les
  droits ; une réponse tardive ne doit pas quitter une nouvelle session.

Écoute réelle, délai perçu du cercle local/distant, portail global et
réception des mèmes entre participants restent à vérifier. Les sons
personnalisés, raccourcis par son/mème, sélecteurs emoji/catégorie des
éditeurs, contrôles audio avancés, imports de mèmes et autres formulaires
ne sont **pas** annoncés équivalents à Tauri. Voir `parite-gpui.md`.

Prochaine étape : terminer les gestes de disposition, figer ce lot sur
`feat/gpui-interface`, puis compilation optimisée, paquetage et contrôle
d’extraction/démarrage. L’instance utilisateur reste ouverte ; ne pas
annoncer le nouveau binaire release disponible avant ces étapes.

### Source figée pour le paquetage

- Lot enregistré en `28b68f5`. Les trois scénarios de gestes de disposition
  passent : repli, quatre bords, annulation, taille/persistance, ordre et
  fermeture isolée des modules, partage flottant et réintégration.
- Dernier passage Wayland silencieux : vidéo 3 518 ms, annulation à
  1 235 ms (signal à 1 200 ms), GIF transparent 1 205 ms, aucun repli X11.
- Les captures finales Général/Audio/Raccourcis sont disponibles sous
  `artifacts/settings-final`. La référence navigateur ne dispose pas de
  l’API audio Tauri : ses périphériques désactivés servent de repère de
  style, pas de validation fonctionnelle. L’onglet « Raccourcis » est
  maintenu sur une ligne ; la compilation optimisée a été reprise après
  ce dernier ajustement, dans notre seul scope de compilation.

La nouvelle archive reste à produire et à vérifier. Ne pas confondre ce
point de code avec une release déjà livrée ; le paquet précédent est
toujours celui du lot `c22985b` tant que la livraison ci-dessous n’est pas
consignée.

Pendant la compilation optimisée, les sept dispositions ont été recapturées
sur la source finale et comparées aux références : **tous les rectangles
contrôlés passent** (11 à 13 par vue, tolérances existantes 2/4 px).
La liste précise des menus encore partiels est ajoutée à `parite-gpui.md`.
En particulier, l’onglet Canal doit encore être séparé de la gestion du
salon : le conteneur est repris, son contenu n’est pas déclaré porté.

### Essai ciblé de ce lot après relance

1. Ouvrir les paramètres : panneau à droite, cinq onglets, cartes et
   interrupteurs Sion. Comparer surtout Général/Audio. Canal et Avancé
   restent partiels, comme détaillé dans `parite-gpui.md`.
2. Ouvrir l’édition d’un son puis d’un mème : petite modale centrée,
   valeurs existantes présentes. L’édition du nom d’un son doit conserver
   son volume ; annuler ne change pas le média.
3. Passer en rail avec Ctrl+B et survoler un salon occupé : les noms
   doivent apparaître, rester visibles en entrant dans la carte puis se
   fermer en quittant celle-ci. Ouvrir les membres et essayer la recherche.
4. En appel, parler puis couper le micro : son propre anneau doit réagir
   au niveau local ; les anneaux distants restent alimentés par LiveKit.
   Comparer le délai perçu avec le client Tauri, sans déduire la latence
   distante du seul test RMS local.
5. Essayer F8/F9 et les combinaisons enregistrées, puis le maintien pour
   parler. Vérifier les confirmations sonores et les deux réglages de
   silence. Le portail global demande l’autorisation du bureau lors de
   son activation ; contrôler ensuite une action hors de la fenêtre.
6. Déclencher/réceptionner un mème existant préparé par Tauri : il doit
   apparaître au-dessus d’une autre fenêtre, laisser passer les clics et
   disparaître en sourdine ou au départ du vocal. Les essais automatisés
   ne jouent pas la piste audio ; son/synchronisation restent à écouter.

Reprendre ensuite l’espace Matrix Manjaro : changement d’espace/salon,
liste des 1 512 membres et remontée d’historique. Les mesures des fixtures
ne suffisent pas à déclarer corrigé le délai réseau de ce compte réel.

Précision relevée pendant la préparation du paquetage : le vrai bouton Ajouter des boards
utilise `Action::BoardUpload` (sondage puis fichier brut). Les formulaires
`ImportSound/ImportMeme` qui appellent la découpe de `imports.rs` ne sont
construits que dans les aperçus de développement, d’où leur avertissement
en release. Les mentions antérieures 15 s / 32 Mio décrivent donc le
parcours préparé, pas une limite du bouton réel. Le prochain lot imports
doit d’abord raccorder ce parcours et ses validations ; `migration-gpui.md`
et `parite-gpui.md` ont été précisés pour ne pas déclarer ce travail terminé.

## Livraison du lot réglages/commandes et nouvelles captures utilisateur

- Construction optimisée de la source `0bbc909` terminée en **34 min 27 s**.
  Documentation d’audit enregistrée ensuite en `9997112`. Aucun code de ce
  binaire n’a changé pendant la construction finale.
- Paquet `dist/gpui/sion-gpui-linux-x86_64.tar.gz` recréé et contrôlé après
  extraction : bibliothèques ASR résolues localement, aucune dépendance
  WebKit/WRY/Tauri, connexion avec profil vide ouverte puis fermée.
- SHA-256 : `5afa471684fb51895540944aa2081f792bc1fbec524a9590e07ff7196d397b4a`.
  Archive 84 872 006 octets, binaire dépouillé 172 892 752 octets,
  installation 205 528 732 octets. Cette archive remplace celle de `c22985b`.
- L’utilisateur a testé puis fourni **16 captures comparatives annotées**
  dans `/home/flamme/Téléchargements/diffsiontaurivssiongpui/`.
  Chaque image a été inspectée ; l’audit complet est enregistré dans
  `docs/audit-captures-gpui-2026-11-07.md`. Aucune correction issue de ce
  nouvel audit n’est encore déclarée réalisée.
- Écarts à traiter en premier : membres invisibles dans les bandes basses,
  menu de message affiché à la place du menu d’un participant dans le
  survol vocal ; puis petits sélecteurs emoji couleur, menus/éditeurs.
  Les médias, mosaïques, aperçus de liens, accusés, épinglés, salons,
  sondages, transcription, Markdown et légende des mèmes sont détaillés
  capture par capture. Vérifier aussi thème/fonds/favoris/volumes à états
  équivalents, sans confondre des préférences distinctes avec un défaut
  démontré du moteur de rendu.

## Reprise après « Go » — bandeaux, participants et langues

L’utilisateur ajoute explicitement le bouton Paramètres sous Sourdine,
ainsi que le choix de langue **comme Tauri** (réponse confirmée : Système,
Français, English). Ces demandes s’ajoutent aux 16 captures ; elles ne
remplacent pas le reste de l’audit.

- Cause du bouton Paramètres trouvée : `render_account_card` le retirait
  dès qu’un appel était connecté. La condition est supprimée ; la
  commande est conservée après Sourdine et avant Raccrocher.
- Bandeau Membres : recherche déplacée dans l’en-tête horizontal,
  présentation compacte sous 160 px, cartes de 124×34 px et avatars 24 px,
  groupes séparés. Les bandes basses utilisent une liste horizontale
  virtualisée, les autres colonnes gardent une liste verticale virtualisée.
- En cours : compilation puis reproduction à 100/160/280 px et avec
  1 500 membres ; empêcher le menu de message derrière la carte vocale
  et ouvrir un vrai menu de participant.
- Langues à raccorder : catalogues FR/EN existants dans `public/locales`,
  choix explicite prioritaire sur la langue du système, français en repli,
  persistance et mise à jour des contrôles natifs. Les textes du chat et
  les noms fournis par les utilisateurs doivent rester leurs données.

Ces changements de source ne sont pas encore validés ni livrés dans une
nouvelle release. Le paquet actuellement vérifié reste le lot `0bbc909`.

Premier contrôle : compilation de développement réussie. Trois scénarios
`check-gpui-members.py` passent (haut/bas à 100 px, puis 1 500 membres avec
recherche du dernier). Recherche dans l’en-tête, cartes de 34 px visibles,
Paramètres présent dans le rail déjà connecté et ouverture du panneau
vérifiés. Capture inspectée ; aucun compte Matrix réel utilisé. Le menu
participant et les langues restent à implémenter dans cette reprise.

### Menu des participants et début de l’internationalisation

- Menu de participant dédié ajouté au survol vocal et à la liste des
  membres. La capture du clic droit empêche le menu du message caché de
  s’ouvrir. Les essais vérifient l’identité et le salon de l’action.
- Volume local 0–200 % et coupure séparée persistants, appliqués aux pistes
  microphone reçues de tous les appareils du compte. Remise à 100 % par
  double-clic sur le curseur ; aucune modification du volume de la personne
  chez les autres participants. Essai sonore réel encore nécessaire.
- MP, poke en privé, salons communs, ignorer, rôle et modération raccordés.
  Exclusion vocale distincte de l’exclusion Matrix ; profil/version/droits
  chargés à l’ouverture. La commande de compte conserve le contexte de
  l’espace prévu par son formulaire. La vue de latence et certains détails
  du menu Tauri restent à terminer ; ne pas déclarer 184133 entièrement porté.
- Deux scénarios de menu passent, avec et sans droits : bonne cible,
  absence de menu caché, coupure/remise à zéro, fermeture et F8/F9.
  **45 tests natifs réussis, deux ignorés** avant ajout des langues.
- Base de langue ajoutée : catalogues Tauri FR/EN intégrés au binaire et
  petits compléments natifs, choix Système/Français/English, priorité du
  choix explicite et repli français. Le sélecteur enregistre ses trois
  choix dans le profil fictif. 32 clés référencées contrôlées dans les
  deux catalogues. Les libellés de l’ancienne UI ne sont pas tous encore
  raccordés ; l’interface entière n’est donc pas déclarée traduite.
- Des essais graphiques ont été relancés après des échecs intermittents de
  survol/choix de langue ; les passages ciblés suivants réussissent. Garder
  une seule fenêtre de contrôle active et vérifier le focus dans le harnais
  pour distinguer une perte de focus d’un défaut de l’application.

À terminer avant livraison : traduction des vues, contrôles finaux et
regressions pertinentes, enregistrement du lot, release optimisée et
paquetage. Les autres captures de l’audit restent ouvertes.

### Choix de langue — raccordement des vues natives

Le choix confirmé reste **Système / Français / English**. Les catalogues
de Tauri sont embarqués tels quels ; les textes propres au client natif
ont un complément FR/EN dans `sion-gpui/assets/locales/`. Aucun appel réseau
n’est nécessaire pour traduire. Les conversations, noms de salons, noms de
membres et catégories existantes restent des données utilisateur.

- Réglages, navigation, connexion, formulaires de gestion et de modération,
  boards, épinglés, transcription et menus participant raccordés.
- Textes variables passés avec des arguments nommés, sans réinterpréter
  les accolades contenues dans les données utilisateur. Compteurs et
  formats de date/unités adaptés à la langue. Les erreurs locales et les
  dialogues de fichier sont raccordés ; les diagnostics provenant de
  Matrix, WebRTC ou des outils externes restent ceux de ces moteurs.
- Langue explicite persistée, priorité au choix utilisateur, sinon langue
  système via `sys-locale` (déjà présente dans les dépendances transitives).
  Valeur non prise en charge : repli français. Les composants GPUI reçoivent
  aussi la langue. Changement immédiat des textes et des espaces réservés.
- **597 clés référencées** contrôlées dans les deux langues à ce stade.
  Premier contrôle graphique réussi des choix anglais/français/système ;
  capture anglaise inspectée : réglages et navigation traduits, messages
  et noms fictifs conservés.
- En cours : compilation après extension aux services, tests unitaires de
  persistance/pluriels et dernières régressions membres/menus. Les essais
  graphiques utilisent uniquement des profils fictifs isolés.

Ce lot reste en source sur `feat/gpui-interface`, sans nouvelle release
optimisée à ce stade. Les autres écarts des 16 captures restent ouverts.

### Vérifications du lot langues/participants

1. Compilation de développement réussie après raccordement des vues et
   des erreurs locales. 600 clés référencées présentes en français et en
   anglais, sans différence de variables entre les traductions.
2. **49 tests natifs réussis, 0 échec, 2 ignorés.** Ajouts : priorité du
   choix de langue/repli système, interpolation sans altération des noms,
   pluriels français/anglais et enregistrement/rechargement des trois
   choix dans un profil temporaire. Le test du volume individuel couvre
   aussi la coupure séparée et les identités de plusieurs appareils.
3. Scénarios graphiques passés successivement : langue anglais/français/
   système ; éditeurs son/mème ; survol vocal et menu avec/sans droits ;
   capture de raccourcis et relâchement ; bandeaux Membres haut/bas/1 500.
   Les derniers essais incluent bien le double-clic de remise à 100 %.
4. Trois vues supplémentaires ouvertes avec langue système anglaise :
   audio, éditeur de son, bandeau Membres. Réglages audio anglais inspectés
   visuellement : texte lisible dans le panneau de 280 px. Les noms et
   messages fictifs français sont conservés, comme les données réelles.
5. Compilation finale du binaire réussie ; contrôle `cargo check --locked
   --offline --jobs 1 --no-default-features` réussi également. Les deux
   compilations ont gardé la limite d’un cœur et la priorité réduite.

Aucune session Matrix réelle, aucun message envoyé ni appareil de la
session utilisateur manipulé par ces contrôles. Le nouveau code ne
remplace pas automatiquement l’instance déjà ouverte. Pour le reprendre
en release, le lanceur existant recompile puis ouvre le client :
`bash build-scripts/run-gpui.sh --release`. Le paquet distribué précédent
reste celui de `0bbc909` ; pas de nouvelle archive annoncée ici.

Prochaine reprise de la parité : sélecteurs emoji couleur compacts ancrés,
labels/choix de catégorie/Test des éditeurs, puis médias/mosaïques/aperçus,
menus de messages et les autres points de l’audit. Le menu participant
n’est pas encore déclaré identique à Tauri (latence/détails visuels).

## Lot suivant — sélecteurs emoji/GIF et éditeurs de boards

L’utilisateur a lancé sa release du lot `08704ae` et demande de poursuivre.
Compilation constatée active ; aucune seconde compilation lancée pendant
ce travail. Les modifications de cette section appartiennent au lot
suivant et ne sont pas annoncées présentes dans sa release en cours.

- Remplacement de la grande modale Emoji par un état de sélecteur séparé
  de la fenêtre principale : saisie, réaction ou champ d’éditeur. Fermeture
  au clic extérieur et à Échap, sans perdre les champs du formulaire parent.
- Dimensions reprises de Tauri : saisie 352×400, réaction 320×360, champ
  de board 320×300. Position ancrée au déclencheur et bornée à la fenêtre.
- Glyphes couleur issus de la police embarquée ; grille par rangées
  virtualisées, sans limite arbitraire aux 300 premiers résultats. Recherche
  par shortcode et caractère Unicode, catégories, huit favoris d’usage
  avec fréquence/ordre récent persistants.
- Onglet GIF réservé à la saisie, activation explicite comme Tauri. Même
  service de recherche et même clé publique de quota que le client Tauri,
  chargée à la compilation sans exécuter le fichier d’environnement.
  Requêtes différées/annulables ; réponse tardive ignorée quand le sélecteur
  est remplacé. Résultats bornés, erreurs sans URL contenant la clé.
- Éditeurs : libellés Nom/Emoji, sélecteur couleur et effacement, choix
  d’une catégorie existante en conservant le texte libre, volume et bouton
  Tester pour le son. Préécoute locale via le mélangeur de rendu ; aucun
  événement de lancement dans le salon vocal.

En cours : raccordement final, compilation et contrôles de gestes après
la fin du build utilisateur. Les nouveaux parcours GIF/réaction/Test sont
prévus en simulation dans les profils fictifs : pas de message ni de son
à envoyer aux autres membres pendant ces vérifications. Ne pas considérer
ce lot comme validé à ce stade.

### Reprise du 8 novembre — priorité Paramètres

L’utilisateur confirme que les options et le style des Paramètres restent
très différents de Tauri. La priorité est maintenant la correspondance
réelle des cinq onglets, en conservant le reste de l’audit comme travail
à faire. Aucun agent supplémentaire lancé.

Écart confirmé dans le code : l’onglet Salon de GPUI ouvre la gestion des
droits/salons (`Page::Room`), alors que Tauri y place Texte (notifications,
aperçus, GIF), Vocal (modèle de transcription, sons d’entrée/sortie) et les
sons d’événements/actions. Général GPUI contient des contrôles de
disposition et de partage qui ne sont pas dans Général de Tauri.

Plan de correction en cours :
- Général : thèmes et accents avec les bons contrôles, fonds, profil,
  langue, salon par défaut et connexion vocale automatique optionnelle.
- Audio : périphériques, seuil/indicateur, test haut-parleur, RNNoise et
  mélange, écho/gain, qualité, alerte micro coupé, arrivée micro coupé et
  partage du son. Relier les réglages au moteur, sans interrupteur factice.
- Salon : remettre les sections et les sons au bon endroit, dont les
  personnalisations et les préécoutes. Garder la gestion d’un salon sur
  son parcours distinct depuis l’en-tête du chat.
- Raccourcis : présentation des deux commandes micro/sourdine de Tauri ;
  garder les autres commandes natives accessibles à un endroit explicite.
- Avancé : reprendre les outils et modèles déjà raccordés, puis traiter
  les écarts de mise à jour/diagnostic/profil restants sans annoncer une
  compatibilité non vérifiée.

Le lot emoji/éditeurs précédent compile. **54 tests natifs réussissent,
2 ignorés.** Un double style de survol qui faisait paniquer le sélecteur
a été corrigé ; les contrôles graphiques sont encore en cours (attendre
la mise en page, puis vérifier les gestes). Le script de build a retrouvé
intégralement son corps d’origine pour les bibliothèques ASR, avec le
chargement de la clé publique GIF ajouté séparément. Rien de ce lot n’a
encore été annoncé livré dans une nouvelle release.

### Point vérifié du 8 novembre — Paramètres et sélecteurs

Sur `feat/gpui-interface`, sans changement de `main` ni remplacement de
l’instance release déjà ouverte. Les modifications utilisateur Tauri/Android
et la préparation 2.0.3 restent séparées.

1. **Organisation et style** : Général reprend Apparence, Fonds, Profil,
   Langue et Salon par défaut. Thèmes importés conservés et sélectionnables,
   accents avec roue couleur, fonds compacts. La disposition a sa page
   accessible depuis le compte. Panneau 280 px, onglets 48 px, cartes à
   arrondi 16 px/padding 16 px, interrupteurs 44×24, listes 36 px. Correction
   de boutons de thème qui débordaient et d’icônes de fond absentes.
2. **Audio** : choix des périphériques, seuil/indicateur, test haut-parleur,
   mélange RNNoise, écho/gain, presets 24/48/128 kbit/s, alerte micro coupé,
   arrivée micro coupé et partage du son. Qualité changée par republication
   du micro ; tentative de restauration si elle échoue. Capture de niveau
   limitée à l’ouverture d’Audio, avec propriétaire libéré à la fermeture ;
   son arrêt ne doit pas être perdu pendant un changement de génération
   d’appel. Les essais de GUI utilisent une simulation, sans ouvrir le micro.
3. **Canal** : Texte/Vocal/Événements/Actions remplacent l’administration du
   salon dans cet onglet. Notifications, aperçus, GIF, modèles/langue de
   transcription (quatre presets, langues Whisper et téléchargements ASR/résumé
   dans la carte), deux préférences de sons et dix sons individuels. Sources
   fichier et URL audio directe, conversion bornée à 5 s/mono 48 kHz, test
   local et remise à zéro. Le formulaire URL rend bien la page parent.
4. **Raccourcis / Avancé** : carte micro/sourdine compacte. Les commandes
   maintien/globales restent dans Disposition. Cartes pour les chemins
   FFmpeg et yt-dlp (les commandes natives les utilisent), moteurs/modèles
   et diagnostic exportable sans messages ni identifiants Matrix. Détection
   des binaires bornée à 3 s, indépendante du créneau d’import média.
5. **Emoji/éditeurs** : les cinq scénarios de gestes passent : saisie avec
   insertion au curseur et récents ; réaction ciblée sans traverser le menu ;
   petite fenêtre ; édition son ; édition mème. Recherche complète, cache
   couleur borné, catégories existantes, champs parents conservés, préécoute
   locale et activation explicite des GIF. Envois/réactions/sons simulés.
6. **Aperçus de liens** : carte compacte avec titre/description/site et
   miniature Matrix. Requête déclenchée par une ligne affichée, trois fetches
   simultanés au maximum, cache limité à 200 et mesure de ligne invalidée
   à réception. L’interrupteur Canal retire réellement les cartes. Le fetch
   passe par le homeserver Matrix ; son support reste à confirmer sur Sion.
7. **Vérifications** : 58 tests natifs réussis, 0 échec, 2 ignorés. Contrôle
   des 701 clés françaises/anglaises réussi. Parcours graphique des cinq
   onglets réussi : thèmes, défaut vocal, seuil/qualité, préférences audio,
   notifications, GIF, son ciblé, source URL/retour parent, capture de touche,
   outils et diagnostic. Langue anglais/français/système vérifiée après
   déplacement dans Général. Compilations debug et sans moteurs optionnels
   vérifiées ; captures dans `sion-gpui/artifacts/settings-nov8`, `emoji` et
   `languages`. Aucune session Matrix réelle ou appareil utilisateur utilisé
   par ces gestes. L’appel avec Picsou reste à tester par l’utilisateur.

**Ce lot ne termine pas la parité.** Points Paramètres encore ouverts :
éditeur complet de découpe/gain des sons, URL YouTube/yt-dlp pour les sons,
compatibilité de l’archive profil Tauri (le profil natif actuel est un JSON),
téléchargement ASR automatique au premier usage (bouton explicite présent),
mises à jour, diagnostic verbeux/journaux/crashs, installation/mise à jour
et versions distantes des outils, purge des caches et détails du compte.
Le contenu des quatre premiers onglets est nettement repris ; Avancé reste
partiel. Voir le tableau actualisé dans `docs/parite-gpui.md`.

**Suite de la migration** : raccorder le vrai parcours d’ajout/préparation
média (mèmes 10 s / 3 Mio), puis albums/mosaïques et lecteurs intégrés,
menus de messages/sondages/épinglés, vues de transcription et derniers détails
des participants. Garder les 16 captures de l’audit comme références. Aucun
de ces points n’est déclaré terminé par la réussite des fixtures de ce lot.

La release ouverte reste l’ancienne : aucun redémarrage ni paquet remplacé.
Pour construire ce nouveau code et le tester en release :
`bash build-scripts/run-gpui.sh --release`.

Dernier complément du lot : le sélecteur de couleur est ouvert par un vrai
clic et Échap ferme uniquement sa palette. Les quatre modèles de Tauri
(Whisper base/small/medium, Parakeet v3) sont proposés même non téléchargés,
avec leur indication de taille, téléchargement/suppression et les actifs
de résumé. La langue parlée est nommée et réservée aux modèles Whisper.
Les profils natifs existants qui contiennent un chemin de modèle connu
retrouvent le bon preset ; un résultat de téléchargement tardif ne remplace
pas le choix d’un autre modèle.

Régressions de gestes passées après ces changements : les cinq onglets,
la palette, les quatre presets/langues Whisper, les trois choix de langue,
les deux éditeurs, le rail vocal, le menu participant administrateur, la
capture de raccourcis et le maintien depuis Compte → Disposition. Les sons,
imports, téléchargements et exports restent simulés dans ces fixtures.

## Lot en cours — retours des captures du 8 novembre, après `8489c06`

Demandes à garder ensemble :
1. Cadres adaptables des réglages/fonds, boutons Télécharger comprimés et
   onglet Raccourcis dont le fond ne contient pas le libellé.
2. Retirer les options du compte d’Avancé ; reprendre le panneau utilisateur
   de `src/components/sidebar/AccountPopover.tsx` (nom/avatar, bannière,
   sécurité, appareils et ignorés, suppression du compte).
3. Reconnaître les modèles et moteurs déjà téléchargés par Tauri. Confirmé
   dans `~/.local/share/com.sion.client/models` : Parakeet et Qwen3.5. GPUI
   n’examinait que son propre dossier. Rechercher les anciens actifs en
   lecture, sans les déplacer ni partager les identifiants de connexion.
4. Laisser jouer le fond vidéo visible quand la fenêtre perd le focus.
5. F8/F9 globaux : corriger le défaut désactivé et la réutilisation d’IDs
   figés du portail après changement de combinaison ; vérifier les réponses
   du bureau et préserver le relâchement du maintien.
6. Indicateur vocal du clip `Enregistrement d'écran_20261108_113335.mp4` :
   quatre barres animées comme le CSS Tauri (850 ms, décalages de 200 ms),
   boîte fixe 16×16, aucune translation du nom/avatar.
7. Classique/réduit : badge AFK/casque en rouge, masquer le micro redondant,
   trier les canaux exactement de la même façon dans les deux modes et
   conserver leur icône ; les avatars vocaux vont en dessous dans le rail.

État source en cours : corrections de géométrie, panneau Compte ancré,
recherche des actifs existants, migration des raccourcis et animation vocale
écrites. `cargo check`, compilation debug et 60 tests natifs passent (0 échec,
2 ignorés). Les régressions visuelles restent en cours. Ne pas annoncer ce
lot livré à ce stade.

Point d’étape demandé ensuite : contrôle des cinq onglets sur affichage
isolé parvenu jusqu’à l’export diagnostic simulé ; la fermeture du processus
de test sans gestionnaire de fenêtres reste à revérifier après adaptation
du harnais. Le parcours Compte → Disposition tient maintenant compte du
défilement du nouveau panneau. Le survol vocal reprend aussi le badge AFK
et le casque rouges, en supprimant le micro redondant et le cercle de parole
des personnes en sourdine. Ces derniers changements de survol restent à
recompiler/vérifier. Syntaxe Python des deux harnais vérifiée.

Avant livraison : terminer les contrôles graphiques (géométrie, compte,
classique/réduit, animation sans déplacement, vidéo sans focus), vérifier la
réutilisation des actifs IA et les fonctions partagées avec Tauri ; confirmer
F8/F9 sur le vrai bureau avec l’utilisateur. Aucune nouvelle release produite.

### Reprise autonome : validations des retours

- Compilation debug réussie, 61 tests GPUI passent (2 ignorés), 22 tests
  `sion-inference` passent (1 ignoré). Le test du crate partagé emploie son
  propre manifeste et son verrou de dépendances ; il n'est pas membre du
  workspace GPUI. 716 clés FR/EN contrôlées.
- `check-gpui-feedback.py` vérifie par gestes et captures : Compte ancré,
  nom/bannière en simulation, ratio 3:1, appareils et retours Échap,
  ouverture puis annulation du formulaire de suppression ; ordre identique
  des salons entre classique/réduit, icône au-dessus des avatars.
- Animation vocale : plusieurs rendus différents, boîte fixe 16×16,
  rectangles des membres identiques sur les six captures. Fond animé :
  plusieurs nouvelles images après passage du focus à une autre fenêtre,
  la fenêtre Sion restant visible. Ces contrôles passent sur affichage isolé.
- Le survol vocal partage les badges et couleurs du rail ; le micro est
  masqué en sourdine, AFK/casque sont rouges et l'anneau de parole est retiré.
- Le cadre du compte reste fixe pendant que son contenu défile. Le harnais
  attend les positions après une modification de nom avant le clic suivant.
- Nouveaux contrôles exécutables via `run-gpui-headless.py` avec Xvfb et un
  ICD Vulkan logiciel. Aucun affichage ni focus du bureau n'est utilisé.
  Les copies temporaires des outils sont sous `/tmp/sion-gpui-headless` ;
  aucune installation système effectuée.

Géométrie des cinq onglets et parcours Compte → Disposition/raccourcis
vérifiés, compilation sans fonctionnalités optionnelles réussie. Le maintien
se ferme désormais dès le relâchement d'un modificateur requis ; tests de
Ctrl+Alt+Espace réussis dans les deux ordres (Ctrl d'abord / Espace d'abord).
Le test sur affichage privé utilise XTest pour mettre à jour l'état XKB,
puis contrôle les états simulés du micro. Aucune capture audio réelle.
F8/F9 globaux et l'appel réel restent à confirmer sur le bureau utilisateur ;
les fixtures n'enregistrent pas les touches globales et n'utilisent ni compte
Matrix ni microphone réel.

Captures et mesures : `sion-gpui/artifacts/feedback-nov8`,
`sion-gpui/artifacts/settings-nov8` et `sion-gpui/artifacts/controls`.
Ces profils fictifs valident les régressions ciblées, pas l'égalité pixel
par pixel ni la totalité du parcours Tauri. Le compte reste notamment à
compléter pour le recadrage d'avatar et les formulaires intégrés au panneau.
La compilation release de ce lot a ensuite réussi sous les limites du mode
jeu ; son contrôle avec profil vide passe également (détail plus bas).

Prochain chantier prioritaire : imports réels des boards. Le bouton Ajouter
utilise encore `BoardUpload` brut ; le découpeur natif de développement n'est
pas raccordé à ce bouton. Reprendre les règles du préparateur Tauri dans
`src-tauri/src/meme_pop.rs` : 10 s, 3 Mio, conservation des GIF/transparence,
H.264 compact avec solutions de repli et aperçu WebP animé/JPEG. Ne pas
annoncer ce parcours terminé tant que le bouton réel, la préécoute et
l'envoi du fichier préparé ne sont pas raccordés.

Point de sauvegarde : `e990ab0` contient le lot vérifié ci-dessus. Sa release
a été compilée avec les limites du mode jeu, puis testée sur affichage isolé.
Le bureau et la session Tauri de l'utilisateur restent ouverts ; aucun
lancement automatique du nouveau client sur son profil n'a été effectué.

Repères précis du prochain lot imports, relevés pendant cette compilation :
1. `ui/boards.rs` ouvre encore `UploadSound`/`UploadMeme` et
   `ui/dialogs.rs::submit` appelle `Action::BoardUpload`. Raccorder à la
   préparation avant envoi ; conserver la bibliothèque cible dès l'ouverture
   du formulaire, sans la recalculer après un choix de fichier asynchrone.
2. Les étapes `choose`/`inspect-url`/préparation et `PublishImport` existent
   déjà dans `imports.rs`. Les formulaires `ImportSound`/`ImportMeme` sont
   aujourd'hui des aperçus de développement. Leur interface de découpe reste
   générique : reprendre le choix fichier/lien, région et préécoute de Tauri.
3. Garder les règles son : 20 s / 1 Mio (`soundboardService.ts`). Remplacer
   pour les mèmes les anciennes limites 15 s / 32 Mio par 10 s / 3 Mio à
   chaque étape, y compris juste avant la publication.
4. Extraire/réutiliser la préparation de `meme_pop.rs` plutôt que multiplier
   les encodeurs divergents : GIF transparent si possible ; MP4 compact,
   plusieurs passes/codecs si besoin ; aperçu WebP animé ou JPEG. Conserver
   les délais, annulation et sorties bornées de `MediaJob` côté GPUI.
5. `MemeImportModal` garde le fichier préparé pour une même source/région :
   Tester puis Envoyer ne réencodent pas deux fois. Garder cet invariant,
   l'emoji, la catégorie, le gain et les dimensions/durée réelles ; envoyer
   aussi la vignette Matrix. Nettoyer les fichiers temporaires à l'annulation
   et ignorer les résultats tardifs d'une source remplacée.
6. Vérifier avec fichiers générés localement (vidéo >10 s, GIF transparent,
   audio >20 s), gestes du vrai bouton Ajouter et publication simulée. Aucun
   envoi à la bibliothèque réelle ou démarrage du microphone pour ces tests.

### Livraison de la release de test `e990ab0`

`bash build-scripts/run-gpui.sh --release --build-only` a terminé avec succès
en **38 min 53 s**, avec CPUQuota 100 %, nice 15, MemoryHigh 6 Gio,
MemoryMax 12 Gio et poids d'E/S 10. La longue phase finale était le Thin LTO ;
les threads du compilateur passaient bien d'une unité de code à la suivante.

Binaire : `sion-gpui/target-release/release/sion-gpui`. Le contrôle de ses
bibliothèques ne trouve ni dépendance manquante ni WebKit/JavaScriptCore/Wry.
Le scénario `--release-login` a ouvert puis fermé la fenêtre sans erreur,
avec profil temporaire vide et raccourcis globaux désactivés pour ce profil.
Le bureau de jeu, le compte Matrix et les périphériques audio réels ne sont
pas utilisés par ce contrôle. Résultat :
`sion-gpui/artifacts/feedback-release-nov8/login.png` et `login.memory.json`.
Les mesures de ce profil vide de test ne remplacent pas celles d'une session
réelle ; aucune nouvelle comparaison mémoire avec Tauri n'est annoncée.

Pour essayer cette release dans son profil GPUI habituel, l'utilisateur
peut lancer `bash build-scripts/run-gpui.sh --release`. La construction est
déjà effectuée pour `e990ab0`. Confirmer ensuite les raccourcis globaux dans
KDE et le vocal réel ; le lot ne termine pas la parité ni les imports.

### Lot imports réels des boards — code `eff3842`, release vérifiée

- Bouton Ajouter raccordé à `ImportSound`/`ImportMeme` ; `BoardUpload` brut
  retiré du backend et des formulaires. La bibliothèque cible vient du
  formulaire ouvert et ne suit pas les changements ultérieurs d'espace.
- Préparateur extrait dans `crates/sion-inference/src/meme_prepare.rs` et
  appelé par Tauri/GPUI : 10 s / 3 Mio / côté maximal 480 px, GIF transparent,
  passes H.264 et codecs de repli, aperçu depuis le clip préparé. Processus
  bornés et annulables, fichiers privés, nettoyage des essais ratés.
- Nouvelle modale GPUI au style Sion, fichier/URL, début/fin, nom, catégorie,
  emoji, gain audio, préparation, Test puis Envoi du même fichier préparé.
  Les champs descriptifs sont relus à l'envoi. Une sortie tardive d'une
  préparation abandonnée est nettoyée ; l'annulation enlève aussi les aperçus.
- `cargo check` natif et sans fonctionnalités optionnelles réussis ;
  **61 tests GPUI passent, 2 ignorés**. **27 tests du moteur partagé passent,
  1 ignoré**, dont GIF transparent, vidéo 60 images/s sans perte de la
  dernière image, bornes 10 s / 3 Mio / 480 px et nettoyage sur échec/annulation.
  Conversion WAV → Opus réellement exécutée et source/permissions préservées.
- `cargo check --lib` Tauri réussi. La compilation du binaire complet de
  tests Tauri a été interrompue pour éviter de reconstruire tout son moteur
  IA pendant la partie ; elle n'est pas annoncée comme réussie. Le moteur
  extrait est couvert directement par les tests du crate partagé.
- Les deux parcours du vrai bouton Ajouter passent sur affichage privé :
  fichier et analyse URL simulés, changement de source, limites/source,
  nom conservé, catégorie présélectionnée, image locale centrée sans débordement,
  emoji couleur, gain, Tester sans réencodage, Envoi par bouton/Entrée relisant
  les champs et gardant la cible initiale, nettoyage du clip et de la vignette.
  Captures : `sion-gpui/artifacts/imports-nov8`. Aucun envoi Matrix ni son réel.
- 716 clés référencées vérifiées dans les catalogues FR/EN. Ancien formulaire
  d'import générique et son téléchargement brut retirés. Le contrôle Paramètres
  exige maintenant le lanceur d'affichage isolé pour éviter un lancement direct.
- Ce lot ne reproduit pas encore le découpeur visuel à poignées de Tauri :
  les bornes sont saisissables et la préécoute utilise le lecteur natif.
  Reprendre aussi les minima de sélection de ses trimmers (500 ms pour un
  mème, 300 ms pour un son, bornés à la durée source) : le préparateur commun
  garde actuellement le plancher de 300 ms de Tauri, donc une saisie de
  mème plus courte est allongée et la durée réelle est indiquée dans l'aperçu.
  Les téléchargements réseau réels et l'envoi à une bibliothèque Matrix restent
  à essayer. Ne pas annoncer une parité complète.

Livraison : `bash build-scripts/run-gpui.sh --release --build-only` terminé
en **39 min 20 s**, un cœur / nice 15 / mémoire 6–12 Gio / poids d'E/S 10.
L'empaquetage réutilise le build terminé (1,37 s pour le contrôle Cargo).
`check-gpui-package.py`, via l'affichage isolé, vérifie l'empreinte, les
bibliothèques depuis le paquet et l'absence de WebKit/JavaScriptCore/Tauri/WRY,
puis ouvre/ferme la connexion avec un profil temporaire vide.

Archive : `dist/gpui/sion-gpui-linux-x86_64.tar.gz`, **81,4 Mio compressés /
197,3 Mio extraits**, modèles et FFmpeg exclus. Empreinte :
`6af9a386a50aa618c3fcf9e66749b01ffacaf74de51f12dacd3b8301394e670a`.
Rapport/capture : `sion-gpui/artifacts/release`. Copie conservée par commit
dans `sion-gpui/artifacts/releases/eff3842`, empreinte recopiée et vérifiée.
Ces tailles de fichiers et le profil vide ne sont pas une mesure de RAM
d'une session connectée. Aucun nouvel essai vocal ou F8/F9 réels annoncé.

### Préparation du prochain lot Avancé — inventaire seulement

Pendant la compilation de la release des imports, les sources Tauri ont été
relues. Cet inventaire ne représente pas des fonctions GPUI implémentées :

1. Reprendre l'ordre et les cartes de `SettingsPanel.tsx` : mise à jour avec
   logo Sion, diagnostic, FFmpeg, TTS, yt-dlp, résumé et purge finale.
   Le panneau GPUI met actuellement les outils en premier et n'a qu'un
   export JSON de diagnostic.
2. Diagnostic : `DiagnosticSettings.tsx` / `diagnostic.rs` ont mode détaillé
   temporaire (une heure), statut de capture propre à la plateforme,
   journaux/crashs et export avec choix d'inclure les rapports. Le filtre
   actuel vise `app_lib`/`sion_matrix` ; l'extraction devra aussi viser
   `sion_gpui`, sans dépendre d'un `AppHandle` ou d'une webview.
3. Outils : reprendre version locale/distante et installation/réinstallation
   yt-dlp/llama avec progression et erreurs. Les chemins GPUI choisis et la
   détection bornée existent ; ne pas confondre cela avec un installeur.
4. Purge : ne retirer que les caches régénérables du profil GPUI ; arrêter
   lecteurs et tâches concernés puis libérer les images GPU. Préserver
   session, chiffrement, préférences, modèles, fonds et sons personnalisés.
   Essayer le nettoyage sur un dossier temporaire avant les gestes de modale.
5. Mise à jour : le backend `mises_a_jour.rs` utilise le plugin Tauri et son
   paquet signé (AppImage sous Linux). Le paquet GPUI est une archive native
   distincte ; définir sa version et son canal/artefact avant de raccorder
   une installation. Une vérification ne doit pas annoncer « à jour » en
   l'absence d'un canal GPUI publié, ni proposer le paquet Tauri.
6. Rejouer les gestes de chaque carte, états occupés/erreurs et défilement
   étroit sur affichage isolé ; distinguer les téléchargements simulés des
   installations effectivement essayées. Comparer ensuite à Tauri.

Ressources : l’utilisateur a demandé de revenir en mode jeu. Aucun build
était actif lors de la vérification ; les compilations suivantes gardent
**un cœur / priorité basse / seuil mémoire 6 Gio, plafond 12 Gio**. Ne pas
relancer de build parallèle ni reprendre les limites temporaires 800 % /
12–20 Gio utilisées pour son build précédent.

Vérification après la nouvelle demande de jouer : aucun Cargo/rustc, test
GPUI ou serveur Xvfb de nos essais encore actif, aucun scope de build/test
restant. Le lanceur conserve un seul job, `nice 15`, CPU à 100 % d’un cœur,
`MemoryHigh=6G`, `MemoryMax=12G`, et un poids d’E/S bas. Pendant la partie,
privilégier les retouches de code et reporter les compilations release et
les parcours graphiques longs. Les prochains essais graphiques restent sur
l’affichage isolé ; ne pas prendre le focus ni déplacer la souris du bureau.

### Sauvegarde avant redémarrage — lot Avancé, 8 novembre

Arrêt à la demande de l'utilisateur qui souhaite redémarrer. Travail en
source sur `feat/gpui-interface` ; aucune nouvelle release de ce lot.

- Cartes Avancé : mise à jour/logo Sion, diagnostic, FFmpeg, TTS, yt-dlp,
  résumé, purge. Le canal GPUI non publié est indiqué sans proposer un
  installateur Tauri. Les états de progression/erreur/succès sont dans la
  carte concernée ; fusion des réponses locales pour garder les autres cartes.
- Nouveau `diagnostic.rs` : journaux privés tournants (3 × 2 Mio), détails
  des modules Sion activables pour une heure et mémorisés, hook de panique,
  export ZIP atomique avec choix des rapports. Exclusion des données de
  session, modèles et préférences ; liens symboliques exclus du relevé.
  `diagnostic_linux.rs` partagé identifie le processus avec le nom du paquet
  (`sion-gpui` / `sion-client`) et garde les sous-processus bornés. La
  configuration Windows WER n'est pas portée dans ce lot.
- Outils : détection locale et consultation explicite des versions distantes
  yt-dlp/llama ; installeur yt-dlp dans `bin` du profil GPUI, téléchargement
  temporaire borné, vérification de démarrage avant remplacement. Un chemin
  utilisateur reste prioritaire. Ce téléchargement réel n'a pas été essayé.
- Purge : confirmation/annulation dans la carte, suppression limitée à
  `cache/media`, sérialisation avec les téléchargements de lecture, libération
  des images. `cache/imports`, Matrix/chiffrement, préférences, modèles, fonds
  et sons personnalisés conservés. Tests temporaires de conservation et de
  refus d'un dossier de cache redirigé réussis.
- Contrôles : build natif de développement réussi (dernier : 20,34 s),
  **65 tests GPUI réussis, 2 ignorés**, dont rotation/export des journaux et
  expiration du diagnostic. **745 clés FR/EN** et syntaxe Python vérifiées.
  Une dépendance directe ZIP déjà présente transitivement a été ajoutée.
- Premier contrôle graphique isolé arrêté sur `KeyError:
  advanced-update-card` : le script lisait le relevé de rectangles avant sa
  mise à jour. Attente ajoutée ; **parcours pas encore validé**, aucune
  capture de ce lot annoncée comme preuve de parité. Pas de compte ni audio.
  Journaux copiés hors de `/tmp` dans `sion-gpui/artifacts/advanced-nov8`.

Reprise exacte après redémarrage :

1. Lire cette section et le statut Git ; préserver les modifications
   utilisateur 2.0.3/Android hors des commits GPUI. La release courante reste
   `eff3842` et la branche reste `feat/gpui-interface`.
2. Rejouer `check-gpui-advanced.py` via `run-gpui-headless.py`, avec Xvfb et
   Lavapipe disponibles. Corriger les écarts des cartes, cadres et défilement,
   puis rejouer le contrôle Paramètres existant pour les régressions.
3. Refaire le contrôle sans fonctionnalités optionnelles (le premier avait
   trouvé deux erreurs, corrigées et couvertes par le build natif depuis),
   puis `cargo check --lib` Tauri pour l'adaptation de diagnostic Linux.
4. Vérifier les courses purge/ouverture tardive d'un lecteur et les chemins
   gérés d'outils ; compléter les tests d'installation sans réseau réel.
   Tester séparément le téléchargement réel et l'export choisi par dialogue.
5. Mettre à jour la liste de parité après ces validations. Ne pas annoncer
   Avancé complet : mise à jour GPUI non publiée et capture Windows absente.
   Ensuite reprendre les autres lots de `parite-gpui.md`.

Aucun build release relancé. Garder un cœur, `nice 15`, `MemoryHigh=6G`,
`MemoryMax=12G`, `IOWeight=10` à la reprise. Ne pas toucher au bureau ni à
l'instance release de l'utilisateur pour terminer les tests.

### Reprise après reboot — Avancé vérifié, bruit de console corrigé

- Ressources demandées : quatre cœurs / quatre tâches Cargo, priorité basse,
  mémoire 6–12 Gio, E/S 10. Valeurs par défaut du lanceur et configuration
  Cargo GPUI mises à jour. Le build release utilisateur déjà actif a reçu
  le quota 400 % sans interruption ; pendant une vérification, répartition
  temporaire 3 + 1 cœurs, puis restauration. Ce build est terminé et précède
  les derniers correctifs ci-dessous. Ne pas lui attribuer ces sources.
- Contrôles graphiques Avancé réussis : ordre des cartes, diagnostic
  activé/désactivé, choix des rapports, export/versions/erreur et nouvel essai
  simulés, chemins saisis/enregistrés avec bouton ou Entrée et remis à zéro,
  maintien du chemin personnalisé pendant l'installation, confirmation et
  annulation de purge. Purge réellement exécutée sur profil jetable : session,
  modèles, fonds, sons, imports et préférences préservés. Fenêtre 950×650
  parcourue sans débordement. Case à cocher des rapports reprise.
- Cinq onglets de Paramètres rejoués avec succès. Fond animé : lecture
  continue vérifiée lorsque sa fenêtre visible perd le focus, sur Xvfb.
  Captures : `artifacts/advanced-nov8`, `settings-nov8`, `feedback-nov8`.
- Ajout d'identifiants aux chargements/erreurs de médias : les réponses d'un
  aperçu abandonné sont ignorées après fermeture, ouverture des Paramètres
  ou purge. Test du backend pour identité de requête et attente des lecteurs
  de cache avant purge réussi.
- Installeur testé sur serveur local : téléchargement partiel/trop grand,
  exécutable invalide et version différente gardent l'ancien outil intact
  et nettoient le temporaire. Cas valide installé, permissions 0700, progrès
  final 100 %. Le test a trouvé `ETXTBSY` : fermeture du descripteur original
  de `NamedTempFile` ajoutée avant de lancer le candidat. Priorité chemin
  explicite → outil géré → PATH vérifiée. Aucun téléchargement GitHub réel.
- Capture utilisateur `Capture d'écran_20261108_200806.png` : INFO
  `blade_graphics::hal::resource` création/destruction d'atlas. Le nouveau
  diagnostic était trop large. Filtre corrigé : WARN/ERROR externes conservés,
  INFO Sion conservés, DEBUG Sion temporaire ; INFO/DEBUG externes rejetés
  même en mode détaillé, pour la console comme les fichiers. Test dédié réussi.
  Pour le binaire release antérieur : `RUST_LOG=warn` calme sa console à la
  prochaine ouverture ; cela n'applique pas le correctif du journal fichier.
- **69 tests GPUI réussis, 2 ignorés**, compilation native réussie (dernier
  contrôle : 7,46 s), contrôle minimal sans moteurs optionnels réussi et
  `cargo check --lib` Tauri réussi (43,51 s). **745 clés FR/EN** vérifiées.
  Le contrôle minimal final, depuis le dossier GPUI et son cache partagé,
  est aussi réussi après le correctif de console (4,41 s). Code sauvegardé
  dans `ccced63` ; captures et journaux du lot conservés dans les artefacts.
  Ne pas annoncer toute la suite de tests Tauri ni un essai vocal réel.
- Le contrôle minimal a utilisé par erreur un dossier cible neuf (2 min 02 s)
  depuis la racine ; succès obtenu, sans continuer cette reconstruction.
  Pour les prochains contrôles, se placer dans `sion-gpui` ou `src-tauri`
  pour reprendre leurs configurations et le cache partagé.
- Harnais : attentes de réponse et de persistance ajoutées avant assertions
  de chemins. Sur Xvfb seul, un premier rendu vide déclenche une nouvelle
  configuration de notre fenêtre privée, sans toucher au bureau. Les outils
  Xvfb/Lavapipe ont été restaurés dans `artifacts/headless-tools` (ignoré par
  Git) pour survivre au reboot ; le lanceur isolé les détecte. Pas
  d'installation système ni d'accès au compte réel, au micro ou aux sons.

Question utilisateur sur le fond animé : FFmpeg lit/décode en boucle, le
lecteur Rust cadence et GPUI affiche des images BGRA (12 images/s, sans son,
décodage logiciel). Le processus reste actif tant que le fond est utilisé,
y compris sans focus. GPUI 0.2.2 ne fournit pas de lecteur MP4/WebM ; son
API publique `paint_surface` est réservée à macOS dans cette version.

**Prochain travail de performance vidéo** : mesurer le décodage et le
renouvellement des textures avant de choisir une intégration directe ou
matérielle. Le chemin courant appelle `drop_image` à chaque remplacement ;
`BladeAtlas::remove` de GPUI 0.2.2 détruit un atlas devenu vide. Cela explique
le cycle observé sans prouver à lui seul une fuite ou la cause de toutes les
saccades. Étudier une mise à jour de texture réutilisable avec mémoire bornée,
garder l'animation d'une fenêtre visible sans focus, vérifier la suspension
lorsqu'elle est réellement masquée. Aucun de ces changements de moteur
vidéo n'est encore implémenté dans ce lot.

Autres suites : mise à jour GPUI/capture Windows, découpeur à poignées,
éditeur des sons et profils Tauri, puis albums/lecteurs, sondages/épinglés,
transcription et comparaison des captures. Le prochain paquet optimisé doit
être reconstruit depuis le nouveau commit et vérifié ; `dist/gpui` reste
l'archive des imports `eff3842` tant que ce paquetage n'a pas été fait.

### Précisions après les nouveaux manques et la question sur un lecteur Rust

Les constats ajoutés à `parite-gpui.md` sont un audit des sources, pas des
correctifs annoncés : aucun accès admin, carte de fonds ou gestionnaire de
pièces jointes n'a été réparé dans cette étape de documentation.

- Navigation : `sidebar_rooms` restreint les salons aux enfants de l'espace
  courant ; le bouton serveur Tauri est dans `ServerHeader` et `RailServeurs`.
  GPUI n'en reproduit pas encore les deux accès. Vérifier les droits globaux
  dès la connexion, sans dépendre de l'ouverture du Compte.
- Modèles : les états manquants et en cours de détection doivent être séparés.
  Les modèles Tauri réutilisés sont actuellement protégés en lecture ; porter
  un bouton Supprimer implique de définir son action réelle, pas seulement son
  libellé. Ne supprimer aucun actif pendant les contrôles.
- Chat : même action de sélecteur local derrière Vidéo et Fichier ; l'import
  externe complet Tauri (formats, résolution, taille, progression et annulation)
  n'est pas couvert par le découpage URL des boards. L'envoi local doit aussi
  passer par la préparation de pièces jointes pour le collage et le dépôt.

Un moteur vidéo peut être intégré au processus Rust. Sources primaires lues :
[GStreamer Rust](https://github.com/GStreamer/gstreamer-rs),
[ffmpeg-next](https://docs.rs/ffmpeg-next/latest/ffmpeg_next/),
[gpui-video-player](https://github.com/cijiugechu/gpui-video-player) et son
`src/video.rs`, ainsi que le rendu libmpv. Pas de moteur sélectionné ni installé.
Le code de gpui-video-player utilise un appsink et des tampons CPU lisibles :
sa seule présence ne prouve pas une chaîne sans copie ou une baisse de CPU/RAM.
L'accélération dépend du pipeline, des codecs, des plugins et du pilote.

**Contrainte historique de Sion retrouvée** : `docs/lecteur-video-natif.md`
et l'en-tête de `src-tauri/src/lecteur_video.rs` documentent un essai direct
`ffmpeg-next` ayant rencontré une collision de symboles FFmpeg avec la copie
statique de LiveKit/libwebrtc. Le processus séparé avait isolé ces symboles.
Reproduire ce point sur les dépendances actuelles avant de généraliser ce
résultat historique ou de choisir un nouveau moteur. Rust autorise l'intégration
d'une bibliothèque vidéo ; ce contexte propre au projet doit guider le test.

Pas de changement au binaire ni de compilation relancée pour cet inventaire.
Les changements utilisateur Tauri/Android restent séparés.
