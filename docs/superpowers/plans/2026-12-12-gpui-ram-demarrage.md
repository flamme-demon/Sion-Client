# Sion GPUI — Réduire la RAM au démarrage sans perdre de fonctionnalités

> **Pour l’exécution :** utiliser `superpowers:subagent-driven-development` ou `superpowers:executing-plans`. Valider la mesure avant de modifier le rendu.

**Objectif :** réduire la mémoire réellement imputable à Sion au démarrage sans retirer Vulkan, le secours OpenGL, les polices, les animations, les codecs ni le partage d’écran.

**Architecture :** mesurer d’abord debug et release à état identique. Ensuite, si le chargement simultané des deux backends a un coût mesurable, initialiser Vulkan en premier et différer OpenGL jusqu’à un échec d’initialisation Vulkan. Les deux comparaisons restent distinctes.

**Périmètre :** GPUI Linux. Pas de changement Tauri ni de redémarrage de l’instance active. Le correctif des paliers est suivi dans `2026-12-12-gpui-ram-staging-vulkan.md` ; garder son état identique entre les variantes d’une comparaison.

## Point de départ — mesure, pas fuite de démarrage

Le relevé bêta.5 debug après démarrage donnait **455 Mio RSS / 316 Mio PSS**. Principaux postes imputés au processus : binaire **133 Mio**, tas/piles/buffers anonymes **115 Mio**, bibliothèques graphiques **34 Mio** dont **22 Mio** de validation Vulkan chargée par le debug, polices **23 Mio**, bibliothèques vidéo **7,5 Mio hors buffers**. La pile graphique compte **151 Mio en RSS**, principalement parce que le RSS lui compte intégralement des bibliothèques partagées. Ne pas annoncer ces 151 Mio comme un gain potentiel, ni prendre la taille du binaire sur disque pour sa mémoire résidente.

## Lot 1 — Comparer debug et release

- [x] Construire le même état source avec `bash build-scripts/run-gpui.sh --build-only` et `bash build-scripts/run-gpui.sh --release --build-only`. Utiliser des cibles séparées et le même mode de construction vidéo. Vérifier l’identité des binaires et du module vidéo effectivement mappé. Ne rien reconstruire par-dessus un binaire conservé comme référence.
- [x] Démarrer chaque variante **sans `--preview`** (réservé au debug), dans un profil vierge via `SION_GPUI_DATA_DIR`, sans compte ni raccourcis globaux. Prendre l’écran de connexion comme référence commune. Alterner au moins **trois lancements par variante** sur le même affichage (Wayland puis X11 pour la compatibilité), GPU, résolution et état de fenêtre. Ne pas comparer l’aperçu debug à l’écran de connexion release.
- [x] Consigner le délai jusqu’à la première image visible, le pic RSS puis RSS, PSS et mémoire anonyme à **30 s et 120 s**. Relever les fichiers mappés, la couche de validation et la VRAM par client DRM ; publier médiane et dispersion sur chaque poste. Ce lot est terminé quand on sait combien coûte réellement le debug, indépendamment de la taille des fichiers et des bibliothèques simplement présentes en RSS.

## Lot 2 — Différer le backend OpenGL sans perdre le secours

