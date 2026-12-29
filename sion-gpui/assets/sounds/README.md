# Sons Sion

Ces dix fichiers reprennent les MP3 de `src/assets/sounds`, en PCM signé
16 bits little-endian, mono, 48 kHz. Ils sont bornés à cinq secondes et
intégrés au binaire pour que les retours d’action démarrent sans conversion
FFmpeg. Le volume par défaut de 0,7 reprend `voiceChannelSounds.ts`.

Régénération : `python3 build-scripts/prepare-gpui-sounds.py`.
Les ressources d’origine et leurs conditions restent celles du projet.
