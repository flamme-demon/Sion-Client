/**
 * Connexion et inscription, le serveur d'abord : Sion lui demande comment on
 * y entre, puis ne montre que ce qui sert (mot de passe, page du serveur,
 * fournisseur, token, e-mail, captcha, conditions). Mêmes écrans et mêmes
 * règles que l'ordinateur (sion-gpui/src/ui/login.rs) ; le téléphone ajoute
 * les QR codes.
 */
import { useCallback, useEffect, useRef, useState, type FormEvent } from "react";
import { useTranslation } from "react-i18next";
import i18n from "../i18n";
import { Attente, CadreEntree, Champ, Etapes, Icone, Message, Refus, ReglesMotDePasse, Titre, type Aide, type NomIcone } from "../components/entree/pieces";
import { ScannerQr, type QrLu } from "../components/qr/ScannerQr";
import { lireConnexionQr, type ConnexionQr } from "../services/connexionQr";
import { terminerDemarrage } from "../services/demarrage";
import {
  adresseServeur, caracteresRefuses, codeErreur, courrielComplet, documentPour, INJOIGNABLE, lireEntrees,
  motDePasseAccepte, nomInscription, nomServeur,
  type Disponibilite, type Entrees, type GenrePorte, type Porte, type SuiviEntree,
} from "../services/entree";
import { lireTexteInvitation, ouvrirEspaceInvitation, retenirEspaceInvitation, useInvitationStore } from "../services/invitationEntrante";
import { annulerEntree, jetonInscriptionValide, renvoyerCourriel, surEntree, verifierNom, type Invitation } from "../services/matrixCore";
import { moteurRust } from "../services/moteur";
import { useAuthStore } from "../stores/useAuthStore";
import { useMatrixStore } from "../stores/useMatrixStore";
import { openExternalUrl } from "../utils/openExternal";
import { SUR_ANDROID } from "../utils/plateforme";

/** Fin de frappe avant d'interroger le serveur. */
const PAUSE_FRAPPE_MS = 450;
const PORTES: Record<GenrePorte, { cle: string; icone: NomIcone }> = {
  invitation: { cle: "invitation", icone: "cle" },
  libre: { cle: "open", icone: "personne" },
  courriel: { cle: "mail", icone: "courriel" },
  captcha: { cle: "captcha", icone: "bouclier" },
  navigateur: { cle: "browser", icone: "globe" },
  fournisseur: { cle: "provider", icone: "globe" },
};

/** Token à vérifier dès que le serveur a répondu. */
interface Reprise { jeton: string; invitation: Invitation | null }
const echue = ({ invitation }: Reprise) => !!invitation?.expire && invitation.expire * 1000 <= Date.now();