- [x] **Confirmer le coût.** `sion-gpui/vendor/gpui-pre-wgpu/src/wgpu_context.rs:486` demande `VULKAN | GL`, et wgpu initialise les backends demandés. Dans une variante de mesure isolée, forcer Vulkan seul et reprendre le protocole à build égal. Vérifier au niveau de wgpu quel backend est choisi ; la présence de bibliothèques GL dans les maps ne suffit pas, d’autres composants peuvent les charger. S’il n’y a pas de gain PSS reproductible supérieur à la dispersion, ou de gain de démarrage sans régression de RAM, ne pas introduire le changement produit.
- [x] **Si le gain est confirmé, préserver le comportement.** Tracer les appels de création de surface, de sélection de l’adaptateur et d’ouverture de la première fenêtre dans `gpui-pre-wgpu` et `gpui-pre-linux`. Initialiser Vulkan d’abord ; si l’initialisation ne permet pas un rendu compatible (surface, adaptateur ou périphérique), retenter avec OpenGL. Conserver les préférences et la sélection du GPU existantes ; ne pas modifier la gestion des pertes de périphérique en cours de session. Livrer via les patchs suivis sous `vendor-patches/sion-gpui/`, puis régénérer le vendor.
- [x] **Vérifier les deux chemins.** Sur Wayland et X11 : Vulkan disponible → ouverture sans initialisation GL par wgpu ; Vulkan indisponible → repli GL et rendu ; aucun backend viable → échec explicite, sans boucle. Comparer première image, fenêtre et redimensionnement, texte/emoji, fond animé, lecture vidéo et partage affiché. Valider aussi sur GPU réel le cas normal : Lavapipe est un test fonctionnel, pas une mesure de gain sur Radeon. Exécuter les contrôles vendor et `run-gpui.sh --check` / `--test` si du code a changé.
- [x] **Décider sur chiffres.** À profil de build égal, garder le changement uniquement si le gain se répète au-delà du bruit et si les contrôles de rendu et de repli passent. Sinon conserver l’initialisation actuelle. Étudier les polices ou le chargement d’autres composants séparément, sans supprimer les fallbacks ni promettre de gain avant mesure.

## Résultats et décision — conserver Vulkan en premier sous Linux

**Ce qui change :** sur la première fenêtre, tester Vulkan matériel seul. Si la
surface, l’adaptateur ou le périphérique ne conviennent pas, recréer ensemble
l’instance et la surface avec la sélection Vulkan + GL d’origine. Conserver
cette sélection en présence de `ZED_DEVICE_ID`. Les fenêtres suivantes partagent
le contexte. Le test sans pilote a révélé une panique de démarrage : Sion
journalise désormais l’erreur, quitte via GPUI et renvoie le code 1.

**Protocole.** Écran de connexion vierge, sans `--preview`, sortie 1 440 × 900,
Sway privé, Wayland natif puis X11 via XWayland, Radeon RX 7900 XTX / RADV.
Trois paires par affichage et par comparaison, ordre alterné, démarrages décalés
de 3 s ; les fenêtres de mesure se chevauchent. Valeurs : médiane [min–max],
mémoire en Mio. La première image est détectée par capture, pas par un timestamp
GPU. VRAM : un seul client DRM par processus. Le module vidéo n’est pas chargé
sur l’écran de connexion. La validation Vulkan est mappée en debug, pas en release.

- **Référence** : même état source, debug `b8f9baff3` contre release `5a19d8321`
  (préfixes SHA-256). Ne pas attribuer cet écart à l’initialisation différée de GL.
- **Comparaison du correctif** : debug avec staging corrigé dans les deux cas,
  initialisation simultanée `cbd59fb75` contre Vulkan prioritaire `1ccb544dc`.
  Les mesures précèdent la gestion propre de l’échec sans pilote. Le debug final
  `759858d66` et la release `2bf52379f` ont fait l’objet d’un nouveau contrôle
  fonctionnel : ouverture sur RADV en Wayland et XWayland, repli et absence
  de pilote sur Xvfb. Les deux profils passent la sonde de repli.

| Affichage et variante | Première image (s) | Pic RSS à 120 s | VRAM à 120 s |
|---|---:|---:|---:|
| Wayland · réf. debug | 0,740 [0,578–0,752] | 275,9 [271,3–280,2] | 79,0 [79,0–79,0] |
| Wayland · réf. release | 0,503 [0,425–0,518] | 234,6 [232,0–239,6] | 79,0 [79,0–79,0] |
| X11 · réf. debug | 0,528 [0,419–0,671] | 267,8 [266,9–268,8] | 73,0 [73,0–73,0] |
| X11 · réf. release | 0,383 [0,303–0,474] | 228,9 [227,8–229,8] | 70,4 [70,4–70,4] |
| Wayland · debug Vulkan + GL | 0,854 [0,659–1,005] | 271,7 [261,8–277,3] | 79,0 [79,0–79,0] |
| Wayland · debug Vulkan prioritaire | 0,613 [0,593–0,748] | 225,0 [224,6–233,1] | 68,7 [68,7–68,7] |
| X11 · debug Vulkan + GL | 0,542 [0,407–0,559] | 279,7 [279,6–280,1] | 73,0 [70,4–73,0] |
| X11 · debug Vulkan prioritaire | 0,490 [0,367–0,501] | 235,0 [234,8–235,4] | 62,7 [62,7–62,7] |

