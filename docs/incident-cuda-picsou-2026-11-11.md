# Arrêts à l'entrée en vocal — diagnostic du 11 novembre 2026

Archive examinée : `sion-diagnostic-2.0.2-1794412368.zip`, Sion 2.0.2,
Linux x86_64. Elle contient un journal et ses métadonnées. Les métadonnées
signalent deux rapports mémoire disponibles, mais aucun n'est inclus dans
l'archive. Aucune panique Rust ni pile native ne figure dans le journal.

## Constat

Plusieurs tentatives d'entrée en vocal sont suivies d'un nouveau démarrage.
À 15:47:10, 15:47:31, 15:47:58, 15:50:13 et 15:50:31 UTC, le journal s'arrête
sur `CudaContext error CUDA_ERROR_OUT_OF_MEMORY`. Des sondes NVENC et VAAPI
échouent aussi. Le problème apparaît également lors d'une tentative dans un
autre salon ; il n'est donc pas démontré qu'il dépend du seul salon signalé.

Les tentatives réussies atteignent ensuite `session SFU établie`, puis la
publication du microphone. La séquence des échecs oriente vers l'initialisation
des codecs, avant cette étape, plutôt que vers le texte du salon.

## Défaut corrigé

Dans `vendor/webrtc-sys/src/nvidia/cuda_context.cpp`, une macro commune aux
fonctions booléennes renvoyait le `CUresult` reçu en cas d'erreur. Ces erreurs
sont non nulles : `CUDA_ERROR_OUT_OF_MEMORY` vaut 2. La conversion en booléen
renvoyait donc `true`, sans contexte créé. La fabrique NVDEC poursuivait alors
son traitement et appelait `GetContext` sur un contexte invalide.

La macro renvoie désormais `false` pour tout échec CUDA. La fabrique existante
refuse ainsi NVDEC et laisse la négociation utiliser les autres décodeurs
disponibles. Le changement couvre aussi les échecs de lecture de version,
de choix du périphérique et de lecture de son nom.

Ce défaut est reproduit et corrigé dans les sources. La concordance avec les
dernières lignes du journal en fait une cause probable des arrêts signalés ;
les rapports natifs et un nouvel essai sur la machine concernée restent
nécessaires pour confirmer le diagnostic de bout en bout.

## Validation isolée

```sh
python3 build-scripts/check-cuda-context.py
```

Le contrôle compile le vrai fichier C++ avec un pilote CUDA simulé et une
fausse bibliothèque de chargement. Il ne charge pas le pilote du bureau et
ne requiert ni GPU NVIDIA, ni toolkit CUDA, ni appel vocal.

- Ancien code conservé temporairement : échec sur l'erreur de création du
  contexte, car `Initialize()` renvoie `true`.
- Code corrigé : 700 cycles pour chaque signature d'API CUDA 12 et CUDA 13,
  soit 1 400 cycles au total. Chaque cycle comprend échec, nouvelle tentative,
  utilisation, deux propriétaires partageant un contexte, puis libération.
- Sept échecs sont injectés : version, initialisation, nombre de périphériques,
  choix du périphérique, nom, création et création sans contexte.
- Le pilote simulé vérifie que les handles reviennent à zéro, qu'un propriétaire
  restant peut encore utiliser le contexte et qu'aucun handle n'est détruit
  deux fois. Aucun thread, callback ou nouvel arc de propriété n'est ajouté
  dans le correctif ; le singleton garde le handle jusqu'à sa dernière référence.

Ces tests ne constituent pas un essai du pilote NVIDIA réel. Le toolkit CUDA
n'est pas installé sur la machine d'analyse ; aucun nouveau binaire embarquant
les codecs NVIDIA corrigés n'a été produit par ce contrôle.

## Contournement pour la 2.0.2

La version `v2.0.2` vérifie déjà `LK_DISABLE_NVDEC` avant ses sondes CUDA de
décodage. Lancer l'AppImage avec `LK_DISABLE_NVDEC=1` permet de tester le parcours
sans NVDEC. Ce contournement ne coupe pas l'encodage NVENC ni les autres usages
du GPU ; sa sonde NVENC gère déjà l'échec de création directement.

Pour confirmer la pile du crash, réexporter depuis la machine concernée en
cochant **Inclure les rapports mémoire dans l’export** dans le diagnostic avancé.

Référence des codes CUDA :
[documentation NVIDIA](https://docs.nvidia.com/cuda/cuda-driver-api/cuda_driver_api/group__CUDA__TYPES.html).