export function LoginPage() {
  useEffect(terminerDemarrage, []);
  const { t } = useTranslation();
  const { login, loginJeton, register, entrerParNavigateur, isLoading: occupe, error, clearError, keyringUnavailable, restoreSession } = useAuthStore();
  const scanner = SUR_ANDROID && moteurRust();

  const [creer, setCreer] = useState(false);
  const [etape, setEtape] = useState<"serveur" | "compte">("serveur");
  const [saisieServeur, setSaisieServeur] = useState(() => {
    const garde = localStorage.getItem("sion_last_homeserver") ?? "";
    return garde.startsWith("http://") ? garde : nomServeur(garde);
  });
  // `null` : réponse attendue.
  const [entrees, setEntrees] = useState<Entrees | null>(null);
  const [choix, setChoix] = useState(0);
  const [jeton, setJeton] = useState("");
  const [etatJeton, setEtatJeton] = useState<"" | "verifie" | "refuse">("");
  const [invitation, setInvitation] = useState<Invitation | null>(null);
  const [perimee, setPerimee] = useState(false);
  const [identifiant, setIdentifiant] = useState(() => {
    const garde = localStorage.getItem("sion_last_username") ?? "";
    return garde.startsWith("@") ? garde.slice(1).split(":")[0] : garde;
  });
  const [nomVu, setNomVu] = useState<{ cle: string; resultat: Disponibilite } | null>(null);
  const [courriel, setCourriel] = useState("");
  const [courrielQuitte, setCourrielQuitte] = useState(false);
  const [motDePasse, setMotDePasse] = useState("");
  const [visible, setVisible] = useState(false);
  const [accord, setAccord] = useState(false);
  const [suivi, setSuivi] = useState<SuiviEntree>({ type: "repos" });
  const [scan, setScan] = useState<"" | "invitation" | "session">("");
  const [connexionQr, setConnexionQr] = useState<ConnexionQr | null>(null);

  const adresse = adresseServeur(saisieServeur);
  const serveur = nomServeur(saisieServeur);
  const porte: Porte | undefined = entrees?.portes[choix];
  // Le token se saisit aussi sans porte : seule une invitation peut en ouvrir une.
  const veutJeton = !!entrees && (porte ? porte.jeton : entrees.joignable);
  const politique = entrees?.politique ?? INJOIGNABLE.politique;
  const page = entrees?.page || serveur;

  // ── Serveur et invitation ────────────────────────────────────────────────

  const ticket = useRef(0);
  const enAttente = useRef<Reprise | null>(null);

  const ouvrirCompte = () => { setEtatJeton(""); setPerimee(false); setCourrielQuitte(false); setEtape("compte"); };

  /** Token refusé : celui d'un lien vaut pour toute l'invitation, qui n'est
   *  plus à corriger mais à redemander. */
  const refuserJeton = (parLien: boolean) => {
    setEtape("serveur");
    setEtatJeton("refuse");
    setPerimee(parLien);
    if (!parLien) return;
    setInvitation(null);
    setJeton("");
  };

  const verifierJeton = async (cible: string, { jeton: valeur, invitation: lue }: Reprise) => {
    const n = ticket.current;
    setEtatJeton("verifie");
    // `null` : ce serveur ne sait pas vérifier un token à part, l'inscription tranchera.
    const valable = moteurRust() ? await jetonInscriptionValide(cible, valeur).catch(() => null) : null;
    if (n !== ticket.current) return;
    if (valable === false) refuserJeton(!!lue);
    else ouvrirCompte();
  };

  /** Oublie ce qu'on savait du serveur et le redemande. */
  const sonder = async (cible: string, attendre: number, reprise: Reprise | null = null) => {
    const n = ++ticket.current;
    enAttente.current = null;
    setEtape("serveur");
    setEntrees(null);
    setChoix(0);
    setEtatJeton("");
    setPerimee(false);
    setAccord(false);
    if (!cible) return;
    if (attendre) await new Promise((fini) => setTimeout(fini, attendre));
    if (n !== ticket.current) return;
    const lues = await lireEntrees(cible);
    if (n !== ticket.current) return;
    setEntrees(lues);
    if (!reprise) return;
    if (!lues.joignable) { enAttente.current = reprise; return; }
    const place = lues.portes.findIndex((p) => p.jeton);
    if (place < 0 || echue(reprise)) { refuserJeton(!!reprise.invitation); return; }
    setChoix(place);
    await verifierJeton(cible, reprise);
  };

  const changerServeur = (valeur: string) => {
    setSaisieServeur(valeur);
    clearError();
    if (adresseServeur(valeur) !== adresse) void sonder(adresseServeur(valeur), PAUSE_FRAPPE_MS);
  };

  /** Lien ouvert par Android, QR code scanné ou lien collé. */
  const appliquerInvitation = (lue: Invitation) => {
    setCreer(true);
    setSaisieServeur(lue.serveur);
    setJeton(lue.jeton);
    setInvitation(lue);
    clearError();
    void sonder(adresseServeur(lue.serveur), 0, { jeton: lue.jeton, invitation: lue });
  };

  // Au montage : le serveur gardé est sondé, sauf si une invitation attend.
  const initial = useRef({ appliquerInvitation, sonder, adresse });
  useEffect(() => { initial.current.appliquerInvitation = appliquerInvitation; });
  useEffect(() => {
    const prendre = (lue: Invitation | null) => {
      if (!lue) return false;
      useInvitationStore.getState().oublier();
      initial.current.appliquerInvitation(lue);
      return true;
    };
    queueMicrotask(() => {
      if (!prendre(useInvitationStore.getState().invitation)) void initial.current.sonder(initial.current.adresse, 0);
    });
    return useInvitationStore.subscribe((etat) => { prendre(etat.invitation); });
  }, []);

  const lienTape = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const changerJeton = (valeur: string) => {
    setJeton(valeur);
    setEtatJeton("");
    clearError();
    if (invitation && invitation.jeton !== valeur.trim()) setInvitation(null);
    clearTimeout(lienTape.current);
    if (!/inscription/i.test(valeur)) return;
    // Tapé lettre à lettre, un lien se lit déjà avant sa fin.
    lienTape.current = setTimeout(() => {
      void lireTexteInvitation(valeur).then((lue) => { if (lue) initial.current.appliquerInvitation(lue); });
    }, 250);
  };

  const lireQrInvitation = async ({ texte }: QrLu): Promise<string | null> => {
    const lue = await lireTexteInvitation(texte);
    if (!lue) return t("entry.notInvitation");
    appliquerInvitation(lue);
    return null;
  };

  const lireQrSession = ({ texte }: QrLu): string | null => {
    const lue = lireConnexionQr(texte);
    if (!lue) return t("qr.notLoginCode");
    setConnexionQr(lue);
    changerServeur(lue.serveur);
    void loginJeton(lue.serveur, lue.jeton).catch(() => setConnexionQr(null));
    return null;
  };

  // ── Identifiant ──────────────────────────────────────────────────────────

  const nom = nomInscription(identifiant);
  const refuses = caracteresRefuses(nom);
  const cleNom = `${adresse} ${nom}`;
  const vu = nomVu?.cle === cleNom ? nomVu.resultat : null;
  const aVerifier = creer && etape === "compte" && !!nom && !refuses.length && !vu;
  useEffect(() => {
    if (!aVerifier) return;
    let perime = false;
    const minuterie = setTimeout(() => {
      const reponse = moteurRust() ? verifierNom(adresse, nom) : Promise.resolve<Disponibilite>({ type: "inconnue" });
      void reponse.catch((): Disponibilite => ({ type: "inconnue" })).then((resultat) => {
        if (!perime) setNomVu({ cle: cleNom, resultat });
      });
    }, PAUSE_FRAPPE_MS);
    return () => { perime = true; clearTimeout(minuterie); };
  }, [aVerifier, adresse, nom, cleNom]);

  const aideNom = (): Aide => {
    if (!nom) return { texte: t("entry.usernameOnce") };
    if (refuses.length) {
      const chars = refuses.map((c) => /\s/.test(c) ? t("entry.usernameSpace") : t("entry.usernameQuoted", { text: c })).join(", ");
      return { texte: t("entry.usernameForbidden", { chars }), ton: "erreur" };
    }
    switch (vu?.type) {
      case undefined: return { texte: t("entry.serverChecking") };
      case "libre": return { texte: t("entry.usernameFree", { name: nom }), ton: "bon" };
      case "pris": return { texte: t("entry.usernameTaken", { name: nom, server: serveur }), ton: "erreur" };
      case "refuse": return { texte: t("entry.usernameRefused", { server: serveur, reason: vu.message }), ton: "erreur" };
      case "inconnue": return { texte: t("entry.usernameUnknown", { server: serveur }) };
    }
  };
  const nomUtilisable = vu?.type === "libre" || vu?.type === "inconnue";
  const pret = !!porte && nomUtilisable && motDePasseAccepte(politique, motDePasse)
    && (!porte.courriel || courrielComplet(courriel)) && (!porte.conditions || accord);

  // ── Entrée ───────────────────────────────────────────────────────────────

  // Page à ouvrir ou e-mail à confirmer, annoncés par le cœur.
  useEffect(() => {
    if (!moteurRust()) return;
    let arret: (() => void) | undefined;
    let demonte = false;
    void surEntree((recu) => {
      setSuivi(recu);
      if (recu.type === "page") void openExternalUrl(recu.url);
    }).then((fin) => { if (demonte) fin(); else arret = fin; });
    return () => { demonte = true; arret?.(); };
  }, []);

  /** Refus qui se corrigent dans l'écran ; les autres s'affichent tels quels. */
  const echec = useRef((_err: unknown) => {});
  useEffect(() => {
    echec.current = (err) => {
      setSuivi({ type: "repos" });
      const code = codeErreur(err);
      if (creer && code === "M_USER_IN_USE") {
        clearError();
        setNomVu({ cle: cleNom, resultat: { type: "pris" } });
      } else if (creer && code === "M_INVALID_TOKEN") {
        clearError();
        // Le serveur n'offre peut-être plus d'inscription du tout.
        void sonder(adresse, 0);
        refuserJeton(!!invitation);
        setJeton("");
      } else if (code === "M_SION_ETAPES") {
        void sonder(adresse, 0);
      }
    };
  });
  const entrer = async (travail: Promise<void>) => {
    try { await travail; } catch (err) { echec.current(err); }
  };

  const creerCompte = async () => {
    if (!porte) return;
    await register(adresse, {
      identifiant: nom,
      motDePasse,
      jeton: porte.jeton ? jeton.trim() : undefined,
      courriel: porte.courriel ? courriel.trim() : undefined,
      conditions: accord,
    });
    const compte = useAuthStore.getState();
    retenirEspaceInvitation(invitation, compte.credentials?.userId);
    // Serveur sans validation déjà synchronisé : l'espace s'ouvre tout de suite.
    if (compte.credentials && !compte.isSuspended && useMatrixStore.getState().connectionStatus === "connected") {
      void ouvrirEspaceInvitation(compte.credentials.userId);
    }
  };

  const reessayer = () => { clearError(); void sonder(adresse, 0, enAttente.current); };

  const suite = () => {
    if (!entrees || occupe) return;
    clearError();
    if (!entrees.joignable) return reessayer();
    if (!creer) {
      return void entrer(entrees.connexion.navigateur ? entrerParNavigateur(adresse, null, false) : login(adresse, identifiant.trim(), motDePasse));
    }
    if (etape === "compte") return void entrer(creerCompte());
    // Serveur fermé : un token collé a pu rouvrir l'inscription.
    if (!porte) return void sonder(adresse, 0, { jeton: jeton.trim(), invitation });
    if (porte.genre === "navigateur") return void entrer(entrerParNavigateur(adresse, null, true));
    if (porte.jeton) return void verifierJeton(adresse, { jeton: jeton.trim(), invitation });
    ouvrirCompte();
  };
  const envoyer = (e: FormEvent) => { e.preventDefault(); if (actif) suite(); };

  const basculer = () => {
    clearError();
    setCreer(!creer);
    setEtape("serveur");
    setEtatJeton("");
  };

  const abandonner = useCallback(() => {
    setSuivi({ type: "repos" });
    void annulerEntree().catch(() => {});
  }, []);

  // ── Affichage ────────────────────────────────────────────────────────────

  const etapes = (p: Porte) => p.genre === "navigateur" || p.genre === "fournisseur"
    ? [t("entry.steps.server"), t("entry.steps.browser")]
    : [t("entry.steps.server"), t("entry.steps.account"), ...(p.courriel ? [t("entry.steps.mail")] : []), ...(p.captcha ? [t("entry.steps.captcha")] : [])];
  const textePorte = (p: Porte) => {
    const lignes = [t(`entry.door.${PORTES[p.genre].cle}.text`, { server: serveur, page })];
    if (p.courriel && p.genre !== "courriel") lignes.push(t("entry.door.alsoMail"));
    if (p.captcha && p.genre !== "captcha") lignes.push(t("entry.door.alsoCaptcha"));
    if (p.conditions) lignes.push(t("entry.door.alsoTerms"));
    return lignes.join(" ");
  };

  if (suivi.type !== "repos") {
    const parCourriel = suivi.type === "courriel";
    const noms = creer && porte ? etapes(porte) : [];
    const courante = noms.indexOf(parCourriel ? t("entry.steps.mail") : suivi.motif === "captcha" ? t("entry.steps.captcha") : t("entry.steps.browser"));
    return (
      <CadreEntree>
        {courante > 0 && <Etapes noms={noms} courante={courante} />}
        {parCourriel ? (
          <Attente
            icone="courriel"
            titre={t("entry.mailTitle")}
            texte={t("entry.mailText", { email: suivi.adresse })}
            note={suivi.envois > 1 ? { texte: t("entry.mailResent") } : undefined}
            action={{ nom: t("entry.mailResend"), faire: () => void renvoyerCourriel() }}
            autre={{ nom: t("entry.mailChange"), faire: abandonner }}
          />
        ) : (
          <Attente
            icone={suivi.motif === "captcha" ? "bouclier" : "globe"}
            titre={suivi.motif === "captcha" ? t("entry.captchaTitle") : t("entry.browserTitle")}
            texte={suivi.motif === "captcha" ? t("entry.captchaText", { server: serveur }) : t("entry.browserText", { page })}
            action={{ nom: t("entry.reopen"), faire: () => void openExternalUrl(suivi.url) }}
            autre={{ nom: t("entry.cancel"), faire: abandonner }}
          />
        )}
      </CadreEntree>
    );
  }

  const joignable = !!entrees?.joignable;
  const parPage = joignable && !!entrees?.connexion.navigateur;
  const compte = creer && etape === "compte" && !!porte;
  const parFournisseur = creer && porte?.genre === "fournisseur";
  const champMotDePasse = (
    <Champ
      nom={t("entry.password")}
      // Le remplissage automatique d'Android demande un vrai champ de mot de passe.
      type={visible ? "text" : "password"}
      name="password"
      autoComplete={compte ? "new-password" : "current-password"}
      value={motDePasse}
      disabled={occupe}
      onChange={(e) => setMotDePasse(e.target.value)}
      apres={<button type="button" className="sion-entree-lien" aria-pressed={visible} onClick={() => setVisible(!visible)}>{visible ? t("entry.hide") : t("entry.show")}</button>}
    >
      {compte && <ReglesMotDePasse politique={politique} motDePasse={motDePasse} />}
    </Champ>
  );
  const champServeur = (
    <Champ
      nom={t("entry.server")}
      inputMode="url"
      autoComplete="off"
      value={saisieServeur}
      disabled={occupe}
      onChange={(e) => changerServeur(e.target.value)}
      apres={adresse && (
        <span className="sion-entree-etat" style={{ "--etat": `var(--color-${!entrees ? "yellow" : joignable ? "green" : "error"})` } as React.CSSProperties}>
          {!entrees ? t("entry.serverChecking") : !joignable ? t("entry.serverUnreachable") : entrees.logiciel?.split(" ")[0] ?? t("entry.serverReachable")}
        </span>
      )}
    />
  );
  const silence = !adresse ? null : !entrees
    ? <p role="status" className="sion-entree-doux">{t("entry.probing")}</p>
    : !joignable && <Message ton="erreur" icone="coupe" titre={t("entry.unreachableTitle")} texte={t("entry.unreachableText")} />;
  const fournisseurs = joignable && !!entrees?.connexion.fournisseurs.length && (
    <div className="sion-entree-fournisseurs" data-creer={creer || undefined}>
      {entrees.connexion.fournisseurs.map((f, i) => {
        const complet = t("entry.continueWith", { provider: f.nom ?? t("entry.providerUnnamed") });
        return (
          <button key={f.id ?? i} type="button" className="sion-entree-bouton" data-second disabled={occupe} aria-label={complet} onClick={() => { clearError(); void entrer(entrerParNavigateur(adresse, f, creer)); }}>
            {creer || !f.nom ? complet : f.nom}
          </button>
        );
      })}
    </div>
  );

  let action = t("entry.continue");
  let actif = !occupe && !!entrees && !!adresse;
  if (entrees && !joignable) action = t("entry.retry");
  else if (!creer) {
    action = occupe ? t("entry.signingIn") : parPage ? t("entry.continueBrowser") : t("entry.signInTitle");
    actif &&= parPage || (!!identifiant.trim() && !!motDePasse);
  } else if (compte) {
    action = occupe ? t("entry.creating") : t("entry.create");
    actif &&= pret;
  } else {
    if (etatJeton === "verifie") action = t("entry.serverChecking");
    else if (porte?.genre === "navigateur") action = t("entry.continueBrowser");
    actif &&= etatJeton !== "verifie" && (!veutJeton || !!jeton.trim());
  }

  return (
    <CadreEntree logo={!creer}>
      {scan && (
        <ScannerQr
          titre={scan === "invitation" ? t("entry.scanInvitation") : t("entry.scanSession")}
          aide={scan === "invitation" ? t("auth.scanInvitationHelp") : t("qr.scanLoginHelp")}
          onLu={scan === "invitation" ? lireQrInvitation : lireQrSession}
          onFermer={() => setScan("")}
        />
      )}
      {creer && porte && <Etapes noms={etapes(porte)} courante={compte ? 1 : 0} />}
      {compte
        ? <Titre titre={t("entry.accountTitle")} texte={t("entry.accountSubtitle")} />
        : creer
          ? <Titre titre={t("entry.signUpTitle")} texte={t("entry.signUpSubtitle")} />
          : <Titre titre={t("entry.signInTitle")} texte={t("entry.signInSubtitle")} />}

      {!creer && scanner && (
        <>
          <div className="sion-entree-pile">
            <button type="button" className="sion-entree-bouton" disabled={occupe} onClick={() => { clearError(); setScan("session"); }}>
              <Icone nom="qr" taille={20} />{t("entry.scanSession")}
            </button>
            <p className="sion-entree-note">{connexionQr && occupe ? t("qr.loggingInAs", { user: connexionQr.utilisateur }) : t("entry.scanSessionHint")}</p>
          </div>
          <div className="sion-entree-ou">{parPage ? t("entry.inBrowser") : t("entry.byHand")}</div>
        </>
      )}

      <form className="sion-entree-colonne" noValidate onSubmit={envoyer}>
        {compte ? (
          <>
            <div className="sion-entree-recap">
              <Icone nom="coche" taille={18} epaisseur={2.4} />
              <span>{t("entry.recap", { server: serveur, door: t(`entry.door.${PORTES[porte.genre].cle}.short`) })}</span>
              <button type="button" className="sion-entree-lien" disabled={occupe} onClick={() => { clearError(); setEtape("serveur"); }}>{t("entry.edit")}</button>
            </div>
            <Champ
              nom={t("entry.username")}
              name="username"
              autoComplete="username"
              placeholder={t("entry.usernamePlaceholder")}
              value={identifiant}
              disabled={occupe}
              onChange={(e) => setIdentifiant(e.target.value)}
              onBlur={() => setIdentifiant(nom)}
              avant={<span className="sion-entree-suffixe">@</span>}
              apres={<span className="sion-entree-suffixe">:{serveur}</span>}
              refuse={aideNom().ton === "erreur"}
              aide={aideNom()}
            />
            {porte.courriel && (() => {
              const incomplet = courrielQuitte && !!courriel && !courrielComplet(courriel);
              return (
                <Champ
                  nom={t("entry.email")}
                  type="email"
                  autoComplete="email"
                  placeholder={t("entry.emailPlaceholder")}
                  value={courriel}
                  disabled={occupe}
                  onChange={(e) => setCourriel(e.target.value)}
                  onBlur={() => setCourrielQuitte(true)}
                  refuse={incomplet}
                  aide={incomplet ? { texte: t("entry.emailIncomplete"), ton: "erreur" } : { texte: t("entry.emailHint") }}
                />
              );
            })()}
            {champMotDePasse}
            {porte.conditions && (
              <div>
                <label className="sion-entree-conditions">
                  <input type="checkbox" checked={accord} disabled={occupe} onChange={(e) => setAccord(e.target.checked)} />
                  <span>{t("entry.termsAccept", { server: serveur })}</span>
                </label>
                <div className="sion-entree-documents">
                  {entrees?.conditions.map((d) => documentPour(d, i18n.language.slice(0, 2))).filter(Boolean).map((d) => (
                    <button key={d.url} type="button" className="sion-entree-lien" onClick={() => void openExternalUrl(d.url)}>{d.nom}</button>
                  ))}
                </div>
              </div>
            )}
          </>
        ) : creer ? (
          <>
            {champServeur}
            {silence}
            {perimee
              ? <Message ton="neutre" icone="sablier" titre={t("entry.spentTitle")} texte={t("entry.spentText", { server: serveur })} />
              : entrees?.refus === "fermee"
                ? <Message ton="neutre" icone="interdit" titre={t("entry.closedTitle")} texte={t("entry.closedText", { server: serveur })} />
                : entrees?.refus === "etapeInconnue"
                  && <Message ton="neutre" icone="interdit" titre={t("entry.unknownTitle")} texte={t("entry.unknownText", { server: serveur })} />}
            {entrees?.portes.length === 1 && porte && !perimee && (
              <Message icone={PORTES[porte.genre].icone} titre={t(`entry.door.${PORTES[porte.genre].cle}.alone`)} texte={textePorte(porte)} />
            )}
            {!!entrees && entrees.portes.length > 1 && (
              <fieldset className="sion-entree-choix">
                <legend>{t("entry.choose")}</legend>
                {entrees.portes.map((p, i) => (
                  <label key={i} className="sion-entree-porte" data-choisie={i === choix || undefined}>
                    <Icone nom={PORTES[p.genre].icone} />
                    <span><strong>{t(`entry.door.${PORTES[p.genre].cle}.title`)}</strong><span className="sion-entree-doux">{textePorte(p)}</span></span>
                    <input type="radio" name="porte" checked={i === choix} onChange={() => { setChoix(i); setEtatJeton(""); }} />
                  </label>
                ))}
              </fieldset>
            )}
            {veutJeton && scanner && (
              <>
                <button type="button" className="sion-entree-bouton" disabled={occupe} onClick={() => { clearError(); setScan("invitation"); }}>
                  <Icone nom="qr" taille={20} />{t("entry.scanInvitation")}
                </button>
                <div className="sion-entree-ou">{t("entry.byHand")}</div>
              </>
            )}
            {veutJeton && (
              <Champ
                nom={!porte || perimee ? t("entry.tokenNewLabel") : t("entry.tokenLabel")}
                autoComplete="off"
                placeholder={t("entry.tokenPlaceholder")}
                value={jeton}
                disabled={occupe}
                onChange={(e) => changerJeton(e.target.value)}
                refuse={etatJeton === "refuse" && !perimee}
                aide={etatJeton === "refuse" && !perimee ? { texte: t("entry.tokenInvalid"), ton: "erreur" } : undefined}
              />
            )}
          </>
        ) : (
          <>
            {champServeur}
            {silence}
            {joignable && !parPage && (
              <>
                <Champ
                  nom={t("entry.username")}
                  name="username"
                  autoComplete="username"
                  placeholder={t("entry.usernamePlaceholder")}
                  value={identifiant}
                  disabled={occupe}
                  onChange={(e) => setIdentifiant(e.target.value)}
                />
                {champMotDePasse}
              </>
            )}
          </>
        )}

        <Refus texte={error} />
        {keyringUnavailable && (
          <button type="button" className="sion-entree-bouton" data-second disabled={occupe} onClick={() => void restoreSession()}>{t("auth.retryKeyring")}</button>
        )}
        <div className="sion-entree-pile">
          {!parFournisseur && <button type="submit" className="sion-entree-bouton" disabled={!actif}>{action}</button>}
          {!creer && fournisseurs && <div className="sion-entree-ou">{t("entry.orWith")}</div>}
          {(!creer || parFournisseur) && fournisseurs}
          {!creer && parPage && <p className="sion-entree-note">{t("entry.signInOn", { page })}</p>}
          {compte && porte.jeton && <p className="sion-entree-note">{t("entry.approvalHint")}</p>}
        </div>
      </form>

      <div className="sion-entree-bascule">
        {creer ? t("entry.haveAccount") : t("entry.noAccount")}
        <button type="button" className="sion-entree-lien" disabled={occupe} onClick={basculer}>{creer ? t("entry.signInTitle") : t("entry.signUpTitle")}</button>
      </div>
    </CadreEntree>
  );
}
