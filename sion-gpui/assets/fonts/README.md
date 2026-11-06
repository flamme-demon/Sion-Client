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
