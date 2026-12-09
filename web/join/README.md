# join.sionchat.fr

La page qui ouvre les liens d'invitation de Sion. C'est l'équivalent de
matrix.to : `https://join.sionchat.fr/#/<adresse>[/<événement>]?via=…`.

- Elle affiche le salon, l'espace ou la personne. L'aperçu vient de
  `/_matrix/client/v1/room_summary`, demandé par le navigateur au serveur du
  salon, sans compte ni suivi. Un salon réservé à ses membres n'a pas
  d'aperçu (403).
- « Ouvrir dans Sion » passe par `sion:` (`sion-gpui/src/deep_links.rs`,
  installeurs). Le format est celui des URI `matrix:`, lu par `adresse_espace`.
- Les autres applications Matrix suivent les formats de lien de matrix.to
  (`src/open/clients`, Apache-2.0).
- Les téléchargements viennent de la dernière version publiée sur GitHub,
  bêta comprise : voir `WITH_PRERELEASES` dans `app.js`.

Aperçu local, avec les données d'exemple de `preview/sample.js` et sans
réseau pour l'aperçu :

```sh
bash build-scripts/build-join-page.sh /tmp/join --preview
python3 -m http.server -d /tmp/join 8000
```

Sans `--preview`, c'est la page déployée. Le workflow
`.github/workflows/join-page.yml` la publie sur GitHub Pages à chaque
modification arrivée sur `main`. Le domaine et le HTTPS se règlent dans
Settings › Pages.
