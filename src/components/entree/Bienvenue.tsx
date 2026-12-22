import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { useAuthStore } from "../../stores/useAuthStore";
import { useBienvenueStore } from "../../stores/useBienvenueStore";
import { useMatrixStore } from "../../stores/useMatrixStore";
import * as matrixService from "../../services/matrixService";
import { annuairePublic, apercuAcces, demanderAcces, type EntreeAnnuaire } from "../../services/matrixCore";
import { creerEspace, rejoindreEspace } from "../../services/espacesService";
import { adresseEspace } from "../../utils/espaces";
import { CarteMonProfil } from "../sidebar/CarteMonProfil";
import { UserAvatar } from "../sidebar/UserAvatar";
import { CadreEntree, Champ, Etapes, Icone, Refus, Titre, type NomIcone } from "./pieces";

/** Accueil d'un compte neuf, une fois validé : la clé, le profil, le premier
 *  espace. Même parcours que l'ordinateur (`sion-gpui/src/ui/onboarding.rs`). */
export function Bienvenue() {
  const { t } = useTranslation();
  const etape = useBienvenueStore((s) => s.etape);
  return (
    <CadreEntree>
      <Etapes noms={[t("bienvenue.stepSecurity"), t("bienvenue.stepProfile"), t("bienvenue.stepJoin")]} courante={etape} />
      {etape === 0 ? <Securite /> : etape === 1 ? <Profil /> : <Rejoindre />}
    </CadreEntree>
  );
}

const message = (e: unknown) => (e instanceof Error ? e.message : String(e));

function Securite() {
  const { t } = useTranslation();
  const cle = useMatrixStore((s) => s.generatedRecoveryKey);
  const creation = useMatrixStore((s) => s.bootstrapStep === "bootstrapping");
  const lu = useMatrixStore((s) => s.chiffrementLu);
  const nonVerifie = useMatrixStore((s) => s.needsVerification);
  const [occupe, setOccupe] = useState(false);
  const [erreur, setErreur] = useState<string | null>(null);
  const [rangee, setRangee] = useState(false);
  const [copiee, setCopiee] = useState(false);
  const partager = (window as unknown as { __SION_PARTAGE__?: { partagerTexte?(titre: string, texte: string): boolean } }).__SION_PARTAGE__;
  const suite = () => {
    // Plus de clé en mémoire : la fenêtre de la clé ne la montrera pas encore.
    if (cle) useMatrixStore.getState().dismissRecoveryKey();
    useBienvenueStore.getState().aller(1);
  };

  // Compte qui avait déjà une identité (créé ailleurs, ouvert par le
  // navigateur) : sa clé existe, il n'y a rien à créer ici.
  useEffect(() => {
    if (!lu || cle || !nonVerifie) return;
    let actif = true;
    void matrixService.checkNeedsBootstrap()
      .then((neuf) => { if (actif && !neuf) useBienvenueStore.getState().aller(1); })
      .catch(() => {});
    return () => { actif = false; };
  }, [lu, cle, nonVerifie]);

  const creer = async () => {
    setOccupe(true);
    setErreur(null);
    try {
      if (nonVerifie) await useMatrixStore.getState().bootstrapE2EE();
      else useMatrixStore.setState({ generatedRecoveryKey: await matrixService.regenerateRecoveryKey(), bootstrapStep: "showRecoveryKey" });
    } catch (e) {
      setErreur(message(e));
    }
    setOccupe(false);
  };
  const copier = async () => {
    await navigator.clipboard.writeText(cle!).then(() => {
      setCopiee(true);
      setTimeout(() => setCopiee(false), 2000);
    }).catch((e) => setErreur(message(e)));
  };

  return (
    <>
      <Titre titre={t("bienvenue.securityTitle")} texte={t("bienvenue.securityHelp")} />
      {cle ? (
        <>
          <div className="sion-bienvenue-cle">{cle.replace(/\s+/g, "").match(/.{1,4}/g)?.map((g, i) => <span key={i}>{g}</span>)}</div>
          <div className="sion-entree-pile">
            <button type="button" className="sion-entree-bouton" data-second onClick={() => void copier()}>{copiee ? t("bienvenue.keyCopied") : t("bienvenue.keyCopy")}</button>
            {partager?.partagerTexte && (
              <button type="button" className="sion-entree-bouton" data-second onClick={() => partager.partagerTexte!(t("bienvenue.keyShareTitle"), cle)}>{t("bienvenue.keyShare")}</button>
            )}
          </div>
          <label className="sion-entree-conditions">
            <input type="checkbox" checked={rangee} onChange={(e) => setRangee(e.target.checked)} />
            {t("bienvenue.keyConfirm")}
          </label>
          <Refus texte={erreur} />
          <button type="button" className="sion-entree-bouton" disabled={!rangee} onClick={suite}>{t("bienvenue.continue")}</button>
        </>
      ) : creation || occupe || !lu ? (
        <p role="status" className="sion-entree-doux">{t("bienvenue.keyCreating")}</p>
      ) : (
        <>
          <Refus texte={erreur ?? (nonVerifie ? t("bienvenue.keyFailed") : null)} />
          {!nonVerifie && !erreur && <p>{t("bienvenue.keyLost")}</p>}
          <button type="button" className="sion-entree-bouton" onClick={() => void creer()}>{nonVerifie || erreur ? t("bienvenue.retry") : t("bienvenue.keyCreate")}</button>
          <button type="button" className="sion-entree-lien" onClick={suite}>{t("bienvenue.continueWithoutKey")}</button>
          <p className="sion-entree-note">{t("bienvenue.keyLater")}</p>
        </>
      )}
    </>
  );
}

