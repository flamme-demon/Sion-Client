#!/usr/bin/env python3
"""Connexion et inscription du cœur Matrix face à de vrais serveurs, en local.

Démarre des serveurs jetables (Docker, 127.0.0.1 seulement, effacés à la fin) :
  - Continuwuity : inscription par token, page OAuth ;
  - Synapse « mail » : e-mail confirmé, conditions, règles de mot de passe, SSO ;
  - Synapse « captcha » : captcha sur la page de secours du serveur.
Une fausse boîte mail, un faux fournisseur de compte et un faux vérificateur de
captcha tournent dans ce script. Aucun compte réel, aucun service extérieur.

  python3 build-scripts/check-entrees.py            # tout, puis nettoyage
  python3 build-scripts/check-entrees.py --garder   # laisse les serveurs tourner

`navigateur <adresse>` est utilisé par le test Rust : il joue la personne dans
son navigateur (remplit les formulaires, suit les redirections jusqu'à Sion).
"""
import argparse
import email
import email.policy
import html
import html.parser
import http.cookiejar
import http.server
import json
import os
from pathlib import Path
import re
import secrets
import socketserver
import subprocess
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.parse
import urllib.request

ROOT = Path(__file__).resolve().parent.parent
CONTINUWUITY = os.environ.get("SION_BANC_CONTINUWUITY", "forgejo.ellis.link/continuwuation/continuwuity:v26.11.1")  # celle de sionchat.fr
SYNAPSE = os.environ.get("SION_BANC_SYNAPSE", "matrixdotorg/synapse:latest")
PORTS = {"cw": 6181, "mail": 6182, "captcha": 6183, "outils": 6184, "smtp": 6185}


# ── La personne dans son navigateur ─────────────────────────────────────────

class Formulaires(html.parser.HTMLParser):
    def __init__(self):
        super().__init__()
        self.formulaires, self.liens = [], []

    def handle_starttag(self, tag, attrs):
        a = dict(attrs)
        if tag == "form":
            self.formulaires.append({"action": a.get("action") or "", "method": (a.get("method") or "get").lower(), "champs": {}})
        elif tag == "input" and self.formulaires and a.get("name"):
            if a.get("type") != "checkbox" or "checked" in a or "required" in a:
                self.formulaires[-1]["champs"][a["name"]] = a.get("value") or ("true" if a.get("type") == "checkbox" else "")
        elif tag == "button" and self.formulaires and a.get("name"):
            self.formulaires[-1]["champs"].setdefault(a["name"], a.get("value") or "")
        elif tag == "a" and a.get("href"):
            self.liens.append(a["href"])


def naviguer(adresse, saisies):
    """Suit la page jusqu'au retour dans Sion (127.0.0.1, code ou loginToken)."""
    # Comme un vrai navigateur, 127.0.0.1 compte pour une adresse sûre : les
    # cookies `Secure` y circulent en http.
    regles = http.cookiejar.DefaultCookiePolicy(secure_protocols=("http", "https"))
    ouvreur = urllib.request.build_opener(urllib.request.HTTPCookieProcessor(http.cookiejar.CookieJar(regles)))

    def ouvrir(url, donnees=None):
        entetes = {"Sec-Fetch-Mode": "navigate", "Sec-Fetch-Dest": "document", "Sec-Fetch-Site": "none" if donnees is None else "same-origin"}
        try:
            reponse = ouvreur.open(urllib.request.Request(url, donnees, entetes), timeout=15)
        except urllib.error.HTTPError as e:
            reponse = e
        return reponse.geturl(), reponse.status, reponse.read().decode("utf-8", "replace")

    url, statut, page = ouvrir(adresse)
    for _ in range(12):
        retour = [k for k in urllib.parse.parse_qs(urllib.parse.urlsplit(url).query) if k in ("code", "loginToken", "error")]
        if retour and urllib.parse.urlsplit(url).port not in PORTS.values():
            print(f"retour dans Sion, HTTP {statut}")
            return
        lecteur = Formulaires()
        lecteur.feed(page)
        lien = next((l for l in lecteur.liens if "loginToken=" in l), None)
        if lien:
            url, statut, page = ouvrir(lien)
            continue
        if "Thanks!" in page or "You may now close this window" in page:
            print("captcha passé")
            return
        if "return to your device" in page:
            print("autre appareil accepté")
            return
        formulaire = next((f for f in lecteur.formulaires if set(f["champs"]) & set(saisies)), None) or (lecteur.formulaires or [None])[0]
        if statut >= 400 or not formulaire:
            sans_style = re.sub(r"(?s)<style.*?</style>", " ", page)
            texte = re.sub(r"\s+", " ", re.sub(r"<[^>]+>", " ", html.unescape(sans_style)))
            raise SystemExit(f"page inattendue (HTTP {statut}) {urllib.parse.urlsplit(url).path} : {texte[:500]}")
        # Une personne remplit ce qu'elle voit ; le reste garde sa valeur.
        champs = {nom: saisies.get(nom, valeur) for nom, valeur in formulaire["champs"].items()}
        if "g-recaptcha" in page:
            champs["g-recaptcha-response"] = "ok"
        donnees = urllib.parse.urlencode(champs).encode()
        cible = urllib.parse.urljoin(url, formulaire["action"]) if formulaire["action"] else url
        url, statut, page = ouvrir(cible, donnees) if formulaire["method"] == "post" else ouvrir(f"{cible.split('?')[0]}?{donnees.decode()}")
    raise SystemExit("trop de pages")


