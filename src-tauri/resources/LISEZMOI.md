# Ressources partagées

Les fichiers de ce dossier ne sont plus copiés dans un paquet : le client
Tauri bureau, qui les livrait à côté de l'exécutable, a été archivé en
décembre 2026. Ils sont intégrés à la compilation (`include_bytes!`).

- `camera/` : modèles de segmentation de personne et de détection de visage
  du flou et des fonds de caméra (`camera-effects/src/vision.rs`), pour l'APK
  Android et le client GPUI. Licences dans `camera/` et `camera-NOTICES.txt`.
- `silero-vad-v6.2-F32.gguf` : détecteur de voix de la transcription
  (`sion-gpui/src/transcription.rs`, `crates/sion-asr`). Licences dans
  `transcription-NOTICES.txt`.
