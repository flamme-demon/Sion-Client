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
- `https://join.sionchat.fr/inscription#serveur=…&jeton=…[&expire=…]` :
  invitation à créer un compte, créée par un admin dans Sion (format de
  `src-tauri/sion-matrix/src/inscription.rs`). `inscription.html` est une
  copie de `index.html` ; le token reste après le `#`, la page ne demande
  au serveur de l'invitation que sa validité. C'est la seule adresse que
  l'app Android ouvre directement (App Links) : `.well-known/assetlinks.json`
  porte l'empreinte du certificat des APK publiés (celle que vérifie
  `build-scripts/verifier-cle-android.sh`). Le workflow publie ce dossier
  caché (`include-hidden-files`).
- Les téléchargements viennent de la dernière version stable publiée sur
  GitHub (`WITH_PRERELEASES` dans `app.js` ajoute les bêtas).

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