# ── Outils : fournisseur de compte, vérificateur de captcha, boîte mail ─────

COURRIERS = {}


class Outils(http.server.BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def rendre(self, statut, corps=None, **entetes):
        donnees = json.dumps(corps or {}).encode()
        self.send_response(statut)
        for nom, valeur in entetes.items():
            self.send_header(nom, valeur)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(donnees)))
        self.end_headers()
        self.wfile.write(donnees)

    def do_GET(self):
        url = urllib.parse.urlsplit(self.path)
        q = {k: v[0] for k, v in urllib.parse.parse_qs(url.query).items()}
        if url.path == "/sso/autoriser":
            cible = q["redirect_uri"] + "?" + urllib.parse.urlencode({"code": "ok", "state": q["state"]})
            return self.rendre(302, Location=cible)
        if url.path == "/sso/moi":
            return self.rendre(200, {"sub": "trinity-1", "login": "trinity", "name": "Trinity"})
        if url.path == "/courrier":
            return self.rendre(200, {"liens": COURRIERS.get(q["adresse"], [])})
        self.rendre(404)

    def do_POST(self):
        self.rfile.read(int(self.headers.get("Content-Length") or 0))
        if self.path == "/sso/jeton":
            return self.rendre(200, {"access_token": "x", "token_type": "Bearer"})
        if self.path == "/captcha":
            return self.rendre(200, {"success": True, "hostname": "captcha.test"})
        self.rendre(404)


class Boite(socketserver.StreamRequestHandler):
    """SMTP réduit au strict nécessaire ; garde les liens de chaque message."""

    def handle(self):
        dire = lambda texte: self.wfile.write((texte + "\r\n").encode())
        dire("220 banc")
        pour = []
        while ligne := self.rfile.readline().decode("utf-8", "replace").strip():
            ordre = ligne.upper()
            if ordre.startswith("RCPT TO:"):
                pour.append(re.search(r"<(.+?)>", ligne)[1])
                dire("250 ok")
            elif ordre == "DATA":
                dire("354 ok")
                brut = b""
                while (morceau := self.rfile.readline()) != b".\r\n":
                    brut += morceau
                message = email.message_from_bytes(brut, policy=email.policy.default)
                texte = message.get_body(("plain", "html")).get_content()
                for adresse in pour:
                    COURRIERS.setdefault(adresse, []).extend(re.findall(r"https?://[^\s\"<>]+", texte)[:1])
                dire("250 ok")
            elif ordre == "QUIT":
                dire("221 ok")
                return
            else:
                dire("250 ok")


class Serveur(socketserver.ThreadingTCPServer):
    allow_reuse_address, daemon_threads = True, True


# ── Serveurs Matrix jetables ────────────────────────────────────────────────

def docker(*args, **kw):
    return subprocess.run(["docker", *args], check=True, capture_output=True, text=True, **kw).stdout.strip()


def conteneur(nom):
    return f"sion-entrees-banc-{nom}"