| Affichage et variante | s | RSS | PSS | Anonyme |
|---|---:|---:|---:|---:|
| Wayland · réf. debug | 30 | 277,1 [255,8–280,9] | 150,0 [121,2–153,2] | 47,7 [42,9–47,9] |
| Wayland · réf. debug | 120 | 252,3 [246,7–280,2] | 120,7 [115,2–146,8] | 47,4 [43,0–47,7] |
| Wayland · réf. release | 30 | 235,5 [222,1–239,3] | 117,6 [104,1–121,3] | 34,2 [29,2–34,3] |
| Wayland · réf. release | 120 | 221,3 [216,5–239,6] | 103,3 [98,4–121,7] | 34,2 [29,6–34,3] |
| X11 · réf. debug | 30 | 267,5 [267,3–268,4] | 132,1 [128,3–142,0] | 42,2 [42,0–42,3] |
| X11 · réf. debug | 120 | 267,8 [266,9–268,8] | 130,7 [129,3–131,9] | 42,4 [42,4–42,6] |
| X11 · réf. release | 30 | 229,0 [227,1–230,0] | 110,0 [105,5–110,6] | 29,9 [27,9–31,5] |
| X11 · réf. release | 120 | 228,9 [227,8–229,8] | 108,3 [105,9–109,3] | 30,3 [28,3–31,5] |
| Wayland · debug Vulkan + GL | 30 | 254,7 [251,4–277,8] | 120,1 [113,2–139,8] | 42,5 [42,5–44,8] |
| Wayland · debug Vulkan + GL | 120 | 255,4 [241,9–270,8] | 126,9 [106,9–132,5] | 42,7 [42,6–44,9] |
| Wayland · debug Vulkan prioritaire | 30 | 223,5 [212,3–233,6] | 122,8 [108,6–130,2] | 38,1 [38,1–38,1] |
| Wayland · debug Vulkan prioritaire | 120 | 221,8 [205,4–223,6] | 118,0 [104,7–127,9] | 38,3 [38,3–38,3] |
| X11 · debug Vulkan + GL | 30 | 279,8 [279,8–280,7] | 144,9 [140,0–144,9] | 47,6 [46,3–49,8] |
| X11 · debug Vulkan + GL | 120 | 279,7 [279,6–280,0] | 144,7 [141,8–144,9] | 47,3 [45,9–49,4] |
| X11 · debug Vulkan prioritaire | 30 | 235,2 [235,1–235,5] | 135,6 [133,5–137,8] | 43,0 [42,9–43,6] |
| X11 · debug Vulkan prioritaire | 120 | 235,0 [234,8–235,4] | 137,7 [132,6–138,0] | 42,7 [42,3–43,2] |

À 120 s, le PSS médian baisse de **7,0 Mio sous X11**. Sous Wayland la
baisse médiane est de **8,9 Mio**, mais le PSS varie selon les pages partagées :
une paire sur trois se dégrade de 1,0 Mio. Un contrôle Wayland supplémentaire
en série, sans chevauchement, donne 157,46 → 147,89 Mio de PSS et 49,95 →
45,07 Mio anonymes. Le gain en mémoire anonyme et en délai de première image
se répète sur toutes les paires de confirmation. Le gain RSS ne correspond pas
à autant de RAM privée libérée. Il ne faut pas soustraire ces valeurs aux
459 Mio relevés dans une session connectée.

**Contrôles fonctionnels.** Wayland et XWayland : `Native(Vulkan)` avec RADV
sans Gallium chargé au login ; `Native(Gl)` après un seul repli sans Vulkan
ou avec Vulkan logiciel et OpenGL matériel. Rendu et redimensionnement de la
fenêtre vérifiés ; sans aucun pilote, sortie 1 sans panique ni boucle. La
[sonde de repli](../../../build-scripts/check-gpui-backends.py) automatise les
deux cas d’indisponibilité sous Xvfb. Le partage d’écran est simulé ; pas de
validation matérielle multi-GPU ni de session utilisateur modifiée.
