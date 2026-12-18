# Sion — `wgpu-core` 30.0.2

Sous Vulkan, `Queue::write_buffer` crée un `StagingBuffer` transitoire.
Certaines versions de `VK_LAYER_KHRONOS_validation` (dont la 1.4.363.1
mesurée) conservent une entrée par identifiant dans le registre des noms
après `vkDestroyBuffer`. La RAM augmente même quand la file est vide.

`0001-vulkan-staging-sans-nom.patch` ne transmet pas le nom de **ce** buffer
interne au HAL Vulkan. Il ne désactive ni la validation, ni les autres noms
de débogage, ni les noms de staging des autres backends. Le nom est absent,
pas une chaîne vide. Le contenu, les usages et la durée de vie du buffer ne
changent pas.

KhronosGroup/Vulkan-ValidationLayers#13312 corrige le registre côté système.
Sion ne distribue pas cette couche et ne peut pas imposer sa mise à jour.
Retirer le patch quand les couches prises en charge corrigent ce défaut ou
quand wgpu ne nomme plus ces objets ; vérifier d'abord sur la version témoin.

## Reproduction (Linux glibc, Vulkan et validation installés)

Depuis la racine, seul dans le processus de test :

```sh
bash build-scripts/run-gpui.sh --test staging_writes_do_not_accumulate_vulkan_names -- --ignored --nocapture
```

La sonde vérifie le chargement de la couche, vide la file après chaque lot,
mesure `mallinfo2` après chauffe et relit les valeurs de toute la destination.
Sur une couche déjà corrigée, un témoin vert ne prouve pas l'effet du patch.