def attendre(port, delai=60):
    limite = time.monotonic() + delai
    while time.monotonic() < limite:
        try:
            with urllib.request.urlopen(f"http://127.0.0.1:{port}/_matrix/client/versions", timeout=2):
                return
        except OSError:
            time.sleep(.3)
    raise SystemExit(f"serveur muet sur le port {port}")


def lancer_continuwuity(jeton):
    port = PORTS["cw"]
    reglages = {
        "SERVER_NAME": "cw.test", "DATABASE_PATH": "/tmp/db", "ADDRESS": "127.0.0.1", "PORT": port,
        "ALLOW_REGISTRATION": "true", "REGISTRATION_TOKEN": jeton, "ALLOW_FEDERATION": "false",
        "WELL_KNOWN__CLIENT": f"http://127.0.0.1:{port}", "TRUSTED_SERVERS": "[]",
    }
    env = [a for cle, valeur in reglages.items() for a in ("-e", f"CONTINUWUITY_{cle}={valeur}")]
    docker("run", "-d", "--rm", "--name", conteneur("cw"), "--network", "host", "--tmpfs", "/tmp", *env, CONTINUWUITY)


def premier_compte():
    """Un serveur Continuwuity neuf n'honore son token qu'après un premier compte,
    créé avec le token à usage unique de son journal."""
    adresse = f"http://127.0.0.1:{PORTS['cw']}/_matrix/client/v3/register"
    limite = time.monotonic() + 20
    trouve = None
    while not trouve and time.monotonic() < limite:
        sortie = subprocess.run(["docker", "logs", conteneur("cw")], capture_output=True, text=True)
        trouve = re.search(r"registration token (\S+)", re.sub(r"\x1b\[[0-9;]*m", "", sortie.stdout + sortie.stderr))
        time.sleep(.2)
    if not trouve:
        raise SystemExit("Continuwuity n'a pas affiché son token de départ")

    def poster(corps):
        requete = urllib.request.Request(adresse, json.dumps(corps).encode(), {"Content-Type": "application/json"})
        try:
            with urllib.request.urlopen(requete, timeout=10) as reponse:
                return json.load(reponse)
        except urllib.error.HTTPError as e:
            return json.load(e)

    compte = {"username": "admin", "password": secrets.token_hex(12)}
    session = poster(compte)["session"]
    cree = poster({**compte, "auth": {"type": "m.login.registration_token", "token": trouve[1], "session": session}})
    if "user_id" not in cree:
        raise SystemExit(f"premier compte refusé : {cree.get('errcode')} {cree.get('error')}")


def lancer_synapse(nom, dossier, reglages):
    port = PORTS[nom]
    base = {
        "server_name": f"{nom}.test", "public_baseurl": f"http://127.0.0.1:{port}/", "report_stats": False,
        "listeners": [{"port": port, "bind_addresses": ["127.0.0.1"], "type": "http", "resources": [
            {"names": ["client", "consent"] if "user_consent" in reglages else ["client"]}]}],
        "database": {"name": "sqlite3", "args": {"database": "/tmp/homeserver.db"}},
        "media_store_path": "/tmp/media", "signing_key_path": "/tmp/cle", "trusted_key_servers": [],
        "macaroon_secret_key": secrets.token_hex(16), "form_secret": secrets.token_hex(16),
        "enable_registration": True, "log_config": "/data/journal.yaml", "federation_domain_whitelist": [],
        "rc_registration": {"per_second": 100, "burst_count": 1000}, "rc_login": {
            c: {"per_second": 100, "burst_count": 1000} for c in ("address", "account", "failed_attempts")},
    }
    (dossier / "homeserver.yaml").write_text(json.dumps({**base, **reglages}))
    (dossier / "journal.yaml").write_text(json.dumps({
        "version": 1, "handlers": {"c": {"class": "logging.StreamHandler"}}, "root": {"level": "WARNING", "handlers": ["c"]}}))
    dossier.chmod(0o755)
    docker("run", "-d", "--rm", "--name", conteneur(nom), "--network", "host", "--tmpfs", "/tmp:mode=1777", "-v", f"{dossier}:/data:ro",
           "--user", f"{os.getuid()}:{os.getgid()}", "--entrypoint", "sh", SYNAPSE, "-c",
           "python -m synapse.app.homeserver -c /data/homeserver.yaml --generate-keys && exec python -m synapse.app.homeserver -c /data/homeserver.yaml")


