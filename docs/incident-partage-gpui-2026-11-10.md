# Mémoire graphique du partage reçu — 10 novembre 2026

Le signalement concerne la réception du partage d'écran d'un autre participant.
Les journaux privés locaux contiennent une hausse rapide de mémoire **du client
DRM de Sion**, alors que son RSS varie peu. Les valeurs suivantes sont exprimées
en Mio ; la VRAM globale de la carte n'est pas additionnée aux compteurs de Sion.

| Heure locale | RSS Sion | VRAM Sion | GTT Sion |
| --- | ---: | ---: | ---: |
| 21:08:35 | 498 | 122 | 26 |
| 21:09:35 | 504 | 6 434 | 26 |
| 21:10:35 | 519 | 19 974 | 9 434 |
| 21:11:35 | 639 | 128 | 26 |

Ce relevé prouve une croissance propre à Sion et sa libération ultérieure. Il
ne donne pas le geste exact effectué à chaque instant, ni une trace de panique
qui expliquerait à elle seule les deux interruptions signalées.

## Défaut

Chaque fenêtre GPUI possède son propre atlas. À la réception d'une nouvelle
image, `receive_voice` remplace `VideoPopout.frame` dans les fenêtres secondaires,
mais n'y appelle pas `Window::drop_image`. L'appel effectué dans la fenêtre
principale ne libère que l'atlas principal. Les textures des images déjà vues
s'accumulent donc dans chaque fenêtre détachée ou incrustation ouverte.

La correction du 9 novembre concernait un autre mécanisme : les transferts
en attente lorsque le dessin s'arrête. Elle ne couvrait pas ce défaut de
libération des images distinctes dans les fenêtres secondaires.

Deux défauts de cycle de vie accompagnent cette fuite : les boutons détacher
et incrustation consultent une table de fenêtres mais insèrent dans l'autre,
et la sortie d'appel ne ferme que l'une des deux tables.

`VideoPopout::set_frame` libère maintenant l'ancienne image dans l'atlas de sa
propre fenêtre. Les deux boutons utilisent chacun leur table, et la sortie
d'appel ferme les deux types de fenêtre.

## Validation

`build-scripts/check-gpui-share-stream.py` fournit des images synthétiques à la
vraie boîte aux lettres vidéo et au même traitement que les flux reçus. Les
boutons utilisent leurs vrais chemins d'ouverture de fenêtre. Le contrôle doit
être exécuté avec `build-scripts/run-gpui-headless.py` : Xvfb et Vulkan logiciel,
profil fictif, aucun appel ni capture de l'écran réel.

Les rapports et captures sont conservés dans
`sion-gpui/artifacts/share-stream-nov10/{baseline,fixed}`.

| Contrôle | Avant correction | Après correction |
| --- | --- | --- |
| Entrées et textures dans chaque fenêtre secondaire | 2 → 18 pour 16 nouvelles images | 1 à 2 sur tout le scénario |
| Flux régulier | Fuite reproduite sur chacun des deux chemins | 120 images avec dessin entre les mises à jour |
| Images reçues sans dessin intermédiaire, avec changement de taille | — | Trois séries de 200 images : 1920×1080, 640×360, 1280×720 |
| Pixels finaux | — | Vérifiés dans les deux fenêtres |
| Clics répétés / retrait du flux / sortie et nouvelle entrée d'appel | — | Nombre de fenêtres et fermeture vérifiés |

Le binaire de développement est reconstruit avec les fonctions vocales natives.
Le contrôle corrigé et `git diff --check` passent. Pour relancer le contrôle :

```sh
python3 build-scripts/run-gpui-headless.py -- python3 build-scripts/check-gpui-share-stream.py
```

L'option `--baseline` a été exécutée sur le code antérieur à la correction ;
elle attend volontairement la fuite et ne doit pas réussir sur le code corrigé.
Ce contrôle ne remplace pas un essai prolongé du partage sur le bureau
Wayland/AMD réel.
