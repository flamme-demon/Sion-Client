# Mises à jour de LiveKit et lk-jwt-service

Ni LiveKit ni lk-jwt-service n’ont de dépôt apt. `sion-maj-binaires` les met à jour depuis leurs publications GitHub, chaque lundi à 3 h par cron. Continuwuity, lui, reste géré par apt.

Pour chaque outil décrit dans `sion-maj-binaires.conf`, le script :

1. cherche la dernière version stable de la **série autorisée** (`v1.13.` pour LiveKit, `v0.10.` pour lk-jwt-service). Une version plus récente hors série est seulement signalée dans le journal ;
2. refuse le fichier si GitHub ne publie pas son empreinte SHA-256, ou si elle ne correspond pas ;
3. sauvegarde l’ancien binaire dans `/var/lib/sion-maj-binaires/sauvegardes/<outil>/<version>`, en garde trois ;
4. remplace le binaire, redémarre le service et attend que son adresse de santé réponde, encore 5 s plus tard ;
5. sinon, remet l’ancien binaire et redémarre à nouveau.

Un redémarrage coupe les appels en cours quelques secondes, d’où le lundi à 3 h.

## Installation sur le serveur

```bash
sudo install -m 755 sion-maj-binaires /usr/local/sbin/
sudo install -m 644 sion-maj-binaires.conf /etc/
sudo install -m 644 sion-maj-binaires.cron /etc/cron.d/sion-maj-binaires
sudo sion-maj-binaires --marquer livekit-server 1.13.7   # versions déjà en place
sudo sion-maj-binaires --marquer lk-jwt-service 0.4.1
sudo sion-maj-binaires                                   # première passe, tout de suite
```

`--marquer` sert seulement à nommer les sauvegardes. Sans lui, la version en place est notée « inconnue ». Un binaire identique à celui de GitHub est reconnu sans redémarrage.

## Usage

```bash
sudo sion-maj-binaires --essai            # ce qui serait installé, sans rien changer
sudo sion-maj-binaires --seul livekit-server
journalctl -t sion-maj-binaires           # ce qu’ont fait les passages du lundi
```

Après une mise à jour faite à la main, lancer `--marquer` avec la nouvelle version. Pour revenir en arrière à la main : `sudo install -m 755 /var/lib/sion-maj-binaires/sauvegardes/<outil>/<version> /usr/local/bin/<binaire>`, redémarrer le service et lancer `--marquer`.

Passer à une nouvelle série (LiveKit 1.14, lk-jwt-service 0.11…) reste une décision humaine : lire les notes de version, puis changer la colonne « série » de `/etc/sion-maj-binaires.conf`. lk-jwt-service 0.10 déclare obsolète le mode autonome qu’utilise Sion. Une série qui le retire ne doit pas être autorisée tant que Continuwuity ne gère pas MSC4195.

## Tests

```bash
python3 -m unittest discover -s server/maj-binaires -p 'test_*.py'
```

Ils utilisent un faux GitHub local et un faux `systemctl` : ni réseau, ni root, ni service touché.