def reglages_mail(dossier):
    conditions = dossier / "conditions" / "en"
    conditions.mkdir(parents=True)
    (conditions / "1.0.html").write_text("<!doctype html><title>Conditions</title><p>Conditions du banc")
    outils = f"http://127.0.0.1:{PORTS['outils']}"
    return {
        "registrations_require_3pid": ["email"],
        "email": {"smtp_host": "127.0.0.1", "smtp_port": PORTS["smtp"], "enable_tls": False, "notif_from": "Banc <banc@mail.test>"},
        "user_consent": {"template_dir": "/data/conditions", "version": "1.0", "require_at_registration": True, "policy_name": "Terms"},
        "password_config": {"policy": {"enabled": True, "minimum_length": 12, "require_digit": True}},
        "oidc_providers": [{
            "idp_id": "banc", "idp_name": "Keycloak", "discover": False, "issuer": outils, "client_id": "banc", "client_secret": "banc",
            "scopes": ["lire"], "authorization_endpoint": f"{outils}/sso/autoriser", "token_endpoint": f"{outils}/sso/jeton",
            "userinfo_endpoint": f"{outils}/sso/moi", "skip_verification": True,
            "user_mapping_provider": {"config": {"subject_claim": "sub", "localpart_template": "{{ user.login }}", "display_name_template": "{{ user.name }}"}},
        }],
    }


REGLAGES_CAPTCHA = {
    "enable_registration_captcha": True, "recaptcha_public_key": "banc", "recaptcha_private_key": "banc",
    "recaptcha_siteverify_api": f"http://127.0.0.1:{PORTS['outils']}/captcha",
}


def main():
    options = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    options.add_argument("--garder", action="store_true", help="laisse les serveurs tourner jusqu'à Entrée")
    options.add_argument("filtre", nargs="?", default="", help="nom d'un seul essai")
    args = options.parse_args()
    jeton = f"banc-{secrets.token_hex(6)}"
    for classe, cle in ((Outils, "outils"), (Boite, "smtp")):
        threading.Thread(target=Serveur(("127.0.0.1", PORTS[cle]), classe).serve_forever, daemon=True).start()
    noms = ["cw", "mail", "captcha"]
    with tempfile.TemporaryDirectory(prefix="sion-entrees-") as temporaire:
        dossiers = {nom: Path(temporaire, nom) for nom in noms[1:]}
        for dossier in dossiers.values():
            dossier.mkdir()
        try:
            lancer_continuwuity(jeton)
            lancer_synapse("mail", dossiers["mail"], reglages_mail(dossiers["mail"]))
            lancer_synapse("captcha", dossiers["captcha"], REGLAGES_CAPTCHA)
            for nom in noms:
                attendre(PORTS[nom])
            premier_compte()
            env = {**os.environ, "SION_BANC_JETON": jeton, "SION_BANC_OUTIL": str(Path(__file__).resolve()), "SION_BANC_PYTHON": sys.executable,
                   **{f"SION_BANC_{nom.upper()}": f"http://127.0.0.1:{port}" for nom, port in PORTS.items()}}
            if args.garder:
                print("\n".join(f"{cle}={valeur}" for cle, valeur in env.items() if cle.startswith("SION_BANC_")), flush=True)
                input("Entrée pour arrêter les serveurs… ")
                return 0
            commande = ["cargo", "test", "-p", "sion-matrix", "--test", "banc_entrees", "--", "--ignored", "--nocapture", args.filtre]
            code = subprocess.run([c for c in commande if c], cwd=ROOT / "src-tauri", env=env).returncode
            if code:
                for nom in noms:
                    print(f"── {nom}\n" + subprocess.run(["docker", "logs", "--tail", "25", conteneur(nom)], capture_output=True, text=True).stderr[-3000:])
            return code
        finally:
            for nom in noms:
                subprocess.run(["docker", "rm", "-f", conteneur(nom)], capture_output=True)


if __name__ == "__main__":
    if sys.argv[1:2] == ["navigateur"]:
        naviguer(sys.argv[2], dict(a.split("=", 1) for a in sys.argv[3:]))
    else:
        sys.exit(main())
