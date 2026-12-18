# Polices natives

Les entrées Roboto/Outfit sont les polices de Sion, sous licence OFL dans
ce dossier. Noto Sans Mono est le repli monospace Linux de la référence ;
son fichier original et sa licence `NOTO-OFL.txt` sont conservés également.

`python3 build-scripts/prepare-gpui-fonts.py` produit les faces statiques
`Sion Sans`, `Sion Heading` et `Sion Mono`. Il requiert fontTools et brotli
pour préparer les fichiers ; l'application n'en dépend pas.

GPUI 0.2.2 ne propose pas de propriété d'espacement des lettres. Ces
dérivés ajoutent l'avance de 0,01 em du CSS aux glyphes et utilisent des
noms distincts. Les originaux, les crédits et les licences sont conservés.

`noto-color-emoji.ttf` est la police Noto Color Emoji de Google, sous OFL
(`NOTO-EMOJI-LICENSE.txt`). Ses glyphes PNG sont extraits en mémoire après
composition Unicode par rustybuzz, puis affichés comme textures. Cela garde
les réactions en couleur sur les moteurs de texte qui substituent des
glyphes monochromes ou ne prennent pas en charge la police bitmap. Aucun
téléchargement d’emoji n’est nécessaire à l’exécution.

`DejaVuSans-Bold.ttf` (licence libre de Bitstream Vera, domaine public pour
les ajouts DejaVu) est intégrée par `cursor_overlay.rs` pour l'étiquette du
nom sous chaque pointeur distant. Elle venait de l'overlay du client Tauri
bureau, retiré en décembre 2026.