/** Nom proposé : celui du profil, sinon l'identifiant sans son serveur. */
const nomPropose = (nom: string | undefined, id: string) =>
  nom?.trim() && nom.trim() !== id ? nom.trim() : id.replace(/^@/, "").split(":")[0];

function Profil() {
  const { t } = useTranslation();
  const compte = useAuthStore((s) => s.credentials);
  const [nom, setNom] = useState(() => nomPropose(compte?.displayName, compte?.userId ?? ""));
  const [occupe, setOccupe] = useState(false);
  const [erreur, setErreur] = useState<string | null>(null);
  const suite = async () => {
    const choisi = nom.trim();
    if (choisi && choisi !== compte?.displayName) {
      setOccupe(true);
      setErreur(null);
      try {
        await matrixService.setDisplayName(choisi);
        useAuthStore.getState().updateCredentials({ displayName: choisi });
      } catch {
        setErreur(t("bienvenue.saveFailed"));
        setOccupe(false);
        return;
      }
    }
    useBienvenueStore.getState().aller(2);
  };
  return (
    <>
      <Titre titre={t("bienvenue.profileTitle")} texte={t("bienvenue.profileHelp")} />
      <CarteMonProfil nom={nom} onNom={setNom} />
      <div className="sion-bienvenue-apercu" aria-hidden="true">
        <UserAvatar name={nom || "?"} speaking={false} size="md" avatarUrl={compte?.avatarUrl} />
        <div><strong>{nom}</strong><span>{t("bienvenue.previewMessage")}</span></div>
      </div>
      <Refus texte={erreur} />
      <button type="button" className="sion-entree-bouton" disabled={occupe || !nom.trim()} onClick={() => void suite()}>{occupe ? t("bienvenue.saving") : t("bienvenue.continue")}</button>
    </>
  );
}

type Choix = "invitation" | "explorer" | "creer";

