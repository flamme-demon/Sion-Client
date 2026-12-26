"""Tests of sion-maj-binaires, without network or root.

A fake local GitHub serves the list of versions and the published files; a fake
systemctl records the restarts and reports the service as stopped when the
installed binary contains "casse".

python3 -m unittest discover -s server/maj-binaires -p 'test_*.py'
"""

import hashlib
import http.server
import io
import json
import os
import subprocess
import tarfile
import tempfile
import threading
import unittest
from pathlib import Path

SCRIPT = Path(__file__).with_name("sion-maj-binaires")
ELF = b"\x7fELF"

FAUX_SYSTEMCTL = """#!/bin/sh
echo "$*" >> "$SION_TEST_JOURNAL"
case "$1" in
  restart) exit 0 ;;
  is-active) grep -q casse "$SION_TEST_BINAIRE" && exit 3; exit 0 ;;
esac
exit 1
"""


class Silencieux(http.server.SimpleHTTPRequestHandler):
    def log_message(self, format: str, *args: object) -> None:
        pass


class Tests(unittest.TestCase):
    def setUp(self):
        self.dossier = Path(tempfile.mkdtemp())
        self.racine = self.dossier / "github"
        (self.racine / "assets").mkdir(parents=True)
        (self.racine / "sante").write_text("OK")
        gestion = lambda *a, **k: Silencieux(*a, directory=str(self.racine), **k)
        self.serveur = http.server.ThreadingHTTPServer(("127.0.0.1", 0), gestion)
        threading.Thread(target=self.serveur.serve_forever, daemon=True).start()
        self.url = f"http://127.0.0.1:{self.serveur.server_port}"

        self.binaire = self.dossier / "bin" / "outil"
        self.binaire.parent.mkdir()
        self.binaire.write_bytes(ELF + b"ancien")
        self.etat = self.dossier / "etat"
        self.journal = self.dossier / "systemctl.log"
        systemctl = self.dossier / "systemctl"
        systemctl.write_text(FAUX_SYSTEMCTL)
        systemctl.chmod(0o755)
        self.conf = self.dossier / "conf"
        self.configurer("v0.10.", "outil_linux_amd64")
        self.versions = []

    def tearDown(self):
        self.serveur.shutdown()
        self.serveur.server_close()

    def configurer(self, serie, fichier):
        self.conf.write_text(
            "# commentaire\n\n"
            f"outil  o/outil  {serie}  {fichier}  {self.binaire}  outil.service  {self.url}/sante\n"
        )

    def publier(self, tag, contenu, fichier="outil_linux_amd64", prerelease=False,
                draft=False, digest=True, faux_digest=False):
        (self.racine / "assets" / f"{tag}-{fichier}").write_bytes(contenu)
        empreinte = hashlib.sha256(b"autre" if faux_digest else contenu).hexdigest()
        self.versions.append({
            "tag_name": tag, "prerelease": prerelease, "draft": draft,
            "assets": [{
                "name": fichier,
                "browser_download_url": f"{self.url}/assets/{tag}-{fichier}",
                "digest": f"sha256:{empreinte}" if digest else None,
            }],
        })
        liste = self.racine / "repos" / "o" / "outil" / "releases"
        liste.parent.mkdir(parents=True, exist_ok=True)
        liste.write_text(json.dumps(self.versions))

    def lancer(self, *options):
        env = dict(os.environ,
                   SION_MAJ_CONF=str(self.conf), SION_MAJ_ETAT=str(self.etat),
                   SION_MAJ_API=self.url, SION_MAJ_SYSTEMCTL=str(self.dossier / "systemctl"),
                   SION_MAJ_ATTENTE="2", SION_MAJ_STABLE="0", SION_MAJ_SANS_JOURNAL="1",
                   SION_TEST_JOURNAL=str(self.journal), SION_TEST_BINAIRE=str(self.binaire))
        return subprocess.run(["bash", str(SCRIPT), *options], env=env,
                              capture_output=True, text=True, timeout=60)

    def redemarrages(self):
        if not self.journal.exists():
            return 0
        return self.journal.read_text().count("restart outil.service")

    def sauvegardes(self):
        dossier = self.etat / "sauvegardes" / "outil"
        return sorted(p.name for p in dossier.iterdir()) if dossier.exists() else []

    def test_installe_la_derniere_version_de_la_serie(self):
        self.publier("v0.9.0", ELF + b"0.9")
        self.publier("v0.10.1", ELF + b"0.10.1")
        self.publier("v0.10.0", ELF + b"0.10.0")
        resultat = self.lancer()
        self.assertEqual(resultat.returncode, 0, resultat.stdout + resultat.stderr)
        self.assertEqual(self.binaire.read_bytes(), ELF + b"0.10.1")
        self.assertEqual((self.etat / "outil.version").read_text(), "0.10.1\n")
        self.assertEqual(self.redemarrages(), 1)
        self.assertEqual(len(self.sauvegardes()), 1)
        self.assertTrue(self.sauvegardes()[0].startswith("inconnue-"))
        self.assertIn("installée, outil.service répond", resultat.stdout)

        resultat = self.lancer()
        self.assertEqual(resultat.returncode, 0)
        self.assertIn("à jour (0.10.1)", resultat.stdout)
        self.assertEqual(self.redemarrages(), 1)

    def test_essai_ne_change_rien(self):
        self.publier("v0.10.0", ELF + b"neuf")
        resultat = self.lancer("--essai")
        self.assertEqual(resultat.returncode, 0)
        self.assertIn("version inconnue → 0.10.0 à installer", resultat.stdout)
        self.assertEqual(self.binaire.read_bytes(), ELF + b"ancien")
        self.assertFalse(self.etat.exists())

    def test_hors_serie_prerelease_et_brouillon_ignores(self):
        self.publier("v0.10.0", ELF + b"0.10.0")
        self.publier("v0.11.0", ELF + b"0.11")
        self.publier("v0.10.5-rc1", ELF + b"rc", prerelease=True)
        self.publier("v0.10.9", ELF + b"brouillon", draft=True)
        resultat = self.lancer()
        self.assertEqual(resultat.returncode, 0, resultat.stdout)
        self.assertEqual(self.binaire.read_bytes(), ELF + b"0.10.0")
        self.assertIn("v0.11.0 est sortie, hors de la série autorisée v0.10.", resultat.stdout)

    def test_empreinte_fausse_ou_absente_refusee(self):
        self.publier("v0.10.0", ELF + b"pirate", faux_digest=True)
        resultat = self.lancer()
        self.assertEqual(resultat.returncode, 1)
        self.assertIn("empreinte SHA-256 incorrecte", resultat.stdout)
        self.assertEqual(self.binaire.read_bytes(), ELF + b"ancien")

        self.versions.clear()
        self.publier("v0.10.0", ELF + b"neuf", digest=False)
        resultat = self.lancer()
        self.assertEqual(resultat.returncode, 1)
        self.assertIn("pas d'empreinte SHA-256 publiée", resultat.stdout)
        self.assertEqual(self.binaire.read_bytes(), ELF + b"ancien")
        self.assertEqual(self.redemarrages(), 0)

    def test_pas_un_executable_refuse(self):
        self.publier("v0.10.0", b"<html>erreur</html>")
        resultat = self.lancer()
        self.assertEqual(resultat.returncode, 1)
        self.assertIn("pas un exécutable Linux", resultat.stdout)
        self.assertEqual(self.binaire.read_bytes(), ELF + b"ancien")

    def test_retour_arriere_si_le_service_ne_repond_plus(self):
        self.lancer("--marquer", "outil", "0.9.0")
        self.publier("v0.10.0", ELF + b"casse")
        resultat = self.lancer()
        self.assertEqual(resultat.returncode, 1)
        self.assertIn("retour à 0.9.0 réussi", resultat.stdout)
        self.assertEqual(self.binaire.read_bytes(), ELF + b"ancien")
        self.assertEqual((self.etat / "outil.version").read_text(), "0.9.0\n")
        self.assertEqual(self.redemarrages(), 2)
        self.assertEqual(self.sauvegardes(), ["0.9.0"])

    def test_archive_et_binaire_deja_installe(self):
        self.configurer("v1.13.", "outil_{v}_linux_amd64.tar.gz:outil-server")
        tampon = io.BytesIO()
        with tarfile.open(fileobj=tampon, mode="w:gz") as archive:
            for nom, contenu in [("LICENSE", b"MIT"), ("outil-server", ELF + b"1.13.11")]:
                info = tarfile.TarInfo(nom)
                info.size = len(contenu)
                archive.addfile(info, io.BytesIO(contenu))
        self.publier("v1.13.11", tampon.getvalue(), fichier="outil_1.13.11_linux_amd64.tar.gz")
        resultat = self.lancer()
        self.assertEqual(resultat.returncode, 0, resultat.stdout)
        self.assertEqual(self.binaire.read_bytes(), ELF + b"1.13.11")
        self.assertEqual(self.redemarrages(), 1)

        # Same binary already in place without a recorded version: nothing to
        # restart.
        (self.etat / "outil.version").unlink()
        resultat = self.lancer()
        self.assertEqual(resultat.returncode, 0, resultat.stdout)
        self.assertIn("1.13.11 déjà installée, version enregistrée", resultat.stdout)
        self.assertEqual(self.redemarrages(), 1)

    def test_jamais_de_retour_a_une_version_plus_ancienne(self):
        self.lancer("--marquer", "outil", "v0.10.4")
        self.publier("v0.10.2", ELF + b"vieux")
        resultat = self.lancer()
        self.assertEqual(resultat.returncode, 0)
        self.assertIn("0.10.4 installée, plus récente que 0.10.2", resultat.stdout)
        self.assertEqual(self.binaire.read_bytes(), ELF + b"ancien")

    def test_garde_trois_sauvegardes(self):
        self.lancer("--marquer", "outil", "0.10.0")
        for i in range(1, 6):
            self.publier(f"v0.10.{i}", ELF + f"0.10.{i}".encode())
            resultat = self.lancer()
            self.assertEqual(resultat.returncode, 0, resultat.stdout)
            os.utime(self.etat / "sauvegardes" / "outil" / f"0.10.{i - 1}", (i, i))
        self.assertEqual(self.sauvegardes(), ["0.10.2", "0.10.3", "0.10.4"])

    def test_marquer_et_options_invalides(self):
        resultat = self.lancer("--marquer", "inconnu", "1.0")
        self.assertEqual(resultat.returncode, 2)
        resultat = self.lancer("--seul", "inconnu")
        self.assertEqual(resultat.returncode, 1)
        self.assertIn("Aucun outil nommé inconnu", resultat.stdout)
        self.assertEqual(self.lancer("--nimporte").returncode, 2)


if __name__ == "__main__":
    unittest.main()
