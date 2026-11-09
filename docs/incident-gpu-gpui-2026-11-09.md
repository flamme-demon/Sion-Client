# Incident graphique GPUI du 9 novembre 2026

La release issue du lot `962239a`, terminée le 8 novembre à 22 h 50 locale,
est restée lancée presque douze heures. À 9 h 45 le lendemain, le noyau AMD
signale `Not enough memory for command submission!`, puis
`amdgpu_vm_validate() failed`. KWin perd son contexte graphique ; Sion observe
la perte du périphérique Vulkan à 9 h 45 min 48 s et panique dans Blade.
Le second `PoisonError`, puis l'abandon pendant le destructeur, suivent cette
première panne. Les avertissements Cargo ne l'expliquent pas.

Sion est le suspect principal : l'utilisateur l'a laissé fonctionner toute
la nuit, et notre extension d'atlas contient bien une accumulation non bornée.
Les journaux ne contiennent pas les compteurs mémoire d'avant l'incident ;
on ne peut donc pas mesurer rétrospectivement le volume exact de cette fuite
ni exclure une autre contribution à la perte globale du contexte graphique.

## Défaut reproduit et correction

`Window::reuse_image` mettait à jour une texture existante, mais chaque appel
réservait immédiatement un nouveau tampon dans le `BufferBelt` GPU et ajoutait
un transfert. Ces tampons n'étaient recyclables qu'après soumission d'un
dessin. Une fenêtre Wayland masquée/minimisée peut ne plus dessiner alors que
ses fonds continuent à fournir de nouvelles images : l'atlas conservait donc
toutes les images intermédiaires malgré la file de décodage déjà bornée.

Le correctif conserve uniquement les derniers pixels **en mémoire CPU** pour
chaque tuile. Le tampon de staging GPU est réservé dans `before_frame`, juste
avant la soumission effective. Une suppression annule le transfert en attente
et l'initialisation éventuelle de la texture libérée. Le rendu d'un fond
visible reste animé lorsque la fenêtre n'a simplement plus le focus.

L'audit du code des fenêtres de mèmes Wayland montre un autre parcours :
deux tampons SHM réutilisés par fenêtre, détruits avec leur pool à la fermeture
(`meme_pop_wayland.rs`). Ce constat de code ne remplace pas un essai Wayland
prolongé ; le défaut mesuré ci-dessous concerne l'atlas Blade de l'interface.

## Vérification isolée

Le contrôle `build-scripts/check-gpui-atlas-stall.py` fait arriver les images
dans un seul callback UI, sans dessin intermédiaire, sur Xvfb/Lavapipe privés.
Il utilise le vrai atlas Blade et ne sollicite ni le GPU du bureau, ni KDE,
ni le compte Matrix, ni le son. Les images synthétiques sont en 1280×720 BGRA.

| Version | Images reçues sans dessin | Transferts gardés | Mémoire des transferts en attente |
| --- | ---: | ---: | ---: |
| Ancienne | 64 | 64 | 225 Mio |
| Corrigée, chacune des trois séquences | 2 000 | 1 | 3,52 Mio |
| Corrigée, après suppression | — | 0 | 0 |

Le nombre de textures et de clés reste identique pendant chaque séquence.
Le contrôle vérifie les pixels de la dernière image, la reprise du dessin
et la fermeture normale. Les rapports bruts et captures sont conservés dans
`sion-gpui/artifacts/gpu-crash-nov9/{baseline,fixed}`. Ce test reproduit le
défaut d'accumulation ; il ne simule pas douze heures de bureau AMD réel.
Les tests GPUI passent : **73 réussis, 2 ignorés**, y compris la lecture des
compteurs DRM et de leurs unités. La compilation de développement est réussie.

## Mesures ajoutées pour le prochain essai prolongé

Une fois par minute, un relevé numérique est écrit dans les journaux privés
rotatifs existants, sans flot supplémentaire dans la console : RSS du
processus, pic RSS, compteurs DRM de ses clients dédupliqués, VRAM/GTT globale
des cartes AMD disponibles. Les compteurs par client et ceux de toute la
carte sont séparés ; ils ne sont pas additionnés. Aucun compte, document,
nom de processus tiers ou ligne de commande n'est collecté. Un relevé est
également ajouté lors d'une panique, s'il est encore lisible.

La release applicative `006e599` est reconstruite le 9 novembre (12 min 38,
quatre cœurs). Module optimisé : contrôles pixels/PCM et cadence réussis ;
archive déplacée et démarrage/fermeture sur profil vide vérifiés en rendu
logiciel privé. La stabilité nocturne sur le vrai bureau reste à confirmer.
Le moteur FFmpeg intégré décode actuellement sur CPU ; ce défaut
concerne l'envoi des images à l'atlas GPUI, aussi utilisé avec le moteur externe.