function Rejoindre() {
  const { t } = useTranslation();
  const [vue, setVue] = useState<Choix | null>(null);
  const [adresse, setAdresse] = useState("");
  const [nomEspace, setNomEspace] = useState("");
  const [occupe, setOccupe] = useState(false);
  const [erreur, setErreur] = useState<string | null>(null);
  const [fait, setFait] = useState<string | null>(null);
  const channels = useMatrixStore((s) => s.channels);
  const serveur = useAuthStore((s) => s.credentials?.userId.replace(/^[^:]*:/, "") ?? "");
  const rejoints = channels.filter((c) => c.isSpace && c.membership !== "invite").map((c) => c.name).join(", ");
  const terminer = () => useBienvenueStore.getState().finir();

  const agir = async (travail: () => Promise<void>): Promise<boolean> => {
    if (occupe) return false;
    setOccupe(true);
    setErreur(null);
    setFait(null);
    try {
      await travail();
      return true;
    } catch (e) {
      const texte = message(e);
      setErreur(texte.startsWith("spaces.") ? t(texte) : texte);
      return false;
    } finally {
      setOccupe(false);
    }
  };

  /** Entre, ou demande l'accès quand l'espace l'exige. */
  const entrer = (entree: string, nomConnu?: string) => agir(async () => {
    const { adresse: cible, via } = adresseEspace(entree);
    // Un serveur peut refuser l'aperçu et accepter l'entrée : pas bloquant.
    const apercu = await apercuAcces(cible, via).catch(() => null);
    if (apercu && !apercu.espace) throw new Error("spaces.notSpace");
    const nom = apercu?.nom ?? nomConnu ?? cible;
    const surDemande = (apercu?.regle === "knock" || apercu?.regle === "knock_restricted")
      && apercu.adhesion !== "invite" && apercu.adhesion !== "join";
    try {
      if (apercu?.regle === "knock" && surDemande) throw new Error("knock");
      await rejoindreEspace(entree);
      setFait(t("bienvenue.joinedNotice", { name: nom }));
    } catch (e) {
      if (!surDemande) throw e;
      await demanderAcces(cible, via);
      setFait(t("bienvenue.askedNotice", { name: nom }));
    }
  });
  const creer = () => agir(async () => {
    await creerEspace(nomEspace, "", false);
    terminer();
  });

  const retour = () => { setErreur(null); setFait(null); if (vue) setVue(null); else useBienvenueStore.getState().aller(1); };
  const notes = <><Refus texte={erreur} />{fait && <p role="status" className="sion-entree-aide" data-ton="bon">{fait}</p>}</>;
  const choix: [Choix, NomIcone, string, string][] = [
    ["invitation", "courriel", t("bienvenue.inviteTitle"), t("bienvenue.inviteHelp")],
    ["explorer", "globe", t("bienvenue.discoverTitle"), t("bienvenue.discoverHelp", { server: serveur })],
    ["creer", "personne", t("bienvenue.createTitle"), t("bienvenue.createHelp")],
  ];
  return (
    <>
      {!vue ? (
        <>
          <h1>{t("bienvenue.joinQuestion")}</h1>
          {rejoints && <p className="sion-entree-doux">{t("bienvenue.joined", { names: rejoints })}</p>}
          <div className="sion-entree-pile">
            {choix.map(([id, icone, titre, aide]) => (
              <button key={id} type="button" className="sion-bienvenue-choix" onClick={() => setVue(id)}>
                <Icone nom={icone} />
                <span><strong>{titre}</strong><span>{aide}</span></span>
              </button>
            ))}
          </div>
          <p className="sion-entree-note">{t("bienvenue.joinLater")}</p>
        </>
      ) : vue === "invitation" ? (
        <form className="sion-bienvenue-vue" onSubmit={(e) => { e.preventDefault(); void entrer(adresse); }}>
          <h1>{t("bienvenue.inviteTitle")}</h1>
          <Champ nom={t("bienvenue.inviteField")} value={adresse} onChange={(e) => setAdresse(e.target.value)} />
          {notes}
          <button type="submit" className="sion-entree-bouton" data-second disabled={occupe || !adresse.trim()}>{occupe ? t("bienvenue.joining") : t("bienvenue.join")}</button>
        </form>
      ) : vue === "explorer" ? (
        <Annuaire serveur={serveur} occupe={occupe} notes={notes} entrer={entrer} />
      ) : (
        <form className="sion-bienvenue-vue" onSubmit={(e) => { e.preventDefault(); void creer(); }}>
          <h1>{t("bienvenue.createTitle")}</h1>
          <Champ nom={t("bienvenue.spaceName")} value={nomEspace} autoCapitalize="sentences" onChange={(e) => setNomEspace(e.target.value)} />
          {notes}
          <button type="submit" className="sion-entree-bouton" data-second disabled={occupe || !nomEspace.trim()}>{occupe ? t("bienvenue.joining") : t("bienvenue.create")}</button>
        </form>
      )}
      <div className="sion-bienvenue-pied">
        <button type="button" className="sion-entree-lien" disabled={occupe} onClick={retour}>{vue ? t("bienvenue.allOptions") : t("bienvenue.back")}</button>
        <button type="button" className="sion-entree-bouton" disabled={occupe} onClick={terminer}>{t("bienvenue.finish")}</button>
      </div>
    </>
  );
}

function Annuaire({ serveur, occupe, notes, entrer }: {
  serveur: string;
  occupe: boolean;
  notes: React.ReactNode;
  entrer: (entree: string, nom?: string) => Promise<boolean>;
}) {
  const { t } = useTranslation();
  const [saisie, setSaisie] = useState(serveur);
  const [demande, setDemande] = useState({ serveur });
  const [reponse, setReponse] = useState<{ demande: object; entrees?: EntreeAnnuaire[]; erreur?: string } | null>(null);
  const [faites, setFaites] = useState<string[]>([]);
  const channels = useMatrixStore((s) => s.channels);
  useEffect(() => {
    let actif = true;
    annuairePublic(demande.serveur === serveur ? undefined : demande.serveur)
      .then((liste) => { if (actif) setReponse({ demande, entrees: liste.filter((e) => e.room_type === "m.space") }); })
      .catch((e) => { if (actif) setReponse({ demande, erreur: message(e) }); });
    return () => { actif = false; };
  }, [demande, serveur]);
  // La réponse d'un serveur quitté entre-temps ne s'affiche pas sous l'autre.
  const lue = reponse?.demande === demande ? reponse : null;
  return (
    <div className="sion-bienvenue-vue">
      <h1>{t("bienvenue.discoverTitle")}</h1>
      <form onSubmit={(e) => { e.preventDefault(); if (saisie.trim()) setDemande({ serveur: saisie.trim() }); }}>
        <Champ nom={t("bienvenue.server")} value={saisie} inputMode="url" onChange={(e) => setSaisie(e.target.value)}
          apres={<button type="submit" className="sion-entree-lien">{t("bienvenue.search")}</button>} />
      </form>
      {notes}
      <Refus texte={lue?.erreur ?? null} />
      {!lue && <p role="status" className="sion-entree-doux">{t("bienvenue.loading")}</p>}
      {lue?.entrees?.length === 0 && <p className="sion-entree-doux">{t("bienvenue.noSpaces")}</p>}
      {!!lue?.entrees?.length && (
        <ul className="sion-bienvenue-annuaire">
          {lue.entrees.map((e) => {
            const nom = e.name || e.room_id;
            const membre = e.membership === "join" || channels.some((c) => c.id === e.room_id && c.membership !== "invite");
            const surDemande = e.join_rule === "knock" || e.join_rule === "knock_restricted";
            const envoyee = !membre && (e.membership === "knock" || (surDemande && faites.includes(e.room_id)));
            const lien = `https://matrix.to/#/${encodeURIComponent(e.room_id)}?via=${encodeURIComponent(demande.serveur)}`;
            return (
              <li key={e.room_id}>
                <UserAvatar name={nom} speaking={false} size="md" />
                <div className="sion-bienvenue-espace">
                  <strong>{nom}</strong>
                  {e.topic && <span className="sion-bienvenue-sujet">{e.topic}</span>}
                  <span>{t("bienvenue.members", { count: e.num_joined_members ?? 0 })}</span>
                </div>
                <button type="button" className="sion-entree-lien" disabled={occupe || membre || envoyee}
                  onClick={() => void entrer(lien, nom).then((ok) => { if (ok) setFaites((f) => [...f, e.room_id]); })}>
                  {membre ? t("bienvenue.member") : envoyee ? t("bienvenue.asked") : surDemande ? t("bienvenue.ask") : t("bienvenue.join")}
                </button>
              </li>
            );
          })}
        </ul>
      )}
    </div>
  );
}
